//! The per-role Redis users of `mq::acl`: a worker user runs everything a
//! worker does and is refused what only servers write.

use common::liveness::NodeRole;
use common::worker::{Task, TaskReply, TaskResult};
use mq::{Mq, ReplyOutcome, Settled};

const BASE: &str = "ops";

fn task(id: &str) -> Task {
    Task {
        id: id.to_string(),
        task_type: "operation".into(),
        executor_name: "operation".into(),
        payload: serde_json::json!({}),
        reply_to: "server-1".into(),
        operation_batch_id: None,
        trace_context: None,
        judgement: None,
    }
}

async fn conn(url: &str) -> redis::aio::MultiplexedConnection {
    redis::Client::open(url)
        .unwrap()
        .get_multiplexed_async_connection()
        .await
        .unwrap()
}

/// Create `user` with `rules`, run as the default user.
async fn create_user(admin: &mut redis::aio::MultiplexedConnection, user: &str, rules: &[String]) {
    let mut cmd = redis::cmd("ACL");
    cmd.arg("SETUSER").arg(user).arg("on").arg(">secret");
    for rule in rules {
        cmd.arg(rule);
    }
    let _: () = cmd.query_async(admin).await.unwrap();
}

/// Whether Redis refused a command for lack of permission.
fn refused<T: std::fmt::Debug>(result: redis::RedisResult<T>) -> bool {
    match result {
        Err(e) => e.code() == Some("NOPERM") || e.to_string().contains("NOPERM"),
        Ok(v) => panic!("allowed: {v:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_worker_user_runs_a_worker_and_writes_nothing_only_servers_write() {
    let (_container, url) = common::test_util::redis().await;
    let mut admin = conn(&url).await;
    create_user(&mut admin, "server", &mq::acl::server()).await;
    create_user(
        &mut admin,
        "lab-pc-1",
        &mq::acl::worker(BASE, Some("lab-pc-1")),
    )
    .await;
    let as_user = |user: &str| url.replacen("redis://", &format!("redis://{user}:secret@"), 1);

    // The server publishes a task, and relays its clock.
    let server = Mq::connect(&as_user("server"), BASE).await.unwrap();
    let _server_claim = common::node_identity::NodeClaim::claim_at_boot(
        redis::Client::open(as_user("server")).unwrap(),
        BASE,
        NodeRole::Server,
        "server-1",
        serde_json::json!({}),
    )
    .await
    .unwrap()
    .own_stream(
        server.topology().reply("server-1"),
        mq::REPLY_STREAM_TTL,
        || {},
    )
    .spawn_heartbeat(|| serde_json::json!({}));
    let mut server_conn = conn(&as_user("server")).await;
    let clock_key = format!("{BASE}:platform-clock");
    let _: () = redis::cmd("SET")
        .arg(&clock_key)
        .arg("0 100 0")
        .query_async(&mut server_conn)
        .await
        .unwrap();

    // The worker claims its id, consumes the task, marks it started, replies,
    // settles it, and uses its cache and the server's clock and cancel keys.
    let worker_url = as_user("lab-pc-1");
    let accepting = || serde_json::json!({ "intake": { "state": "accepting" } });
    let worker_claim = common::node_identity::NodeClaim::claim_at_boot(
        redis::Client::open(worker_url.as_str()).unwrap(),
        BASE,
        NodeRole::Worker,
        "lab-pc-1",
        accepting(),
    )
    .await
    .unwrap()
    .announce_changes(|payload| payload["intake"].clone());
    assert_eq!(
        worker_claim.renew(accepting()).await.unwrap(),
        common::node_identity::RenewOutcome::Renewed
    );
    let mut worker_heartbeat = worker_claim.spawn_heartbeat(accepting);
    let worker = Mq::connect(&worker_url, BASE).await.unwrap();
    let tasks = worker.task_consumer("lab-pc-1");
    tasks.ensure_groups().await.unwrap();
    server.publish_task(&task("t1"), None).await.unwrap();
    let delivery = tasks.reader().read(1).await.unwrap().remove(0);
    tasks.mark_started(&delivery.entry).await.unwrap();
    let reply = TaskReply::Completed {
        result: TaskResult {
            task_id: "t1".into(),
            success: true,
            output: serde_json::json!({}),
            error: None,
            task_type: None,
            operation: None,
            worker_id: None,
            fault: None,
        },
    };
    assert_eq!(
        worker.publish_reply("server-1", &reply).await.unwrap(),
        ReplyOutcome::Delivered
    );
    assert_eq!(tasks.ack(&delivery.entry).await.unwrap(), Settled::Done);
    worker.drain_unread_private_streams().await.unwrap();
    tasks.reclaim(1, &[]).await.unwrap();

    let mut w = conn(&worker_url).await;
    let _: () = redis::cmd("SET")
        .arg(format!("{BASE}:task-cache:k"))
        .arg("{}")
        .arg("NX")
        .query_async(&mut w)
        .await
        .unwrap();
    let relayed: Option<String> = redis::cmd("GET")
        .arg(&clock_key)
        .query_async(&mut w)
        .await
        .unwrap();
    assert_eq!(relayed.as_deref(), Some("0 100 0"));
    let cancel =
        common::cancel::RedisCancelChecker::new(redis::Client::open(worker_url.as_str()).unwrap());
    assert!(!cancel.is_cancelled(Some("b"), "t1").await.unwrap());

    // The worker's claim renews and is released at shutdown.
    worker_heartbeat.shutdown().await;
    let liveness: Option<String> = redis::cmd("GET")
        .arg(NodeRole::Worker.key(BASE, "lab-pc-1"))
        .query_async(&mut server_conn)
        .await
        .unwrap();
    assert_eq!(liveness, None, "released");

    // What only servers write.
    let set = |key: String| {
        let mut w = w.clone();
        async move {
            redis::cmd("SET")
                .arg(key)
                .arg("x")
                .query_async::<()>(&mut w)
                .await
        }
    };
    assert!(refused(set(clock_key.clone()).await), "the relayed clock");
    assert!(
        refused(set(NodeRole::Worker.key(BASE, "lab-pc-2")).await),
        "another worker's liveness"
    );
    assert!(
        refused(set(NodeRole::Server.key(BASE, "server-1")).await),
        "a server's liveness"
    );
    assert!(
        refused(set(common::cancel::cancel_op_key("t1")).await),
        "a cancel key"
    );
    assert!(
        refused(set(format!("{BASE}:log:submissions")).await),
        "a server's rate log"
    );
    assert!(
        refused(
            redis::cmd("CONFIG")
                .arg("GET")
                .arg("maxmemory")
                .query_async::<Vec<String>>(&mut w)
                .await
        ),
        "administration"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_worker_user_answers_log_queries_for_itself_only() {
    let (_container, url) = common::test_util::redis().await;
    let mut admin = conn(&url).await;
    create_user(
        &mut admin,
        "lab-pc-1",
        &mq::acl::worker(BASE, Some("lab-pc-1")),
    )
    .await;
    let worker_url = url.replacen("redis://", "redis://lab-pc-1:secret@", 1);
    let client = redis::Client::open(worker_url.as_str()).unwrap();

    // It listens on its own channel, never another worker's.
    let mut own = client.get_async_pubsub().await.unwrap();
    own.subscribe(common::node_logs::channel(NodeRole::Worker, "lab-pc-1"))
        .await
        .unwrap();
    let mut other = client.get_async_pubsub().await.unwrap();
    let denied = other
        .subscribe(common::node_logs::channel(NodeRole::Worker, "lab-pc-2"))
        .await;
    assert!(denied.is_err(), "another worker's channel");

    // It writes an answer and reads none, not even another worker's.
    let mut w = conn(&worker_url).await;
    let key = common::node_logs::reply_key("r1");
    redis::cmd("SET")
        .arg(&key)
        .arg("{}")
        .arg("EX")
        .arg(30)
        .query_async::<()>(&mut w)
        .await
        .unwrap();
    assert!(
        refused(
            redis::cmd("GET")
                .arg(&key)
                .query_async::<Option<String>>(&mut w)
                .await
        ),
        "a reply"
    );
}
