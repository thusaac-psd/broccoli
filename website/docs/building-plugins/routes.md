---
title: Routes
sidebar_label: Routes
sidebar_position: 2
---

# Routes

A plugin route is an HTTP endpoint the server forwards to one exported function
of your plugin. You declare in `plugin.toml` who may call it and which contest
or problem its path names. The server checks both before your handler runs, with
the same rules as its own contest and problem endpoints, and hands the handler
the contest it resolved. Your handler never decides whether a contest is visible
or running.

Routes are served under `/api/v1/p/<plugin-id>`, followed by the route's `path`.

## Declare a route

```toml
[[server.routes]]
method = "GET"
path = "/api/plugins/ioi/contests/{contest_id}/problems/{problem_id}/submission-status"
handler = "api_submission_status"
access = "participant"
contest = "{contest_id}"
problem = "{problem_id}"
contest_type = "ioi"
```

| Key | Meaning |
| --- | --- |
| `method`, `path`, `handler` | The HTTP method, the path pattern and the exported function that answers it. |
| `access` | Who may call the route: `public`, `user` (the default), `participant`, `spectator` or `broadcast`. |
| `permission` | A permission the caller must hold, such as `contest:manage`. |
| `contest` | The path parameter that names the contest the route acts on, written as it appears in `path`. |
| `problem` | The path parameter that names a problem: one of the route's contest when it declares `contest`, else a standalone problem. |
| `contest_type` | The only contest type the route serves. Needs `contest`. |
| `scopes` | The broadcast key scopes a `broadcast` route takes, such as `["director"]`. |
| `limits` | A `broadcast` route's `max_body_bytes` (at most 1 MiB) and `per_second`, the most requests one key sends it in a second (at most 100). |

A manifest that combines these keys in a way the server cannot enforce does not
load, and `broccoli-dev plugin build` reports it: a `public` route that names a
contest, a problem or a permission, `participant` without `contest`, a
`spectator` route that is not a `GET`, names no contest, or names a problem or
a permission, a `broadcast` route that names no contest, names a problem or
a permission, or lacks `scopes` or `limits`, `scopes` or `limits` on any other
route,
`contest_type` without `contest`, a parameter missing from `path`, or an unknown
key. A manifest that declares the same `method` and `path` twice does not load
either, so a route's access is never replaced by a later declaration.

## Who may call it

| `access` | Caller |
| --- | --- |
| `public` | Anyone, signed in or not. Use it for routes that authenticate their own callers, like the print plugin's station endpoints. |
| `user` | A signed-in user. |
| `participant` | A signed-in user registered in the route's contest, or one holding `contest:manage`. |
| `spectator` | Whoever may read the route's contest, as for `user`, and, while an organizer has made the contest's results public, anyone else too, signed in or not. A broadcast key for the contest reads it either way. Only a `GET` route that names a contest and no problem or permission. |
| `broadcast` | A broadcast key for the route's contest, of a scope the route names in `scopes`, and nobody else, signed in or not. Any method. A route that names a contest and no problem or permission, and declares its `limits`. |

A request with an invalid, expired or stale access token is answered `401` on
every route, `public` ones included, so the web client refreshes the token. A
token is stale once the user's roles, password or account change after it was
issued. Your handler therefore always sees the caller's current permissions in
`req.auth`.

### Spectators

A `spectator` route is how a plugin shows a contest's results to people who
cannot otherwise read the contest, such as the public scoreboard an organizer
hands out at an onsite contest. The organizer switches it on per contest with
**Public Results** in the contest's settings (`public_results`), and the web
app serves the contest's `ranking.content` slot at
`/public/contests/<id>/ranking` for anyone, signed in or not. While that is
off, or before the contest is activated and after it is deactivated, a caller
who cannot read the contest gets the same `404` as for any contest they cannot
read.

The server resolves a spectator's contest like any other, with
`participant: false` and the contest's own phase, and with no `auth` when the
caller is not signed in. What your handler shows them is up to you, exactly as
for a signed-in viewer who is neither a participant nor staff: a scoreboard
that is hidden during the contest or frozen near its end stays hidden or frozen
for spectators too. Only declare `spectator` on a route whose answer you would
show anyone who reads the contest; never on one that reads its problems.

A broadcast key is a key an organizer makes for one contest's
broadcast: overlays send it in the `X-Broadcast-Key` header and read the
contest's spectator routes whether or not its results are public, and no other
route. Your handler sees such a caller as a spectator with no `auth`, and
`contest.broadcast` is the key's scope: `"overlay"` for a key made for the
on-air sources, `"desk"` for one made for the people presenting the broadcast
(it is absent without a key). Show either what you show a spectator while the
contest's results are public. An overlay key's address sits in every on-air
source, so keep anything meant only for the presenters, such as their notes,
to a desk key. The server never forwards the key itself, and a
plugin request that carries one has no `auth` even when it also carries a
user's token, so an organizer previewing an overlay sees what goes on air.
The key also opens the contest's live stream, which then hears every
[live update](./live-updates.md) published to the whole contest, so an
overlay reads your route again as soon as you announce a change.

```toml
[[server.routes]]
method = "GET"
path = "/api/plugins/icpc/contests/{contest_id}/standings"
handler = "api_standings"
access = "spectator"
contest = "{contest_id}"
contest_type = "icpc"
```

### Programs that send

A key reads, except on a `broadcast` route. That is how a program holding a
key sends to your plugin, such as a director that proposes the next shot.
The server checks the route's rules before your handler runs:

- Only a key for the route's contest, of a scope in `scopes`, reaches it, with
  any method. A request without a key gets `401`, even beside an organizer's
  token. A key of another scope gets `403`, and a key for another contest
  gets `404`. The key is read from its header only, never from the query.
- A body larger than `limits.max_body_bytes` gets `413`. More than
  `limits.per_second` requests from one key in a second get `429`, counted
  across every server.
- A revoked key stops working at its next request.

Your handler sees the caller as it would on a spectator route, with no `auth`
and with `contest.broadcast` set. Still check the body: the key's holder is a
program, and whoever holds a leaked key can send anything your route accepts
for that one contest. Keep what a broadcast route can change to what its
scopes are for.

```toml
[[server.routes]]
method = "POST"
path = "/api/plugins/studio/contests/{contest_id}/suggestions"
handler = "api_post_suggestions"
access = "broadcast"
contest = "{contest_id}"
scopes = ["director"]
limits = { max_body_bytes = 8192, per_second = 10 }
```

## What the server checks

The server answers these before your handler runs, exactly like its own
endpoint for the same resource:

| Status | Code | When |
| --- | --- | --- |
| `400` | `VALIDATION_ERROR` | A declared `contest` or `problem` parameter is not an id, or the route declares a problem of a contest that has not started (answered whether or not the problem is in the contest; `contest:manage` reads it early). |
| `401` | `TOKEN_MISSING`, `TOKEN_INVALID` | No token on a route that needs one, or a token that is invalid or stale. |
| `403` | `PERMISSION_DENIED` | The caller lacks `permission`, or is not a participant of a public contest on a `participant` route. |
| `404` | `NOT_FOUND` | The caller cannot read the contest or problem, it does not exist, the problem is not in the contest, or the contest has another `contest_type`. |
| `503` | `PLUGIN_DISABLED` | Your plugin, or the plugin that decides who may read the route's problem, is disabled. Carries a `Retry-After` of 30 seconds: it serves again once an administrator enables it. |
| `503` | `PLUGIN_UNAVAILABLE` | The plugin that decides who may read the route's problem cannot answer right now. Carries `Retry-After`. |

While a contest-type plugin is disabled or not loaded, the server keeps its
contests readable and marks them with `plugin_outage`. Problems and submissions
the plugin governs are listed with their plugin-governed fields `null` and a
`withheld` field saying why, and a read whose whole answer is the plugin's
answers one of the `503`s above. Outside its contests, a problem in one of
them stays withheld while the plugin cannot answer only for the kinds its
visibility query declares deciding there; declare them when your plugin hides
a problem from the problemset until a contest opens it:

```toml
[[server.queries]]
topic = "visibility"
function = "decide_visibility"
outside_contest = ["problem", "sample", "attachment"]
```

The kinds are `problem`, `sample`, `attachment` and `submission`. A kind you do
not declare follows the host's rules there.

Declare the kinds your visibility query decides at all with `decides`. The host
never asks it about a resource of another kind, and that resource follows the
host's rules alone. A plugin that only hides submissions' outcomes declares:

```toml
[[server.queries]]
topic = "visibility"
function = "decide_visibility"
decides = ["submission"]
```

The kinds are those of `outside_contest` plus `contest` and `clarification`.
Without `decides`, your query is asked about every kind, so the host decides
each viewer's contest pages and clarifications through your plugin and cannot
share one read of them between viewers. A visibility query is never asked about staff
(`contest:manage` or `submission:view_all`); they see what the host rules show.
A route that shows staff more than a contestant decides staff the same way,
with `req.is_staff()`, and a plugin frontend with `isStaff` from
`@broccoli/web-sdk/permissions`.

The host reuses your visibility query's answer to the same query for up to 3
seconds while nothing it can see has changed: the submission's row, its
contest and phase, the viewer's registration, your plugin's configuration, a
write one of your routes accepted (any method but `GET`, answered with a
success), or a timer of yours that ran. A route write or a timer retires your
earlier answers at once on the server it ran on; other servers show the change
within 3 seconds. What your plugin writes from anything else (an evaluator
callback, a hook) shows within 3 seconds everywhere, and so does a decision
that a clock inside your plugin turns from shown to hidden for a resource it
already answered about. When your query cannot answer in time, what it governs
is withheld; its last answer to the same query from the past minute can only
hide more of it, never show more, and never turns the outage into "not
found".

A contest that is not activated or already deactivated is visible to
`contest:manage` only. A private contest is visible to its participants and to
`contest:manage`.

## What the handler receives

`req.contest()` is the resolved contest of a route that declares `contest`, and
`req.problem_id()` the problem of a route that declares `problem`:

```rust
fn handle_submission_status(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let user_id = req.require_user_id()?;
    let contest = req.contest()?;
    let problem_id = req.problem_id()?;
    if contest.phase != ContestPhase::Running {
        return Err(PluginHttpResponse::refuse(
            409,
            Refusal::ContestNotRunning,
            "The contest is not running",
        )
        .into());
    }
    // ...
}
```

`RouteContest` carries `id`, `contest_type`, `is_public`, `participant` (whether
the caller is registered) and `phase`. `phase` is the server's `ContestPhase`:
`Unactivated`, `Upcoming`, `Running`, `Ended` or `Deactivated`. Compare against
it, or use `has_started()`, `has_ended()` and `stage()`, a `ContestStage`
(`Before`, `During` or `After`), for a scoreboard. Do not compute a phase from `start_time` and
`end_time` in your own SQL.

`phase` is the contest's. It stays `Running` until its last contestant is
done (one who starts late, has extra time or is paused alone), so a
contestant on time can be past their own end while it runs. Gate an action a
contestant takes for themselves (spending a token, claiming something) on
their own clock too, as the host gates a submission:
`contest::participant_clock(host, contest_id, user_id)?.may_act()` is true
inside their own window while neither the contest nor they alone are paused.

Calling `req.contest()` on a route that does not declare `contest` is a bug in
the plugin and fails the request as an internal error.

Other path parameters, such as a match or submission id, are yours to read with
`req.param::<T>("name")`. A missing or unparsable value is a `400
INVALID_PATH_PARAMETER` response.

## Share an expensive read

A `GET` route whose answer is the same for every viewer of one kind, such as a
scoreboard, can declare `shared`. The server then computes the answer once per
class of viewers and serves it to all of them, with an `ETag`, until it is
`max_age_ms` old (at most 60 000) or any plugin config changes. A client that
holds the answer gets a bodiless `304`; the web SDK's `api.get` sends
`If-None-Match` for you.

```toml
[[server.routes]]
method = "GET"
path = "/api/plugins/icpc/contests/{contest_id}/standings"
contest = "{contest_id}"
handler = "api_standings"
shared = { max_age_ms = 2000 }
```

The handler of a shared read is never told who asks. Its request has no `auth`,
no headers and no body. `req.viewer` names the class instead: whether the
viewers are signed in and which permissions they hold. `req.contest()` still
says whether they are registered (`participant`). `req.is_shared()` is true,
`req.user_id()` is `None`, and `req.is_signed_in()`, `req.is_staff()` and
`req.has_permission()` answer for the class. The server keys the answer by that
request, so viewers share an answer exactly when the handler could not tell
them apart. One viewer's view is never served to another.

A shared read sees only the query parameters it declares, at most 8; any
other parameter a client adds never reaches the handler, so `?_=1`, `?_=2` and
so on share one answer. Contest and problem ids in the path reach it as the ids
the server resolved, so `/contests/007/...` and `/contests/7/...` are one
request too.

```toml
shared = { max_age_ms = 2000, query = ["page"] }
```

When the answer does depend on who asks, for example a contestant's own row on
a private board, return `PluginHttpResponse::per_viewer()`. The server then
calls the handler again with that caller's full request, unshared:

```rust
if req.is_shared() && board_is_private && req.is_signed_in() && !req.is_staff() {
    return Ok(PluginHttpResponse::per_viewer());
}
```

A shared answer shows the plugin's data as it was when it was computed, so a
viewer sees it up to `max_age_ms` late. Pick the longest delay your page can
show. A write one of your routes accepts, such as an organizer revealing a
frozen board, makes the server that took it compute your shared answers again
at once; other servers catch up within `max_age_ms`.
A [live update](./live-updates.md) your plugin publishes about a contest does
the same for your shared answers about that contest to broadcast keys, on every
server as it hears the event, so an overlay that reads again when it hears the
event gets the change. Every other viewer keeps the `max_age_ms` copy.

When the server is too busy to compute a shared answer in time (your handler
misses its deadline, or the database is busy or unreachable), it serves the last
answer it computed for that class of viewers instead of `503
PLUGIN_UNAVAILABLE`, as long as that answer is at most `max_age_ms` plus 30
seconds old, counted from when its computation began, even if a write has since
made it out of date. Such an answer carries an `x-broccoli-stale` header that
gives its age in seconds. It never crosses a config change: a board made
private stops being served at once. A handler that fails for any other reason
(an error, a malformed answer, a plugin that is not loaded or is shutting down)
answers its error to the request that ran it; every viewer waiting on that
computation gets `503 PLUGIN_UNAVAILABLE` and retries. A refusal
or a per-viewer answer is never served stale.

The header marks only this fallback. An answer that is past `max_age_ms` but
still current (no write since) is served without it, up to 30 seconds past its
age, while its successor is computed.

Each server keeps its own answers, so with several servers a viewer may get an
older answer from one than another has already shown, for up to `max_age_ms`
plus 30 seconds while the first is too busy.

## Serve a long list a page at a time

A route whose answer holds a list that can grow long, such as a scoreboard's
rows, can declare `list`. The handler still computes the whole list, once for
every viewer of a class when the route is also `shared`, and the server serves
each caller one page of it:

```toml
list = { field = "rows", key = "user_id", search = ["username", "display_name"] }
```

`field` names the array in the answer that holds the rows, in order. The server
reads four query parameters, which never reach the handler:

- `page` (from 1) and `per_page` (default 50, at most 200) pick the page.
- `search` keeps the rows whose `search` fields contain it, ignoring case.
- `pin` names a row by its `key` field. The server returns that row whatever
  page or search is asked, so a viewer can see their own row on any page.

The answer is the handler's object with `field` holding the page, plus
`pagination` (`page`, `per_page`, `total` rows matching the search,
`total_pages`), `pinned` (the pinned row, or `null`) and `list_version`, which
changes whenever the whole list does: a client that reads every page, such as
a CSV export, checks that each page has the same `list_version`, and reads
again from the first page when one differs. The rows keep the
fields the handler gave them, so a rank the handler computed over the whole
list stays right on every page and in every search. A `shared` route may not
also declare these parameters in its `query`.

## Type the answers for your frontend

A handler that returns `Answer<T>` answers 200 with `T` as its JSON body, and
says so in its signature. `testing::Contract` turns those signatures into
`frontend/src/contract.gen.ts`: every type your routes answer with or read, and a
`Routes` interface that says which route answers with what. A field renamed in
Rust then fails your frontend's type check instead of reading as `undefined`.

Turn the generator on for your tests only, so the WASM module never carries it:

```toml
[dev-dependencies]
broccoli-server-sdk = { version = "0.2", features = ["guest", "typescript"] }
ts-rs = "12.0.1"
```

Derive `TS` on the types, and name every route of `plugin.toml` with its
handler:

```rust
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Status {
    pub enabled: bool,
    pub wait_seconds: Option<u32>,
}

pub fn handle_status(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Status>, ApiError> {
    // ...
}

#[test]
fn the_frontend_contract_is_current() {
    broccoli_server_sdk::testing::Contract::new()
        .route("api_status", handle_status)
        .route_with_body("api_reset", handle_reset)
        .limit("MAX_REASON_CHARS", MAX_REASON_CHARS)
        .check();
}
```

`Created<T>` answers 201 instead. A handler that reads a body takes it as a third
argument, which its export parses with `parse_body(req, code)`: a missing or
malformed body is refused with 400 and your own refusal code. A route your
frontend does not call is named with `not_for_the_frontend`, and `query_value`
adds a type that only a query parameter takes. The test fails when a route is
missing or the file is out of date. Write the file by running the test with
`WRITE_PLUGIN_CONTRACT=1`, and commit it.

A route that declares `shared` can return `SharedAnswer<T>`: `Everyone(answer)`, or
`PerViewer` in place of `PluginHttpResponse::per_viewer()`. When its `shared` also
declares a `list`, the generated answer type carries the paging fields the server
adds.

A field with `skip_serializing_if` also needs
`#[cfg_attr(test, ts(optional))]`. Only then is it written as a field that may be
missing.

Call the routes with `usePluginRoutes`, which checks the path, its parameters and
the body, and types the answer:

```tsx
import { usePluginRoutes } from '@broccoli/web-sdk/api';

import { LIMITS, type Routes } from './contract.gen';

const routes = usePluginRoutes<Routes>('my-plugin');
const status = await routes.get(
  '/api/plugins/my-plugin/contests/{contest_id}/status',
  { path: { contest_id: contestId } },
);
```

`routes.post` sends an idempotency key, so a retry after a lost reply does not act
twice. `routes.send('PUT', path, options)` sends the request once with no key and
returns the answer: use it for a request that does no harm when it runs twice, such
as most PUT and DELETE routes.

## Errors

A handler returns `Result<PluginHttpResponse, ApiError>`, and an `ApiError` is
one of two things:

- A client error, built with `PluginHttpResponse::refuse(status, code,
  message)`. Its body is the server's error shape, `{"code": ..., "message":
  ...}`. `code` is one of your plugin's refusal codes, which you declare once
  with `refusal_codes!` (see below), and `message` is your English text for
  logs.
- An internal error: every `SdkError` that `?` converts, such as a failed
  query, and anything you wrap with `ApiError::internal(detail)`. The detail
  goes to the server log. The caller receives `500 INTERNAL_ERROR` with a
  generic message, never the detail.

The server sends a client error on under your plugin's id: a `COOLDOWN_ACTIVE`
from the `cooldown` plugin reaches the caller as `cooldown.COOLDOWN_ACTIVE`,
and its text comes from `cooldown.apiError.COOLDOWN_ACTIVE` in your
translation pack (see [Translations](./translations.md)). A plugin's code
therefore never reads as one of the server's own, such as `TOKEN_INVALID` or
`PLUGIN_UNAVAILABLE`, which the web client acts on. A client error goes out as
`400`, `403`, `404`, `409`, `413` or `429`; any other client error status is
sent as `400`. Whether the caller is signed in is the server's to say: declare
`access` in the manifest rather than answering `401`. `req.require_user_id()`
on a `public` route answers an anonymous caller `403 SIGN_IN_REQUIRED`.

Declare every code your routes and hooks refuse with in one enum, and pin with
one test that each has a text in every pack, so no refusal reaches a user as a
generic message that means something else:

```rust
broccoli_server_sdk::refusal_codes! {
    pub enum Refusal {
        /// A token is spent while the contest is not running.
        ContestNotRunning = "CONTEST_NOT_RUNNING",
    }
}

#[test]
fn every_refusal_code_has_a_text_in_every_pack() {
    broccoli_server_sdk::testing::assert_refusal_codes_translated::<Refusal>();
}
```

The test reads your `plugin.toml` and the packs it declares, and also asks for
the codes the SDK itself answers your routes with (`INVALID_PATH_PARAMETER`,
`SIGN_IN_REQUIRED`).

A refusal names the numbers it is about with `.detail(name, value)`, which
takes only numbers and words. The client passes each to the code's text as a
parameter, so the pack text says what the limit is:

```rust
PluginHttpResponse::refuse(413, Refusal::TooManyPages, "too long")
    .detail("pages", pages)
    .detail("limit", max_pages)
```

```toml
'print.apiError.TOO_MANY_PAGES' = 'This document has {pages} pages; this contest prints at most {limit} pages.'
```

The server answers every `5xx` from a plugin route itself, so database or host
text can never reach a response body, even from a handler that builds a `500`
response by hand. A status that is neither a success nor a client error, such
as a redirect, is answered the same way.

A response is a status and a JSON body, nothing else: the server writes every
header itself. The body is always sent as `application/json`, with
`X-Content-Type-Options: nosniff` and a `Content-Security-Policy` that lets
nothing run, so a route can never set a cookie, redirect or serve a page on the
server's origin.

Answer `404` for a resource the caller may not see, the same as for one that
does not exist, so a route never tells a caller which ids are taken.

## Read a contest's results

A board or a view of a contest's results reads them through the SDK's contest
helpers, so every plugin reads them by the same rules:

- `contest::problems(host, contest_id)` gives the contest's problems in its
  order, each with the label the contest gives it. Name a board's columns by
  these labels, as the host's own contest pages do.
- `contest::standing_result("s")` is the SQL condition that submission row
  `s` holds its standing result. The host keeps a result that may still
  change (one in flight, or a system error the retry may still take back) at a
  status that is not terminal, so a board that reads only standing results
  never drops a cell to 0 while a submission is judged again.
- `contest::results_may_change(host, contest_id, phase)` says whether a board
  may still change: the contest runs, or a submission is still being judged.
  Answer it as the board's `live`, and the web SDK's `liveBoardPace` paces the
  board's refreshes by it.
- `visibility::hide_outcome()` is the visibility decision that withholds a
  submission's whole outcome from a viewer, as a scoreboard freeze or a
  feedback level that shows nothing does. Every client then reads the
  submission as withheld, never as judged without a result.
- A plugin action that changes what a viewer may see of a submission (a
  token that unlocks a hidden outcome, say) calls the web SDK's
  `announceSubmissionVisibilityChange(submissionId)` once it is done. The
  host then reads every view of that submission again, in every open tab of
  the app, including views that stopped refreshing because the outcome was
  hidden. A query of your own whose answer depends on what the viewer may
  see (a token count, a breakdown, a board that scores tokened submissions)
  takes its key from `submissionViewKeys.plugin(pluginId, ...)`, and the
  host reads it again with the rest. Decide what such an action is offered
  for from what your route says, never from the submission's status: the
  viewer may be reading it withheld.

## Ask whether a contest's results are held

A route that shows something only while a contest's results are public (a
broadcast's live cut, a feed of first solves) declares `results_held`, and its
request's contest then says whether they are held now:

```toml
[[server.routes]]
method = "GET"
path = "/contests/{contest_id}/feed"
contest = "{contest_id}"
results_held = true
handler = "feed"
```

```rust
let held = req.contest.as_ref().and_then(|c| c.results_held);
if !held.is_some_and(|h| h.is_open()) {
    // Held, or unknown: show nothing that a held result would give away.
}
```

The value is `held`, `open` or `unknown`. Treat `unknown` as `held`: it means
the contest's type declares no rule, or its answer failed or came too late. The
host asks only for a route that declares `results_held`, so a route that does
not need it pays nothing. A `results_held` route names a contest and is not
`shared`, since its answer holds only for the instant it was read.

The same request's `contest.results_hold` is the rule the value came from (see
below), absent when the value is `unknown`. Read it to say when results will be
held, not only whether they are now: a contest whose rule is `until_end` reads
`open` before it starts, yet holds its results for the whole of it.

### Declare the rule of a contest type

A contest type says how it holds results back by answering the `results_hold`
query with a rule, never a yes or no. The host works out the value on each
request from the rule, the contest's length as it stands and the contest
clock, so a hold starts on the next request after its instant, whatever the
host keeps cached:

```toml
[[server.queries]]
topic = "results_hold"
function = "results_hold"
```

```rust
use broccoli_server_sdk::types::{ResultsHold, ResultsHoldQuery, hold_minutes};

#[plugin_fn]
pub fn results_hold(input: String) -> FnResult<String> {
    let ResultsHoldQuery { contest_id } = serde_json::from_str(&input)?;
    let host = Host::new();
    let duration_ms = contest::clock(&host, contest_id)?.clock.duration_ms();
    let rule = ResultsHold::LastMinutes {
        minutes: hold_minutes(saved_minutes(&host, contest_id)?, duration_ms),
        revealed: revealed(&host, contest_id)?,
        opened_ms: None,
    };
    Ok(serde_json::to_string(&rule)?)
}
```

The rules are:

| Rule | Before the start | While it runs | After the end |
| --- | --- | --- | --- |
| `never` | open | open | open |
| `always` | held | held | held |
| `until_end` | open | held | open |
| `last_minutes` | open | held from `minutes` before the end | held until `revealed` |

A `last_minutes` hold that has already started stays started: give the contest
time it started at as `opened_ms`, and an end moved later while it holds makes
the hold longer instead of showing what it held. `hold_minutes` and
`hold_from_ms` give the same minutes and start as the host, so a board that
freezes on the rule agrees with it to the millisecond.

The query answers within 200 milliseconds, or the route reads `unknown`. The
host keeps a contest's rule for up to 10 seconds, and a failed answer for 2.
Whenever anything your rule reads in your own storage changes (a reveal, say),
call `host.live.hold_changed(contest_id)`, which needs the `live` permission:
every server drops the rule it keeps and asks again. The host reads the
contest's times and pauses on every request, and drops the rule itself when the
contest is edited or a plugin setting of the contest (or a plugin-wide one) is
saved, so none of those needs a call.

## Serve a feed other plugins find

A route can serve a contest's feed of a kind that other plugins read without naming yours, such as deliveries for a broadcast's floor map. Declare it beside the route:

```toml
[[server.routes]]
method = "GET"
path = "/api/plugins/my-plugin/contests/{contest_id}/deliveries"
handler = "api_deliveries"
access = "spectator"
contest = "{contest_id}"

[[server.feeds]]
kind = "deliveries"
route = "/api/plugins/my-plugin/contests/{contest_id}/deliveries"
label = "my-plugin.feed.deliveries"
```

- `kind` is lowercase letters, digits and dashes. Agree on it, and on the shape of the answer, with the plugins that read it.
- `route` is the path of one of your `GET` routes that names a contest. The plugin fails to load otherwise.
- `label` is a key in your own translations: the name a reader shows for the feed.

A reader asks `GET /api/v1/contests/{id}/feeds?kind=deliveries` (`listContestFeeds`). The answer lists every plugin loaded on the server that declares a feed of that kind: its id, the route with the contest filled in, and the label. Whoever may read the contest's board may ask: a broadcast key for the contest, anyone while the contest publishes its results, or a signed-in user who can read it. The route keeps its own access rule, so the listing tells only where the feed is. A contest that does not use your plugin should get an answer that says so, such as `404`.

## Place a submission on the contest's clock

An organizer can pause a running contest. While it is paused the contest's
clock stands still, so its end, a scoreboard freeze and every submission's
elapsed time move later by the time it stood paused. Never subtract
`start_time` yourself; read contest time through the SDK:

- `contest::clock(host, contest_id)` reads the contest's clock and the
  database clock's now in one statement. Its `now_elapsed_ms()` is the
  contest time now, `clock.elapsed_ms(t)` the contest time of the instant
  `t`, `clock.duration_ms()` the contest's length, `wall_ms(t)` the instant
  contest time reaches `t` (where a freeze starts on the wall clock), and
  `clock.end_at_ms(now)` when the contest ends.
- `contest::instant_ms_sql("s.created_at")` is an instant in epoch
  milliseconds, on the same rounding as the clock.
- `contest::elapsed_ms_sql("c", "s.created_at")` is the SQL expression of a
  submission's contest time in milliseconds, with the pauses before it taken
  out.
- `contest::participant_elapsed_ms_sql("c", "cu", "s.created_at")` is the
  same on the contestant's own clock, reading their registration `cu`
  (`LEFT JOIN contest_user cu ON cu.contest_id = s.contest_id AND
  cu.user_id = s.user_id`): an organizer can give a contestant a late start,
  extra time or a pause of their own, and their time counts from their own
  start with the pauses after it (the contest's and their own) taken out.
  Extra time moves only an end, so it never changes a contest time.
- `contest::end_ms_sql("c", "NOW()")` is the SQL expression of the contest's
  end in epoch milliseconds, moved by every pause so far. Compare against it
  wherever something closes at the end.
- `contest::participant_clock(host, contest_id, user_id)` is the clock for
  one contestant, from their own start to their own end.
  `contest::participant_times(host, contest_id)` reads the own time
  (`ParticipantTime`) of every contestant timed apart from the contest, and
  `clock.for_participant(&time)` moves the contest's clock to one of them.
- `time.settled_elapsed_ms()` is the contest time every contestant's own
  clock has passed now. Hold a result ranked on contest time that a
  contestant timed apart could still beat (a first solve) until it is at or
  before this.
- `contest::closes_ms_sql("c", "NOW()")` and `time.closes_at_ms()` are when
  the contest stops running for its last contestant: `end_ms_sql` moved by
  the most any contestant runs past it, and by a pause of their own still
  going. Compare against it wherever something stays open while anyone
  still competes.

Place anything on a contestant's time (a penalty, a solve time, a
tie-break, a freeze cut) on their own clock.

On a board, which reads every submission of the contest, select the instant
with `instant_ms_sql`, read the clock and `participant_times` once, and place
each row in Rust on its contestant's clock. `elapsed_ms_sql` reads the
contest's pauses on every row, which costs a board several times as much
after a pause. Contest time never runs backwards, so within one contestant
an aggregate over the instant gives the same answer: take `MIN(created_ms)`
and place it, and order their submissions by the instant. Across
contestants, order by each one's own elapsed time, not by the instant: a
contestant who starts late can solve later on the wall clock but earlier on
their own clock, so a first solve or a tie-break goes by the elapsed time.
Keep the SQL expressions for a query over a few rows.

They all follow one rule, `broccoli_server_sdk::types::ContestClock`, which
the host uses for its own submit window, so a plugin and the host agree to
the millisecond. The `contest_clock` repository guard fails a plugin that
reads the contest's raw `start_time` or `end_time` itself.

```rust
let sql = format!(
    "SELECT s.user_id, {at} AS created_ms FROM submission s \
     WHERE s.contest_id = {id} ORDER BY s.created_at, s.id",
    at = contest::instant_ms_sql("s.created_at"),
    id = p.bind(contest_id),
);
let rows: Vec<Row> = host.db.query_with_args(&sql, &p.into_args())?;
let time = contest::clock(host, contest_id)?;
let own_times = contest::participant_times(host, contest_id)?;
for row in &rows {
    let own = own_times
        .get(&row.user_id)
        .map_or(time.clock.clone(), |t| time.clock.for_participant(t));
    let elapsed_ms = own.elapsed_ms(row.created_ms);
    // rank on elapsed_ms
}
let frozen_from_ms = time.clock.duration_ms() - freeze_minutes * 60_000;
let frozen = time.now_elapsed_ms() >= frozen_from_ms;
```

### A contest type that keeps its own time

A contest type whose own timers do not follow the contest clock (game
deadlines, scheduled stages) cannot be paused: a pause would stop
submissions while its timers run on. The host refuses to pause a contest of
such a type with `409 CONTEST_CLOCK_UNSUPPORTED`. Declare that your type
follows the clock when every time it keeps comes from the SDK:

```rust
host.registry.register_contest_type_with_options(
    "my-type",
    "my_submit",
    "my_code_run",
    ContestTypeOptions {
        follows_contest_clock: true,
        ..ContestTypeOptions::default()
    },
)?;
```

`register_contest_type` declares nothing, so a type registered with it
cannot be paused.

### A pass-or-fail contest type

A contest type that judges each submission accepted or not, with no points,
declares `pass_fail: true` in the same options. The host's pages then show its
submissions' verdicts with no score beside them, since a score of 1 or 0 says
nothing the verdict does not.

