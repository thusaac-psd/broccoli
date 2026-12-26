//! HTTP handler logic, kept off wasm so it unit-tests on the host. The
//! `#[plugin_fn]` wrappers in `lib.rs` adapt these to the WASM ABI.

use broccoli_server_sdk::prelude::*;
use broccoli_server_sdk::types::host_io::LiveAudience;
use serde::de::DeserializeOwned;

use crate::auth;
use crate::config;
use crate::jobs::JobWithSource;
use crate::jobs::{self, JobFilters, NewJob};
use crate::lifecycle::{Change, JobStatus};
use crate::models::{
    self, ArbitraryJobRequest, CheckedIn, ClaimRequest, Claimed, ContestSettings, Data,
    HeartbeatRequest, JobPage, JobRow, Moved, Pagination, PinRequest, PrinterState, Queued,
    StationJob, Stations, StatusRequest, Summary,
};
use crate::refusal::Refusal;
use crate::stations;

const MAX_FILENAME_LEN: usize = 200;

/// The request's body, for a handler that takes one parsed.
pub fn parse_body<T: DeserializeOwned>(req: &PluginHttpRequest) -> Result<T, ApiError> {
    broccoli_server_sdk::prelude::parse_body(req, Refusal::InvalidRequestBody)
}

fn path_i32(req: &PluginHttpRequest, name: &str) -> Result<i32, ApiError> {
    Ok(req.param(name)?)
}

fn path_i64(req: &PluginHttpRequest, name: &str) -> Result<i64, ApiError> {
    Ok(req.param(name)?)
}

/// The contest a request asks for with `contest_id`, if any. One that is no
/// number is refused: read as none, it would answer for every contest.
fn query_contest(req: &PluginHttpRequest) -> Result<Option<i32>, ApiError> {
    req.query
        .get("contest_id")
        .map(|s| s.parse())
        .transpose()
        .map_err(|_| {
            PluginHttpResponse::refuse(400, Refusal::InvalidContest, "Invalid contest_id").into()
        })
}

fn require_login(req: &PluginHttpRequest) -> Result<i32, ApiError> {
    req.require_user_id().map_err(ApiError::from)
}

fn caller_username(req: &PluginHttpRequest) -> String {
    req.auth
        .as_ref()
        .map(|a| a.username.clone())
        .unwrap_or_default()
}

/// Reduce a client filename to a safe basename, or the default.
fn sanitize_filename(raw: &str, default: &str) -> String {
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(raw)
        .trim()
        .trim_matches('.');
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_FILENAME_LEN)
        .collect();
    if cleaned.is_empty() {
        default.to_string()
    } else {
        cleaned
    }
}

/// The topic a job's author, and the queue's staff, hear when it moves
/// (`print.jobs`).
pub const JOBS_TOPIC: &str = "jobs";

/// Who works the queue (`/admin/jobs`, by the same permission).
const QUEUE_STAFF: &str = "contest:assist";

/// Where, and to whom, a job of `user_id` in `contest_id` is announced: its
/// author, in its contest or on the site, and the queue's staff on the site,
/// where the queue lists every contest's jobs.
pub fn job_hearers(user_id: i32, contest_id: Option<i32>) -> [(Option<i32>, LiveAudience); 2] {
    [(contest_id, LiveAudience::User { user_id }), queue_staff()]
}

/// The queue's staff, who hear every new job.
fn queue_staff() -> (Option<i32>, LiveAudience) {
    (
        None,
        LiveAudience::Permission {
            permission: QUEUE_STAFF.into(),
        },
    )
}

/// Send `JOBS_TOPIC` to `hearers`. The change stands whether or not the
/// hint goes out: the lists also poll.
fn announce(host: &Host, hearers: impl IntoIterator<Item = (Option<i32>, LiveAudience)>) {
    for (contest_id, audience) in hearers {
        let sent = match contest_id {
            Some(contest_id) => host.live.publish(contest_id, JOBS_TOPIC, audience),
            None => host.live.publish_site(JOBS_TOPIC, audience),
        };
        if let Err(error) = sent {
            let _ = host
                .log
                .info(&format!("Could not announce a print job's change: {error}"));
        }
    }
}

/// Tell the author of job `id` and the queue's staff that it moved
/// (approved, printing, printed, failed, canceled), so their lists read it
/// now.
fn announce_job(host: &Host, id: i64, contest_filter: Option<i32>) {
    match jobs::job_owner(host, id, contest_filter) {
        Ok(Some((user_id, contest_id))) => announce(host, job_hearers(user_id, contest_id)),
        Ok(None) => {}
        Err(error) => {
            let _ = host
                .log
                .info(&format!("Could not announce a print job's move: {error}"));
        }
    }
}

/// Perform `change` on job `id`, answering 404 when the job does not exist (in
/// `contest_filter`) and 409 when its state does not allow the move.
fn move_job(
    host: &Host,
    id: i64,
    change: Change<'_>,
    contest_filter: Option<i32>,
) -> Result<Answer<Moved>, ApiError> {
    if jobs::apply(host, id, &change, contest_filter)? {
        // A print that failed or that staff withdrew does not use up one of
        // the contestant's: the limit is there for runaway printing, not to
        // charge a team for a jammed printer.
        if matches!(change.edge().1, JobStatus::Failed | JobStatus::Canceled) {
            jobs::refund_job_quota(host, id)?;
        }
        announce_job(host, id, contest_filter);
        return Ok(Answer(Moved { ok: true }));
    }
    match jobs::job_status(host, id, contest_filter)? {
        None => Err(PluginHttpResponse::refuse(404, Refusal::JobNotFound, "Job not found").into()),
        Some(status) => Err(PluginHttpResponse::refuse(
            409,
            Refusal::JobStateConflict,
            format!(
                "A {} job cannot be {}",
                status.as_str(),
                match change {
                    Change::Approve => "approved".to_string(),
                    Change::Cancel => "canceled".to_string(),
                    Change::Reprint => "reprinted".to_string(),
                    Change::Pin { .. } => "pinned".to_string(),
                    Change::Claim { printer, .. } => format!("claimed onto printer '{printer}'"),
                    Change::Report { .. } => {
                        "reported on by a claim that is not its current one".to_string()
                    }
                }
            ),
        )
        .into()),
    }
}

pub fn handle_print_submission(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Created<Queued>, ApiError> {
    let contest_id = req.contest()?.id;
    let submission_id = path_i32(req, "submission_id")?;
    let user_id = require_login(req)?;

    let cfg = config::load_contest_config(host, contest_id)?;
    if !cfg.enabled {
        return Err(PluginHttpResponse::refuse(
            403,
            Refusal::PrintingDisabled,
            "Printing is disabled for this contest",
        )
        .into());
    }

    let sub = jobs::fetch_submission(host, submission_id)?.ok_or_else(|| {
        PluginHttpResponse::refuse(404, Refusal::SubmissionNotFound, "Submission not found")
    })?;

    // Someone else's submission is not found, exactly like one that does
    // not exist, so the route cannot tell which ids are taken.
    if (sub.user_id != user_id && !req.is_staff()) || sub.contest_id != Some(contest_id) {
        return Err(PluginHttpResponse::refuse(
            404,
            Refusal::SubmissionNotFound,
            "Submission not found",
        )
        .into());
    }

    let label = jobs::fetch_problem_label(host, contest_id, sub.problem_id)?;

    let files: Vec<SourceFile> =
        serde_json::from_value(sub.files.clone()).map_err(SdkError::from)?;
    if files.is_empty() {
        return Err(PluginHttpResponse::refuse(
            400,
            Refusal::NothingToPrint,
            "Submission has no files to print",
        )
        .into());
    }

    // Validate every file up front so we never insert a partial set.
    let mut planned = Vec::with_capacity(files.len());
    for f in &files {
        if f.content.chars().count() > models::MAX_SOURCE_CHARS {
            return Err(PluginHttpResponse::refuse(
                413,
                Refusal::DocumentTooLarge,
                format!("{} is too large to print", f.filename),
            )
            .into());
        }
        let pages = models::estimate_pages(&f.content);
        if pages > cfg.max_pages {
            return Err(PluginHttpResponse::refuse(
                413,
                Refusal::TooManyPages,
                format!(
                    "{} is too long ({pages} pages, limit {})",
                    f.filename, cfg.max_pages
                ),
            )
            .detail("pages", pages)
            .detail("limit", cfg.max_pages)
            .into());
        }
        planned.push((f, pages));
    }

    let status = JobStatus::initial(cfg.require_approval);
    let total_pages: i32 = planned.iter().map(|(_, pages)| *pages).sum();
    let new_jobs: Vec<NewJob> = planned
        .iter()
        .map(|(f, pages)| NewJob {
            contest_id: Some(contest_id),
            user_id: sub.user_id,
            username: sub.username.clone(),
            problem_label: label.clone(),
            submission_id: Some(submission_id),
            language: sub.language.clone(),
            filename: sanitize_filename(&f.filename, "submission.txt"),
            source: f.content.clone(),
            pages_est: *pages,
            status,
            quota_counted: counts_quota(req, &cfg),
        })
        .collect();
    queue_jobs(host, req, &cfg, contest_id, sub.user_id, &new_jobs)?;

    Ok(Created(Queued {
        ok: true,
        jobs: planned.len(),
        pages: total_pages,
        status,
    }))
}

pub fn handle_print_arbitrary(
    host: &Host,
    req: &PluginHttpRequest,
    body: ArbitraryJobRequest,
) -> Result<Created<Queued>, ApiError> {
    let user_id = require_login(req)?;

    if body.source.trim().is_empty() {
        return Err(
            PluginHttpResponse::refuse(400, Refusal::NothingToPrint, "Nothing to print").into(),
        );
    }
    if body.source.chars().count() > models::MAX_SOURCE_CHARS {
        return Err(PluginHttpResponse::refuse(
            413,
            Refusal::DocumentTooLarge,
            "Document is too large to print",
        )
        .into());
    }

    // Pasted code prints only inside a contest: the route's contest, checked
    // by the host, whose config and quota the print draws on.
    let contest = req.contest()?;
    let contest_id = contest.id;
    let cfg = config::load_contest_config(host, contest_id)?;
    if !cfg.enabled {
        return Err(PluginHttpResponse::refuse(
            403,
            Refusal::PrintingDisabled,
            "Printing is disabled for this contest",
        )
        .into());
    }
    if !cfg.allow_arbitrary {
        return Err(PluginHttpResponse::refuse(
            403,
            Refusal::PastedCodeDisabled,
            "Printing pasted code is disabled for this contest",
        )
        .into());
    }
    if !req.is_staff() && !contest.participant {
        return Err(PluginHttpResponse::refuse(
            403,
            Refusal::NotAContestant,
            "Only contestants can print in this contest",
        )
        .into());
    }

    let pages = models::estimate_pages(&body.source);
    if pages > cfg.max_pages {
        return Err(PluginHttpResponse::refuse(
            413,
            Refusal::TooManyPages,
            format!("Too long to print ({pages} pages, limit {})", cfg.max_pages),
        )
        .detail("pages", pages)
        .detail("limit", cfg.max_pages)
        .into());
    }

    // Label the printout when the code was printed from a contest problem page.
    // Scoped by (contest_id, problem_id), so an unrelated problem id yields no
    // label rather than leaking one; contest access is already checked above.
    // Before the start a contestant's print carries no label: which problems
    // the contest holds is hidden until then, and a label would name one.
    let problem_label = match body.problem_id {
        Some(pid) if req.is_staff() || contest.phase.has_started() => {
            jobs::fetch_problem_label(host, contest_id, pid)?
        }
        _ => None,
    };

    let language = body
        .language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("text")
        .to_string();
    let filename = sanitize_filename(&body.filename, "print.txt");
    let status = JobStatus::initial(cfg.require_approval);

    queue_jobs(
        host,
        req,
        &cfg,
        contest_id,
        user_id,
        &[NewJob {
            contest_id: Some(contest_id),
            user_id,
            username: caller_username(req),
            problem_label,
            submission_id: None,
            language,
            filename,
            source: body.source,
            pages_est: pages,
            status,
            quota_counted: counts_quota(req, &cfg),
        }],
    )?;

    Ok(Created(Queued {
        ok: true,
        jobs: 1,
        pages,
        status,
    }))
}

/// Whether a print by the caller takes one of their prints: staff prints and
/// contests without a limit take none.
fn counts_quota(req: &PluginHttpRequest, cfg: &config::PrintConfig) -> bool {
    cfg.max_jobs_per_user > 0 && !req.is_staff()
}

/// Queue `new_jobs`, all or none, for `user_id` in `contest_id`, taking them
/// from the user's quota unless the caller is staff.
fn queue_jobs(
    host: &Host,
    req: &PluginHttpRequest,
    cfg: &config::PrintConfig,
    contest_id: i32,
    user_id: i32,
    new_jobs: &[NewJob],
) -> Result<(), ApiError> {
    let counted = counts_quota(req, cfg);
    let count = new_jobs.len() as i32;
    if counted && !jobs::claim_quota(host, contest_id, user_id, count, cfg.max_jobs_per_user)? {
        return Err(PluginHttpResponse::refuse(
            429,
            Refusal::PrintLimitReached,
            format!(
                "Print limit reached ({} jobs per contestant)",
                cfg.max_jobs_per_user
            ),
        )
        .detail("limit", cfg.max_jobs_per_user)
        .into());
    }
    if let Err(e) = jobs::insert_jobs(host, new_jobs) {
        if counted {
            jobs::refund_quota(host, contest_id, user_id, count)?;
        }
        return Err(e.into());
    }
    // The queue lists the new jobs now.
    announce(host, [queue_staff()]);
    Ok(())
}

/// What the contest's print settings let a contestant do: whether printing
/// is on, and whether pasted code may be printed too.
pub fn handle_contest_settings(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<ContestSettings>, ApiError> {
    require_login(req)?;
    let contest_id = req.contest()?.id;
    let cfg = config::load_contest_config(host, contest_id)?;
    Ok(Answer(ContestSettings {
        enabled: cfg.enabled,
        allow_arbitrary: cfg.enabled && cfg.allow_arbitrary,
    }))
}

pub fn handle_my_jobs(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Data<Vec<JobRow>>>, ApiError> {
    let user_id = require_login(req)?;
    let contest_id = query_contest(req)?;
    let mut jobs = jobs::list_my_jobs(host, user_id, contest_id)?;
    // Newest first, so the last queued one is next to print. A pinned job
    // waits for one printer alone, whose queue the count would not match.
    let next = jobs
        .iter_mut()
        .rev()
        .find(|job| job.status == JobStatus::Pending);
    if let Some(job) = next.filter(|job| job.target_printer.is_none())
        && let Some(contest_id) = contest_id
    {
        let contest = config::load_contest_config(host, contest_id)?;
        let global = config::load_global_config(host)?;
        let listed = auth::listed_rooms(&[&contest.stations, &global.stations]);
        job.ahead = Some(jobs::jobs_ahead(host, job, listed)?);
    }
    Ok(Answer(Data { data: jobs }))
}

/// Whether the contest prints, and how many jobs wait.
pub fn handle_contest_summary(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Summary>, ApiError> {
    let contest_id = req.contest()?.id;
    let counts = stations::job_counts(host, Some(contest_id))?;
    Ok(Answer(Summary {
        enabled: config::load_contest_config(host, contest_id)?.enabled,
        waiting: counts.pending + counts.approval,
    }))
}

pub fn handle_admin_list_jobs(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<JobPage>, ApiError> {
    let page = req
        .query
        .get("page")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(1)
        .max(1);
    let per_page = req
        .query
        .get("per_page")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(25)
        .clamp(1, 200);
    let status = match req.query.get("status").map(String::as_str) {
        None | Some("") => None,
        Some(raw) => Some(JobStatus::parse(raw).ok_or_else(|| {
            PluginHttpResponse::refuse(400, Refusal::InvalidStatusFilter, "Invalid status filter")
        })?),
    };
    let filters = JobFilters {
        status,
        contest_id: query_contest(req)?,
        station: req.query.get("station").cloned(),
        printer: req.query.get("printer").cloned(),
        room: req.query.get("room").cloned(),
        search: req
            .query
            .get("search")
            .or_else(|| req.query.get("q"))
            .cloned(),
        page,
        per_page,
        sort_by: req
            .query
            .get("sort_by")
            .cloned()
            .unwrap_or_else(|| "created_at".into()),
        sort_order: req
            .query
            .get("sort_order")
            .cloned()
            .unwrap_or_else(|| "desc".into()),
    };

    let (rows, total) = jobs::list_admin_jobs(host, &filters)?;
    let total_pages = ((total + per_page - 1) / per_page).max(1);
    Ok(Answer(JobPage {
        data: rows,
        pagination: Pagination {
            page,
            per_page,
            total,
            total_pages,
        },
    }))
}

pub fn handle_admin_approve(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Moved>, ApiError> {
    move_job(host, path_i64(req, "id")?, Change::Approve, None)
}

pub fn handle_admin_reprint(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Moved>, ApiError> {
    move_job(host, path_i64(req, "id")?, Change::Reprint, None)
}

pub fn handle_admin_cancel(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Moved>, ApiError> {
    move_job(host, path_i64(req, "id")?, Change::Cancel, None)
}

pub fn handle_admin_pin(
    host: &Host,
    req: &PluginHttpRequest,
    body: PinRequest,
) -> Result<Answer<Moved>, ApiError> {
    let id = path_i64(req, "id")?;
    let target = body.target.as_ref();
    move_job(host, id, Change::Pin { target }, None)
}

pub fn handle_admin_get_job(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Data<JobWithSource>>, ApiError> {
    let id = path_i64(req, "id")?;
    match jobs::fetch_job_source(host, id)? {
        Some(data) => Ok(Answer(Data { data })),
        None => Err(PluginHttpResponse::refuse(404, Refusal::JobNotFound, "Job not found").into()),
    }
}

/// The stations with their printers' health and work, for the staff queue:
/// the deployment-wide ones and, with `contest_id`, the contest's own, whose
/// jobs alone the counts are then of. With a contest the answer also names
/// what waits for nobody: the rooms no station lists, and the queued jobs no
/// online station with a working printer would take.
pub fn handle_admin_stations(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Stations>, ApiError> {
    let contest_id = query_contest(req)?;
    let global = config::load_global_config(host)?.stations;
    let contest = match contest_id {
        Some(id) => config::load_contest_config(host, id)?.stations,
        None => Vec::new(),
    };
    let mut credentials: Vec<(String, &config::StationCredential)> = global
        .iter()
        .map(|s| (format!("global/{}", s.name), s))
        .collect();
    if let Some(id) = contest_id {
        credentials.extend(
            contest
                .iter()
                .map(|s| (format!("contest-{id}/{}", s.name), s)),
        );
    }
    let names: Vec<&str> = credentials.iter().map(|(name, _)| name.as_str()).collect();
    let rows = stations::list_stations(host, &names, contest_id)?;

    let (rooms, unserved_rooms, unserved_jobs) = match contest_id {
        Some(id) => {
            let rooms = stations::contest_rooms(host, id)?;
            let configured: Vec<_> = credentials.iter().map(|(_, s)| *s).collect();
            let unserved_rooms = stations::unserved_rooms(&rooms, &configured);
            let serving: Vec<stations::Serving> = credentials
                .iter()
                .filter(|(_, s)| !s.token.is_empty())
                .filter_map(|(name, s)| {
                    let row = rows.iter().find(|row| row.name == *name && row.online)?;
                    Some(stations::Serving {
                        name: name.clone(),
                        printers: row
                            .printers
                            .iter()
                            .filter(|p| p.state != PrinterState::Error)
                            .map(|p| p.name.clone())
                            .collect(),
                        route: auth::RoomRoute::of(s, &[&global, &contest]),
                    })
                })
                .collect();
            let unserved_jobs = stations::unserved_jobs(host, id, &serving)?;
            (rooms, Some(unserved_rooms), unserved_jobs)
        }
        None => (Vec::new(), None, Vec::new()),
    };

    let work = stations::printer_work(host, contest_id)?;
    let data = rows
        .into_iter()
        .map(|row| {
            let listed = credentials
                .iter()
                .find(|(name, _)| *name == row.name)
                .map(|(_, s)| s.rooms.clone())
                .unwrap_or_default();
            let empty_rooms = match contest_id {
                Some(_) => stations::empty_rooms(&listed, &rooms),
                None => Vec::new(),
            };
            models::StationView {
                empty_rooms,
                ..models::station_view(row, listed, &work)
            }
        })
        .collect();
    let counts = stations::job_counts(host, contest_id)?;
    Ok(Answer(Stations {
        data,
        pending_jobs: counts.pending,
        approval_jobs: counts.approval,
        failed_jobs: counts.failed,
        unserved_jobs,
        rooms,
        unserved_rooms,
    }))
}

pub fn handle_station_heartbeat(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<CheckedIn>, ApiError> {
    let station = auth::authenticate_station(host, req)?;
    let body: HeartbeatRequest = parse_body(req)?;
    stations::heartbeat(host, &station.name, &body)?;
    let void = jobs::void_claims(host, &station.name, &body.holding)?;
    Ok(Answer(CheckedIn {
        station: station.name,
        void,
    }))
}

/// Contest configs read once each while a request is answered.
type ConfigCache = std::collections::HashMap<i32, config::PrintConfig>;

fn cached_config<'a>(
    host: &Host,
    cache: &'a mut ConfigCache,
    contest_id: i32,
) -> Result<&'a config::PrintConfig, SdkError> {
    use std::collections::hash_map::Entry;
    Ok(match cache.entry(contest_id) {
        Entry::Occupied(entry) => entry.into_mut(),
        Entry::Vacant(entry) => entry.insert(config::load_contest_config(host, contest_id)?),
    })
}

/// Leave to each contest's own stations the rooms they list, when `station`
/// prints whatever room no station names.
fn respect_contest_rooms(
    host: &Host,
    station: &mut auth::StationAuth,
    contests: impl IntoIterator<Item = i32>,
    cache: &mut ConfigCache,
) -> Result<(), SdkError> {
    for contest_id in contests {
        let config = cached_config(host, cache, contest_id)?;
        let rooms = auth::listed_rooms(&[&config.stations]);
        station.route.contests.push((contest_id, rooms));
    }
    Ok(())
}

/// Whether `station` prints for every contest, in the rooms no station names.
fn serves_unnamed_rooms_everywhere(station: &auth::StationAuth) -> bool {
    station.contest_filter.is_none() && station.route.own.is_empty()
}

pub fn handle_station_jobs(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Data<Vec<StationJob>>>, ApiError> {
    let mut auth = auth::authenticate_station(host, req)?;
    let printers: Vec<String> = req
        .query
        .get("printers")
        .and_then(|raw| serde_json::from_str(raw).ok())
        .ok_or_else(|| {
            PluginHttpResponse::refuse(
                400,
                Refusal::InvalidPrinters,
                "`printers` must be a JSON array naming the printers free to take a job",
            )
        })?;
    if printers.is_empty() {
        return Ok(Answer(Data { data: Vec::new() }));
    }
    let limit = req
        .query
        .get("limit")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(20);
    let mut configs = ConfigCache::new();
    if serves_unnamed_rooms_everywhere(&auth) {
        let contests = jobs::waiting_contests(host)?;
        respect_contest_rooms(host, &mut auth, contests, &mut configs)?;
    }
    let mut jobs = jobs::list_station_jobs(
        host,
        &auth.name,
        &printers,
        &auth.route,
        auth.contest_filter,
        limit,
    )?;
    // Each job carries its contest's banner (Printing > Header banner text).
    for job in &mut jobs {
        if let Some(contest_id) = job.contest_id {
            let banner = cached_config(host, &mut configs, contest_id)?.banner.trim();
            job.banner = Some(banner.to_string()).filter(|b| !b.is_empty());
        }
    }
    Ok(Answer(Data { data: jobs }))
}

pub fn handle_station_claim(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Claimed>, ApiError> {
    let mut station = auth::authenticate_station(host, req)?;
    let id = path_i64(req, "id")?;
    let body: ClaimRequest = parse_body(req)?;
    if serves_unnamed_rooms_everywhere(&station)
        && let Some((_, Some(contest_id))) = jobs::job_owner(host, id, None)?
    {
        respect_contest_rooms(host, &mut station, [contest_id], &mut ConfigCache::new())?;
    }
    let claim_id = jobs::new_claim_id(host)?;
    let change = Change::Claim {
        station: &station.name,
        printer: &body.printer,
        route: &station.route,
        claim_id: &claim_id,
    };
    move_job(host, id, change, station.contest_filter)?;
    Ok(Answer(Claimed { ok: true, claim_id }))
}

pub fn handle_station_status(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Moved>, ApiError> {
    let station = auth::authenticate_station(host, req)?;
    let id = path_i64(req, "id")?;
    let body: StatusRequest = parse_body(req)?;
    let change = Change::Report {
        claim_id: &body.claim_id,
        report: body.status,
        pages: body.pages,
        error: body.error.as_deref(),
        may_be_printed: body.may_be_printed,
    };
    move_job(host, id, change, station.contest_filter)
}

#[cfg(test)]
mod tests {
    use super::*;
    use broccoli_server_sdk::api::RouteAnswer;
    use serde_json::json;
    use std::collections::HashMap;

    #[test]
    fn the_frontend_contract_is_current() {
        broccoli_server_sdk::testing::Contract::new()
            .route("api_print_submission", handle_print_submission)
            .route_with_body("api_print_arbitrary", handle_print_arbitrary)
            .route("api_contest_settings", handle_contest_settings)
            .route("api_my_jobs", handle_my_jobs)
            .route("api_contest_summary", handle_contest_summary)
            .route("api_admin_list_jobs", handle_admin_list_jobs)
            .route("api_admin_get_job", handle_admin_get_job)
            .route("api_admin_approve", handle_admin_approve)
            .route("api_admin_reprint", handle_admin_reprint)
            .route("api_admin_cancel", handle_admin_cancel)
            .route_with_body("api_admin_pin", handle_admin_pin)
            .route("api_admin_stations", handle_admin_stations)
            .not_for_the_frontend("api_station_heartbeat")
            .not_for_the_frontend("api_station_jobs")
            .not_for_the_frontend("api_station_claim")
            .not_for_the_frontend("api_station_status")
            .limit("AHEAD_MAX", models::AHEAD_MAX as usize)
            .check();
    }

    fn request() -> PluginHttpRequest {
        PluginHttpRequest {
            method: "GET".into(),
            path: String::new(),
            params: HashMap::new(),
            query: HashMap::new(),
            headers: HashMap::new(),
            body: None,
            auth: None,
            contest: None,
            problem_id: None,
            viewer: None,
        }
    }

    fn with_user(mut req: PluginHttpRequest, user_id: i32) -> PluginHttpRequest {
        req.auth = Some(PluginHttpAuth {
            user_id,
            username: format!("user{user_id}"),
            roles: vec![],
            permissions: vec![],
        });
        req
    }

    #[test]
    fn sanitize_filename_strips_paths_and_defaults() {
        assert_eq!(sanitize_filename("../../etc/passwd", "x.txt"), "passwd");
        assert_eq!(sanitize_filename("a\\b\\main.cpp", "x.txt"), "main.cpp");
        assert_eq!(sanitize_filename("   ", "print.txt"), "print.txt");
        assert_eq!(sanitize_filename("ok.py", "x.txt"), "ok.py");
    }

    #[test]
    fn my_jobs_requires_login() {
        let host = Host::mock();
        let err = handle_my_jobs(&host, &request()).unwrap_err();
        assert_eq!(err.into_response().status, 403);
    }

    #[test]
    fn my_jobs_returns_data_for_logged_in_user() {
        let host = Host::mock();
        host.db.queue_query_result(json!([
            { "id": 1, "user_id": 10, "username": "user10", "language": "cpp", "filename": "a.cpp", "status": "pending" }
        ]));
        let resp = handle_my_jobs(&host, &with_user(request(), 10))
            .and_then(RouteAnswer::into_response)
            .unwrap();
        assert_eq!(resp.status, 200);
        assert!(resp.body.unwrap()["data"].is_array());
    }

    #[test]
    fn arbitrary_print_rejects_empty_source() {
        let host = Host::mock();
        let mut req = with_user(request(), 10);
        req.body = Some(json!({ "filename": "a.txt", "source": "   " }));
        let err = print_arbitrary(&host, &req).unwrap_err();
        assert_eq!(err.into_response().status, 400);
    }

    /// A pasted-code print on contest 5's route, by a registered contestant
    /// or not.
    fn arbitrary_request(
        user_id: i32,
        participant: bool,
        body: serde_json::Value,
    ) -> PluginHttpRequest {
        let mut req = with_user(request(), user_id);
        req.contest = Some(broccoli_server_sdk::types::RouteContest {
            id: 5,
            contest_type: Some("icpc".into()),
            is_public: true,
            phase: broccoli_server_sdk::types::ContestPhase::Running,
            participant,
            broadcast: None,
            results_held: None,
            results_hold: None,
        });
        req.body = Some(body);
        req
    }

    /// [`handle_print_arbitrary`] as the route runs it.
    fn print_arbitrary(
        host: &Host,
        req: &PluginHttpRequest,
    ) -> Result<PluginHttpResponse, ApiError> {
        handle_print_arbitrary(host, req, parse_body(req)?)?.into_response()
    }

    fn scratch() -> serde_json::Value {
        json!({ "filename": "scratch.py", "language": "python3", "source": "print(1)\n" })
    }

    #[test]
    fn contest_settings_say_whether_printing_is_on() {
        let host = Host::mock();
        let req = arbitrary_request(10, true, json!({}));
        let read = |host: &Host| {
            serde_json::to_value(handle_contest_settings(host, &req).unwrap().0).unwrap()
        };
        assert_eq!(
            read(&host),
            json!({ "enabled": false, "allow_arbitrary": false })
        );
        host.config.seed(
            "contest",
            "5",
            config::NAMESPACE,
            json!({ "enabled": true, "allow_arbitrary": true }),
        );
        assert_eq!(
            read(&host),
            json!({ "enabled": true, "allow_arbitrary": true })
        );
    }

    #[test]
    fn arbitrary_print_is_off_unless_the_contest_allows_it() {
        let host = Host::mock();
        host.config.seed(
            "contest",
            "5",
            config::NAMESPACE,
            json!({ "enabled": true }),
        );
        let err = print_arbitrary(&host, &arbitrary_request(10, true, scratch())).unwrap_err();
        assert_eq!(err.into_response().status, 403);
        assert!(host.db.executions().is_empty());
    }

    #[test]
    fn arbitrary_print_is_for_contest_participants_only() {
        let host = Host::mock();
        host.config.seed(
            "contest",
            "5",
            config::NAMESPACE,
            json!({ "enabled": true, "allow_arbitrary": true }),
        );
        let err = print_arbitrary(&host, &arbitrary_request(10, false, scratch())).unwrap_err();
        assert_eq!(err.into_response().status, 403);
        assert!(host.db.executions().is_empty());
    }

    #[test]
    fn arbitrary_print_takes_a_job_from_the_quota_then_queues_it() {
        let host = Host::mock();
        host.config.seed(
            "contest",
            "5",
            config::NAMESPACE,
            json!({ "enabled": true, "allow_arbitrary": true, "max_jobs_per_user": 3 }),
        );
        host.db.queue_execute_result(1); // quota claimed
        host.db.queue_execute_result(1); // job inserted
        let resp = print_arbitrary(&host, &arbitrary_request(10, true, scratch())).unwrap();
        assert_eq!(resp.status, 201);
        let execs = host.db.executions();
        assert!(
            execs[0].sql.starts_with("INSERT INTO print_quota"),
            "{}",
            execs[0].sql
        );
        assert!(
            execs[1].sql.starts_with("INSERT INTO print_job"),
            "{}",
            execs[1].sql
        );
        // The queue's staff hear of it on the site; no contestant does.
        let published = host.live.published();
        assert_eq!(published.len(), 1);
        assert_eq!(published[0].contest_id, None);
        assert_eq!(published[0].name, JOBS_TOPIC);
        assert_eq!(published[0].audience, queue_staff().1);
    }

    /// Before the start a contestant's print names no problem: the label
    /// lookup never runs, so the job reveals nothing about which problems
    /// the contest holds.
    #[test]
    fn arbitrary_print_before_the_start_reads_no_problem_label() {
        let host = Host::mock();
        host.config.seed(
            "contest",
            "5",
            config::NAMESPACE,
            json!({ "enabled": true, "allow_arbitrary": true, "max_jobs_per_user": 3 }),
        );
        host.db.queue_execute_result(1); // quota claimed
        host.db.queue_execute_result(1); // job inserted
        let mut body = scratch();
        body["problem_id"] = json!(42);
        let mut req = arbitrary_request(10, true, body);
        if let Some(contest) = req.contest.as_mut() {
            contest.phase = broccoli_server_sdk::types::ContestPhase::Upcoming;
        }
        let resp = print_arbitrary(&host, &req).unwrap();
        assert_eq!(resp.status, 201);
        assert!(
            host.db
                .queries()
                .iter()
                .all(|q| !q.sql.contains("contest_problem")),
            "{:?}",
            host.db.queries()
        );
    }

    #[test]
    fn arbitrary_print_past_the_quota_is_refused_and_queues_nothing() {
        let host = Host::mock();
        host.config.seed(
            "contest",
            "5",
            config::NAMESPACE,
            json!({ "enabled": true, "allow_arbitrary": true }),
        );
        host.db.queue_execute_result(0); // quota exhausted
        let err = print_arbitrary(&host, &arbitrary_request(10, true, scratch())).unwrap_err();
        assert_eq!(err.into_response().status, 429);
        assert_eq!(host.db.executions().len(), 1);
    }

    #[test]
    fn station_endpoints_require_token() {
        let host = Host::mock();
        let err = handle_station_jobs(&host, &request()).unwrap_err();
        assert_eq!(err.into_response().status, 403);
    }

    #[test]
    fn station_status_rejects_invalid_status() {
        let host = Host::mock();
        host.config.seed(
            "plugin",
            "",
            config::NAMESPACE,
            json!({ "stations": [{ "name": "hall", "token": "G" }] }),
        );
        let mut req = request();
        req.headers
            .insert("authorization".into(), "PrintStation G".into());
        req.params.insert("id".into(), "5".into());
        req.body = Some(json!({ "claim_id": "c1", "status": "pending" }));
        let err = handle_station_status(&host, &req).unwrap_err();
        assert_eq!(err.into_response().status, 400);
    }

    #[test]
    fn station_claim_conflict_when_not_updated() {
        let host = Host::mock();
        host.config.seed(
            "plugin",
            "",
            config::NAMESPACE,
            json!({ "stations": [{ "name": "hall", "token": "G" }] }),
        );
        host.db
            .queue_query_result(json!([{ "user_id": 1, "contest_id": 5 }]));
        host.db.queue_query_result(json!([{ "id": "c1" }]));
        host.db.queue_execute_result(0); // claim updates nothing
        host.db.queue_query_result(json!([{ "status": "claimed" }]));
        let mut req = request();
        req.headers
            .insert("authorization".into(), "PrintStation G".into());
        req.params.insert("id".into(), "5".into());
        req.body = Some(json!({ "printer": "main" }));
        let err = handle_station_claim(&host, &req)
            .unwrap_err()
            .into_response();
        assert_eq!(err.status, 409);
        let message = err.body.unwrap()["message"].as_str().unwrap().to_string();
        assert_eq!(
            message,
            "A claimed job cannot be claimed onto printer 'main'"
        );
    }

    fn station_request(id: i64, body: serde_json::Value) -> (Host, PluginHttpRequest) {
        let host = Host::mock();
        host.config.seed(
            "plugin",
            "",
            config::NAMESPACE,
            json!({ "stations": [{ "name": "hall", "token": "G" }] }),
        );
        let mut req = request();
        req.headers
            .insert("authorization".into(), "PrintStation G".into());
        req.params.insert("id".into(), id.to_string());
        req.body = Some(body);
        (host, req)
    }

    /// The contest's Printing > Header banner reaches the station with each
    /// of its jobs, so the printout carries it.
    #[test]
    fn each_job_carries_its_contests_banner_to_the_station() {
        let (host, mut req) = station_request(0, json!({}));
        req.body = None;
        req.query.insert("printers".into(), r#"["main"]"#.into());
        host.db.queue_query_result(json!([{ "contest_id": 5 }]));
        host.config.seed(
            "contest",
            "5",
            config::NAMESPACE,
            json!({ "banner": " Regionals 2026 " }),
        );
        host.db.queue_query_result(json!([
            { "id": 1, "contest_id": 5, "username": "a", "language": "cpp",
              "filename": "a.cpp", "source": "x" },
            { "id": 2, "contest_id": 6, "username": "b", "language": "cpp",
              "filename": "b.cpp", "source": "y" },
            { "id": 3, "contest_id": 5, "username": "c", "language": "cpp",
              "filename": "c.cpp", "source": "z" },
        ]));
        let body = serde_json::to_value(handle_station_jobs(&host, &req).unwrap().0).unwrap();
        let banners: Vec<_> = body["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|j| j["banner"].clone())
            .collect();
        assert_eq!(
            banners,
            [
                json!("Regionals 2026"),
                json!(null),
                json!("Regionals 2026")
            ]
        );
    }

    #[test]
    fn a_claim_records_the_authenticated_station_not_the_body() {
        let (host, req) = station_request(5, json!({ "station": "impostor", "printer": "main" }));
        host.db
            .queue_query_result(json!([{ "user_id": 1, "contest_id": 5 }]));
        host.db.queue_query_result(json!([{ "id": "c1" }]));
        host.db.queue_execute_result(1);
        assert_eq!(handle_station_claim(&host, &req).unwrap().0.claim_id, "c1");
        let sql = &host.db.executions()[0].sql;
        assert!(sql.contains("claimed_by = $"), "{sql}");
        assert!(!sql.contains("impostor"));
    }

    /// A listing that names no free printers is refused, so a station never
    /// polls for work it could not place.
    #[test]
    fn a_listing_names_the_free_printers() {
        for printers in [None, Some("main"), Some(r#"{"name":"main"}"#)] {
            let (host, mut req) = station_request(0, json!({}));
            if let Some(printers) = printers {
                req.query.insert("printers".into(), printers.into());
            }
            let err = handle_station_jobs(&host, &req).unwrap_err();
            assert_eq!(err.into_response().status, 400, "{printers:?}");
        }
        let (host, mut req) = station_request(0, json!({}));
        req.query.insert("printers".into(), "[]".into());
        assert!(handle_station_jobs(&host, &req).unwrap().0.data.is_empty());
    }

    #[test]
    fn a_disallowed_move_is_a_conflict_and_a_missing_job_is_not_found() {
        let mut req = request();
        req.params.insert("id".into(), "9".into());

        let host = Host::mock();
        host.db.queue_execute_result(0);
        host.db
            .queue_query_result(json!([{ "status": "pending_approval" }]));
        let err = handle_admin_reprint(&host, &req).unwrap_err();
        assert_eq!(err.into_response().status, 409);

        let host = Host::mock();
        host.db.queue_execute_result(0);
        let err = handle_admin_reprint(&host, &req).unwrap_err();
        assert_eq!(err.into_response().status, 404);
    }

    #[test]
    fn admin_list_rejects_an_unknown_status_filter() {
        let host = Host::mock();
        let mut req = request();
        req.query.insert("status".into(), "bogus".into());
        let err = handle_admin_list_jobs(&host, &req).unwrap_err();
        assert_eq!(err.into_response().status, 400);
    }

    #[test]
    fn a_contest_filter_that_is_no_number_is_refused_not_read_as_every_contest() {
        let host = Host::mock();
        let mut req = request();
        req.query.insert("contest_id".into(), "NaN".into());
        let err = handle_admin_list_jobs(&host, &req).unwrap_err();
        assert_eq!(err.into_response().status, 400);
        let err = handle_admin_stations(&host, &req).unwrap_err();
        assert_eq!(err.into_response().status, 400);
        assert!(host.db.queries().is_empty());
    }

    #[test]
    fn a_moved_job_is_told_to_its_author_and_the_queue_staff_alone() {
        let staff = (
            None,
            LiveAudience::Permission {
                permission: "contest:assist".into(),
            },
        );
        assert_eq!(
            job_hearers(10, Some(3)),
            [(Some(3), LiveAudience::User { user_id: 10 }), staff.clone()]
        );
        assert_eq!(
            job_hearers(10, None),
            [(None, LiveAudience::User { user_id: 10 }), staff]
        );
    }
}
