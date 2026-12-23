//! HTTP handler logic. The `#[plugin_fn]` wrappers in `lib.rs` adapt these
//! to the WASM ABI.

use broccoli_server_sdk::prelude::*;
use broccoli_server_sdk::types::host_io::LiveAudience;
use broccoli_server_sdk::types::{BroadcastScope, ResultsHeld, ResultsHold};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::auto;
use crate::capture::{self, AgentReport, AssignRefused, Assignment, EnrolRefused};
use crate::crib;
use crate::danmaku;
use crate::feeds::{self, Feeds};
use crate::kit::Kit;
use crate::kits;
use crate::presets::{self, Invalid};
use crate::recording::{self, Setting};
use crate::refusal::Refusal;
use crate::relay;
use crate::show::{self, Move, Shot};
use crate::slate::{self, Slate};
use crate::slates::{self, Refused};
use crate::store::{self, Mover, Stored};
use crate::suggestions::{self, Post, Taken};
use crate::venue::{self, Item, Plan};
use crate::venues;
use crate::warm;

/// The live topic a move of what is on air announces (take, undo, hold):
/// pages hear `studio.show`.
pub const ON_AIR_TOPIC: &str = "show";

/// The live topic a change of preview announces: `studio.preview`. Apart
/// from [`ON_AIR_TOPIC`], so a take right after a preview is not held back
/// behind it (the host sends an identical event at most every 250 ms).
pub const PREVIEW_TOPIC: &str = "preview";

/// The live topic a change of the desk's notes announces: `studio.crib`.
pub const CRIB_TOPIC: &str = "crib";

/// The live topic a change of the feed settings announces: `studio.feeds`.
pub const FEEDS_TOPIC: &str = "feeds";

/// The live topic a change of the contest's slates announces:
/// `studio.slates`.
pub const SLATES_TOPIC: &str = "slates";
/// Announced when the brand kit is saved.
pub const KIT_TOPIC: &str = "kit";

/// How many moves the log answers at most.
pub const LOG_MAX: i64 = 500;

fn ok(body: serde_json::Value) -> Result<PluginHttpResponse, ApiError> {
    Ok(PluginHttpResponse {
        status: 200,
        body: Some(body),
        per_viewer: false,
    })
}

fn parse_body<T: DeserializeOwned>(req: &PluginHttpRequest) -> Result<T, ApiError> {
    broccoli_server_sdk::prelude::parse_body(req, Refusal::InvalidRequestBody)
}

fn contest_id(req: &PluginHttpRequest) -> Result<i32, ApiError> {
    Ok(req.contest().map_err(ApiError::internal)?.id)
}

/// The show as a viewer reads it: whole for staff, and for a key only what
/// its page draws. What the director readies, and what undo would put back,
/// go to the desk alone; an overlay reads which feeds are likely to go on
/// air next, and nothing else of it.
fn show_body(
    stored: Stored,
    staff: bool,
    key: Option<BroadcastScope>,
) -> Result<serde_json::Value, ApiError> {
    let next = (key == Some(BroadcastScope::Overlay))
        .then(|| warm::next_feeds(&stored.show, stored.auto_next.as_ref()));
    let mut value = serde_json::to_value(&stored).map_err(|e| ApiError::internal(e.to_string()))?;
    // When each team was last on air is Auto's own, one entry a team: no
    // reader needs it, and every read would carry it.
    if let Some(auto) = value.get_mut("auto").and_then(|auto| auto.as_object_mut()) {
        auto.remove("shown");
    }
    if !staff && let Some(object) = value.as_object_mut() {
        object.remove("changed_by");
        // Who turned Auto on is the desk's.
        object.remove("auto");
        if key != Some(BroadcastScope::Desk) {
            object.remove("preview");
            object.remove("previous");
        }
    }
    if let Some(next) = next
        && let Some(object) = value.as_object_mut()
    {
        object.insert("next".into(), serde_json::json!(next));
    }
    Ok(value)
}

/// What a replay of `team`'s verdict at `verdict_at_ms` needs that the show
/// does not hold: when the results were last held, whether the relay records
/// webcams now and said so lately, since when the team's webcam has been up
/// at full rate, and what the team's machine keeps and sent of it.
fn replay_needs(
    host: &Host,
    contest_id: i32,
    team: i64,
    verdict_at_ms: i64,
) -> Result<show::ReplayNeeds, ApiError> {
    #[derive(Deserialize)]
    struct Row {
        results_held_at_ms: Option<i64>,
        results_unknown: Option<bool>,
        cam_up_since_ms: Option<i64>,
        kept_since_ms: Option<i64>,
        clip: Option<bool>,
        relay_ahead_ms: Option<i64>,
    }
    let row: Option<Row> = host.db.query_one_with_args(
        "SELECT (SELECT (extract(epoch FROM s.results_held_at) * 1000)::bigint \
                 FROM studio_suggestion s WHERE s.contest_id = $1) AS results_held_at_ms, \
                (SELECT s.results_unknown \
                 FROM studio_suggestion s WHERE s.contest_id = $1) AS results_unknown, \
                (SELECT (e.v->>'up_since_ms')::bigint \
                 FROM studio_feed f, jsonb_array_elements(COALESCE(f.relay_feeds, '[]'::jsonb)) e(v) \
                 WHERE f.contest_id = $1 AND e.v->>'path' = $2 \
                   AND (e.v->>'ready')::boolean LIMIT 1) AS cam_up_since_ms, \
                (SELECT (extract(epoch FROM a.seen_at) * 1000 \
                         - (a.report->>'replay_secs')::float8 * 1000)::bigint \
                 FROM studio_capture_agent a \
                 WHERE a.contest_id = $1 AND a.user_id = $3 \
                   AND a.report->>'replay_secs' IS NOT NULL \
                   AND (a.report->>'hub')::boolean \
                   AND a.seen_at > now() - make_interval(secs => $4::float8) \
                 ORDER BY 1 LIMIT 1) AS kept_since_ms, \
                (SELECT (e.v->>'ready')::boolean \
                 FROM studio_feed f, jsonb_array_elements(COALESCE(f.relay_clips, '[]'::jsonb)) e(v) \
                 WHERE f.contest_id = $1 AND (e.v->>'user_id')::bigint = $3 \
                   AND (e.v->>'verdict_at_ms')::bigint = $5 LIMIT 1) AS clip, \
                (SELECT f.relay_ahead_ms FROM studio_feed f \
                 WHERE f.contest_id = $1) AS relay_ahead_ms",
        &[
            serde_json::Value::from(contest_id),
            serde_json::Value::from(format!("c{contest_id}/u{team}/cam")),
            serde_json::Value::from(team),
            serde_json::Value::from(capture::SILENT_SECS),
            serde_json::Value::from(verdict_at_ms),
        ],
    )?;
    let recording = recording::read(host, contest_id)?;
    let heard = recording
        .relay_heard_secs_ago
        .is_some_and(|secs| secs <= suggestions::RELAY_FRESH_SECS);
    Ok(show::ReplayNeeds {
        results_held_at_ms: row.as_ref().and_then(|row| row.results_held_at_ms),
        results_unknown: row
            .as_ref()
            .and_then(|row| row.results_unknown)
            .unwrap_or(false),
        webcams_recorded: recording.recording_webcams && heard,
        clips_asked: recording::asks_machines(recording.mode, recording.in_window) && heard,
        cam_up_since_ms: row.as_ref().and_then(|row| row.cam_up_since_ms),
        kept_since_ms: row.as_ref().and_then(|row| row.kept_since_ms),
        clip: row.as_ref().and_then(|row| row.clip),
        relay_ahead_ms: row.and_then(|row| row.relay_ahead_ms),
    })
}

/// The replay contest `contest_id`'s show offers now, or why it offers none.
fn replay_offer(
    host: &Host,
    contest_id: i32,
    stored: &Stored,
) -> Result<Result<show::Offer, show::Unoffered>, ApiError> {
    let Some(aired) = &stored.show.aired else {
        return Ok(Err(show::Unoffered::NoStory));
    };
    // Past its offer, nothing more is read.
    if stored.now_ms - aired.verdict_at_ms > show::REPLAY_OFFER_MS {
        return Ok(Err(show::Unoffered::Expired));
    }
    let needs = replay_needs(host, contest_id, aired.team, aired.verdict_at_ms)?;
    Ok(show::replay_offer(&stored.show, stored.now_ms, &needs))
}

/// The show as `staff` or a key reads it, with the replay it offers for
/// staff.
fn show_reply(
    host: &Host,
    contest_id: i32,
    stored: Stored,
    staff: bool,
    key: Option<BroadcastScope>,
) -> Result<serde_json::Value, ApiError> {
    let offer = if staff {
        Some(replay_offer(host, contest_id, &stored)?)
    } else {
        None
    };
    let mut value = show_body(stored, staff, key)?;
    if let Some(offer) = offer
        && let Some(object) = value.as_object_mut()
    {
        let json = |v: serde_json::Result<serde_json::Value>| {
            v.map_err(|e| ApiError::internal(e.to_string()))
        };
        object.insert(
            "replay_offer".into(),
            json(serde_json::to_value(offer.as_ref().ok()))?,
        );
        object.insert(
            "replay_unoffered".into(),
            json(serde_json::to_value(offer.as_ref().err()))?,
        );
    }
    Ok(value)
}

/// No replay can be played: the refusal.
fn no_replay(message: &str) -> ApiError {
    PluginHttpResponse::refuse(409, Refusal::NoReplay, message).into()
}

/// The show, for a broadcast key or the contest's staff only. Preview and
/// a shot's params are typed by a director who sees the live results (a
/// medal card readied during the freeze), so no contestant or spectator reads
/// them, and of the keys only the desk's reads preview ([`show_body`]).
pub fn handle_show(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let (info, staff) = broadcast_reader(req)?;
    let (mut stored, lapsed) = store::read(host, info.id)?;
    // This read found the clock moved the show (a replay past its length,
    // or Auto's suggestions gone for a minute): write it for good and tell
    // every page, so each console says so without asking again.
    if lapsed && store::settle_now(host, info.id)? {
        stored = store::read(host, info.id)?.0;
        announce(host, info.id, ON_AIR_TOPIC);
    }
    ok(show_reply(host, info.id, stored, staff, info.broadcast)?)
}

/// Tells the contest's pages `topic` changed. The change stands whether or
/// not the hint goes out: pages also poll.
fn announce(host: &Host, contest_id: i32, topic: &str) {
    if let Err(error) = host.live.publish(contest_id, topic, LiveAudience::Contest) {
        let _ = host
            .log
            .info(&format!("Could not announce the show's change: {error}"));
    }
}

/// The route's contest, and whether its reader is staff, for a read that
/// answers only a broadcast key or the contest's staff.
fn broadcast_reader(req: &PluginHttpRequest) -> Result<(&RouteContest, bool), ApiError> {
    let info = req.contest().map_err(ApiError::internal)?;
    // The relay's key is on the media machine: it reads only its own config.
    if info.broadcast == Some(BroadcastScope::Relay) {
        return Err(PluginHttpResponse::refuse(
            403,
            Refusal::RelayKey,
            "A relay key reads only the relay's own config",
        )
        .into());
    }
    let staff = req.is_staff();
    if info.broadcast.is_none() && !staff {
        return Err(PluginHttpResponse::refuse(
            403,
            Refusal::ShowHidden,
            "The show is read with a broadcast key, or by the contest's staff",
        )
        .into());
    }
    Ok((info, staff))
}

/// The MC's crib, for a broadcast key or the contest's staff only, as much
/// of it as the reader is served (`crib::View::of`): the notes may tell how
/// a problem is solved.
pub fn handle_crib(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let (info, staff) = broadcast_reader(req)?;
    let reader = match (staff, info.broadcast) {
        (_, Some(scope)) => crib::Reader::Key(scope),
        _ => crib::Reader::Staff,
    };
    let crib = crib::read(host, info.id, crib::View::of(reader, info.phase))?;
    ok(serde_json::to_value(&crib).map_err(|e| ApiError::internal(e.to_string()))?)
}

/// Sets one problem's notes for the desk; empty notes clear them.
pub fn handle_note(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let problem_id = req
        .problem_id
        .ok_or_else(|| ApiError::internal("the notes route names a problem"))?;
    let body: crib::NoteRequest = parse_body(req)?;
    let note = body.checked().map_err(|(field, max)| {
        ApiError::from(
            PluginHttpResponse::refuse(
                400,
                Refusal::NoteTooLong,
                format!("The {field} is longer than {max} characters"),
            )
            .detail("max", max as i64),
        )
    })?;
    let name = req.auth.as_ref().map_or("", |a| a.username.as_str());
    crib::write_note(host, contest_id, problem_id, &note, name)?;
    // Open MC pages read the crib again.
    if let Err(error) = host
        .live
        .publish(contest_id, CRIB_TOPIC, LiveAudience::Contest)
    {
        let _ = host
            .log
            .info(&format!("Could not announce the desk's notes: {error}"));
    }
    ok(serde_json::json!({ "idea": note.idea, "note": note.note }))
}

/// The desk's presets.
pub fn handle_presets(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    json(&presets::read(host, contest_id(req)?)?)
}

/// Replaces the desk's presets, over the version the console read, and
/// answers them as saved.
pub fn handle_save_presets(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let body: presets::Versioned = parse_body(req)?;
    let checked = body.presets.checked().map_err(|invalid| {
        let refusal = match invalid {
            Invalid::TooMany => PluginHttpResponse::refuse(
                400,
                Refusal::InvalidPresets,
                format!("At most {} presets of each kind", presets::PRESETS_MAX),
            )
            .detail("max", presets::PRESETS_MAX as i64),
            Invalid::TooLong(max) => PluginHttpResponse::refuse(
                400,
                Refusal::InvalidPresets,
                format!("A preset's field is longer than {max} characters"),
            )
            .detail("max", max as i64),
            Invalid::Empty => PluginHttpResponse::refuse(
                400,
                Refusal::InvalidPresets,
                "A lower third needs a name, and a notice some text",
            ),
        };
        ApiError::from(refusal)
    })?;
    let saved = presets::save(host, contest_id, body.version, checked, by(req))?.ok_or_else(
        || -> ApiError {
            PluginHttpResponse::refuse(
                409,
                Refusal::PresetsChanged,
                "The presets were saved since this console read them",
            )
            .into()
        },
    )?;
    json(&saved)
}

#[derive(Deserialize)]
struct Versioned {
    /// The show version the console read.
    version: i64,
}

#[derive(Deserialize)]
struct PreviewRequest {
    version: i64,
    shot: Shot,
}

#[derive(Deserialize)]
struct HoldRequest {
    version: i64,
    held: bool,
}

#[derive(Deserialize)]
struct PinRequest {
    version: i64,
    /// The run to keep on the ticker; absent or null lets the pinned one go.
    #[serde(default)]
    run: Option<i64>,
}

enum MoveKind {
    Preview,
    OnAir,
}

/// Makes `mv` on the show read at `expected`, tells the contest's pages, and
/// answers the show after it.
fn moved(
    host: &Host,
    req: &PluginHttpRequest,
    expected: i64,
    mv: Move,
) -> Result<PluginHttpResponse, ApiError> {
    moved_then(host, req, expected, mv, |_, _| {})
}

/// [`moved`], with `then` making its part of the move on the show after it.
fn moved_then(
    host: &Host,
    req: &PluginHttpRequest,
    expected: i64,
    mv: Move,
    then: impl FnOnce(&mut show::Show, i64),
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let mv_kind = if matches!(mv, Move::Preview(_)) {
        MoveKind::Preview
    } else {
        MoveKind::OnAir
    };
    let name = req.auth.as_ref().map_or("", |a| a.username.as_str());
    let by = Mover {
        user_id: req.user_id(),
        name,
    };
    let decided = store::make_move(host, contest_id, &mv.clone(), by, |current, now_ms| {
        let mut next = show::apply(current, expected, mv, now_ms, name)?;
        then(&mut next, now_ms);
        Ok(next)
    })?;
    let stored = decided.map_err(|(code, message)| {
        let status = if matches!(
            code,
            Refusal::ShowChanged
                | Refusal::SlateNotOnAir
                | Refusal::AutoNotDriver
                | Refusal::AutoWaits
        ) {
            409
        } else {
            400
        };
        let mut refusal = PluginHttpResponse::refuse(status, code, message);
        match code {
            Refusal::InvalidScene => refusal = refusal.detail("max", show::SCENE_MAX as i64),
            Refusal::InvalidParams => {
                refusal = refusal.detail("max", show::PARAMS_MAX_BYTES as i64)
            }
            _ => {}
        }
        ApiError::from(refusal)
    })?;
    // The move stands whether or not the hint goes out: overlays also poll.
    // A broadcast key's stream hears only what the whole contest hears, so
    // the hint goes to the whole contest: every contestant page hears a
    // content-free `studio.*` it does not follow, and reads nothing for it
    // (the show answers keys and staff only).
    let topic = match mv_kind {
        MoveKind::Preview => PREVIEW_TOPIC,
        MoveKind::OnAir => ON_AIR_TOPIC,
    };
    if let Err(error) = host.live.publish(contest_id, topic, LiveAudience::Contest) {
        let _ = host
            .log
            .info(&format!("Could not announce the show's move: {error}"));
    }
    ok(show_reply(host, contest_id, stored, true, None)?)
}

/// Readies a shot. A slate is readied at its latest version, which the
/// shot keeps (`version`) once taken, whatever is saved after.
pub fn handle_preview(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let mut body: PreviewRequest = parse_body(req)?;
    if body.shot.params.contains_key(danmaku::CHAT) {
        return Err(PluginHttpResponse::refuse(
            400,
            Refusal::InvalidParams,
            "A danmaku is readied from the danmaku list only",
        )
        .into());
    }
    if body.shot.scene == show::SLATE {
        let id = body
            .shot
            .params
            .get("slate")
            .and_then(serde_json::Value::as_i64);
        let stored = match id {
            Some(id) => slates::read(host, contest_id(req)?, id, None)?,
            None => None,
        };
        let stored = stored.ok_or_else(no_such_slate)?;
        body.shot
            .params
            .insert("version".into(), stored.version.into());
    }
    if body.shot.scene == show::REPLAY {
        let contest_id = contest_id(req)?;
        let (stored, _) = store::read(host, contest_id)?;
        replay_offer(host, contest_id, &stored)?
            .ok()
            .filter(|offer| show::replays(&body.shot, offer))
            .ok_or_else(|| no_replay("That replay is not offered now"))?;
        // Readied as the server writes it, with nothing else in it.
        body.shot = stored.show.aired.map_or(body.shot, |aired| aired.replay());
    }
    moved(host, req, body.version, Move::Preview(body.shot))
}

/// Takes preview to air. A replay is taken only while it is offered; a
/// shot taken from the director's suggestions for a high story made by a
/// verdict is noted, so the console offers to replay it.
pub fn handle_take(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let body: Versioned = parse_body(req)?;
    let contest_id = contest_id(req)?;
    let (stored, _) = store::read(host, contest_id)?;
    let preview = &stored.show.preview;
    if preview.scene == show::REPLAY {
        replay_offer(host, contest_id, &stored)?
            .ok()
            .filter(|offer| show::replays(preview, offer))
            .ok_or_else(|| no_replay("That replay can no longer be played"))?;
        return moved(host, req, body.version, Move::Take);
    }
    let served = suggestions::read(host, contest_id, |_, _| true)?;
    let story = served
        .list
        .iter()
        .filter(|each| each.stakes == broccoli_studio_engine::Stakes::High)
        .find(|each| auto::on_air(&each.shot, preview))
        .and_then(|each| Some((each.reason.clone(), each.verdict_at_ms?)));
    moved_then(host, req, body.version, Move::Take, |next, now_ms| {
        show::note_aired(next, story, now_ms)
    })
}

pub fn handle_undo(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let body: Versioned = parse_body(req)?;
    moved(host, req, body.version, Move::Undo)
}

pub fn handle_hold(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let body: HoldRequest = parse_body(req)?;
    moved(host, req, body.version, Move::Hold(body.held))
}

pub fn handle_pin(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let body: PinRequest = parse_body(req)?;
    moved(host, req, body.version, Move::Pin(body.run))
}

#[derive(Deserialize)]
struct AutoPauseRequest {
    version: i64,
    paused: bool,
}

/// Turns Auto on, from any console.
pub fn handle_auto_on(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let body: Versioned = parse_body(req)?;
    moved(host, req, body.version, Move::AutoOn)
}

/// Turns Auto off, from any console.
pub fn handle_auto_off(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let body: Versioned = parse_body(req)?;
    moved(host, req, body.version, Move::AutoOff)
}

/// Pins the shot on air, or lets Auto go on.
pub fn handle_auto_pause(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let body: AutoPauseRequest = parse_body(req)?;
    moved(host, req, body.version, Move::AutoPause(body.paused))
}

pub fn handle_log(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let limit = req
        .query
        .get("limit")
        .and_then(|l| l.parse::<i64>().ok())
        .unwrap_or(100)
        .clamp(1, LOG_MAX);
    let entries = store::log(host, contest_id(req)?, limit)?;
    ok(serde_json::json!({ "entries": entries }))
}

/// The most moves, and the most playbacks, one log export carries.
pub const EXPORT_MAX: i64 = 50_000;

/// The whole log for its export: every move on the show, every opening of a
/// team's recordings and every suggestion shown and gone, oldest first. `truncated` says a list stopped at
/// [`EXPORT_MAX`].
pub fn handle_log_export(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let mut moves = store::export_log(host, contest_id, EXPORT_MAX + 1)?;
    let mut playbacks = recording::export_playbacks(host, contest_id, EXPORT_MAX + 1)?;
    let mut suggestions = suggestions::export_log(host, contest_id, EXPORT_MAX + 1)?;
    let max = EXPORT_MAX as usize;
    let truncated = moves.len() > max || playbacks.len() > max || suggestions.len() > max;
    moves.truncate(max);
    playbacks.truncate(max);
    suggestions.truncate(max);
    ok(serde_json::json!({
        "moves": moves,
        "playbacks": playbacks,
        "suggestions": suggestions,
        "truncated": truncated,
    }))
}

/// Where the overlays play team feeds from, for a broadcast key or the
/// contest's staff only.
pub fn handle_feeds(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let (info, _) = broadcast_reader(req)?;
    let feeds = feeds::read(host, info.id)?;
    let mut body = serde_json::to_value(&feeds).map_err(|e| ApiError::internal(e.to_string()))?;
    // Whether the contest's results are public now, and how its type holds
    // them while it runs, so the setup page can say when they stay held.
    let results = info.results_held.unwrap_or(ResultsHeld::Unknown);
    body["results"] =
        serde_json::to_value(results).map_err(|e| ApiError::internal(e.to_string()))?;
    body["hold"] = serde_json::Value::from(hold_while_running(info.results_hold));
    // Whether the contest has started: before it, the run feed is hidden.
    body["started"] = serde_json::Value::from(info.phase.has_started());
    body["ended"] = serde_json::Value::from(info.phase.has_ended());
    ok(body)
}

/// The teams at work on their screens now, for an overlay or desk key or
/// the contest's staff: their ids alone, never a value. Empty while the
/// contest does not measure screen activity. The overlay marks a team only
/// once it has stayed here a while, and only while screens may go on air.
pub fn handle_activity(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let (info, _) = broadcast_reader(req)?;
    let working = capture::working(host, info.id)?;
    ok(serde_json::json!({ "working": working }))
}

/// How a contest type's rule holds results while the contest runs, as the
/// setup page names it: `always`, `until_end`, `until_reveal` (from the
/// start, through the end until staff reveal them), `late` (only a last
/// stretch, which the board shows as a freeze), `never`, or `unknown` with
/// no rule.
fn hold_while_running(rule: Option<ResultsHold>) -> &'static str {
    match rule {
        None => "unknown",
        Some(ResultsHold::Never) => "never",
        Some(ResultsHold::Always) => "always",
        Some(ResultsHold::UntilEnd) => "until_end",
        Some(ResultsHold::LastMinutes { minutes, .. }) if minutes <= 0 => "never",
        Some(ResultsHold::LastMinutes {
            opened_ms: Some(0), ..
        }) => "until_reveal",
        Some(ResultsHold::LastMinutes { .. }) => "late",
    }
}

/// Sets where the overlays play team feeds from; announces `studio.feeds`.
pub fn handle_save_feeds(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let body: Feeds = parse_body(req)?;
    let checked = body.checked().map_err(|invalid| {
        let why = match invalid {
            feeds::Invalid::NotHttp => "The relay address is an http or https address".to_owned(),
            feeds::Invalid::TooLong => format!(
                "The relay address is longer than {} characters",
                feeds::RELAY_URL_MAX
            ),
            feeds::Invalid::Extra => {
                "The relay address carries no query, fragment or credentials".to_owned()
            }
        };
        ApiError::from(PluginHttpResponse::refuse(400, Refusal::InvalidRelay, why))
    })?;
    let name = req.auth.as_ref().map_or("", |a| a.username.as_str());
    feeds::write(host, contest_id, &checked, name)?;
    // Open overlays read the settings again.
    if let Err(error) = host
        .live
        .publish(contest_id, FEEDS_TOPIC, LiveAudience::Contest)
    {
        let _ = host
            .log
            .info(&format!("Could not announce the feed settings: {error}"));
    }
    let saved = feeds::read(host, contest_id)?;
    ok(serde_json::to_value(&saved).map_err(|e| ApiError::internal(e.to_string()))?)
}

#[derive(Deserialize)]
struct ScreensWhileHeld {
    on: bool,
}

/// Lets team screens on air while results are hidden, or stops it; logged
/// with who did it, and announced as `studio.feeds` so open overlays and
/// consoles follow at once.
pub fn handle_screens_while_held(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let body: ScreensWhileHeld = parse_body(req)?;
    feeds::set_screens_while_held(host, contest_id, body.on, req.user_id(), by(req))?;
    if let Err(error) = host
        .live
        .publish(contest_id, FEEDS_TOPIC, LiveAudience::Contest)
    {
        let _ = host
            .log
            .info(&format!("Could not announce the feed settings: {error}"));
    }
    json(&feeds::read(host, contest_id)?)
}

/// A feed token for watching the contest's team feeds on the relay, for an
/// overlay or desk key or the contest's staff; never a relay key, a
/// contestant or a spectator.
pub fn handle_feed_token(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let (info, _) = broadcast_reader(req)?;
    if info.broadcast == Some(BroadcastScope::Director) {
        return Err(PluginHttpResponse::refuse(
            403,
            Refusal::DirectorKey,
            "A Suggestions key proposes shots and plays no feed",
        )
        .into());
    }
    // A screen in public view is in contestants' sight: it plays webcams
    // only, unless the contest has ended and staff let teams' screens on
    // air while results are hidden.
    let screens = info.broadcast != Some(BroadcastScope::Display)
        || (info.phase.has_ended() && feeds::read(host, info.id)?.screens_while_held);
    let token = if screens {
        relay::issue_read_token(host, info.id)?
    } else {
        relay::issue_cams_token(host, info.id)?
    };
    ok(serde_json::json!({
        "token": token,
        "screens": screens,
        "expires_in_secs": relay::READ_TOKEN_SECS,
    }))
}

/// The relay's MediaMTX config, where it asks its sign-in check and where it
/// reports, for the contest's relay key only. Each fetch makes the relay a
/// new secret, so a config fetched before stops passing the check, and marks
/// feed tokens enforced. While another relay of the contest reports, a fetch
/// is refused unless it asks to take over (`?take_over=1`).
pub fn handle_relay_config(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let info = req.contest().map_err(ApiError::internal)?;
    if info.broadcast != Some(BroadcastScope::Relay) {
        return Err(PluginHttpResponse::refuse(
            403,
            Refusal::NotRelay,
            "The relay config is read with the contest's relay key",
        )
        .into());
    }
    let take_over = req.query.get("take_over").is_some_and(|v| v == "1");
    let instance = relay::instance_of(req.query.get("instance").map(String::as_str));
    let Some(secret) = relay::rotate_relay_secret(host, info.id, take_over, instance)? else {
        return Err(PluginHttpResponse::refuse(
            409,
            Refusal::RelayBusy,
            "Another relay is running for this contest",
        )
        .into());
    };
    ok(serde_json::json!({
        "mediamtx": relay::mediamtx_config(info.id, recording::retention_days(host, info.id)?),
        "auth_path": relay::auth_path(&secret),
        "report_path": relay::report_path(&secret),
        "warm_path": relay::warm_path(&secret),
        "hub_port": relay::HUB_PORT,
    }))
}

/// The secret a relay route was called with, from its query.
fn relay_secret(req: &PluginHttpRequest) -> &str {
    req.query.get("secret").map_or("", String::as_str)
}

/// The relay's sign-in check, called by MediaMTX before every publish and
/// read with the secret of its config in the query. Answers 200 to let the
/// client through and 403 otherwise; it says nothing of why.
pub fn handle_relay_auth(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let request: relay::AuthRequest = parse_body(req)?;
    if relay::allows(host, relay_secret(req), &request)? {
        ok(serde_json::json!({}))
    } else {
        Err(PluginHttpResponse::refuse(403, Refusal::FeedRefused, "Refused").into())
    }
}

/// The relay's report of its feeds, every 2 seconds, with the secret of its
/// config in the query. Refused once another relay has taken over, which
/// tells this one to stop.
pub fn handle_relay_report(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let report: relay::RelayReport = parse_body(req)?;
    if report.feeds.len() > relay::REPORT_FEEDS_MAX {
        return Err(PluginHttpResponse::refuse(
            413,
            Refusal::InvalidRequestBody,
            format!("A report holds at most {} feeds", relay::REPORT_FEEDS_MAX),
        )
        .into());
    }
    if let Some(contest_id) = relay::record_report(host, relay_secret(req), &report)? {
        // A clip that came, or cannot, changes the replay the console offers.
        if relay::record_clips(host, contest_id, &report.clips)? {
            announce(host, contest_id, ON_AIR_TOPIC);
        }
        let mut answer = relay::read_relay_status(host, contest_id)?.answer();
        answer.drop = relay::to_drop(
            &report.feeds,
            contest_id,
            &capture::publishing(host, contest_id)?,
        );
        answer.record = Some(recording::on_report(
            host,
            contest_id,
            report.disk.as_ref(),
            report.deleted.as_deref(),
        )?);
        answer.warm = warm::current(host, contest_id);
        ok(serde_json::to_value(answer).map_err(|e| ApiError::internal(e.to_string()))?)
    } else {
        Err(PluginHttpResponse::refuse(
            403,
            Refusal::RelayReplaced,
            "Another relay took over this contest",
        )
        .into())
    }
}

/// Which feeds each machine sends at full rate, for the relay's order hub:
/// read with the relay's secret in the query, on each studio event the relay
/// hears, so a take or a hover reaches the machines within a second.
pub fn handle_relay_warm(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let Some(contest_id) = relay::contest_of(host, relay_secret(req))? else {
        return Err(PluginHttpResponse::refuse(
            403,
            Refusal::RelayReplaced,
            "Another relay took over this contest",
        )
        .into());
    };
    // A set that could not be read is a failed read for the relay, which
    // keeps the set it has.
    match warm::current(host, contest_id) {
        Some(set) => json(&set),
        None => Err(ApiError::internal("the warm set could not be read")),
    }
}

#[derive(Deserialize)]
struct Looking {
    hovered: Option<i32>,
    selected: Option<i32>,
}

/// What a console hovers and selects on its feed wall: their feeds warm so a
/// cut to them is clean. The console says it again while it holds, and a
/// word unheard for a while counts for nothing.
pub fn handle_feeds_looking(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let looking: Looking = parse_body(req)?;
    let viewer = req
        .user_id()
        .map_or_else(|| by(req).to_string(), |id| id.to_string());
    if !warm::is_on(host, contest_id)? {
        return json(&serde_json::json!({ "on": false }));
    }
    // A repeat of the same word only keeps it fresh; a change reads the
    // set again so the relay hears of it at once.
    let changed = warm::look(host, contest_id, &viewer, looking.hovered, looking.selected)?;
    let teams = if changed {
        match warm::current(host, contest_id) {
            Some(set) => set.teams,
            None => warm::last_teams(host, contest_id)?,
        }
    } else {
        warm::last_teams(host, contest_id)?
    };
    json(&serde_json::json!({
        "on": true,
        "repeat_secs": warm::LOOKING_REPEAT_SECS,
        "warm": teams,
    }))
}

/// The relay and every team's feeds, for the setup page.
pub fn handle_relay_feeds(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let info = req.contest().map_err(ApiError::internal)?;
    let status = relay::read_relay_status(host, info.id)?;
    ok(serde_json::to_value(status).map_err(|e| ApiError::internal(e.to_string()))?)
}

fn by(req: &PluginHttpRequest) -> &str {
    req.auth.as_ref().map_or("", |a| a.username.as_str())
}

fn json<T: serde::Serialize>(value: &T) -> Result<PluginHttpResponse, ApiError> {
    ok(serde_json::to_value(value).map_err(|e| ApiError::internal(e.to_string()))?)
}

fn agent_id(req: &PluginHttpRequest) -> Result<i64, ApiError> {
    Ok(req.param("agent_id")?)
}

/// Capture for the setup page: the enrolment code, the switch, every
/// machine and every team a machine can be assigned.
pub fn handle_capture(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    json(&capture::read(host, contest_id(req)?)?)
}

/// A new enrolment code, replacing the one before.
pub fn handle_capture_code(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    capture::make_code(host, contest_id, by(req))?;
    json(&capture::read(host, contest_id)?)
}

/// Revokes the enrolment code; enrolled machines keep working.
pub fn handle_capture_revoke(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    capture::revoke_code(host, contest_id, by(req))?;
    json(&capture::read(host, contest_id)?)
}

#[derive(Deserialize)]
struct Switch {
    paused: Option<bool>,
    thumbs: Option<bool>,
    activity: Option<bool>,
    on_demand: Option<bool>,
    /// Turn on-demand feeds even though the contest has started, knowing
    /// every feed blinks once.
    #[serde(default)]
    confirm: bool,
}

/// Pauses capture on every machine, or resumes it, and turns the small
/// copies for the feed wall, the screen activity meter and on-demand feeds
/// on or off: each machine follows within one beat.
///
/// Turning on-demand feeds restarts every machine's capture and every feed
/// path on the relay, so every feed blinks once: once the contest has
/// started it is refused unless confirmed. It needs the small copies,
/// which stand in for a feed while it warms: they cannot be turned off
/// while it is on.
pub fn handle_capture_switch(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let switch: Switch = parse_body(req)?;
    // Everything is checked before anything is written, against the
    // switches as they stand once this request is applied.
    let now = capture::read(host, contest_id)?;
    let on_demand = switch.on_demand.filter(|on| *on != now.on_demand);
    let thumbs = switch.thumbs.unwrap_or(now.thumbs);
    if !thumbs && switch.on_demand.unwrap_or(now.on_demand) {
        return Err(if on_demand.is_some() {
            PluginHttpResponse::refuse(
                409,
                Refusal::OnDemandNeedsCopies,
                "On-demand feeds need the small copies on",
            )
        } else {
            PluginHttpResponse::refuse(
                409,
                Refusal::CopiesHoldOnDemand,
                "The small copies stay on while on-demand feeds are on",
            )
        }
        .into());
    }
    if on_demand.is_some() && now.started && !switch.confirm {
        return Err(PluginHttpResponse::refuse(
            409,
            Refusal::OnDemandBlinks,
            "Turning on-demand feeds restarts every feed once; confirm it during the contest",
        )
        .into());
    }
    if let Some(paused) = switch.paused {
        capture::set_paused(host, contest_id, paused, by(req))?;
    }
    // On-demand goes off before the small copies do, and on after they
    // are on, so the machines never see it on without them.
    if on_demand == Some(false) {
        capture::set_on_demand(host, contest_id, false, by(req))?;
    }
    if let Some(thumbs) = switch.thumbs {
        capture::set_thumbs(host, contest_id, thumbs, by(req))?;
        // The overlays ask for a feed's small copy only while it is sent.
        if thumbs != now.thumbs
            && let Err(error) = host
                .live
                .publish(contest_id, FEEDS_TOPIC, LiveAudience::Contest)
        {
            let _ = host
                .log
                .info(&format!("Could not announce the feed settings: {error}"));
        }
    }
    if let Some(activity) = switch.activity {
        capture::set_activity(host, contest_id, activity, by(req))?;
    }
    if on_demand == Some(true) {
        capture::set_on_demand(host, contest_id, true, by(req))?;
    }
    json(&capture::read(host, contest_id)?)
}

/// Sets one machine's team, and whether it is stopped.
pub fn handle_capture_assign(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let assignment: Assignment = parse_body(req)?;
    match capture::assign(host, contest_id, agent_id(req)?, assignment)? {
        Ok(()) => json(&capture::read(host, contest_id)?),
        Err(AssignRefused::NoAgent) => Err(PluginHttpResponse::refuse(
            404,
            Refusal::NoSuchMachine,
            "No such machine in this contest",
        )
        .into()),
        Err(AssignRefused::NoTeam) => Err(PluginHttpResponse::refuse(
            400,
            Refusal::NoSuchTeam,
            "No such team in this contest",
        )
        .into()),
    }
}

/// Forgets one machine: its secret stops working at once.
pub fn handle_capture_forget(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    if !capture::forget(host, contest_id, agent_id(req)?)? {
        return Err(PluginHttpResponse::refuse(
            404,
            Refusal::NoSuchMachine,
            "No such machine in this contest",
        )
        .into());
    }
    json(&capture::read(host, contest_id)?)
}

/// Staff confirm a re-enrolled machine is the one at its seat.
pub fn handle_capture_confirm(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    if !capture::confirm(host, contest_id, agent_id(req)?)? {
        return Err(PluginHttpResponse::refuse(
            404,
            Refusal::NoSuchMachine,
            "No such machine in this contest",
        )
        .into());
    }
    json(&capture::read(host, contest_id)?)
}

/// Assigns every enrolled machine the team the contest's seat plan seats
/// at it (each team's `machine`).
pub fn handle_capture_seats(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let applied = capture::apply_seats(host, contest_id)?;
    json(&serde_json::json!({
        "applied": applied,
        "capture": capture::read(host, contest_id)?,
    }))
}

#[derive(Deserialize)]
struct Enrolment {
    code: String,
    hostname: String,
}

/// A machine enrols with the contest's code and its hostname, and gets its
/// secret, once. Called with no user: the code names the contest.
pub fn handle_capture_enrol(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let enrolment: Enrolment = parse_body(req)?;
    match capture::enrol(host, enrolment.code.trim(), enrolment.hostname.trim())? {
        Ok(enrolled) => json(&enrolled),
        Err(EnrolRefused::Code) => Err(PluginHttpResponse::refuse(
            403,
            Refusal::EnrolCodeInvalid,
            "The enrolment code is not valid",
        )
        .into()),
        Err(EnrolRefused::Hostname) => Err(PluginHttpResponse::refuse(
            400,
            Refusal::InvalidHostname,
            format!(
                "A hostname is 1 to {} letters, digits, '.', '-' and '_'",
                capture::HOSTNAME_MAX
            ),
        )
        .into()),
        Err(EnrolRefused::Full) => Err(PluginHttpResponse::refuse(
            409,
            Refusal::TooManyMachines,
            format!("A contest enrols at most {} machines", capture::AGENTS_MAX),
        )
        .into()),
        Err(EnrolRefused::Busy) => Err(PluginHttpResponse::refuse(
            429,
            Refusal::EnrolBusy,
            "The enrolment code is not valid, and many wrong codes came in the last minute",
        )
        .into()),
        Err(EnrolRefused::Active) => Err(PluginHttpResponse::refuse(
            409,
            Refusal::MachineActive,
            "A machine with this hostname is running in this contest",
        )
        .into()),
    }
}

/// A capture agent's beat, every 10 seconds, with its secret in the query:
/// what it found and runs. The answer says what it captures and where.
pub fn handle_capture_beat(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let report: AgentReport = parse_body(req)?;
    let secret = req.query.get("secret").map_or("", String::as_str);
    match capture::beat(host, secret, report)? {
        Some(orders) => json(&orders),
        None => Err(PluginHttpResponse::refuse(
            403,
            Refusal::AgentUnknown,
            "This machine is not enrolled",
        )
        .into()),
    }
}

/// Recording, for the setup page.
pub fn handle_recording(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    json(&recording::read(host, contest_id(req)?)?)
}

/// Saves what is recorded and for how long it is kept. The relay follows on
/// its next report.
pub fn handle_save_recording(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let setting: Setting = parse_body(req)?;
    if recording::save(host, contest_id, setting, by(req))?.is_none() {
        return Err(PluginHttpResponse::refuse(
            400,
            Refusal::InvalidRetention,
            format!(
                "Recordings are kept 1 to {} days",
                recording::RETENTION_MAX_DAYS
            ),
        )
        .into());
    }
    json(&recording::read(host, contest_id)?)
}

/// Asks the relay to delete every recording of the contest.
pub fn handle_delete_recordings(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    recording::request_delete(host, contest_id, by(req))?;
    json(&recording::read(host, contest_id)?)
}

/// What a contestant is told of capture and recording in their contest:
/// `null` for anyone not taking part, and for staff, who see it on the
/// Recording tab instead.
pub fn handle_recording_notice(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let info = req.contest().map_err(ApiError::internal)?;
    if !info.participant || req.is_staff() {
        return ok(serde_json::Value::Null);
    }
    json(&recording::notice(host, info.id)?)
}

/// A playback token for one team's recordings on the relay, logged with
/// who asked, and where to play them from.
pub fn handle_playback(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let user_id: i32 = req.param("user_id")?;
    let status = relay::read_relay_status(host, contest_id)?;
    if !status.teams.iter().any(|team| team.user_id == user_id) {
        return Err(PluginHttpResponse::refuse(
            404,
            Refusal::NoSuchTeam,
            "No such team in this contest",
        )
        .into());
    }
    let Some(base) = feeds::read(host, contest_id)?
        .relay_url
        .as_deref()
        .and_then(relay::playback_base)
    else {
        return Err(PluginHttpResponse::refuse(
            409,
            Refusal::NoRelay,
            "Set the relay's address first",
        )
        .into());
    };
    let token = relay::issue_playback_token(host, contest_id, user_id, by(req))?;
    ok(serde_json::json!({
        "token": token,
        "expires_in_secs": relay::PLAYBACK_TOKEN_SECS,
        "base": base,
        "cam": format!("c{contest_id}/u{user_id}/cam"),
        "screen": format!("c{contest_id}/u{user_id}/screen"),
    }))
}

/// A replay token for the team of the replay on air, or else in preview,
/// for an overlay key or the contest's staff, and where to play it from: the
/// team's own clip on the relay (`clip`), or else the relay's recording, from
/// `recorded_from_ms` on the relay's clock.
/// Logged among who opened which team's recordings.
pub fn handle_replay_token(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let (info, staff) = broadcast_reader(req)?;
    if !staff && info.broadcast != Some(BroadcastScope::Overlay) {
        return Err(no_replay("Only an overlay key plays a replay"));
    }
    let (stored, _) = store::read(host, info.id)?;
    let show = &stored.show;
    let (team, verdict_at_ms) = [&show.program, &show.preview]
        .into_iter()
        .find_map(show::replayed)
        .ok_or_else(|| no_replay("No replay is on air or in preview"))?;
    let relay_url = feeds::read(host, info.id)?.relay_url;
    let bases = relay_url
        .as_deref()
        .and_then(|url| relay::playback_base(url).zip(relay::hub_base(url)));
    let Some((base, hub)) = bases else {
        return Err(PluginHttpResponse::refuse(
            409,
            Refusal::NoRelay,
            "Set the relay's address first",
        )
        .into());
    };
    let needs = replay_needs(host, info.id, i64::from(team), verdict_at_ms)?;
    let clip = (needs.footage(verdict_at_ms) == Ok(show::Footage::Clip))
        .then(|| format!("{hub}/clip?user={team}&verdict={verdict_at_ms}"));
    let token = relay::issue_replay_token(host, info.id, team)?;
    ok(serde_json::json!({
        "clip": clip,
        "recorded_from_ms": needs
            .relay_ahead_ms
            .map(|ahead| verdict_at_ms - show::REPLAY_BEFORE_MS + ahead),
        "token": token,
        "expires_in_secs": relay::REPLAY_TOKEN_SECS,
        "base": base,
        "path": format!("c{}/u{team}/cam", info.id),
    }))
}

#[derive(Deserialize)]
struct ReplayEndRequest {
    /// When the replay went on air: its name in the show (`replay.at_ms`).
    at_ms: i64,
    /// The overlay could not play it.
    #[serde(default)]
    unavailable: bool,
}

/// An overlay reports the replay it played has ended, or that it could not
/// play it: what the replay replaced goes back on air. Of the overlays that
/// report one replay (the main OBS and its backup), the first ends it and
/// the rest are told it already ended.
pub fn handle_replay_end(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let info = req.contest().map_err(ApiError::internal)?;
    if info.broadcast != Some(BroadcastScope::Overlay) {
        return Err(no_replay("Only an overlay key ends a replay"));
    }
    let body: ReplayEndRequest = parse_body(req)?;
    let mv = Move::ReplayEnd {
        at_ms: body.at_ms,
        unavailable: body.unavailable,
    };
    let by = Mover {
        user_id: None,
        name: "overlay",
    };
    let made = store::make_move(host, info.id, &mv.clone(), by, |current, now_ms| {
        show::apply(current, current.version, mv, now_ms, "overlay")
    })?;
    let ended = made.is_ok();
    if ended {
        announce(host, info.id, ON_AIR_TOPIC);
    }
    ok(serde_json::json!({ "ended": ended }))
}

fn no_such_slate() -> ApiError {
    PluginHttpResponse::refuse(404, Refusal::NoSuchSlate, "No such slate in this contest").into()
}

fn slate_id(req: &PluginHttpRequest) -> Result<i64, ApiError> {
    req.params
        .get("slate_id")
        .and_then(|id| id.parse().ok())
        .ok_or_else(no_such_slate)
}

fn announce_slates(host: &Host, contest_id: i32) {
    // Slates answer keys and staff only, so the hint carries nothing.
    if let Err(error) = host
        .live
        .publish(contest_id, SLATES_TOPIC, LiveAudience::Contest)
    {
        let _ = host
            .log
            .info(&format!("Could not announce the slates: {error}"));
    }
}

/// A slate and its name as sent, checked, or the refusal.
fn checked_slate(name: &str, slate: Slate) -> Result<(String, Slate), ApiError> {
    let invalid = |reason: String| -> ApiError {
        PluginHttpResponse::refuse(400, Refusal::InvalidSlate, reason.clone())
            .detail("reason", reason)
            .into()
    };
    let name = slate::checked_name(name).map_err(invalid)?;
    slate.check().map_err(invalid)?;
    Ok((name, slate))
}

fn refused(refused: Refused) -> ApiError {
    match refused {
        Refused::Full => PluginHttpResponse::refuse(
            409,
            Refusal::TooManySlates,
            format!("A contest keeps at most {} slates", slates::SLATES_MAX),
        )
        .detail("max", slates::SLATES_MAX),
        Refused::Missing => return no_such_slate(),
        Refused::Changed(version) => PluginHttpResponse::refuse(
            409,
            Refusal::SlateChanged,
            format!("The slate is at version {version}: someone saved it since"),
        )
        .detail("version", version),
    }
    .into()
}

/// The contest's slates, for the console and the editor.
pub fn handle_slates(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let list = slates::list(host, contest_id(req)?)?;
    json(&serde_json::json!({ "slates": list, "max": slates::SLATES_MAX }))
}

/// One slate, at `?version=` or its latest, for a broadcast key or the
/// contest's staff: an overlay draws the version the show names.
pub fn handle_slate(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let (info, _) = broadcast_reader(req)?;
    let version = match req.query.get("version") {
        Some(v) => Some(v.parse::<i64>().map_err(|_| no_such_slate())?),
        None => None,
    };
    let stored = slates::read(host, info.id, slate_id(req)?, version)?.ok_or_else(no_such_slate)?;
    json(&stored)
}

#[derive(Deserialize)]
struct CreateSlate {
    name: String,
    /// Absent for an empty slate; a duplicate or an import sends one.
    #[serde(default)]
    slate: Option<Slate>,
}

/// Adds a slate; announces `studio.slates`.
pub fn handle_create_slate(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let body: CreateSlate = parse_body(req)?;
    let (name, slate) = checked_slate(&body.name, body.slate.unwrap_or_else(Slate::empty))?;
    let stored = slates::create(host, contest_id, &name, &slate, by(req))?.map_err(refused)?;
    announce_slates(host, contest_id);
    json(&stored)
}

#[derive(Deserialize)]
struct SaveSlate {
    /// The version the editor read.
    version: i64,
    name: String,
    slate: Slate,
}

/// Saves a slate as its next version; announces `studio.slates`. A slate
/// on air stays at the version taken until the director updates it.
pub fn handle_save_slate(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let id = slate_id(req)?;
    let body: SaveSlate = parse_body(req)?;
    let (name, slate) = checked_slate(&body.name, body.slate)?;
    let stored = slates::save(host, contest_id, id, body.version, &name, &slate, by(req))?
        .map_err(refused)?;
    announce_slates(host, contest_id);
    json(&stored)
}

/// Deletes a slate; announces `studio.slates`. A show that names it draws
/// the overlays' text hold instead.
pub fn handle_delete_slate(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    if !slates::delete(host, contest_id, slate_id(req)?)? {
        return Err(no_such_slate());
    }
    announce_slates(host, contest_id);
    ok(serde_json::Value::Null)
}

/// Puts a slate's latest save on air, where the show has it.
pub fn handle_update_slate_on_air(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let id = slate_id(req)?;
    let body: Versioned = parse_body(req)?;
    let stored = slates::read(host, contest_id(req)?, id, None)?.ok_or_else(no_such_slate)?;
    moved(
        host,
        req,
        body.version,
        Move::UpdateSlate {
            slate: id,
            version: stored.version,
        },
    )
}

/// Where each team sits, for a broadcast key or the contest's staff: what a
/// slate's floor map draws.
pub fn handle_floor(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let (info, _) = broadcast_reader(req)?;
    json(&crate::floor::read(host, info.id)?)
}

/// The contest's brand kit, for a broadcast key or the contest's staff.
pub fn handle_kit(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let (info, _) = broadcast_reader(req)?;
    json(&kits::read(host, info.id)?)
}

#[derive(Deserialize)]
struct SaveKit {
    /// The version the editor read: 0 for a kit never saved.
    version: i64,
    kit: Kit,
}

/// Saves the brand kit as its next version; announces `studio.kit`, so
/// every slate on a screen draws it at once.
pub fn handle_save_kit(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let body: SaveKit = parse_body(req)?;
    body.kit.check().map_err(|reason| -> ApiError {
        PluginHttpResponse::refuse(400, Refusal::InvalidKit, reason.clone())
            .detail("reason", reason)
            .into()
    })?;
    let stored = kits::save(host, contest_id, body.version, &body.kit, by(req))?.map_err(
        |version| -> ApiError {
            PluginHttpResponse::refuse(
                409,
                Refusal::KitChanged,
                format!("The kit is at version {version}: someone saved it since"),
            )
            .detail("version", version)
            .into()
        },
    )?;
    // The kit answers keys and staff only, so the hint carries nothing.
    if let Err(error) = host
        .live
        .publish(contest_id, KIT_TOPIC, LiveAudience::Contest)
    {
        let _ = host
            .log
            .info(&format!("Could not announce the kit: {error}"));
    }
    json(&stored)
}

/// Announced when a venue screen pairs, moves or is forgotten, or the
/// venue's groups are saved: every venue screen and the Screens page read
/// again.
pub const VENUE_TOPIC: &str = "venue";

fn announce_venue(host: &Host, contest_id: i32) {
    // Venue routes answer venue keys and staff only, so the hint carries
    // nothing.
    if let Err(error) = host
        .live
        .publish(contest_id, VENUE_TOPIC, LiveAudience::Contest)
    {
        let _ = host
            .log
            .info(&format!("Could not announce the venue: {error}"));
    }
}

fn invalid_venue(reason: String) -> ApiError {
    PluginHttpResponse::refuse(400, Refusal::InvalidVenue, reason.clone())
        .detail("reason", reason)
        .into()
}

fn no_such_screen() -> ApiError {
    PluginHttpResponse::refuse(404, Refusal::NoSuchScreen, "No such screen in this contest").into()
}

fn screen_id(req: &PluginHttpRequest) -> Result<i64, ApiError> {
    req.params
        .get("screen_id")
        .and_then(|id| id.parse().ok())
        .ok_or_else(no_such_screen)
}

/// `group` when the venue has it, or the refusal.
fn known_group(host: &Host, contest_id: i32, group: &str) -> Result<(), ApiError> {
    let plan = venues::read(host, contest_id)?.plan;
    if plan.groups.iter().any(|g| g.id == group) {
        Ok(())
    } else {
        Err(invalid_venue(format!("The venue has no group '{group}'")))
    }
}

/// The venue for the Screens page: the groups at their version, and every
/// screen, paired or waiting with its code.
pub fn handle_venue(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let stored = venues::read(host, contest_id)?;
    let screens = venues::screens(host, contest_id)?;
    ok(serde_json::json!({
        "version": stored.version,
        "plan": stored.plan,
        "screens": screens,
    }))
}

#[derive(Deserialize)]
struct SaveVenue {
    /// The version the Screens page read: 0 before the first save.
    version: i64,
    plan: Plan,
}

/// Saves the venue's groups as their next version; announces
/// `studio.venue`.
pub fn handle_save_venue(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let body: SaveVenue = parse_body(req)?;
    let plan = body.plan.checked().map_err(invalid_venue)?;
    let stored = venues::save(host, contest_id, body.version, &plan, by(req))?.map_err(
        |version| -> ApiError {
            PluginHttpResponse::refuse(
                409,
                Refusal::VenueChanged,
                format!("The venue is at version {version}: someone saved it since"),
            )
            .detail("version", version)
            .into()
        },
    )?;
    announce_venue(host, contest_id);
    json(&stored)
}

#[derive(Deserialize)]
struct Pair {
    code: String,
    name: String,
    group: String,
    /// The display key the Screens page made for the screen, and its id.
    key: String,
    key_id: i32,
}

/// Pairs the waiting screen that shows `code`; announces `studio.venue`, so
/// the screen starts showing its group's item at once.
pub fn handle_pair_screen(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let body: Pair = parse_body(req)?;
    let name = venue::checked_name(&body.name, true).map_err(invalid_venue)?;
    let no_code = || -> ApiError {
        PluginHttpResponse::refuse(
            404,
            Refusal::NoSuchCode,
            "No waiting screen shows that code: check it, or reload the screen for a new one",
        )
        .into()
    };
    known_group(host, contest_id, &body.group)?;
    let code = venue::normalize_code(&body.code).ok_or_else(no_code)?;
    if body.key.is_empty() || body.key.len() > 200 {
        return Err(invalid_venue(
            "A screen is paired with its display key".into(),
        ));
    }
    let id = venues::pair(
        host,
        contest_id,
        &code,
        &name,
        &body.group,
        &body.key,
        body.key_id,
    )?
    .ok_or_else(no_code)?;
    announce_venue(host, contest_id);
    ok(serde_json::json!({ "id": id }))
}

#[derive(Deserialize)]
struct UpdateScreen {
    name: String,
    group: String,
    /// Its own item, or none to show its group's.
    #[serde(default)]
    item: Option<Item>,
}

/// Renames a screen, moves it to a group, or gives it its own item;
/// announces `studio.venue`.
pub fn handle_update_screen(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let id = screen_id(req)?;
    let body: UpdateScreen = parse_body(req)?;
    let name = venue::checked_name(&body.name, true).map_err(invalid_venue)?;
    let item = body
        .item
        .map(Item::checked)
        .transpose()
        .map_err(invalid_venue)?;
    known_group(host, contest_id, &body.group)?;
    if !venues::update(host, contest_id, id, &name, &body.group, item.as_ref())? {
        return Err(no_such_screen());
    }
    announce_venue(host, contest_id);
    ok(serde_json::json!({ "id": id }))
}

/// Forgets a screen; its browser shows a new pairing code. Answers the id
/// of the key made for it, for the Screens page to revoke. Announces
/// `studio.venue`.
pub fn handle_forget_screen(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let key_id = venues::forget(host, contest_id, screen_id(req)?)?.ok_or_else(no_such_screen)?;
    announce_venue(host, contest_id);
    ok(serde_json::json!({ "key_id": key_id }))
}

/// Has a paired screen show its name large for a few seconds, so staff
/// find it by eye. Announces `studio.venue`.
pub fn handle_identify_screen(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    if !venues::identify(host, contest_id, screen_id(req)?)? {
        return Err(no_such_screen());
    }
    announce_venue(host, contest_id);
    ok(serde_json::json!({}))
}

/// Forgets every screen waiting to be paired: any that is real shows a new
/// code at its next ask.
pub fn handle_clear_waiting(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let cleared = venues::clear_waiting(host, contest_id)?;
    announce_venue(host, contest_id);
    ok(serde_json::json!({ "cleared": cleared }))
}

#[derive(Deserialize)]
struct HelloRequest {
    contest_id: i32,
    /// The secret the screen was given before, if it has one.
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    report: venues::Report,
}

/// A venue screen asking what to show: its secret (new on first ask), and
/// either the code it shows until it is paired or, once it is, its name,
/// what it shows now and, once, its display key. A slate is stamped with
/// its latest save; a slate since deleted shows Program. Public: the
/// screen has no sign-in, and no key until it is paired.
pub fn handle_screen_hello(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let body: HelloRequest = parse_body(req)?;
    let contest_id = body.contest_id;
    let token = body
        .token
        .as_deref()
        .filter(|t| !t.is_empty() && t.len() <= 128);
    let agent = req
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
        .map(|(_, value)| value.as_str());
    let hello = venues::hello(host, contest_id, token, &body.report.trimmed(), agent)?.map_err(
        |refused| -> ApiError {
            match refused {
                venues::HelloRefused::NoContest => {
                    PluginHttpResponse::refuse(404, Refusal::NoSuchScreen, "No such contest").into()
                }
                venues::HelloRefused::Full => PluginHttpResponse::refuse(
                    409,
                    Refusal::ScreensFull,
                    format!("A contest pairs at most {} screens", venue::SCREENS_MAX),
                )
                .into(),
            }
        },
    )?;
    let showing = if hello.screen.name.is_some() {
        let plan = venues::read(host, contest_id)?.plan;
        let item = plan.resolve(hello.screen.group.as_deref(), hello.screen.item.as_ref());
        Some(stamped(host, contest_id, item)?)
    } else {
        None
    };
    ok(serde_json::json!({
        "token": hello.token,
        "id": hello.screen.id,
        "name": hello.screen.name,
        "code": hello.screen.code,
        "showing": showing,
        "key": hello.key,
        "identify_ms": hello.identify_ms,
        // A screen with no pairing is anyone's: it learns nothing of the
        // contest until staff pair it.
        "contest_title": hello.screen.name.as_ref().map(|_| hello.contest_title),
    }))
}

/// `item` with a slate's latest version added to it, as a show stamps a
/// slate taken to preview; the stream when the slate is gone.
fn stamped(host: &Host, contest_id: i32, item: Item) -> Result<Item, ApiError> {
    let Item::Shot { mut shot } = item else {
        return Ok(item);
    };
    let Some(id) = venue::slate_of(&shot) else {
        return Ok(Item::Shot { shot });
    };
    Ok(match slates::read(host, contest_id, id, None)? {
        Some(stored) => {
            shot.params.insert("version".into(), stored.version.into());
            Item::Shot { shot }
        }
        None => Item::Program,
    })
}

/// The live topic a change of the contest's danmaku announces, to staff
/// only: `studio.danmaku`.
pub const DANMAKU_TOPIC: &str = "danmaku";

#[derive(Deserialize)]
struct DanmakuSwitch {
    enabled: bool,
}

#[derive(Deserialize)]
struct DanmakuPick {
    version: i64,
    msg_id: String,
}

/// Danmaku for the contest: on or off, how the agent stands, and while on
/// its newest messages.
pub fn handle_danmaku(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    json(&danmaku::status(host, contest_id(req)?)?)
}

/// Turns danmaku on or off. Off takes a danmaku on air or in preview off
/// at once.
pub fn handle_save_danmaku(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let switch: DanmakuSwitch = parse_body(req)?;
    danmaku::set_enabled(host, contest_id, switch.enabled, by(req))?;
    if !switch.enabled {
        take_danmaku_off(host, req, contest_id)?;
    }
    announce_to_staff(host, contest_id, DANMAKU_TOPIC);
    json(&danmaku::status(host, contest_id)?)
}

/// Takes a danmaku off air and out of preview, whatever moves came since
/// the show was last read: danmaku is off, so none may stay.
fn take_danmaku_off(host: &Host, req: &PluginHttpRequest, contest_id: i32) -> Result<(), ApiError> {
    let name = by(req);
    let mover = Mover {
        user_id: req.user_id(),
        name,
    };
    let made = store::make_move(
        host,
        contest_id,
        &Move::ChatOff,
        mover,
        |current, now_ms| {
            let shows_chat = [&current.program, &current.preview]
                .iter()
                .any(|shot| shot.params.contains_key(danmaku::CHAT));
            if !shows_chat {
                return Err(None);
            }
            show::apply(current, current.version, Move::ChatOff, now_ms, name).map_err(Some)
        },
    )?;
    match made {
        Ok(_) => announce(host, contest_id, ON_AIR_TOPIC),
        Err(None) => {}
        Err(Some((_, message))) => return Err(ApiError::internal(message)),
    }
    Ok(())
}

/// A new inbox token, shown once; the one before stops posting at once.
pub fn handle_danmaku_token(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    if !danmaku::enabled(host, contest_id)? {
        return Err(danmaku_off());
    }
    let token = danmaku::issue_token(host, contest_id, by(req))?;
    announce_to_staff(host, contest_id, DANMAKU_TOPIC);
    ok(serde_json::json!({ "token": token }))
}

/// Readies a stored danmaku in preview, over the shot on air
/// ([`show::with_chat`]): the director sees it there, then takes it.
pub fn handle_danmaku_preview(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = contest_id(req)?;
    let pick: DanmakuPick = parse_body(req)?;
    let Some(message) = danmaku::message(host, contest_id, &pick.msg_id)? else {
        return Err(PluginHttpResponse::refuse(
            404,
            Refusal::NoSuchDanmaku,
            "No such danmaku: danmaku is off, or it is no longer kept",
        )
        .into());
    };
    let (stored, _) = store::read(host, contest_id)?;
    let shot = show::with_chat(&stored.show, message.on_air());
    moved(host, req, pick.version, Move::Preview(shot))
}

/// Takes a danmaku off air, and out of preview.
pub fn handle_danmaku_off(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let body: Versioned = parse_body(req)?;
    moved(host, req, body.version, Move::ChatOff)
}

/// The inbox's answer to a token that is not the contest's current one.
fn inbox_refused() -> ApiError {
    PluginHttpResponse::refuse(
        401,
        Refusal::InboxRefused,
        "Refused: not this contest's inbox token",
    )
    .into()
}

/// The agent's post: its state and what arrived, with its inbox token in
/// `Authorization: Inbox <token>`, never in the address. It answers
/// nothing but whether it took the post.
pub fn handle_danmaku_inbox(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let token = req
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
        .and_then(|(_, value)| value.strip_prefix("Inbox "))
        .map_or("", str::trim);
    if !danmaku::token_shaped(token) {
        return Err(inbox_refused());
    }
    let size = req.body.as_ref().map_or(0, |body| body.to_string().len());
    if size > danmaku::POST_MAX_BYTES {
        return Err(PluginHttpResponse::refuse(
            413,
            Refusal::InvalidRequestBody,
            format!("A post is at most {} bytes", danmaku::POST_MAX_BYTES),
        )
        .into());
    }
    let post: danmaku::Post = parse_body(req)?;
    danmaku::check_post(&post)
        .map_err(|message| PluginHttpResponse::refuse(400, Refusal::InvalidRequestBody, message))?;
    match danmaku::take(host, token, &post)? {
        danmaku::Taken::Taken => {
            if !post.messages.is_empty() {
                announce_to_staff(host, post.contest_id, DANMAKU_TOPIC);
            }
            ok(serde_json::json!({}))
        }
        danmaku::Taken::Unknown => Err(inbox_refused()),
        danmaku::Taken::Off => Err(danmaku_off()),
        danmaku::Taken::TooMany => Err(PluginHttpResponse::refuse(
            429,
            Refusal::InboxBusy,
            "Too many posts: wait a few seconds",
        )
        .into()),
    }
}

fn danmaku_off() -> ApiError {
    PluginHttpResponse::refuse(409, Refusal::DanmakuOff, "Danmaku is off for this contest").into()
}

/// Tells the contest's staff pages `topic` changed.
fn announce_to_staff(host: &Host, contest_id: i32, topic: &str) {
    if let Err(error) = host.live.publish(contest_id, topic, LiveAudience::Staff) {
        let _ = host
            .log
            .info(&format!("Could not announce the change: {error}"));
    }
}

/// Whether teams' screens may go on air, given whether a console or the
/// director's list asks for them: only while the contest's results are
/// known to be public (the route asks the host, `results_held`), or while
/// staff let screens on air though results are held. The caller's word
/// only chooses the webcam over the screen; it never puts a screen on air.
fn screens_on_air(
    host: &Host,
    req: &PluginHttpRequest,
    contest_id: i32,
) -> Result<impl Fn(bool) -> bool + use<>, ApiError> {
    let open = req
        .contest
        .as_ref()
        .and_then(|contest| contest.results_held)
        .is_some_and(|held| held.is_open());
    let while_held = feeds::read(host, contest_id)?.screens_while_held;
    Ok(move |asked| screens_allowed(asked, open, while_held))
}

/// [`screens_on_air`]'s rule: staff's word stands; otherwise the asker's,
/// only while results are public.
fn screens_allowed(asked: bool, results_open: bool, while_held: bool) -> bool {
    while_held || (asked && results_open)
}

/// Studio's own reading of which teams may go on air now, by team and
/// whether screens are asked for: the relay's latest report, when a relay
/// is set, and the machines ([`suggestions::showable`]), with screens as
/// [`screens_on_air`] allows them.
fn showable_now(
    host: &Host,
    req: &PluginHttpRequest,
    contest_id: i32,
    warm_only: bool,
) -> Result<impl Fn(i32, bool) -> bool + use<>, ApiError> {
    let settings = feeds::read(host, contest_id)?;
    let relay = match settings.relay_url {
        Some(_) => Some(relay::read_relay_status(host, contest_id)?),
        None => None,
    };
    let capture = capture::read(host, contest_id)?;
    let screens_on = screens_on_air(host, req, contest_id)?;
    Ok(move |team, screens| {
        suggestions::showable(
            team,
            relay.as_ref(),
            Some(&capture),
            screens_on(screens),
            warm_only,
        )
    })
}

/// The live topic a change of the director's suggestions announces to
/// staff: `studio.suggestions`.
pub const SUGGESTIONS_TOPIC: &str = "suggestions";

/// A director key posts its ranked list. The host takes only a director key
/// here, within the route's size and rate limits; nothing in the list is
/// trusted either: it is checked for its shape and the contest's own teams.
pub fn handle_post_suggestions(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let info = req.contest().map_err(ApiError::internal)?;
    if info.broadcast != Some(BroadcastScope::Director) {
        return Err(PluginHttpResponse::refuse(
            403,
            Refusal::NotDirector,
            "Suggestions are posted with a Suggestions key",
        )
        .into());
    }
    // Each refusal is counted, and told in the platform log at most once a
    // `REFUSAL_LOG_SECS`: the program that posts reads only its 400.
    let invalid = |message: String| -> ApiError {
        match suggestions::note_refusal(host, info.id) {
            Ok(Some(held)) => {
                let _ = host
                    .log
                    .info(&suggestions::refusal_line(info.id, &message, held));
            }
            Ok(None) => {}
            Err(error) => {
                let _ = host.log.info(&format!(
                    "Could not count a refused suggestions post: {error}"
                ));
            }
        }
        PluginHttpResponse::refuse(400, Refusal::InvalidSuggestions, message).into()
    };
    let value = req
        .body
        .clone()
        .ok_or_else(|| invalid("Missing request body".into()))?;
    let post: Post = serde_json::from_value(value).map_err(|e| invalid(e.to_string()))?;
    let roster = suggestions::contest_roster(host, info.id)?;
    suggestions::check(&post, &roster).map_err(invalid)?;
    #[derive(Deserialize)]
    struct Now {
        now_ms: i64,
    }
    let now: Option<Now> = host.db.query_one_with_args(
        "SELECT (extract(epoch FROM now()) * 1000)::bigint AS now_ms",
        &[] as &[serde_json::Value],
    )?;
    let now_ms = now.map_or(0, |now| now.now_ms);
    suggestions::check_verdicts(&post, now_ms).map_err(invalid)?;
    // A post after Auto went a minute unheard finds it off, and leaves it
    // off: the off is settled before this post counts as heard.
    if store::settle_now(host, info.id)? {
        announce(host, info.id, ON_AIR_TOPIC);
    }
    let Taken { version, changed } = suggestions::store(host, info.id, &post)?;
    suggestions::note_results(
        host,
        info.id,
        info.results_held.unwrap_or(ResultsHeld::Unknown),
    )?;
    if changed
        && let Err(error) = host
            .live
            .publish(info.id, SUGGESTIONS_TOPIC, LiveAudience::Staff)
    {
        let _ = host
            .log
            .info(&format!("Could not announce the suggestions: {error}"));
    }
    // Auto's list and the board's top warm their teams; the relay hears of a
    // change at once. A set that cannot be read never fails the post.
    warm::current(host, info.id);
    let auto = run_auto(host, req, info.id, roster.teams.len(), post.screens)?;
    ok(serde_json::json!({ "version": version, "changed": changed, "auto": auto }))
}

/// Runs Auto on contest `contest_id`'s show, of `teams` teams, with
/// `screens` the engine's word on whether screens may go on air, as the
/// director's list now stands: reads the show and the served list, decides
/// one move by Auto's rules (`auto::step`) and makes it only if the show is
/// still at the version it read. Answers the move's log name, if it made
/// one. The list is served to Auto as to every reader: what has expired,
/// what studio's own reading says cannot go on air and what was told are
/// gone before Auto sees it. It also keeps the feeds Auto is likely to cut
/// to after that, and tells the overlays when they change.
fn run_auto(
    host: &Host,
    req: &PluginHttpRequest,
    contest_id: i32,
    teams: usize,
    screens: bool,
) -> Result<Option<&'static str>, ApiError> {
    let (stored, _) = store::read(host, contest_id)?;
    let Some(driver) = stored.show.auto.driver.clone() else {
        suggestions::note_next(host, contest_id, None)?;
        return Ok(None);
    };
    // Auto never cuts to a cold feed: its team waits on the list, warm
    // because it is there, and Auto takes the next warm one meanwhile.
    let showable = showable_now(host, req, contest_id, true)?;
    let served = suggestions::read(host, contest_id, showable)?;
    if served.stale {
        return Ok(None);
    }
    let pages = auto::pages(teams);
    let next = |show: &show::Show, now_ms: i64| {
        let shot = auto::next_cut(show, &served.list, pages, now_ms);
        let feeds = shot.as_ref().and_then(warm::NextFeeds::of);
        suggestions::note_next(host, contest_id, feeds.as_ref())
    };
    let now_ms = stored.now_ms;
    let Some(mut mv) = auto::step(&stored.show, &served.list, pages, now_ms) else {
        if next(&stored.show, now_ms)? {
            announce(host, contest_id, PREVIEW_TOPIC);
        }
        return Ok(None);
    };
    if let Move::AutoCut {
        screens: screens_on,
        ..
    } = &mut mv
    {
        *screens_on = screens_on_air(host, req, contest_id)?(screens);
    }
    let action = mv.action();
    let decided = stored.show.version;
    let by = Mover {
        user_id: None,
        name: &driver.by,
    };
    let made = store::make_move(host, contest_id, &mv.clone(), by, |current, now_ms| {
        auto::made(current, decided, mv, now_ms, &driver.by).ok_or(())
    })?;
    let Ok(made) = made else {
        return Ok(None);
    };
    next(&made.show, made.now_ms)?;
    announce(host, contest_id, ON_AIR_TOPIC);
    Ok(Some(action))
}

/// The director's suggestions, for the contest's staff: none once stale,
/// and only those whose team may go on air now.
pub fn handle_suggestions(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let info = req.contest().map_err(ApiError::internal)?;
    let reader = match info.broadcast {
        Some(BroadcastScope::Desk) => true,
        Some(_) => false,
        None => req.is_staff(),
    };
    if !reader {
        return Err(PluginHttpResponse::refuse(
            403,
            Refusal::SuggestionsHidden,
            "Suggestions are read by the contest's staff and the desk",
        )
        .into());
    }
    // Staff and the desk get one list, served by one function. A cold team
    // stays on it: a cut by hand plays its small copy until it warms.
    let showable = showable_now(host, req, info.id, false)?;
    let served = suggestions::read(host, info.id, showable)?;
    ok(serde_json::to_value(&served).map_err(|e| ApiError::internal(e.to_string()))?)
}

#[cfg(test)]
mod tests {
    use broccoli_server_sdk::types::{BroadcastScope, ResultsHold};

    use super::{hold_while_running, screens_allowed, show_body};
    use crate::show::{Recent, Shot, Show};
    use crate::store::Stored;

    /// Staff read Auto's state but not the teams it showed; a key reads
    /// neither.
    #[test]
    fn the_show_body_carries_no_list_of_teams_shown() {
        let mut show = Show::default();
        show.auto.shown = vec![Recent { team: 7, at_ms: 1 }];
        let stored = Stored {
            show,
            changed_at_ms: None,
            changed_by: Some("dana".into()),
            heard_at_ms: None,
            auto_next: None,
            now_ms: 0,
        };
        let staff = show_body(stored.clone(), true, None).unwrap();
        assert!(staff["auto"].get("shown").is_none(), "{staff}");
        assert!(staff["auto"].get("paused").is_some(), "{staff}");
        let key = show_body(stored, false, Some(BroadcastScope::Overlay)).unwrap();
        assert!(key.get("auto").is_none(), "{key}");
        assert!(key.get("changed_by").is_none(), "{key}");
    }

    /// What the director readies goes to staff and the desk. An overlay
    /// reads which feeds it plays, never the shot or its words, and a
    /// screen in public view not even those.
    #[test]
    fn a_key_reads_no_more_of_preview_than_its_page_needs() {
        let shot = |value| serde_json::from_value::<Shot>(value).unwrap();
        let stored = Stored {
            show: Show {
                preview: shot(serde_json::json!({
                    "scene": "team",
                    "params": { "team": 7, "note": "gold" },
                })),
                previous: Some(shot(serde_json::json!({ "scene": "board", "params": {} }))),
                ..Show::default()
            },
            changed_at_ms: None,
            changed_by: None,
            heard_at_ms: None,
            auto_next: None,
            now_ms: 0,
        };
        let read = |staff, key| show_body(stored.clone(), staff, key).unwrap();
        for (staff, key) in [(true, None), (false, Some(BroadcastScope::Desk))] {
            let body = read(staff, key);
            assert_eq!(body["preview"]["params"]["note"], "gold", "{key:?}");
            assert_eq!(body["previous"]["scene"], "board", "{key:?}");
            assert!(body.get("next").is_none(), "{key:?}");
        }
        for key in [
            BroadcastScope::Overlay,
            BroadcastScope::Display,
            BroadcastScope::Director,
        ] {
            let body = read(false, Some(key));
            assert!(body.get("preview").is_none(), "{key:?}: {body}");
            assert!(body.get("previous").is_none(), "{key:?}: {body}");
            assert!(!body.to_string().contains("gold"), "{key:?}: {body}");
            let next = body.get("next");
            if key == BroadcastScope::Overlay {
                assert_eq!(
                    next,
                    Some(&serde_json::json!({ "scene": "team", "teams": [7] }))
                );
            } else {
                assert_eq!(next, None, "{key:?}");
            }
        }
    }

    /// Each rule names how it holds results while the contest runs; a
    /// window opened at the start holds the whole contest.
    #[test]
    fn a_rule_names_how_it_holds_results_while_the_contest_runs() {
        let last = |minutes, opened_ms| ResultsHold::LastMinutes {
            minutes,
            revealed: false,
            opened_ms,
        };
        for (rule, named) in [
            (None, "unknown"),
            (Some(ResultsHold::Never), "never"),
            (Some(ResultsHold::Always), "always"),
            (Some(ResultsHold::UntilEnd), "until_end"),
            (Some(last(60, None)), "late"),
            (Some(last(60, Some(240 * 60_000))), "late"),
            (Some(last(60, Some(0))), "until_reveal"),
            (Some(last(0, Some(0))), "never"),
        ] {
            assert_eq!(hold_while_running(rule), named, "{rule:?}");
        }
    }

    /// A screen goes on air only while results are public and the caller
    /// asks for it, or while staff let screens on air though results are
    /// held; held or unknown results (not open) never let one on.
    #[test]
    fn a_screen_goes_on_air_only_while_results_are_public_or_staff_let_it() {
        for (asked, open, while_held, on_air) in [
            (true, true, false, true),
            (false, true, false, false),
            (true, false, false, false),
            (false, false, false, false),
            (true, false, true, true),
            (false, false, true, true),
            (false, true, true, true),
        ] {
            assert_eq!(
                screens_allowed(asked, open, while_held),
                on_air,
                "asked {asked}, open {open}, while held {while_held}"
            );
        }
    }
}
