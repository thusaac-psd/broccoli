//! The Lua scripts behind the steps that must be atomic. Each runs as one
//! `EVALSHA` (`redis::Script` falls back to `EVAL` after a Redis restart).
//!
//! Entries carry the payload in field `p`; `n` is the number of deliveries an
//! entry had before it was moved to the stream it is in now.

use std::sync::LazyLock;

use redis::Script;

/// Records `ARGV[1]` in the publishing server's outstanding ledger (`KEYS[1]`),
/// scored by Redis `TIME` in milliseconds, and keeps the ledger for
/// `ARGV[2]` ms. Shared by both publish scripts, so a task and its ledger
/// entry are written in one step and a Redis that loses one loses both.
const RECORD_OUTSTANDING: &str = r#"
local now = redis.call('TIME')
redis.call('ZADD', KEYS[1], now[1] * 1000 + math.floor(now[2] / 1000), ARGV[1])
redis.call('PEXPIRE', KEYS[1], ARGV[2])
"#;

/// Publish a task to the shared stream and record it as outstanding.
///
/// KEYS: outstanding ledger, shared stream. ARGV: task id, ledger TTL ms,
/// payload.
pub(crate) static PUBLISH_SHARED: LazyLock<Script> = LazyLock::new(|| {
    Script::new(&format!(
        r#"{RECORD_OUTSTANDING}
redis.call('XADD', KEYS[2], '*', 'p', ARGV[3])
"#
    ))
});

/// Defines `takes_work(key)`: whether the worker whose liveness key is `key`
/// is live and takes work, the `intake` its heartbeat carries
/// (`common::worker::Intake`). A live worker that takes no work reads no
/// task, not even one pinned to it.
const TAKES_WORK: &str = r#"
local function takes_work(key)
  local value = redis.call('GET', key)
  if not value then
    return false
  end
  local ok, doc = pcall(cjson.decode, value)
  return ok and type(doc) == 'table' and type(doc.intake) == 'table'
    and doc.intake.state == 'accepting'
end
"#;

/// Publish a pinned task: to the worker's private stream if the worker takes
/// work, else to the shared stream. Records it as outstanding either way.
///
/// KEYS: outstanding ledger, worker liveness key, private stream, shared
/// stream, pinned set. ARGV: task id, ledger TTL ms, payload, worker id.
/// Returns 1 when pinned, 0 when shared.
pub(crate) static PUBLISH_PINNED: LazyLock<Script> = LazyLock::new(|| {
    Script::new(&format!(
        r#"{RECORD_OUTSTANDING}{TAKES_WORK}
if takes_work(KEYS[2]) then
  redis.call('SADD', KEYS[5], ARGV[4])
  redis.call('XADD', KEYS[3], '*', 'p', ARGV[3])
  return 1
end
redis.call('XADD', KEYS[4], '*', 'p', ARGV[3])
return 0
"#
    ))
});

/// Publish a reply if its server's reply stream exists, and take a completed
/// task out of the server's outstanding ledger in the same step. A missing
/// stream means its server is gone (or lost the stream, and with it every
/// waiter). The reply is added first: a script error (Redis out of memory)
/// stops the script before the ledger entry goes, so the ledger never loses a
/// task whose reply was not written.
///
/// KEYS: reply stream, outstanding ledger. ARGV: payload, length cap, id of
/// the completed task (empty for a start notification). Returns 1 (added) or
/// 0 (dropped).
pub(crate) static PUBLISH_REPLY: LazyLock<Script> = LazyLock::new(|| {
    Script::new(
        r#"
local added = 0
if redis.call('EXISTS', KEYS[1]) == 1 then
  redis.call('XADD', KEYS[1], 'MAXLEN', '~', ARGV[2], '*', 'p', ARGV[1])
  added = 1
end
if ARGV[3] ~= '' then
  redis.call('ZREM', KEYS[2], ARGV[3])
end
return added
"#,
    )
});

/// Check a server's outstanding operations against its ledger: which of the
/// given task ids it no longer holds, and the id of the reply stream's last
/// entry at that moment (its server deletes only entries it has read, so
/// every unread reply is at or before it). Also keeps the ledger for `ARGV[1]` ms and drops
/// entries older than `ARGV[2]` ms on the Redis clock (tasks the host
/// cancelled, whose worker settled them without a reply).
///
/// KEYS: outstanding ledger, reply stream. ARGV: ledger TTL ms, max entry
/// age ms, task ids... Returns `{missing ids, last entry id or false}`.
pub(crate) static CHECK_OUTSTANDING: LazyLock<Script> = LazyLock::new(|| {
    Script::new(
        r#"
local now = redis.call('TIME')
local now_ms = now[1] * 1000 + math.floor(now[2] / 1000)
redis.call('ZREMRANGEBYSCORE', KEYS[1], '-inf', '(' .. (now_ms - tonumber(ARGV[2])))
redis.call('PEXPIRE', KEYS[1], ARGV[1])
local missing = {}
for i = 3, #ARGV do
  if not redis.call('ZSCORE', KEYS[1], ARGV[i]) then
    table.insert(missing, ARGV[i])
  end
end
local last = redis.call('XREVRANGE', KEYS[2], '+', '-', 'COUNT', 1)[1]
return {missing, last and last[1] or false}
"#,
    )
});

/// Claim pending entry `p` (an `XPENDING` row) for `consumer`, counting a
/// delivery when `every` is `'1'` (`mq::Attempts::Deliveries`) or the
/// entry's last owner started it (marked in the started hash): one a
/// consumer only read ahead and lost unrun keeps its count. Clears the mark,
/// since the new owner has not started it. Appends `{id, deliveries,
/// fields}` to `out`, deliveries counting this one.
const CLAIM_COUNTING_STARTS: &str = r#"
local function claim(stream, started_key, group, consumer, min_idle, every, p, out)
  local started = redis.call('HDEL', started_key, p[1]) == 1 or every == '1'
  local claimed
  if started then
    claimed = redis.call('XCLAIM', stream, group, consumer, min_idle, p[1])
  else
    claimed = redis.call('XCLAIM', stream, group, consumer, min_idle, p[1], 'RETRYCOUNT', p[4])
  end
  local entry = claimed[1]
  if entry and entry[2] then
    local deliveries = p[4]
    if started then
      deliveries = deliveries + 1
    end
    table.insert(out, {entry[1], deliveries, entry[2]})
  end
end
"#;

/// Take over entries idle for at least the threshold
/// ([`CLAIM_COUNTING_STARTS`]), except this consumer's own entries listed in
/// `ARGV[6..]`: those it tracks are still in its hands, held across a link
/// outage that let them idle past the threshold, and taking one back would
/// run it a second time beside the run still going.
///
/// KEYS: stream, its started hash. ARGV: group, consumer, min idle ms, count,
/// whether every delivery counts, tracked ids... Returns `{time, entries}`:
/// Redis `TIME`, and per entry `{id, deliveries, fields}` where deliveries
/// counts this one.
pub(crate) static RECLAIM: LazyLock<Script> = LazyLock::new(|| {
    Script::new(&format!(
        r#"{CLAIM_COUNTING_STARTS}
local now = redis.call('TIME')
local tracked = {{}}
for i = 6, #ARGV do
  tracked[ARGV[i]] = true
end
local out = {{}}
local pending = redis.call('XPENDING', KEYS[1], ARGV[1], 'IDLE', ARGV[3], '-', '+', ARGV[4] + #ARGV - 5)
for _, p in ipairs(pending) do
  if #out >= tonumber(ARGV[4]) then
    break
  end
  if not (p[2] == ARGV[2] and tracked[p[1]]) then
    claim(KEYS[1], KEYS[2], ARGV[1], ARGV[2], ARGV[3], ARGV[5], p, out)
  end
end
return {{now, out}}
"#
    ))
});

/// Take back this consumer's own pending entries that it no longer tracks:
/// those it held before it restarted, or whose read reply it lost to a
/// dropped connection. Entries listed in `ARGV[5..]` are tracked and skipped.
///
/// KEYS: stream, its started hash. ARGV: group, consumer, count, whether
/// every delivery counts, tracked ids... Returns `{time, entries}` like
/// [`RECLAIM`].
pub(crate) static ADOPT: LazyLock<Script> = LazyLock::new(|| {
    Script::new(&format!(
        r#"{CLAIM_COUNTING_STARTS}
local now = redis.call('TIME')
local tracked = {{}}
for i = 5, #ARGV do
  tracked[ARGV[i]] = true
end
local out = {{}}
local pending = redis.call('XPENDING', KEYS[1], ARGV[1], '-', '+', ARGV[3] + #ARGV - 4, ARGV[2])
for _, p in ipairs(pending) do
  if #out >= tonumber(ARGV[3]) then
    break
  end
  if not tracked[p[1]] then
    claim(KEYS[1], KEYS[2], ARGV[1], ARGV[2], 0, ARGV[4], p, out)
  end
end
return {{now, out}}
"#
    ))
});

/// Mark an entry as started, if this consumer still owns it: one another
/// consumer took over, or this one settled, is left unmarked, so a mark sent
/// beside a run never lands on someone else's attempt or outlives its entry.
///
/// KEYS: stream, its started hash. ARGV: group, consumer, id. Returns 1 when
/// marked.
pub(crate) static MARK_STARTED: LazyLock<Script> = LazyLock::new(|| {
    Script::new(
        r#"
local ok, p = pcall(redis.call, 'XPENDING', KEYS[1], ARGV[1], ARGV[3], ARGV[3], 1, ARGV[2])
if not ok or #p == 0 then
  return 0
end
redis.call('HSET', KEYS[2], ARGV[3], 1)
return 1
"#,
    )
});

/// Reset the idle time of entries this consumer still owns, without counting
/// a delivery. Entries another consumer took are left alone and returned.
///
/// KEYS: stream. ARGV: group, consumer, ids... Returns the ids no longer owned.
pub(crate) static REFRESH: LazyLock<Script> = LazyLock::new(|| {
    Script::new(
        r#"
local lost = {}
for i = 3, #ARGV do
  local p = redis.call('XPENDING', KEYS[1], ARGV[1], ARGV[i], ARGV[i], 1, ARGV[2])
  if #p == 1 then
    redis.call('XCLAIM', KEYS[1], ARGV[1], ARGV[2], 0, ARGV[i], 'JUSTID')
  else
    table.insert(lost, ARGV[i])
  end
end
return lost
"#,
    )
});

/// Move the private stream of a worker that takes no work (dead, or live
/// and refusing it) to the shared stream, keeping each entry's delivery count
/// in `n`. Does nothing while the worker takes work. A dead worker's entries
/// all move; a live worker keeps the entries it holds: read, not settled,
/// and refreshed within the claim threshold (idle less than `ARGV[5]` ms),
/// since it is still running or giving them back. An entry idle longer has
/// lost its owner, as for a reclaim (a previous instance of the worker read
/// it), and moves; a moved entry is acknowledged, so an owner that stalled
/// past the threshold settles nothing.
///
/// An entry without a payload cannot be run anywhere: it becomes a
/// `DESERIALIZATION_ERROR` dead letter (a `common::DlqEnvelope`) instead.
///
/// A moved entry counts the deliveries its owners started (the private
/// stream's started hash), as [`RECLAIM`] does.
///
/// KEYS: worker liveness key, private stream, shared stream, pinned set,
/// dead-letter stream, the private stream's started hash. ARGV: worker id,
/// group, batch size, dead-letter length cap, claim threshold in ms. Returns
/// the entries moved, or -1 when the worker takes work.
pub(crate) static DRAIN_PRIVATE: LazyLock<Script> = LazyLock::new(|| {
    Script::new(&format!(
        r#"{TAKES_WORK}
if takes_work(KEYS[1]) then
  return -1
end
local live = redis.call('EXISTS', KEYS[1]) == 1
-- A live worker's held entries are skipped, so read past them.
local held = 0
if live then
  local ok, summary = pcall(redis.call, 'XPENDING', KEYS[2], ARGV[2])
  if ok then
    held = summary[1]
  end
end
local entries = redis.call('XRANGE', KEYS[2], '-', '+', 'COUNT', ARGV[3] + held)
local moved = 0
for _, e in ipairs(entries) do
  local id, fields = e[1], e[2]
  local payload, prior = nil, 0
  for i = 1, #fields, 2 do
    if fields[i] == 'p' then
      payload = fields[i + 1]
    elseif fields[i] == 'n' then
      prior = tonumber(fields[i + 1]) or 0
    end
  end
  local ok, p = pcall(redis.call, 'XPENDING', KEYS[2], ARGV[2], id, id, 1)
  local pending = ok and #p == 1
  if not (live and pending and p[1][3] < tonumber(ARGV[5])) then
    if pending then
      prior = prior + p[1][4]
      if redis.call('HDEL', KEYS[6], id) == 0 then
        prior = prior - 1
      end
      redis.call('XACK', KEYS[2], ARGV[2], id)
    end
    if payload then
      redis.call('XADD', KEYS[3], '*', 'p', payload, 'n', prior)
    else
      local envelope = '{{"message_id":"' .. id .. '","message_type":"operation_task",'
        .. '"submission_id":null,"payload":{{"stream":"' .. KEYS[2] .. '"}},'
        .. '"error_code":"{unreadable}","error_message":"entry has no payload field",'
        .. '"retry_history":[]}}'
      redis.call('XADD', KEYS[5], 'MAXLEN', '~', ARGV[4], '*', 'p', envelope)
    end
    redis.call('XDEL', KEYS[2], id)
    moved = moved + 1
  end
end
if redis.call('XLEN', KEYS[2]) == 0 then
  redis.call('DEL', KEYS[2], KEYS[6])
  redis.call('SREM', KEYS[4], ARGV[1])
end
return moved
"#,
        unreadable = common::DlqErrorCode::DeserializationError.as_str(),
    ))
});

/// Settle an entry, but only if this consumer still owns it: a consumer
/// that stalled past the claim threshold may find another one running it.
/// `ack` acknowledges and deletes it; `dead_letter` first adds `ARGV[5]` to
/// the dead-letter stream; `requeue` first adds a copy (payload `ARGV[5]`,
/// earlier deliveries `ARGV[6]`) to the end of the entry's own stream.
///
/// The entry's started mark goes with it.
///
/// KEYS: stream, dead-letter stream, the stream's started hash. ARGV: group,
/// consumer, id, mode, payload, prior deliveries, dead-letter length cap.
/// Returns 1 when settled, 0 when the entry is not this consumer's (any more).
pub(crate) static SETTLE: LazyLock<Script> = LazyLock::new(|| {
    Script::new(
        r#"
local ok, p = pcall(redis.call, 'XPENDING', KEYS[1], ARGV[1], ARGV[3], ARGV[3], 1, ARGV[2])
if not ok or #p == 0 then
  return 0
end
if ARGV[4] == 'dead_letter' then
  redis.call('XADD', KEYS[2], 'MAXLEN', '~', ARGV[7], '*', 'p', ARGV[5])
elseif ARGV[4] == 'requeue' then
  redis.call('XADD', KEYS[1], '*', 'p', ARGV[5], 'n', ARGV[6])
end
redis.call('XACK', KEYS[1], ARGV[1], ARGV[3])
redis.call('XDEL', KEYS[1], ARGV[3])
redis.call('HDEL', KEYS[3], ARGV[3])
return 1
"#,
    )
});

/// Length and PEL size of each stream, from the first of the ARGV groups the
/// stream has; 0 pending for a stream without any.
///
/// KEYS: streams. ARGV: groups. Returns `{len, pending}` per key.
pub(crate) static DEPTHS: LazyLock<Script> = LazyLock::new(|| {
    Script::new(
        r#"
local out = {}
for i, key in ipairs(KEYS) do
  local len = redis.call('XLEN', key)
  local pending = 0
  for _, group in ipairs(ARGV) do
    local ok, summary = pcall(redis.call, 'XPENDING', key, group)
    if ok then
      pending = summary[1]
      break
    end
  end
  out[i] = {len, pending}
end
return out
"#,
    )
});

/// Count one event in a fixed window: the first event starts the window
/// (the key's TTL, kept by Redis), and later ones, admitted or not, only
/// count, so a client retrying past the limit never extends its wait.
///
/// KEYS: counter. ARGV: window length in ms. Returns {count, ms left}.
pub(crate) static COUNT_IN_WINDOW: LazyLock<Script> = LazyLock::new(|| {
    Script::new(
        r#"
local n = redis.call('INCR', KEYS[1])
local left = redis.call('PTTL', KEYS[1])
if left < 0 then
  redis.call('PEXPIRE', KEYS[1], ARGV[1])
  left = tonumber(ARGV[1])
end
return {n, left}
"#,
    )
});

/// A sliding-log quota: the events of the last window, one member each,
/// scored by their time on the Redis clock in microseconds. Events older
/// than the window are dropped first; a full log refuses and records nothing,
/// so the log never holds more than the limit and any window-long span admits
/// at most the limit.
///
/// KEYS: log. ARGV: limit, window in microseconds, op (`check`: refuse while
/// full; `count`: record one event unless full; `clear`: forget every event
/// unless full), a nonce that makes the member unique. Returns
/// {admitted (1 or 0), microseconds until the oldest event leaves the window}.
pub(crate) static SLIDING_LOG: LazyLock<Script> = LazyLock::new(|| {
    Script::new(
        r#"
local t = redis.call('TIME')
local now = tonumber(t[1]) * 1000000 + tonumber(t[2])
local limit = tonumber(ARGV[1])
local window = tonumber(ARGV[2])
redis.call('ZREMRANGEBYSCORE', KEYS[1], '-inf', now - window)
if redis.call('ZCARD', KEYS[1]) >= limit then
  local oldest = tonumber(redis.call('ZRANGE', KEYS[1], 0, 0, 'WITHSCORES')[2])
  return {0, oldest + window - now}
end
if ARGV[3] == 'count' then
  redis.call('ZADD', KEYS[1], now, now .. '-' .. ARGV[4])
  redis.call('PEXPIRE', KEYS[1], math.ceil(window / 1000))
elseif ARGV[3] == 'clear' then
  redis.call('DEL', KEYS[1])
end
return {1, 0}
"#,
    )
});
