//! Redis ACL rules per role, so a lab worker's credentials reach only what a
//! worker does. Each rule is one `ACL SETUSER` argument; the runbook prints
//! them, and a test runs a worker and a server as these users.
//!
//! What a worker may do, by key:
//!
//! - consume and settle tasks: the shared stream, every worker's private
//!   stream (a worker moves a dead worker's pinned tasks to the shared
//!   stream), the pinned set, the started hashes and the dead-letter stream;
//! - reply: every server's reply stream and outstanding ledger;
//! - heartbeat: read every node's liveness key, write its own (or every
//!   worker's, for a user that all workers share), mark its claim released
//!   (a marker named by a per-process token, so any worker's), and announce
//!   on the heartbeat channel;
//! - its step cache and the cache election;
//! - read the relayed platform clock, cancel keys and pre-warm jobs, and
//!   report its own pre-warm progress;
//! - answer an administrator's ask for its recent log: listen on its own
//!   channel and write (never read) the reply keys.
//!
//! What no rule can scope: consuming a stream is writing it (`XACK`, `XCLAIM`,
//! `XDEL`), and a worker gives tasks back with `XADD` to the same stream, so
//! a worker user can add tasks to the shared stream and its private one. A
//! worker's credentials are therefore organizer-held, on organizer-controlled
//! machines.

/// Rules for a worker user. With `worker_id`, the user writes only that
/// worker's liveness key and pre-warm progress; without, one user serves
/// every worker and may write any worker's.
pub fn worker(namespace: &str, worker_id: Option<&str>) -> Vec<String> {
    let own = worker_id.unwrap_or("*");
    let mut rules = common_rules();
    rules.extend([
        // Tasks: consume, settle, give back, dead-letter.
        format!("~{namespace}"),
        format!("~{namespace}:started"),
        format!("~{namespace}:worker:*"),
        format!("~{namespace}:pinned"),
        format!("~{namespace}:dlq"),
        // Replies to whichever server published a task.
        format!("~{namespace}:reply:*"),
        format!("~{namespace}:outstanding:*"),
        // Liveness: read the fleet, write its own.
        format!("%R~{namespace}:heartbeat:*"),
        format!("~{namespace}:heartbeat:worker:{own}"),
        format!("~{namespace}:released:*"),
        format!("&{namespace}:heartbeat-changes"),
        // The step cache and the election of who builds a step.
        format!("~{namespace}:task-cache:*"),
        "~broccoli:cache-leader:*".to_string(),
        // What the servers publish for workers to read.
        format!("%R~{namespace}:platform-clock"),
        "%R~broccoli:cancel:*".to_string(),
        "%R~broccoli:warm:job:*".to_string(),
        format!("~broccoli:warm:progress:*:{own}"),
        "&broccoli:warm".to_string(),
        // Its recent log, on an administrator's ask.
        format!("&broccoli:logs:worker:{own}"),
        "%W~broccoli:logs:reply:*".to_string(),
    ]);
    rules
}

/// Rules for a server user: every key and channel.
pub fn server() -> Vec<String> {
    let mut rules = common_rules();
    rules.extend(["~*".to_string(), "&*".to_string()]);
    rules
}

/// What either role may run: everything but administration, plus `INFO`,
/// which the queue reads the Redis version from.
fn common_rules() -> Vec<String> {
    [
        "resetkeys",
        "resetchannels",
        "+@all",
        "-@admin",
        "-@dangerous",
        "+info",
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
}

/// The `ACL SETUSER` command for `user` with `password` and `rules`, as an
/// operator runs it.
pub fn setuser(user: &str, password: &str, rules: &[String]) -> String {
    format!("ACL SETUSER {user} on >{password} {}", rules.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The runbook prints these rules for operators to paste: it shows what
    /// the code grants, for a worker and for a server.
    #[test]
    fn the_runbook_prints_the_rules_as_they_are() {
        let runbook = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../release/docs/operator-runbook.md"),
        )
        .unwrap();
        for line in [
            setuser("broccoli-server", "SERVER_PASSWORD", &server()),
            setuser(
                "lab-pc-07",
                "WORKER_PASSWORD",
                &worker("operation_tasks", Some("lab-pc-07")),
            ),
        ] {
            assert!(
                runbook.lines().any(|l| l == line),
                "release/docs/operator-runbook.md lacks:\n{line}"
            );
        }
    }
}
