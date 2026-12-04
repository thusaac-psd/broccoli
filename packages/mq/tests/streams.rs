//! The queue against a real Redis: delivery, redelivery, dead letters, reply
//! routing and Redis restarts, each checked for lost messages.

use std::collections::BTreeSet;
use std::time::Duration;

use common::liveness::{NodeRole, TTL};
use common::worker::{Intake, Task, TaskReply, TaskResult};
use common::{DlqEnvelope, DlqErrorCode, DlqMessageType};
use mq::{CLAIM_IDLE, Delivery, MAX_DELIVERIES, Mq, ReplyOutcome, Route, Settled};
use testcontainers::ImageExt;
use testcontainers::runners::AsyncRunner;
use testcontainers_modules::redis::Redis;

const BASE: &str = "ops";

use common::test_util::{redis, restartable_redis, start_again};

async fn admin(url: &str) -> redis::aio::MultiplexedConnection {
    redis::Client::open(url)
        .unwrap()
        .get_multiplexed_async_connection()
        .await
        .unwrap()
}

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

fn envelope(id: &str) -> DlqEnvelope {
    DlqEnvelope {
        message_id: id.to_string(),
        message_type: DlqMessageType::OperationTask,
        submission_id: None,
        payload: serde_json::json!({ "task_id": id }),
        error_code: DlqErrorCode::MaxRetriesExceeded,
        error_message: "boom".into(),
        retry_history: vec![],
    }
}

fn ids(deliveries: &[Delivery<Task>]) -> BTreeSet<String> {
    deliveries
        .iter()
        .map(|d| d.payload.as_ref().unwrap().id.clone())
        .collect()
}

async fn set_live(conn: &mut redis::aio::MultiplexedConnection, role: NodeRole, id: &str) {
    set_liveness(conn, role, id, &Intake::Accepting).await;
}

/// The liveness key of a node whose heartbeat says `intake`.
async fn set_liveness(
    conn: &mut redis::aio::MultiplexedConnection,
    role: NodeRole,
    id: &str,
    intake: &Intake,
) {
    let _: () = redis::cmd("SET")
        .arg(role.key(BASE, id))
        .arg(serde_json::json!({ "intake": intake }).to_string())
        .arg("PX")
        .arg(TTL.as_millis() as u64)
        .query_async(conn)
        .await
        .unwrap();
}

async fn xlen(conn: &mut redis::aio::MultiplexedConnection, key: &str) -> u64 {
    redis::cmd("XLEN").arg(key).query_async(conn).await.unwrap()
}

#[tokio::test]
async fn a_redis_older_than_7_is_refused() {
    let container = Redis::default()
        .with_tag("6.2-alpine")
        .start()
        .await
        .expect("start redis");
    let port = container.get_host_port_ipv4(6379).await.unwrap();
    let err = Mq::connect(&format!("redis://127.0.0.1:{port}"), BASE)
        .await
        .err()
        .expect("Redis 6 must be refused");
    assert!(matches!(err, mq::MqError::RedisTooOld { ref found } if found.starts_with("6.")));
}

#[tokio::test]
async fn a_queue_key_of_another_type_is_refused_by_name() {
    let (_c, url) = redis().await;
    let _: () = redis::cmd("SET")
        .arg(format!("{BASE}:dlq"))
        .arg("not a stream")
        .query_async(&mut admin(&url).await)
        .await
        .unwrap();
    let err = Mq::connect(&url, BASE).await.err().expect("refused");
    assert!(
        matches!(&err, mq::MqError::WrongKeyType { key, found, .. } if key == "ops:dlq" && found == "string"),
        "{err}"
    );
}

#[tokio::test]
async fn published_tasks_are_delivered_once_and_gone_after_ack() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let consumer = mq.task_consumer("w1");
    consumer.ensure_groups().await.unwrap();
    for i in 0..3 {
        assert_eq!(
            mq.publish_task(&task(&format!("t{i}")), None)
                .await
                .unwrap(),
            Route::Shared
        );
    }

    let mut reader = consumer.reader();
    let got = reader.read(10).await.unwrap();
    assert_eq!(
        ids(&got),
        BTreeSet::from(["t0".into(), "t1".into(), "t2".into()])
    );
    assert!(got.iter().all(|d| d.deliveries == 1));
    for d in &got {
        assert_eq!(consumer.ack(&d.entry).await.unwrap(), Settled::Done);
    }

    let other = mq.task_consumer("w2");
    other.ensure_groups().await.unwrap();
    assert!(other.reader().read(10).await.unwrap().is_empty());
    let depths = mq.depths(&[mq.topology().shared()]).await.unwrap();
    assert_eq!((depths[0].unread, depths[0].pending), (0, 0));
    assert_eq!(
        xlen(&mut admin(&url).await, &mq.topology().shared()).await,
        0
    );
}

#[tokio::test]
async fn a_dead_consumers_tasks_are_redelivered_and_a_live_ones_are_not() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let dead = mq.task_consumer("dead");
    dead.ensure_groups().await.unwrap();
    mq.publish_task(&task("held"), None).await.unwrap();
    let held = dead.reader().read(1).await.unwrap();
    assert_eq!(held.len(), 1);
    dead.mark_started(&held[0].entry).await.unwrap();

    // Under the default threshold the entry still belongs to its owner.
    let survivor = mq.task_consumer("survivor");
    assert!(survivor.reclaim(10, &[]).await.unwrap().is_empty());

    // Past the threshold it is taken over, with the started delivery counted.
    let mut conn = admin(&url).await;
    age(&mut conn, "dead", &held[0].entry, CLAIM_IDLE * 2).await;
    let eager = survivor;
    let taken = eager.reclaim(10, &[]).await.unwrap();
    assert_eq!(ids(&taken), BTreeSet::from(["held".into()]));
    assert_eq!(taken[0].deliveries, 2);

    // The old owner learns it lost the entry, and nobody else can take it now.
    assert_eq!(
        dead.refresh(&[held[0].entry.clone()]).await.unwrap().len(),
        1
    );
    assert_eq!(eager.ack(&taken[0].entry).await.unwrap(), Settled::Done);
    assert!(eager.reclaim(10, &[]).await.unwrap().is_empty());
    let depths = mq.depths(&[mq.topology().shared()]).await.unwrap();
    assert_eq!((depths[0].unread, depths[0].pending), (0, 0));
}

/// An entry a consumer still runs can idle past the threshold when a link
/// outage keeps its refresh from Redis. Its own reclaim, the first thing it
/// does once the link is back, leaves the entries it tracks alone, so the
/// run going on is not started a second time; another consumer still takes
/// it over, and so does its owner once it no longer tracks it.
#[tokio::test]
async fn a_consumer_does_not_take_back_an_entry_it_still_runs() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let mut conn = admin(&url).await;
    let owner = mq.task_consumer("owner");
    owner.ensure_groups().await.unwrap();
    mq.publish_task(&task("running"), None).await.unwrap();
    mq.publish_task(&task("lost"), None).await.unwrap();
    let held = owner.reader().read(2).await.unwrap();
    assert_eq!(held.len(), 2);
    for d in &held {
        owner.mark_started(&d.entry).await.unwrap();
        age(&mut conn, "owner", &d.entry, CLAIM_IDLE * 2).await;
    }
    let running = held
        .iter()
        .find(|d| d.payload.as_ref().unwrap().id == "running")
        .unwrap();

    let taken = owner
        .reclaim(10, std::slice::from_ref(&running.entry))
        .await
        .unwrap();
    assert_eq!(ids(&taken), BTreeSet::from(["lost".into()]));

    age(&mut conn, "owner", &running.entry, CLAIM_IDLE * 2).await;
    let other = mq.task_consumer("other");
    let theirs = other
        .reclaim(10, std::slice::from_ref(&running.entry))
        .await
        .unwrap();
    assert_eq!(ids(&theirs), BTreeSet::from(["running".into()]));
}

/// Make `entry` look idle for `idle` without waiting, keeping its owner.
async fn age(
    conn: &mut redis::aio::MultiplexedConnection,
    owner: &str,
    entry: &mq::EntryRef,
    idle: Duration,
) {
    common::test_util::age_entry(
        conn,
        &entry.stream,
        mq::WORKERS_GROUP,
        owner,
        &entry.id,
        idle,
    )
    .await;
}

/// A consumer that stalled past the threshold settles nothing: the consumer
/// that took the entry over owns it.
#[tokio::test]
async fn a_stale_owner_cannot_settle_an_entry_taken_over() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let mut conn = admin(&url).await;
    let stale = mq.task_consumer("stale");
    stale.ensure_groups().await.unwrap();
    mq.publish_task(&task("contested"), None).await.unwrap();
    let mine = stale.reader().read(1).await.unwrap().remove(0);
    age(&mut conn, "stale", &mine.entry, CLAIM_IDLE * 2).await;
    let fresh = mq.task_consumer("fresh");
    let theirs = fresh.reclaim(1, &[]).await.unwrap().remove(0);

    assert_eq!(stale.ack(&mine.entry).await.unwrap(), Settled::HandedOver);
    assert_eq!(
        stale
            .dead_letter(&mine.entry, &envelope("contested"))
            .await
            .unwrap(),
        Settled::HandedOver
    );
    assert_eq!(stale.requeue(&mine).await.unwrap(), Settled::HandedOver);
    let shared = mq.topology().shared();
    let depths = mq
        .depths(&[shared.clone(), mq.topology().dead_letter()])
        .await
        .unwrap();
    assert_eq!(
        (depths[0].unread, depths[0].pending),
        (0, 1),
        "no copy added"
    );
    assert_eq!(depths[1].unread, 0, "nothing dead-lettered");

    assert_eq!(fresh.ack(&theirs.entry).await.unwrap(), Settled::Done);
    assert_eq!(xlen(&mut conn, &shared).await, 0);
}

/// A task consumer counts an attempt only for a delivery it started: an entry
/// read ahead by one consumer after another, each lost before it ran (lab
/// machines switching off), is never a poison message. Its first start
/// counts once it is lost too.
#[tokio::test]
async fn an_entry_read_ahead_and_lost_unrun_counts_no_attempt() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let mut conn = admin(&url).await;
    let first = mq.task_consumer("c0");
    first.ensure_groups().await.unwrap();
    mq.publish_task(&task("read-ahead"), None).await.unwrap();
    let mut last = first.reader().read(1).await.unwrap().remove(0);
    assert_eq!(last.deliveries, 1);
    let mut owner = "c0".to_string();
    for n in 1..=MAX_DELIVERIES + 2 {
        age(&mut conn, &owner, &last.entry, CLAIM_IDLE * 2).await;
        owner = format!("c{n}");
        // Every other consumer takes it back after a restart instead.
        last = if n % 2 == 0 {
            mq.task_consumer(&owner)
                .reclaim(1, &[])
                .await
                .unwrap()
                .remove(0)
        } else {
            age(&mut conn, &owner, &last.entry, Duration::ZERO).await;
            mq.task_consumer(&owner)
                .adopt_own(1, &[])
                .await
                .unwrap()
                .remove(0)
        };
        assert_eq!(last.deliveries, 1, "lost unrun {n} times, never started");
    }
    assert!(!last.is_poison());

    let runner = mq.task_consumer(&owner);
    runner.mark_started(&last.entry).await.unwrap();
    age(&mut conn, &owner, &last.entry, CLAIM_IDLE * 2).await;
    let next = mq
        .task_consumer("next")
        .reclaim(1, &[])
        .await
        .unwrap()
        .remove(0);
    assert_eq!(next.deliveries, 2, "the started delivery counts");
    age(&mut conn, "next", &next.entry, CLAIM_IDLE * 2).await;
    let after = mq
        .task_consumer("after")
        .reclaim(1, &[])
        .await
        .unwrap()
        .remove(0);
    assert_eq!(
        after.deliveries, 2,
        "the next owner's unstarted read does not"
    );
}

/// A start mark lands only while its consumer owns the entry: a mark sent
/// beside a run that arrives after a takeover or a settle changes nothing,
/// and leaves no key behind.
#[tokio::test]
async fn a_start_mark_after_a_takeover_or_settle_is_dropped() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let mut conn = admin(&url).await;
    let stale = mq.task_consumer("stale");
    stale.ensure_groups().await.unwrap();
    mq.publish_task(&task("contested"), None).await.unwrap();
    let mine = stale.reader().read(1).await.unwrap().remove(0);
    age(&mut conn, "stale", &mine.entry, CLAIM_IDLE * 2).await;
    let fresh = mq.task_consumer("fresh");
    let theirs = fresh.reclaim(1, &[]).await.unwrap().remove(0);
    stale.mark_started(&mine.entry).await.unwrap();
    age(&mut conn, "fresh", &theirs.entry, CLAIM_IDLE * 2).await;
    let third = mq
        .task_consumer("third")
        .reclaim(1, &[])
        .await
        .unwrap()
        .remove(0);
    assert_eq!(
        third.deliveries, 1,
        "the stale owner's mark is not fresh's start"
    );

    let third_consumer = mq.task_consumer("third");
    assert_eq!(
        third_consumer.ack(&third.entry).await.unwrap(),
        Settled::Done
    );
    third_consumer.mark_started(&third.entry).await.unwrap();
    let started_keys: Vec<String> = redis::cmd("KEYS")
        .arg(format!("{BASE}*:started"))
        .query_async(&mut conn)
        .await
        .unwrap();
    assert!(started_keys.is_empty(), "left behind: {started_keys:?}");
}

/// A pinned task its dead worker read but never started moves to the shared
/// stream without an attempt counted.
#[tokio::test]
async fn a_pinned_task_read_ahead_by_a_dead_worker_moves_without_an_attempt() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let mut conn = admin(&url).await;
    set_live(&mut conn, NodeRole::Worker, "w1").await;
    let w1 = mq.task_consumer("w1");
    w1.ensure_groups().await.unwrap();
    for id in ["unrun", "started"] {
        assert_eq!(
            mq.publish_task(&task(id), Some("w1")).await.unwrap(),
            Route::Pinned
        );
    }
    let taken = w1.reader().read(2).await.unwrap();
    let started = taken
        .iter()
        .find(|d| d.payload.as_ref().unwrap().id == "started")
        .unwrap();
    w1.mark_started(&started.entry).await.unwrap();
    let _: () = redis::cmd("DEL")
        .arg(NodeRole::Worker.key(BASE, "w1"))
        .query_async(&mut conn)
        .await
        .unwrap();
    assert_eq!(mq.drain_unread_private_streams().await.unwrap(), 2);

    let w2 = mq.task_consumer("w2");
    w2.ensure_groups().await.unwrap();
    let mut got: Vec<(String, u32)> = w2
        .reader()
        .read(10)
        .await
        .unwrap()
        .iter()
        .map(|d| (d.payload.as_ref().unwrap().id.clone(), d.deliveries))
        .collect();
    got.sort();
    assert_eq!(got, [("started".into(), 2), ("unrun".into(), 1)]);
    let started_hash: bool = redis::cmd("EXISTS")
        .arg(format!("{}:started", mq.topology().private("w1")))
        .query_async(&mut conn)
        .await
        .unwrap();
    assert!(!started_hash, "the drained stream's marks go with it");
}

/// The dead-letter consumer handles what it reads at once, so every
/// delivery is an attempt, started or not.
#[tokio::test]
async fn a_dead_letter_consumer_counts_every_delivery() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let mut conn = admin(&url).await;
    let dlq = mq.dead_letter_consumer("s0");
    dlq.ensure_groups().await.unwrap();
    let _: String = redis::cmd("XADD")
        .arg(mq.topology().dead_letter())
        .arg("*")
        .arg("p")
        .arg(serde_json::to_string(&envelope("letter")).unwrap())
        .query_async(&mut conn)
        .await
        .unwrap();
    let mut last = dlq.reader().read(1).await.unwrap().remove(0);
    let mut owner = "s0".to_string();
    for n in 1..=MAX_DELIVERIES {
        common::test_util::age_entry(
            &mut conn,
            &last.entry.stream,
            mq::SERVERS_GROUP,
            &owner,
            &last.entry.id,
            CLAIM_IDLE * 2,
        )
        .await;
        owner = format!("s{n}");
        last = mq
            .dead_letter_consumer(&owner)
            .reclaim(1, &[])
            .await
            .unwrap()
            .remove(0);
        assert_eq!(last.deliveries, n + 1);
    }
    assert!(last.is_poison());
}

#[tokio::test]
async fn refreshing_an_entry_keeps_it_from_being_reclaimed() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let owner = mq.task_consumer("owner");
    owner.ensure_groups().await.unwrap();
    mq.publish_task(&task("long-job"), None).await.unwrap();
    let held = owner.reader().read(1).await.unwrap();

    // The job has run for longer than the threshold, refreshing as it goes.
    let mut conn = admin(&url).await;
    age(&mut conn, "owner", &held[0].entry, CLAIM_IDLE * 2).await;
    assert!(
        owner
            .refresh(&[held[0].entry.clone()])
            .await
            .unwrap()
            .is_empty()
    );
    let other = mq.task_consumer("other");
    assert!(
        other.reclaim(10, &[]).await.unwrap().is_empty(),
        "an entry refreshed just now is not idle"
    );
}

#[tokio::test]
async fn poison_and_undecodable_entries_end_in_the_dead_letter_stream() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let mut conn = admin(&url).await;
    let shared = mq.topology().shared();

    let first = mq.task_consumer("c0");
    first.ensure_groups().await.unwrap();
    mq.publish_task(&task("poison"), None).await.unwrap();
    let mut last = first.reader().read(1).await.unwrap().remove(0);
    let mut owner = first.clone();
    // Each consumer takes it, starts it and dies running it.
    for n in 1..=MAX_DELIVERIES {
        owner.mark_started(&last.entry).await.unwrap();
        age(
            &mut conn,
            &format!("c{}", n - 1),
            &last.entry,
            CLAIM_IDLE * 2,
        )
        .await;
        owner = mq.task_consumer(&format!("c{n}"));
        last = owner.reclaim(1, &[]).await.unwrap().remove(0);
    }
    assert_eq!(last.deliveries, MAX_DELIVERIES + 1);
    assert!(last.is_poison());
    assert_eq!(
        owner
            .dead_letter(&last.entry, &envelope("poison"))
            .await
            .unwrap(),
        Settled::Done
    );

    let _: String = redis::cmd("XADD")
        .arg(&shared)
        .arg("*")
        .arg("p")
        .arg("{not json")
        .query_async(&mut conn)
        .await
        .unwrap();
    let bad = first.reader().read(1).await.unwrap().remove(0);
    assert!(bad.payload.is_err());
    assert_eq!(bad.raw_payload(), "{not json");
    assert_eq!(
        first
            .dead_letter(&bad.entry, &envelope("bad"))
            .await
            .unwrap(),
        Settled::Done
    );

    assert_eq!(
        xlen(&mut conn, &shared).await,
        0,
        "nothing stays in the work stream"
    );
    let dlq = mq.dead_letter_consumer("server-1");
    dlq.ensure_groups().await.unwrap();
    let letters = dlq.reader().read(10).await.unwrap();
    let got: BTreeSet<String> = letters
        .iter()
        .map(|d| d.payload.as_ref().unwrap().message_id.clone())
        .collect();
    assert_eq!(got, BTreeSet::from(["poison".into(), "bad".into()]));
}

#[tokio::test]
async fn replies_reach_only_their_server_and_a_gone_server_drops_them() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let mut conn = admin(&url).await;
    for server in ["s1", "s2"] {
        let _: String = redis::cmd("XADD")
            .arg(mq.topology().reply(server))
            .arg("MAXLEN")
            .arg(0)
            .arg("*")
            .arg("_")
            .arg("")
            .query_async(&mut conn)
            .await
            .unwrap();
    }
    let mut s1 = mq.reply_inbox("s1");
    let mut s2 = mq.reply_inbox("s2");

    let reply = |id: &str| TaskReply::Completed {
        result: TaskResult {
            task_id: id.to_string(),
            success: true,
            output: serde_json::json!({}),
            error: None,
            task_type: None,
            operation: None,
            worker_id: None,
            fault: None,
        },
    };
    for i in 0..3 {
        assert_eq!(
            mq.publish_reply("s1", &reply(&format!("r{i}")))
                .await
                .unwrap(),
            ReplyOutcome::Delivered
        );
    }
    let got: Vec<String> = s1
        .next_batch()
        .await
        .unwrap()
        .into_iter()
        .map(|r| match r.unwrap() {
            TaskReply::Completed { result } => result.task_id,
            TaskReply::Started { notification } => notification.task_id,
        })
        .collect();
    assert_eq!(got, ["r0", "r1", "r2"], "in publish order");
    assert!(s2.next_batch().await.unwrap().is_empty(), "s2 gets nothing");

    // The next read deletes what s1 has read.
    assert!(s1.next_batch().await.unwrap().is_empty());
    assert_eq!(xlen(&mut conn, &mq.topology().reply("s1")).await, 0);

    // Without its reply stream a server gets nothing, live or not.
    assert_eq!(
        mq.publish_reply("gone", &reply("late")).await.unwrap(),
        ReplyOutcome::ServerGone
    );
    let exists: bool = redis::cmd("EXISTS")
        .arg(mq.topology().reply("gone"))
        .query_async(&mut conn)
        .await
        .unwrap();
    assert!(!exists, "a reply never creates a stream");
}

fn completed(id: &str) -> TaskReply {
    TaskReply::Completed {
        result: TaskResult {
            task_id: id.to_string(),
            success: true,
            output: serde_json::json!({}),
            error: None,
            task_type: None,
            operation: None,
            worker_id: None,
            fault: None,
        },
    }
}

fn task_ids(batch: Vec<Result<TaskReply, mq::DecodeError>>) -> Vec<String> {
    batch
        .into_iter()
        .map(|r| match r.unwrap() {
            TaskReply::Completed { result } => result.task_id,
            TaskReply::Started { notification } => notification.task_id,
        })
        .collect()
}

/// Only replies already returned are deleted, and a stream recreated with
/// ids behind the cursor (a Redis clock behind the old one) is read from the
/// start.
#[tokio::test]
async fn the_reply_inbox_deletes_what_it_read_and_survives_a_recreated_stream() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let mut conn = admin(&url).await;
    let key = mq.topology().reply("s1");
    let add = |id: &'static str, reply: TaskReply| {
        let key = key.clone();
        let url = url.clone();
        async move {
            let _: String = redis::cmd("XADD")
                .arg(&key)
                .arg(id)
                .arg("p")
                .arg(serde_json::to_string(&reply).unwrap())
                .query_async(&mut admin(&url).await)
                .await
                .unwrap();
        }
    };
    let mut inbox = mq.reply_inbox("s1");
    add("5000-0", completed("r0")).await;
    assert_eq!(task_ids(inbox.next_batch().await.unwrap()), ["r0"]);
    add("5000-1", completed("r1")).await;
    assert_eq!(task_ids(inbox.next_batch().await.unwrap()), ["r1"]);
    assert_eq!(
        xlen(&mut conn, &key).await,
        1,
        "r0 is deleted; r1 waits for the next read"
    );

    // The stream is lost and recreated with lower ids.
    let _: () = redis::cmd("DEL")
        .arg(&key)
        .query_async(&mut conn)
        .await
        .unwrap();
    add("10-0", completed("after-recreate")).await;
    let mut got = Vec::new();
    while got.is_empty() {
        got = task_ids(inbox.next_batch().await.unwrap());
    }
    assert_eq!(got, ["after-recreate"]);
    assert_eq!(
        xlen(&mut conn, &key).await,
        1,
        "a recreated reply is never trimmed unread"
    );
}

/// A mark names an entry of the stream as it was when the mark was taken.
/// Once the stream is lost (and recreated with ids from the Redis clock, or
/// left missing), the inbox starts over and the mark can never be passed:
/// it reads as stale instead of as not reached yet.
#[tokio::test]
async fn a_reply_mark_from_before_the_stream_was_lost_reads_as_stale() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let mut conn = admin(&url).await;
    let key = mq.topology().reply("s1");
    let mut inbox = mq.reply_inbox("s1");
    let mut add = async |id: &str, reply: TaskReply| {
        let _: String = redis::cmd("XADD")
            .arg(&key)
            .arg(id)
            .arg("p")
            .arg(serde_json::to_string(&reply).unwrap())
            .query_async(&mut conn)
            .await
            .unwrap();
    };
    add("5000-0", completed("r0")).await;
    assert_eq!(task_ids(inbox.next_batch().await.unwrap()), ["r0"]);
    // A check sees an entry the inbox has not read yet.
    add("5000-1", completed("r1")).await;
    let before = inbox.mark(Some("5000-1".into()));
    assert_eq!(inbox.read_through(&before), Some(false));

    // The stream is lost before the inbox reads that entry, and comes back
    // with lower ids.
    let _: () = redis::cmd("DEL")
        .arg(&key)
        .query_async(&mut admin(&url).await)
        .await
        .unwrap();
    add("10-0", completed("after-recreate")).await;
    let mut got = Vec::new();
    while got.is_empty() {
        got = task_ids(inbox.next_batch().await.unwrap());
    }
    assert_eq!(got, ["after-recreate"]);
    assert_eq!(inbox.read_through(&before), None, "the old mark is stale");
    let after = inbox.mark(Some("10-0".into()));
    assert_eq!(inbox.read_through(&after), Some(true));

    // A missing stream starts the inbox over too.
    let _: () = redis::cmd("DEL")
        .arg(&key)
        .query_async(&mut admin(&url).await)
        .await
        .unwrap();
    assert!(inbox.next_batch().await.unwrap().is_empty());
    assert_eq!(inbox.read_through(&after), None);
    let missing = inbox.mark(None);
    assert!(inbox.next_batch().await.unwrap().is_empty());
    assert_eq!(
        inbox.read_through(&missing),
        Some(true),
        "a stream that stays missing does not start over again"
    );
}

/// A mark taken before the inbox's first read names an entry of the stream
/// as it is then; once that stream is lost, the mark reads as stale too.
#[tokio::test]
async fn a_reply_mark_taken_before_the_first_read_reads_as_stale_once_the_stream_is_lost() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let mut conn = admin(&url).await;
    let key = mq.topology().reply("s1");
    let mut inbox = mq.reply_inbox("s1");
    let _: String = redis::cmd("XADD")
        .arg(&key)
        .arg("5000-0")
        .arg("p")
        .arg(serde_json::to_string(&completed("r0")).unwrap())
        .query_async(&mut conn)
        .await
        .unwrap();
    let before = inbox.mark(Some("5000-0".into()));
    assert_eq!(inbox.read_through(&before), Some(false));

    let _: () = redis::cmd("DEL")
        .arg(&key)
        .query_async(&mut conn)
        .await
        .unwrap();
    assert!(inbox.next_batch().await.unwrap().is_empty());
    assert_eq!(inbox.read_through(&before), None, "the old mark is stale");
}

#[tokio::test]
async fn pinned_tasks_follow_their_worker_and_move_to_the_shared_stream_when_it_dies() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let mut conn = admin(&url).await;
    set_live(&mut conn, NodeRole::Worker, "w1").await;
    let w1 = mq.task_consumer("w1");
    w1.ensure_groups().await.unwrap();

    assert_eq!(
        mq.publish_task(&task("p0"), Some("w1")).await.unwrap(),
        Route::Pinned
    );
    assert_eq!(
        mq.publish_task(&task("p1"), Some("w1")).await.unwrap(),
        Route::Pinned
    );
    assert_eq!(
        mq.publish_task(&task("to-dead"), Some("nobody"))
            .await
            .unwrap(),
        Route::Shared,
        "a dead worker gets no pinned task"
    );
    // w1 takes one entry of each stream (COUNT applies per stream), starts
    // them, and dies.
    let taken = w1.reader().read(1).await.unwrap();
    assert_eq!(ids(&taken), BTreeSet::from(["p0".into(), "to-dead".into()]));
    for delivery in &taken {
        w1.mark_started(&delivery.entry).await.unwrap();
    }
    assert_eq!(
        mq.drain_unread_private_streams().await.unwrap(),
        0,
        "w1 is live"
    );
    let _: () = redis::cmd("DEL")
        .arg(NodeRole::Worker.key(BASE, "w1"))
        .query_async(&mut conn)
        .await
        .unwrap();

    // An entry without a payload also sits in the private stream.
    let _: String = redis::cmd("XADD")
        .arg(mq.topology().private("w1"))
        .arg("*")
        .arg("junk")
        .arg("1")
        .query_async(&mut conn)
        .await
        .unwrap();

    assert_eq!(mq.drain_unread_private_streams().await.unwrap(), 3);
    let dlq = mq.dead_letter_consumer("server-1");
    dlq.ensure_groups().await.unwrap();
    let letters = dlq.reader().read(10).await.unwrap();
    assert_eq!(
        letters.len(),
        1,
        "the entry without a payload is a dead letter"
    );
    let letter = letters[0].payload.as_ref().expect("a well-formed envelope");
    assert_eq!(letter.error_code, DlqErrorCode::DeserializationError);
    let w2 = mq.task_consumer("w2");
    w2.ensure_groups().await.unwrap();
    let mut got = w2.reader().read(10).await.unwrap();
    got.sort_by_key(|d| d.payload.as_ref().unwrap().id.clone());
    let summary: Vec<(String, u32)> = got
        .iter()
        .map(|d| (d.payload.as_ref().unwrap().id.clone(), d.deliveries))
        .collect();
    assert_eq!(
        summary,
        [("p0".into(), 2), ("p1".into(), 1)],
        "the taken task keeps its delivery; w1's shared entry waits for a reclaim"
    );
    // w1 comes back and refreshes what it held: it lost it, and its private
    // stream is not recreated outside the pinned set.
    let private_entry = taken
        .iter()
        .find(|d| d.payload.as_ref().unwrap().id == "p0")
        .unwrap()
        .entry
        .clone();
    let lost = w1.refresh(&[private_entry]).await.unwrap();
    assert_eq!(lost.len(), 1);
    let exists: bool = redis::cmd("EXISTS")
        .arg(mq.topology().private("w1"))
        .query_async(&mut conn)
        .await
        .unwrap();
    assert!(
        !exists,
        "a refresh never recreates a drained private stream"
    );
    let pinned: Vec<String> = redis::cmd("SMEMBERS")
        .arg(mq.topology().pinned_set())
        .query_async(&mut conn)
        .await
        .unwrap();
    assert!(pinned.is_empty());
    assert_eq!(xlen(&mut conn, &mq.topology().private("w1")).await, 0);
}

#[tokio::test]
async fn a_live_worker_that_takes_no_work_gets_no_pinned_task_and_gives_up_its_unread_ones() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let mut conn = admin(&url).await;
    set_live(&mut conn, NodeRole::Worker, "w1").await;
    let w1 = mq.task_consumer("w1");
    w1.ensure_groups().await.unwrap();
    for id in ["held", "unread-0", "unread-1"] {
        assert_eq!(
            mq.publish_task(&task(id), Some("w1")).await.unwrap(),
            Route::Pinned
        );
    }
    // w1 holds the first one when it stops taking work.
    let held = w1.reader().read(1).await.unwrap();
    assert_eq!(ids(&held), BTreeSet::from(["held".into()]));
    let refusing = Intake::from_missing(vec!["broccoli-compare".into()]);
    set_liveness(&mut conn, NodeRole::Worker, "w1", &refusing).await;

    assert_eq!(
        mq.publish_task(&task("after"), Some("w1")).await.unwrap(),
        Route::Shared,
        "a worker that takes no work gets no pinned task"
    );
    assert_eq!(
        mq.drain_unread_private_streams().await.unwrap(),
        2,
        "the entries w1 never read move; the one it holds stays with it"
    );
    let w2 = mq.task_consumer("w2");
    w2.ensure_groups().await.unwrap();
    let got = w2.reader().read(10).await.unwrap();
    assert_eq!(
        ids(&got),
        BTreeSet::from(["unread-0".into(), "unread-1".into(), "after".into()])
    );
    assert!(got.iter().all(|d| d.deliveries == 1));
    assert!(
        w1.refresh(&[held[0].entry.clone()])
            .await
            .unwrap()
            .is_empty(),
        "w1 still owns the entry it holds"
    );
    assert_eq!(mq.drain_unread_private_streams().await.unwrap(), 0);

    // Taking work again, w1 keeps its stream.
    set_live(&mut conn, NodeRole::Worker, "w1").await;
    assert_eq!(
        mq.publish_task(&task("back"), Some("w1")).await.unwrap(),
        Route::Pinned
    );
    assert_eq!(mq.drain_unread_private_streams().await.unwrap(), 0);
}

/// A worker that restarts under the same id without a platform tool takes no
/// work and never adopts what its previous instance read: those entries go
/// idle, and once idle past the claim threshold they are no longer held but
/// move to the shared stream, keeping their delivery count.
#[tokio::test]
async fn a_refusing_workers_entries_idle_past_the_claim_threshold_move_to_the_shared_stream() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let mut conn = admin(&url).await;
    set_live(&mut conn, NodeRole::Worker, "w1").await;
    let w1 = mq.task_consumer("w1");
    w1.ensure_groups().await.unwrap();
    for id in ["fresh", "stale"] {
        assert_eq!(
            mq.publish_task(&task(id), Some("w1")).await.unwrap(),
            Route::Pinned
        );
    }
    let held = w1.reader().read(2).await.unwrap();
    assert_eq!(held.len(), 2);
    let stale = held
        .iter()
        .find(|d| d.payload.as_ref().is_ok_and(|t| t.id == "stale"))
        .unwrap();
    w1.mark_started(&stale.entry).await.unwrap();
    age(&mut conn, "w1", &stale.entry, mq::CLAIM_IDLE * 2).await;
    let refusing = Intake::from_missing(vec!["broccoli-compare".into()]);
    set_liveness(&mut conn, NodeRole::Worker, "w1", &refusing).await;

    assert_eq!(
        mq.drain_unread_private_streams().await.unwrap(),
        1,
        "the stale entry moves; the one refreshed within the threshold stays"
    );
    let w2 = mq.task_consumer("w2");
    w2.ensure_groups().await.unwrap();
    let got = w2.reader().read(10).await.unwrap();
    assert_eq!(ids(&got), BTreeSet::from(["stale".into()]));
    assert_eq!(got[0].deliveries, 2, "the started delivery moves with it");
}

#[tokio::test]
async fn requeued_entries_go_back_to_their_stream() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let w1 = mq.task_consumer("w1");
    w1.ensure_groups().await.unwrap();
    mq.publish_task(&task("unstarted"), None).await.unwrap();
    let d = w1.reader().read(1).await.unwrap().remove(0);
    assert_eq!(w1.requeue(&d).await.unwrap(), Settled::Done);

    let w2 = mq.task_consumer("w2");
    w2.ensure_groups().await.unwrap();
    let again = w2.reader().read(1).await.unwrap();
    assert_eq!(ids(&again), BTreeSet::from(["unstarted".into()]));
    assert_eq!(
        again[0].deliveries, 1,
        "a task never started is not counted"
    );
    let depths = mq.depths(&[mq.topology().shared()]).await.unwrap();
    assert_eq!(depths[0].pending, 1, "only the new delivery is pending");
}

/// Every command fails fast while Redis is down instead of hanging, and the
/// queue works again once it is back. Work in flight across the restart is
/// neither lost nor duplicated.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_redis_restart_mid_flight_loses_nothing() {
    let (container, url) = restartable_redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let w1 = mq.task_consumer("w1");
    w1.ensure_groups().await.unwrap();
    for i in 0..4 {
        mq.publish_task(&task(&format!("t{i}")), None)
            .await
            .unwrap();
    }
    let mut reader = w1.reader();
    let in_flight = reader.read(2).await.unwrap();
    assert_eq!(in_flight.len(), 2);

    container.stop().await.expect("stop redis");
    assert!(mq.publish_task(&task("during"), None).await.is_err());
    assert!(reader.read(1).await.is_err());
    assert!(w1.ack(&in_flight[0].entry).await.is_err());

    // The first command once Redis is back reconnects and goes through.
    start_again(&container).await;
    mq.publish_task(&task("t4"), None).await.unwrap();

    // The two in-flight entries are still ours; the rest are still unread.
    let mut seen = BTreeSet::new();
    for d in &in_flight {
        assert_eq!(w1.ack(&d.entry).await.unwrap(), Settled::Done);
        seen.insert(d.payload.as_ref().unwrap().id.clone());
    }
    loop {
        let batch = reader.read(10).await.unwrap();
        if batch.is_empty() {
            break;
        }
        for d in &batch {
            assert!(
                seen.insert(d.payload.as_ref().unwrap().id.clone()),
                "no duplicates"
            );
            assert_eq!(w1.ack(&d.entry).await.unwrap(), Settled::Done);
        }
    }
    let expected: BTreeSet<String> = (0..5).map(|i| format!("t{i}")).collect();
    assert_eq!(seen, expected);
}

/// A restart that lost the data (and so the consumer groups) is recovered by
/// recreating the groups on the next read, without surfacing an error.
#[tokio::test]
async fn a_lost_consumer_group_is_recreated() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let w1 = mq.task_consumer("w1");
    w1.ensure_groups().await.unwrap();
    let _: () = redis::cmd("FLUSHALL")
        .query_async(&mut admin(&url).await)
        .await
        .unwrap();

    let mut reader = w1.reader();
    assert!(reader.read(1).await.unwrap().is_empty());
    assert!(w1.reclaim(1, &[]).await.unwrap().is_empty());
    mq.publish_task(&task("after-flush"), None).await.unwrap();
    assert_eq!(
        ids(&reader.read(1).await.unwrap()),
        BTreeSet::from(["after-flush".into()])
    );
}

/// Copy of `keys` as Redis holds them now, to put back with [`restore`]: what
/// a Redis that restarts from a snapshot taken at this moment comes back with.
async fn snapshot(
    conn: &mut redis::aio::MultiplexedConnection,
    keys: &[String],
) -> Vec<(String, Option<Vec<u8>>)> {
    let mut out = Vec::new();
    for key in keys {
        let dump: Option<Vec<u8>> = redis::cmd("DUMP").arg(key).query_async(conn).await.unwrap();
        out.push((key.clone(), dump));
    }
    out
}

async fn restore(
    conn: &mut redis::aio::MultiplexedConnection,
    snapshot: &[(String, Option<Vec<u8>>)],
) {
    for (key, dump) in snapshot {
        let _: () = redis::cmd("DEL").arg(key).query_async(conn).await.unwrap();
        if let Some(dump) = dump {
            let _: () = redis::cmd("RESTORE")
                .arg(key)
                .arg(0)
                .arg(dump)
                .query_async(conn)
                .await
                .unwrap();
        }
    }
}

/// A published task stays in its server's outstanding ledger until its
/// completed reply is published. A Redis that comes back from an older
/// snapshot loses a task and its ledger entry together, so the check reports
/// exactly the lost task, while the server's reply stream (in the snapshot)
/// still exists and no stream-loss detection fires.
#[tokio::test]
async fn the_outstanding_ledger_reports_tasks_a_stale_snapshot_lost() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let mut conn = admin(&url).await;
    let t = mq.topology().clone();
    // The server's reply stream exists, as its claim keeps it.
    let _: String = redis::cmd("XADD")
        .arg(t.reply("server-1"))
        .arg("*")
        .arg("init")
        .arg("1")
        .query_async(&mut conn)
        .await
        .unwrap();

    mq.publish_task(&task("kept"), None).await.unwrap();
    mq.publish_task(&task("answered"), None).await.unwrap();
    let saved = snapshot(
        &mut conn,
        &[t.shared(), t.outstanding("server-1"), t.reply("server-1")],
    )
    .await;
    mq.publish_task(&task("lost"), None).await.unwrap();
    restore(&mut conn, &saved).await;
    assert_eq!(
        xlen(&mut conn, &t.shared()).await,
        2,
        "the late task is gone"
    );

    let ids: Vec<String> = ["kept", "answered", "lost"].map(String::from).to_vec();
    let found = mq.check_outstanding("server-1", &ids).await.unwrap();
    assert_eq!(found.missing, ["lost"]);

    assert_eq!(
        mq.publish_reply("server-1", &completed("answered"))
            .await
            .unwrap(),
        ReplyOutcome::Delivered
    );
    let found = mq.check_outstanding("server-1", &ids).await.unwrap();
    assert_eq!(found.missing, ["answered", "lost"]);
    let last: Vec<(String, Vec<(String, String)>)> = redis::cmd("XREVRANGE")
        .arg(t.reply("server-1"))
        .arg("+")
        .arg("-")
        .arg("COUNT")
        .arg(1)
        .query_async(&mut conn)
        .await
        .unwrap();
    assert_eq!(
        found.replies_through.as_deref(),
        Some(last[0].0.as_str()),
        "the reply that answered it is at or before the noted id"
    );
}

/// A reply Redis refuses (here for lack of memory) leaves its task in the
/// ledger, so the server never takes the task for lost while its worker
/// retries the publish.
#[tokio::test]
async fn a_refused_reply_keeps_its_task_in_the_ledger() {
    let (_c, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let mut conn = admin(&url).await;
    let _: String = redis::cmd("XADD")
        .arg(mq.topology().reply("server-1"))
        .arg("*")
        .arg("init")
        .arg("1")
        .query_async(&mut conn)
        .await
        .unwrap();
    mq.publish_task(&task("pending"), None).await.unwrap();

    let set = |key: &str, value: &str| {
        redis::cmd("CONFIG")
            .arg("SET")
            .arg(key)
            .arg(value)
            .to_owned()
    };
    let _: () = set("maxmemory-policy", "noeviction")
        .query_async(&mut conn)
        .await
        .unwrap();
    let _: () = set("maxmemory", "1").query_async(&mut conn).await.unwrap();
    assert!(
        mq.publish_reply("server-1", &completed("pending"))
            .await
            .is_err()
    );
    let _: () = set("maxmemory", "0").query_async(&mut conn).await.unwrap();

    let found = mq
        .check_outstanding("server-1", &["pending".to_string()])
        .await
        .unwrap();
    assert!(found.missing.is_empty(), "{found:?}");
}

/// Reachability follows Redis: unreachable once a command fails because Redis
/// is gone, reachable again once it is back, with no command needed in
/// between while it stays up.
#[tokio::test]
async fn reachability_follows_redis_going_away_and_coming_back() {
    let (container, url) = restartable_redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    assert!(mq.check_reachable().await);

    container.stop().await.unwrap();
    let err = mq.ping().await.unwrap_err();
    assert!(err.is_unreachable(), "{err}");
    assert!(!mq.check_reachable().await);

    start_again(&container).await;
    assert!(mq.check_reachable().await);
    mq.ping().await.unwrap();
}

/// Credentials Redis rejects are not an outage: waiting does not fix them.
#[tokio::test]
async fn rejected_credentials_are_not_unreachable() {
    let (_container, url) = redis().await;
    let mut conn = admin(&url).await;
    let _: () = redis::cmd("CONFIG")
        .arg("SET")
        .arg("requirepass")
        .arg("right")
        .query_async(&mut conn)
        .await
        .unwrap();
    let wrong = url.replace("redis://", "redis://:wrong@");
    let err = match Mq::connect(&wrong, BASE).await {
        Ok(_) => panic!("connected with a wrong password"),
        Err(e) => e,
    };
    assert!(!err.is_unreachable(), "{err}");
}

/// A fixed window counts every event, admitted or not, and closes when its
/// first event's TTL runs out: events past the limit never push it back.
#[tokio::test]
async fn a_fixed_window_counts_every_event_and_is_never_extended() {
    let (_container, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let length = Duration::from_secs(60);
    let (first, opened) = mq.count_in_window("login:10.0.0.1", length).await.unwrap();
    assert_eq!(first, 1);
    assert!(
        opened <= length && opened > Duration::from_secs(55),
        "{opened:?}"
    );
    let mut left = opened;
    for n in 2..=15 {
        let (count, now_left) = mq.count_in_window("login:10.0.0.1", length).await.unwrap();
        assert_eq!(count, n);
        assert!(now_left <= left, "{now_left:?} after {left:?}");
        left = now_left;
    }
    let (other, _) = mq.count_in_window("login:10.0.0.2", length).await.unwrap();
    assert_eq!(other, 1);
}

/// A sliding log admits at most its limit in any window-long span: a full
/// log refuses every op and records nothing, and says how long until its
/// oldest event leaves the window.
#[tokio::test]
async fn a_sliding_log_admits_at_most_its_limit_in_any_window() {
    use mq::{LogAnswer, LogOp};
    let (_container, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let window = Duration::from_secs(60);
    let log = "sign-in:10.0.0.1:alice";
    for _ in 0..3 {
        assert_eq!(
            mq.sliding_log(log, 3, window, LogOp::Count).await.unwrap(),
            LogAnswer::Admitted
        );
    }
    for op in [LogOp::Count, LogOp::Check, LogOp::Clear] {
        match mq.sliding_log(log, 3, window, op).await.unwrap() {
            LogAnswer::Full { wait } => {
                assert!(wait <= window && wait > Duration::from_secs(55), "{wait:?}")
            }
            LogAnswer::Admitted => panic!("{op:?} was admitted on a full log"),
        }
    }
    // Another log is its own.
    assert_eq!(
        mq.sliding_log("sign-in:10.0.0.1:bob", 3, window, LogOp::Check)
            .await
            .unwrap(),
        LogAnswer::Admitted
    );
}

/// Events leave a sliding log one by one as each grows older than the
/// window, and a clear forgets them all.
#[tokio::test]
async fn a_sliding_log_forgets_events_older_than_its_window() {
    use mq::{LogAnswer, LogOp};
    let (_container, url) = redis().await;
    let mq = Mq::connect(&url, BASE).await.unwrap();
    let log = "sign-in:10.0.0.2:alice";
    // Events recorded with a one-microsecond window are older than the
    // window by the next op.
    let tiny = Duration::from_micros(1);
    for _ in 0..5 {
        mq.sliding_log(log, 1, tiny, LogOp::Count).await.unwrap();
    }
    let window = Duration::from_secs(60);
    assert_eq!(
        mq.sliding_log(log, 2, window, LogOp::Count).await.unwrap(),
        LogAnswer::Admitted,
        "events older than the window do not count"
    );
    mq.sliding_log(log, 2, window, LogOp::Count).await.unwrap();
    assert!(matches!(
        mq.sliding_log(log, 2, window, LogOp::Check).await.unwrap(),
        LogAnswer::Full { .. }
    ));
    let other = "sign-in:10.0.0.2:bob";
    mq.sliding_log(other, 2, window, LogOp::Count)
        .await
        .unwrap();
    assert_eq!(
        mq.sliding_log(other, 2, window, LogOp::Clear)
            .await
            .unwrap(),
        LogAnswer::Admitted
    );
    mq.sliding_log(other, 2, window, LogOp::Count)
        .await
        .unwrap();
    assert_eq!(
        mq.sliding_log(other, 2, window, LogOp::Check)
            .await
            .unwrap(),
        LogAnswer::Admitted,
        "a clear forgets every event"
    );
}
