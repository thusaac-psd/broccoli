//! The station: which jobs it holds, on which printer, and what it owes each
//! server about them. Every tick it reads the printers, checks in, sends the
//! reports it owes, and gives each free printer a job. The server's atomic
//! claim serializes stations, and each printer's pacing (`pacing`) decides
//! when it takes the next job.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::api::{ClaimOutcome, Failure, Holding, Job, Report, Status, Upstream};
use crate::config::{Config, PrinterCfg};
use crate::health::{PrinterHealth, Probe};
use crate::pacing::{Claim, Pacer, Rotation, Waiting};
use crate::print::{Outcome, Spooler};
use crate::sending::{Sent, send};
use crate::state::{Saved, SavedJob, SavedTaken, Store};

/// A claimed job being rendered or handed to its printer.
struct Taken {
    claim: Claim,
    printer: usize,
    /// Set once the claim is void, so the thread sending it stops in time.
    void: Arc<AtomicBool>,
    /// Set, and saved, right before the job goes to the print system.
    handed: Arc<AtomicBool>,
}

type Results = (Sender<(Claim, Sent)>, Receiver<(Claim, Sent)>);

pub struct Station {
    cfg: Arc<Config>,
    /// Each server under the name claims know it by (`ServerCfg::key`).
    servers: Vec<(String, Arc<dyn Upstream>)>,
    spooler: Arc<dyn Spooler>,
    /// Shared with the sending threads, which record there that a job is about
    /// to reach its printer.
    store: Arc<Mutex<Store>>,
    /// One per printer of the config, in its order.
    pacers: Vec<Pacer>,
    taken: Vec<Taken>,
    /// Final reports no server has taken yet, oldest first.
    reports: Vec<Report>,
    /// Jobs a print system gave up on once: the second time it is the job.
    aborted: HashSet<(String, i64)>,
    /// What the sending threads answer.
    results: Results,
}

/// Whether `printer` may take `job`: the server pins a job to a printer by the
/// name a station's heartbeat lists, and claims it onto that printer only.
fn printer_matches(printer: &PrinterCfg, job: &Job) -> bool {
    job.target_printer
        .as_deref()
        .is_none_or(|target| target == printer.name)
}

fn done(claim: Claim, pages: u32) -> Report {
    Report {
        claim,
        status: Status::Done,
        pages: Some(pages),
        error: None,
        may_be_printed: false,
    }
}

fn returned(claim: Claim, why: String) -> Report {
    Report {
        claim,
        status: Status::Returned,
        pages: None,
        error: Some(why),
        may_be_printed: false,
    }
}

fn failed(claim: Claim, why: String) -> Report {
    Report {
        claim,
        status: Status::Failed,
        pages: None,
        error: Some(why),
        may_be_printed: false,
    }
}

/// Failed with a copy that may be, or may still come, on paper.
fn maybe_printed(claim: Claim, why: String) -> Report {
    Report {
        may_be_printed: true,
        ..failed(claim, why)
    }
}

impl Station {
    /// A station that takes up what its last run left in `store`.
    pub fn new(
        cfg: Config,
        servers: Vec<(String, Arc<dyn Upstream>)>,
        spooler: Arc<dyn Spooler>,
        mut store: Store,
        now: Instant,
    ) -> Self {
        let cooldown = Duration::from_secs(cfg.cooldown_secs);
        let saved = store.load();
        let mut station = Self {
            pacers: cfg
                .printers
                .iter()
                .map(|_| Pacer::new(now, cooldown))
                .collect(),
            cfg: Arc::new(cfg),
            servers,
            spooler,
            store: Arc::new(Mutex::new(store)),
            taken: Vec::new(),
            reports: Vec::new(),
            aborted: HashSet::new(),
            results: channel(),
        };
        station.restore(saved, now);
        station
    }

    fn restore(&mut self, saved: Saved, now: Instant) {
        self.reports = saved.reports;
        for SavedTaken { claim, handed } in saved.taken {
            self.reports.push(if handed {
                let why = "the station stopped while the job was going to its printer: check the \
                           printer before reprinting";
                maybe_printed(claim, why.to_string())
            } else {
                let why = "the station restarted before the job reached a printer";
                returned(claim, why.to_string())
            });
        }
        for SavedJob { printer, job } in saved.queued {
            match self.cfg.printers.iter().position(|p| p.name == printer) {
                Some(i) => self.pacers[i].sent(job, now),
                None if job.void => {}
                None => {
                    let why = format!(
                        "printer '{printer}' was taken out of the station's config with this job \
                         in its queue: check it before reprinting"
                    );
                    self.reports.push(maybe_printed(job.claim, why));
                }
            }
        }
        self.reports.retain(|report| {
            let known = self
                .servers
                .iter()
                .any(|(key, _)| *key == report.claim.server);
            if !known {
                eprintln!(
                    "  ! job #{} is from {}, which the config no longer names: it stays as that \
                     server last heard",
                    report.claim.job_id, report.claim.server
                );
            }
            known
        });
    }

    /// One round: read the printers, then for each server check in, send what
    /// it is owed and take new work.
    pub fn tick(&mut self, now: Instant) {
        while let Ok((claim, sent)) = self.results.1.try_recv() {
            self.settle(claim, sent, now);
        }
        let health = self.observe(now);
        self.save();

        // Each printer takes at most one new job a tick, from the first server
        // that has one for it; the least busy printer picks first.
        let mut free: Vec<usize> = (0..self.pacers.len())
            .filter(|&i| self.pacers[i].takes_work() && self.taken.iter().all(|t| t.printer != i))
            .collect();
        free.sort_by_key(|&i| self.pacers[i].load());

        for server in 0..self.servers.len() {
            let (key, upstream) = self.servers[server].clone();
            match upstream.heartbeat(&health, &self.holding(&key)) {
                Ok(beat) => {
                    for job_id in beat.void {
                        self.void(&key, job_id);
                    }
                }
                Err(e) => {
                    eprintln!("  ! check-in with {key} failed: {e}");
                    continue;
                }
            }
            if self.deliver_reports(&key, &*upstream) && !free.is_empty() {
                self.take_work(&key, &upstream, &mut free);
            }
        }
        self.save();
    }

    /// Waits up to `limit` for the next tick, taking in what the sending
    /// threads finish so it is saved at once, and stopping early once
    /// `running` is false.
    pub fn wait(&mut self, limit: Duration, running: &AtomicBool) {
        let until = Instant::now() + limit;
        while running.load(Ordering::Relaxed) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            match self
                .results
                .1
                .recv_timeout(left.min(Duration::from_millis(200)))
            {
                Ok((claim, sent)) => {
                    self.settle(claim, sent, Instant::now());
                    self.save();
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Before the station stops: waits for the jobs being sent and reports
    /// them. Whatever stays in a queue is in the state file.
    pub fn finish(&mut self) {
        while !self.taken.is_empty() {
            let Ok((claim, sent)) = self.results.1.recv() else {
                break;
            };
            self.settle(claim, sent, Instant::now());
            self.save();
        }
        for (key, upstream) in self.servers.clone() {
            self.deliver_reports(&key, &*upstream);
        }
        self.save();
    }

    fn save(&mut self) {
        // Read under the lock, so a job handed over meanwhile is not saved as
        // still here.
        let mut store = self.store.lock().unwrap();
        let queued = self
            .cfg
            .printers
            .iter()
            .zip(&self.pacers)
            .flat_map(|(printer, pacer)| {
                pacer.waiting.iter().map(|job| SavedJob {
                    printer: printer.name.clone(),
                    job: job.clone(),
                })
            })
            .collect();
        store.save(Saved {
            taken: self
                .taken
                .iter()
                .map(|t| SavedTaken {
                    claim: t.claim.clone(),
                    handed: t.handed.load(Ordering::Relaxed),
                })
                .collect(),
            queued,
            reports: self.reports.clone(),
        });
    }

    /// The claims of `server` the station holds: being sent, in a queue, or
    /// with a report still owed.
    fn holding(&self, server: &str) -> Vec<Holding> {
        let taken = self
            .taken
            .iter()
            .filter(|t| !t.void.load(Ordering::Relaxed));
        let waiting = self.pacers.iter().flat_map(|p| &p.waiting);
        taken
            .map(|t| &t.claim)
            .chain(waiting.filter(|w| !w.void).map(|w| &w.claim))
            .chain(self.reports.iter().map(|r| &r.claim))
            .filter(|claim| claim.server == server)
            .map(|claim| Holding {
                job_id: claim.job_id,
                claim_id: claim.claim_id.clone(),
            })
            .collect()
    }

    /// The claim on `job_id` is no longer this station's: staff canceled the
    /// job or sent it again. Its copy is stopped, and nothing is reported.
    fn void(&mut self, server: &str, job_id: i64) {
        let is_it = |claim: &Claim| claim.server == server && claim.job_id == job_id;
        self.reports.retain(|r| !is_it(&r.claim));
        for taken in self.taken.iter().filter(|t| is_it(&t.claim)) {
            taken.void.store(true, Ordering::Relaxed);
        }
        for waiting in self.pacers.iter_mut().flat_map(|p| &mut p.waiting) {
            if is_it(&waiting.claim) {
                println!("  ✗ job #{job_id} was withdrawn or sent elsewhere: canceling it");
                waiting.void = true;
            }
        }
        self.cancel_void();
    }

    /// Takes the void jobs off their queues. One that cannot be taken off yet
    /// is tried again every tick until it leaves the queue.
    fn cancel_void(&mut self) {
        let spooler = &self.spooler;
        for pacer in &mut self.pacers {
            pacer
                .waiting
                .retain(|w| !w.void || spooler.cancel(&w.os_job).is_err());
        }
    }

    /// Sends `server` the reports it is owed, once each. Answers whether the
    /// server was reached.
    fn deliver_reports(&mut self, server: &str, upstream: &dyn Upstream) -> bool {
        let mut reached = true;
        self.reports.retain(|report| {
            if report.claim.server != server || !reached {
                return true;
            }
            let id = report.claim.job_id;
            match upstream.report(report) {
                Ok(()) => false,
                Err(Failure::Conflict(_)) => {
                    println!("  · job #{id} is no longer this station's: nothing to report");
                    false
                }
                Err(Failure::Rejected(e)) => {
                    eprintln!("  ! the server refused what became of job #{id}: {e}");
                    false
                }
                Err(Failure::Refused(e)) => {
                    eprintln!("  ! report on job #{id} will be sent again: {e}");
                    true
                }
                Err(Failure::Unreachable(e)) => {
                    eprintln!("  ! report on job #{id} will be sent again: {e}");
                    reached = false;
                    true
                }
            }
        });
        reached
    }

    /// Gives each of the `free` printers a job of `server`, taking the ones
    /// that got one off the list. A claim whose answer is lost is claimed
    /// again when the server next lists the job, as it does for its holder.
    fn take_work(&mut self, server: &str, upstream: &Arc<dyn Upstream>, free: &mut Vec<usize>) {
        let names: Vec<&str> = free
            .iter()
            .map(|&i| self.cfg.printers[i].name.as_str())
            .collect();
        // One for each, and spares for those another station takes first.
        let jobs = match upstream.fetch_jobs(&names, free.len() * 2) {
            Ok(jobs) => jobs,
            Err(e) => {
                eprintln!("  ! no jobs from {server}: {e}");
                return;
            }
        };
        let mut settled: HashSet<i64> = self
            .holding(server)
            .into_iter()
            .map(|held| held.job_id)
            .collect();
        let mut claimed: Vec<(usize, Job, Claim)> = Vec::new();
        let mut reached = true;
        free.retain(|&i| {
            let printer = &self.cfg.printers[i];
            for job in &jobs {
                if !reached || settled.contains(&job.id) || !printer_matches(printer, job) {
                    continue;
                }
                match upstream.claim(job.id, &printer.name) {
                    Ok(ClaimOutcome::Claimed(claim_id)) => {
                        settled.insert(job.id);
                        let claim = Claim {
                            server: server.to_string(),
                            job_id: job.id,
                            claim_id,
                        };
                        claimed.push((i, job.clone(), claim));
                        return false;
                    }
                    Ok(ClaimOutcome::Taken) => {
                        settled.insert(job.id);
                    }
                    Err(e) => {
                        eprintln!("  ! claim of job #{} failed: {e}", job.id);
                        reached = !matches!(e, Failure::Unreachable(_));
                    }
                }
            }
            true
        });

        // Saved before they are sent, so a restart hands them back.
        let flags: Vec<(Arc<AtomicBool>, Arc<AtomicBool>)> =
            claimed.iter().map(|_| Default::default()).collect();
        for ((printer, _, claim), (void, handed)) in claimed.iter().zip(&flags) {
            self.taken.push(Taken {
                claim: claim.clone(),
                printer: *printer,
                void: void.clone(),
                handed: handed.clone(),
            });
        }
        self.save();
        for ((i, job, claim), (void, handed)) in claimed.into_iter().zip(flags) {
            let printer = self.cfg.printers[i].clone();
            println!(
                "  ▶ job #{} ({}, {}) → printer '{}'",
                job.id, job.username, job.filename, printer.name
            );
            let (cfg, upstream) = (self.cfg.clone(), upstream.clone());
            let (spooler, results) = (self.spooler.clone(), self.results.0.clone());
            let store = self.store.clone();
            std::thread::spawn(move || {
                let hand_over = || {
                    if void.load(Ordering::Relaxed) {
                        return false;
                    }
                    let mut store = store.lock().unwrap();
                    handed.store(true, Ordering::Relaxed);
                    store.hand_over(&claim);
                    true
                };
                let sent = catch_unwind(AssertUnwindSafe(|| {
                    send(
                        &*upstream, &*spooler, &cfg, &printer, &job, &claim, &hand_over,
                    )
                }))
                .unwrap_or_else(|_| Sent::Unprintable("render error: it crashed".into()));
                let _ = results.send((claim, sent));
            });
        }
    }

    /// Takes in what became of a claimed job.
    fn settle(&mut self, claim: Claim, sent: Sent, now: Instant) {
        let Some(at) = self.taken.iter().position(|t| t.claim == claim) else {
            return;
        };
        let taken = self.taken.remove(at);
        let void = taken.void.load(Ordering::Relaxed);
        let id = claim.job_id;
        let name = &self.cfg.printers[taken.printer].name;
        let pacer = &mut self.pacers[taken.printer];
        let report = match sent {
            Sent::Queued { os_job, pages } => {
                println!("    → job #{id} queued as {os_job} ({pages} page(s))");
                let waiting = Waiting {
                    claim,
                    os_job,
                    pages,
                    void,
                };
                pacer.sent(waiting, now);
                if void {
                    self.cancel_void();
                }
                return;
            }
            Sent::NotTaken(why) => {
                eprintln!("  ✗ printer '{name}' did not take job #{id}: {why}");
                pacer.fault(why.clone(), now);
                returned(claim, format!("printer '{name}' did not take it: {why}"))
            }
            Sent::MaybePrinted(why) => {
                eprintln!("  ✗ job #{id} may not have printed on '{name}': {why}");
                pacer.fault(why.clone(), now);
                let why = format!(
                    "printing it on '{name}' failed ({why}): check the printer before reprinting"
                );
                maybe_printed(claim, why)
            }
            Sent::Printed { pages } => {
                println!("  ✓ job #{id} printed on '{name}' ({pages} page(s))");
                done(claim, pages)
            }
            Sent::Unprintable(why) => {
                eprintln!("  ✗ job #{id}: {why}");
                failed(claim, why)
            }
            Sent::NotStarted(why) => {
                eprintln!("  ↩ job #{id} not printed: {why}");
                returned(claim, why)
            }
            Sent::Void => {
                println!("  ✗ job #{id} is no longer this station's: not printed");
                return;
            }
        };
        if !void {
            self.reports.push(report);
        }
    }

    /// Reads every printer, settles what its reading says, and answers each
    /// printer's health for the heartbeat.
    fn observe(&mut self, now: Instant) -> Vec<PrinterHealth> {
        self.cancel_void();
        let cfg = self.cfg.clone();
        let spooler = &*self.spooler;
        // At once, since a print system that hangs takes each its whole limit.
        let probes: Vec<Probe> = std::thread::scope(|scope| {
            let asked: Vec<_> = cfg
                .printers
                .iter()
                .map(|printer| scope.spawn(|| spooler.probe(printer)))
                .collect();
            asked
                .into_iter()
                .map(|probe| probe.join().unwrap_or_else(|_| Probe::unknown()))
                .collect()
        });
        for (i, probe) in probes.iter().enumerate() {
            let name = &cfg.printers[i].name;
            let was_out = matches!(self.pacers[i].rotation, Rotation::Out { .. });
            let actions = self.pacers[i].observe(probe, now);
            match &self.pacers[i].rotation {
                Rotation::Out { reason, .. } if !was_out => {
                    eprintln!("  ! printer '{name}' out of rotation: {reason}");
                }
                Rotation::Cooling { .. } if was_out => {
                    println!(
                        "  ✓ printer '{name}' ready again; resting {}s before new work",
                        cfg.cooldown_secs
                    );
                }
                _ => {}
            }
            for waiting in actions.left.into_iter().filter(|w| !w.void) {
                self.left_queue(i, waiting, now);
            }
            for (waiting, reason) in actions.returned {
                let why = format!("printer '{name}' in trouble: {reason}");
                self.hand_back(name, waiting, &why);
            }
        }
        cfg.printers
            .iter()
            .zip(&self.pacers)
            .map(|(printer, pacer)| PrinterHealth {
                name: printer.name.clone(),
                state: pacer.state,
                reason: pacer.reason.clone(),
                os_queue: pacer.os_queue,
            })
            .collect()
    }

    /// A job of ours is no longer in its printer's queue: printed, unless the
    /// system says it was canceled or given up, or still holds it in another
    /// queue, where the station does not follow it.
    fn left_queue(&mut self, printer: usize, waiting: Waiting, now: Instant) {
        let name = &self.cfg.printers[printer].name;
        let id = waiting.claim.job_id;
        let report = match self.spooler.outcome(&waiting.os_job) {
            Outcome::Canceled => {
                eprintln!("  ✗ job #{id} was canceled in the queue of '{name}'");
                let why = format!("canceled in the queue of printer '{name}'");
                failed(waiting.claim, why)
            }
            Outcome::Aborted => {
                eprintln!("  ✗ the print system gave up on job #{id} on '{name}'");
                let why = format!("the print system gave up on it on printer '{name}'");
                let key = (waiting.claim.server.clone(), id);
                if self.aborted.insert(key) {
                    self.pacers[printer].fault("the print system gave up on a job".into(), now);
                    returned(waiting.claim, why)
                } else {
                    failed(waiting.claim, why)
                }
            }
            Outcome::Active => {
                let why = format!("it left the queue of printer '{name}' and has not printed");
                let name = name.clone();
                return self.hand_back(&name, waiting, &why);
            }
            Outcome::Completed | Outcome::Unknown => {
                println!("  ✓ job #{id} printed on '{name}'");
                done(waiting.claim, waiting.pages)
            }
        };
        self.reports.push(report);
    }

    /// Takes a job off the print system, for `why`, so another printer prints
    /// it.
    fn hand_back(&mut self, name: &str, waiting: Waiting, why: &str) {
        let id = waiting.claim.job_id;
        let canceled = self.spooler.cancel(&waiting.os_job);
        let claim = waiting.claim;
        let outcome = match &canceled {
            Ok(()) => Outcome::Canceled,
            Err(_) => self.spooler.outcome(&waiting.os_job),
        };
        let report = match outcome {
            Outcome::Completed => done(claim, waiting.pages),
            Outcome::Canceled | Outcome::Aborted => {
                println!("  ↩ job #{id} handed back from '{name}' for another printer");
                returned(claim, why.to_string())
            }
            // It may yet print, so a second copy is staff's call.
            Outcome::Active | Outcome::Unknown => {
                if let Err(e) = canceled {
                    eprintln!("  ✗ could not take job #{id} off '{name}': {e}");
                }
                maybe_printed(
                    claim,
                    format!(
                        "{why}; the job could not be canceled: check the printer before \
                         reprinting"
                    ),
                )
            }
        };
        self.reports.push(report);
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::api::Beat;
    use crate::health::State;
    use crate::pacing::RETURN_AFTER;
    use crate::print::{SendError, SendResult};
    use crate::state::tests::scratch;

    const SERVER: &str = "http://judge";

    /// A server that hands out `jobs`, checking claim ids as the real one does.
    #[derive(Default)]
    struct Server(Mutex<ServerState>);

    #[derive(Default)]
    struct ServerState {
        /// The test's name, so no two tests share a claim id.
        test: String,
        jobs: Vec<i64>,
        /// The job, the current claim on it, and the printer it is on.
        claims: Vec<(i64, String, String)>,
        claimed: usize,
        reports: Vec<Report>,
        beats: Vec<(Vec<PrinterHealth>, Vec<Holding>)>,
        down: bool,
        /// Claims succeed and their answers are lost.
        lose_claims: bool,
    }

    impl Server {
        fn with(test: &str, jobs: &[i64]) -> Arc<Self> {
            Arc::new(Self(Mutex::new(ServerState {
                test: test.into(),
                jobs: jobs.to_vec(),
                ..ServerState::default()
            })))
        }

        fn edit<T>(&self, change: impl FnOnce(&mut ServerState) -> T) -> T {
            change(&mut self.0.lock().unwrap())
        }

        /// Each final report as `(job, status)`.
        fn ends(&self) -> Vec<(i64, Status)> {
            self.edit(|s| {
                s.reports
                    .iter()
                    .filter(|r| r.status != Status::Printing)
                    .map(|r| (r.claim.job_id, r.status))
                    .collect()
            })
        }

        fn last_report(&self) -> Report {
            self.edit(|s| s.reports.last().unwrap().clone())
        }

        fn printers_of(&self, job: i64) -> Vec<String> {
            self.edit(|s| {
                s.claims
                    .iter()
                    .filter(|c| c.0 == job)
                    .map(|c| c.2.clone())
                    .collect()
            })
        }
    }

    impl ServerState {
        fn reach(&self) -> Result<(), Failure> {
            match self.down {
                true => Err(Failure::Unreachable("no route".into())),
                false => Ok(()),
            }
        }

        fn current(&self, job: i64) -> Option<&str> {
            let last = self.claims.iter().rev().find(|c| c.0 == job)?;
            Some(last.1.as_str())
        }
    }

    impl Upstream for Server {
        fn heartbeat(
            &self,
            printers: &[PrinterHealth],
            holding: &[Holding],
        ) -> Result<Beat, Failure> {
            self.edit(|s| {
                s.reach()?;
                s.beats.push((printers.to_vec(), holding.to_vec()));
                Ok(Beat {
                    station: "global/hall".into(),
                    void: holding
                        .iter()
                        .filter(|h| s.current(h.job_id) != Some(&h.claim_id))
                        .map(|h| h.job_id)
                        .collect(),
                })
            })
        }

        fn fetch_jobs(&self, _: &[&str], limit: usize) -> Result<Vec<Job>, Failure> {
            self.edit(|s| {
                s.reach()?;
                Ok(s.jobs.iter().take(limit).map(|&id| job(id, None)).collect())
            })
        }

        fn claim(&self, job_id: i64, printer: &str) -> Result<ClaimOutcome, Failure> {
            self.edit(|s| {
                s.reach()?;
                s.claimed += 1;
                let id = format!("{}-{}", s.test, s.claimed);
                s.claims.push((job_id, id.clone(), printer.to_string()));
                if s.lose_claims {
                    return Err(Failure::Unreachable("answer lost".into()));
                }
                Ok(ClaimOutcome::Claimed(id))
            })
        }

        fn report(&self, report: &Report) -> Result<(), Failure> {
            self.edit(|s| {
                s.reach()?;
                let job = report.claim.job_id;
                if s.current(job) != Some(&report.claim.claim_id) {
                    return Err(Failure::Conflict("not this claim's".into()));
                }
                match report.status {
                    Status::Returned if !s.jobs.contains(&job) => s.jobs.push(job),
                    Status::Returned => {}
                    _ => s.jobs.retain(|id| *id != job),
                }
                s.reports.push(report.clone());
                Ok(())
            })
        }
    }

    /// A print system whose queues hold what was sent until a test moves it.
    #[derive(Default)]
    struct Printers(Mutex<PrintersState>);

    #[derive(Default)]
    struct PrintersState {
        /// `(printer, os job)` waiting.
        queue: Vec<(String, String)>,
        sent: usize,
        /// Printers whose sends fail.
        broken: Vec<String>,
        /// Printers that fail after they were given the job.
        cut_off: Vec<String>,
        /// The station's config, whose state file each send copies to
        /// `at_send`, as a station killed at that moment leaves it.
        config: Option<PathBuf>,
        at_send: Option<Saved>,
        /// Printers in trouble.
        jammed: Vec<String>,
        outcomes: Vec<(String, Outcome)>,
        stuck: bool,
        canceled: Vec<String>,
        /// Whether the print system answers questions about itself.
        mute: bool,
    }

    impl Printers {
        fn edit<T>(&self, change: impl FnOnce(&mut PrintersState) -> T) -> T {
            change(&mut self.0.lock().unwrap())
        }

        /// The oldest job of `printer` leaves its queue as `outcome`.
        fn leave(&self, printer: &str, outcome: Outcome) {
            self.edit(|p| {
                let at = p.queue.iter().position(|(q, _)| q == printer).unwrap();
                let (_, os_job) = p.queue.remove(at);
                p.outcomes.push((os_job, outcome));
            });
        }
    }

    impl Spooler for Printers {
        fn probe(&self, printer: &PrinterCfg) -> Probe {
            self.edit(|p| {
                if p.mute {
                    return Probe::unknown();
                }
                let ids: Vec<String> = p
                    .queue
                    .iter()
                    .filter(|(q, _)| *q == printer.name)
                    .map(|(_, id)| id.clone())
                    .collect();
                let jammed = p.jammed.contains(&printer.name);
                Probe {
                    state: if jammed { State::Error } else { State::Ready },
                    reason: jammed.then(|| "media-jam".into()),
                    queued: Some(ids.len()),
                    queued_ids: Some(ids),
                    connecting: false,
                }
            })
        }

        fn print(&self, printer: &PrinterCfg, _: &str, pdf: &Path) -> SendResult {
            assert!(pdf.exists());
            self.edit(|p| {
                if p.broken.contains(&printer.name) {
                    return Err(SendError::NotSent("lp: no such printer".into()));
                }
                p.at_send = p.config.as_deref().map(|c| Store::beside(c).load());
                p.sent += 1;
                if p.cut_off.contains(&printer.name) {
                    return Err(SendError::MaybePrinted("it did not finish in 120s".into()));
                }
                let id = format!("{}-{}", printer.name, p.sent);
                p.queue.push((printer.name.clone(), id.clone()));
                Ok(Some(id))
            })
        }

        fn cancel(&self, os_job: &str) -> anyhow::Result<()> {
            self.edit(|p| {
                if p.stuck {
                    anyhow::bail!("cannot cancel");
                }
                p.queue.retain(|(_, id)| id != os_job);
                p.canceled.push(os_job.to_string());
                Ok(())
            })
        }

        fn outcome(&self, os_job: &str) -> Outcome {
            self.edit(|p| {
                p.outcomes
                    .iter()
                    .find(|(id, _)| id == os_job)
                    .map_or(Outcome::Unknown, |(_, outcome)| *outcome)
            })
        }
    }

    fn job(id: i64, target: Option<&str>) -> Job {
        Job {
            id,
            username: "u".into(),
            display_name: None,
            problem_label: None,
            language: "text".into(),
            filename: "a.txt".into(),
            source: "x".into(),
            target_printer: target.map(String::from),
            created_at: None,
            room: None,
            seat: None,
            banner: None,
        }
    }

    fn printer(name: &str) -> PrinterCfg {
        PrinterCfg {
            name: name.into(),
            os_id: None,
            command: None,
        }
    }

    /// A test's station with its clock, server and printers.
    struct Hall {
        dir: PathBuf,
        names: Vec<&'static str>,
        server: Arc<Server>,
        printers: Arc<Printers>,
        station: Station,
        now: Instant,
    }

    impl Hall {
        fn new(test: &str, printers: &[&'static str], jobs: &[i64]) -> Self {
            let dir = scratch(test);
            let (server, spooler) = (Server::with(test, jobs), Arc::<Printers>::default());
            let now = Instant::now();
            Self {
                station: station(&dir, printers, &server, &spooler, now),
                names: printers.to_vec(),
                dir,
                server,
                printers: spooler,
                now,
            }
        }

        /// The station's program stops where it is and starts again.
        fn restart(&mut self) {
            self.station = station(
                &self.dir,
                &self.names,
                &self.server,
                &self.printers,
                self.now,
            );
        }

        /// A tick `secs` later, and everything it sends.
        fn tick(&mut self, secs: u64) {
            self.now += Duration::from_secs(secs);
            self.station.tick(self.now);
            self.arrive();
        }

        fn arrive(&mut self) {
            while !self.station.taken.is_empty() {
                let (claim, sent) = self.station.results.1.recv().unwrap();
                self.station.settle(claim, sent, self.now);
                self.station.save();
            }
        }
    }

    impl Drop for Hall {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn station(
        dir: &Path,
        printers: &[&str],
        server: &Arc<Server>,
        spooler: &Arc<Printers>,
        now: Instant,
    ) -> Station {
        let cfg = Config {
            printers: printers.iter().map(|name| printer(name)).collect(),
            ..Config::default()
        };
        let upstream: Arc<dyn Upstream> = server.clone();
        Station::new(
            cfg,
            vec![(SERVER.into(), upstream)],
            spooler.clone(),
            Store::beside(&dir.join("print-client.toml")),
            now,
        )
    }

    #[test]
    fn a_job_is_done_once_it_leaves_the_queue() {
        let mut hall = Hall::new("done", &["main"], &[1]);
        hall.tick(0);
        hall.tick(3);
        assert_eq!(hall.server.ends(), [], "still in the printer");
        hall.printers.leave("main", Outcome::Completed);
        hall.tick(3);
        assert_eq!(hall.server.ends(), [(1, Status::Done)]);
    }

    /// A dead print system gives jobs back instead of failing one a tick, and
    /// the printer beside it prints them.
    #[test]
    fn a_printer_that_takes_no_job_hands_it_back_and_rests() {
        let mut hall = Hall::new("send", &["bad", "good"], &[1, 2, 3]);
        hall.printers.edit(|p| {
            p.broken.push("bad".into());
        });
        hall.tick(0);
        for _ in 0..4 {
            hall.tick(3);
            while hall.printers.edit(|p| !p.queue.is_empty()) {
                hall.printers.leave("good", Outcome::Completed);
            }
        }
        hall.tick(3);
        let ends = hall.server.ends();
        assert!(ends.iter().all(|(_, s)| *s != Status::Failed), "{ends:?}");
        let returned = ends.iter().filter(|(_, s)| *s == Status::Returned).count();
        assert_eq!(returned, 1, "tried once, then rested: {ends:?}");
        let mut done: Vec<i64> = ends
            .iter()
            .filter(|(_, s)| *s == Status::Done)
            .map(|(id, _)| *id)
            .collect();
        done.sort();
        assert_eq!(done, [1, 2, 3]);
        let bad = hall.server.edit(|s| s.beats.last().unwrap().0[0].clone());
        assert_eq!(bad.state, State::Error);
        assert_eq!(bad.reason.as_deref(), Some("lp: no such printer"));
    }

    #[test]
    fn a_job_canceled_in_the_queue_is_failed_and_an_aborted_one_printed_elsewhere_once() {
        let mut hall = Hall::new("outcome", &["a"], &[1]);
        hall.tick(0);
        hall.printers.leave("a", Outcome::Canceled);
        hall.tick(3);
        assert_eq!(hall.server.ends(), [(1, Status::Failed)]);
        assert!(
            hall.server
                .last_report()
                .error
                .unwrap()
                .contains("canceled")
        );

        let mut hall = Hall::new("aborted", &["a", "b"], &[1]);
        hall.tick(0);
        hall.printers.leave("a", Outcome::Aborted);
        hall.tick(3);
        assert_eq!(hall.server.printers_of(1), ["a", "b"], "not a again");
        hall.printers.leave("b", Outcome::Aborted);
        hall.tick(3);
        assert_eq!(
            hall.server.ends(),
            [(1, Status::Returned), (1, Status::Failed)],
            "two printers gave up on it: it is the job"
        );
    }

    #[test]
    fn a_job_that_printed_while_the_station_was_down_is_reported_and_not_printed_again() {
        let mut hall = Hall::new("restart", &["main"], &[1]);
        hall.tick(0);
        hall.printers.leave("main", Outcome::Completed);
        hall.restart();
        hall.tick(3);
        assert_eq!(hall.server.ends(), [(1, Status::Done)]);
        assert_eq!(hall.printers.edit(|p| p.sent), 1);
    }

    #[test]
    fn a_report_waits_for_its_server_across_an_outage_and_a_restart() {
        let mut hall = Hall::new("outbox", &["main"], &[1]);
        hall.tick(0);
        hall.printers.leave("main", Outcome::Completed);
        hall.server.edit(|s| s.down = true);
        for _ in 0..50 {
            hall.tick(3);
        }
        hall.restart();
        hall.tick(3);
        assert_eq!(hall.server.ends(), []);
        hall.server.edit(|s| s.down = false);
        hall.tick(3);
        assert_eq!(hall.server.ends(), [(1, Status::Done)]);
        let held = hall.server.edit(|s| s.beats.last().unwrap().1.clone());
        assert_eq!(held.len(), 1, "held until the report arrives");
        hall.tick(3);
        let held = hall.server.edit(|s| s.beats.last().unwrap().1.clone());
        assert_eq!(held, []);
    }

    /// A station killed as it sends a job leaves the job marked handed over: it
    /// may be on paper, so staff look before it prints again. One killed before
    /// that hands the job back.
    #[test]
    fn a_job_being_sent_when_the_station_died_is_not_printed_again_by_itself() {
        let mut hall = Hall::new("killed", &["main"], &[1]);
        let config = hall.dir.join("print-client.toml");
        hall.printers.edit(|p| p.config = Some(config.clone()));
        hall.tick(0);
        let mut left = hall.printers.edit(|p| p.at_send.take()).unwrap();
        assert_eq!(left.taken.len(), 1);
        assert!(left.taken[0].handed);

        Store::beside(&config).save(left.clone());
        hall.restart();
        let [report] = &hall.station.reports[..] else {
            panic!("one report");
        };
        assert_eq!(report.status, Status::Failed);
        assert!(report.may_be_printed);
        hall.tick(3);
        assert_eq!(hall.printers.edit(|p| p.sent), 1);

        left.taken[0].handed = false;
        Store::beside(&config).save(left);
        hall.restart();
        assert_eq!(hall.station.reports[0].status, Status::Returned);
    }

    #[test]
    fn a_job_cut_off_while_it_was_sent_is_not_printed_again_by_itself() {
        let mut hall = Hall::new("cut-off", &["a", "b"], &[1]);
        hall.printers.edit(|p| p.cut_off.push("a".into()));
        hall.tick(0);
        for _ in 0..5 {
            hall.tick(3);
        }
        assert_eq!(hall.server.ends(), [(1, Status::Failed)]);
        assert!(hall.server.last_report().may_be_printed);
        assert_eq!(hall.printers.edit(|p| p.sent), 1);
    }

    /// The job was moved to another queue, or the config names another one: it
    /// has not printed, and nothing here would hear of it when it does.
    #[test]
    fn a_job_active_outside_its_printers_queue_is_canceled_and_never_done() {
        let mut hall = Hall::new("moved", &["main"], &[1]);
        hall.tick(0);
        hall.printers.leave("main", Outcome::Active);
        hall.tick(3);
        assert_eq!(hall.printers.edit(|p| p.canceled.clone()), ["main-1"]);
        assert_eq!(hall.server.ends(), [(1, Status::Returned)]);

        let mut hall = Hall::new("moved-stuck", &["main"], &[1]);
        hall.tick(0);
        hall.printers.edit(|p| p.stuck = true);
        hall.printers.leave("main", Outcome::Active);
        hall.tick(3);
        assert_eq!(hall.server.ends(), [(1, Status::Failed)]);
        assert!(hall.server.last_report().may_be_printed);
    }

    /// It must not print once the printer recovers, however late.
    #[test]
    fn a_void_copy_is_canceled_until_it_is_gone_even_on_a_printer_in_trouble() {
        let mut hall = Hall::new("void-jam", &["main"], &[1]);
        hall.tick(0);
        hall.server.edit(|s| {
            s.claims.push((1, "elsewhere".into(), "other".into()));
            s.jobs.clear();
        });
        hall.printers.edit(|p| {
            p.jammed.push("main".into());
            p.stuck = true;
        });
        hall.tick(3);
        hall.tick(RETURN_AFTER.as_secs());
        hall.tick(3);
        hall.printers.edit(|p| p.stuck = false);
        hall.tick(3);
        assert_eq!(hall.printers.edit(|p| p.canceled.clone()), ["main-1"]);
        assert_eq!(hall.server.ends(), []);
    }

    /// Staff send a job again while its first copy waits: that copy is taken
    /// off the queue, and its end says nothing about the second.
    #[test]
    fn a_void_claims_copy_is_canceled_and_never_reported() {
        let mut hall = Hall::new("void", &["main"], &[1]);
        hall.tick(0);
        hall.server.edit(|s| {
            s.claims.push((1, "elsewhere".into(), "other".into()));
            s.jobs.clear();
        });
        hall.printers.edit(|p| p.stuck = true);
        hall.tick(3);
        assert_eq!(hall.printers.edit(|p| p.queue.len()), 1);
        hall.printers.edit(|p| p.stuck = false);
        hall.tick(3);
        assert_eq!(hall.printers.edit(|p| p.canceled.clone()), ["main-1"]);
        hall.tick(3);
        assert_eq!(hall.server.ends(), []);
        let held = hall.server.edit(|s| s.beats.last().unwrap().1.clone());
        assert_eq!(held, []);
    }

    #[test]
    fn a_claim_whose_answer_was_lost_is_made_again() {
        let mut hall = Hall::new("lost", &["main"], &[1]);
        hall.server.edit(|s| s.lose_claims = true);
        hall.tick(0);
        assert_eq!(hall.printers.edit(|p| p.sent), 0);
        hall.server.edit(|s| s.lose_claims = false);
        hall.tick(3);
        hall.printers.leave("main", Outcome::Completed);
        hall.tick(3);
        assert_eq!(hall.server.ends(), [(1, Status::Done)]);
        assert_eq!(hall.server.last_report().claim.claim_id, "lost-2");
    }

    #[test]
    fn a_jam_hands_the_waiting_jobs_to_the_printer_beside_it() {
        let mut hall = Hall::new("jam", &["a", "b"], &[1]);
        hall.tick(0);
        hall.printers.edit(|p| p.jammed.push("a".into()));
        hall.tick(3);
        hall.tick(RETURN_AFTER.as_secs());
        assert_eq!(hall.printers.edit(|p| p.canceled.clone()), ["a-1"]);
        assert_eq!(hall.server.printers_of(1), ["a", "b"]);
    }

    #[test]
    fn a_job_stuck_in_a_jammed_printers_queue_may_still_print() {
        let mut hall = Hall::new("stuck", &["a"], &[1]);
        hall.tick(0);
        hall.printers.edit(|p| {
            p.jammed.push("a".into());
            p.stuck = true;
        });
        hall.tick(3);
        hall.tick(RETURN_AFTER.as_secs());
        let report = hall.server.last_report();
        assert_eq!(report.status, Status::Failed);
        assert!(report.may_be_printed);
    }

    /// The print system that does not answer says nothing about the job.
    #[test]
    fn a_silent_print_system_ends_no_job() {
        let mut hall = Hall::new("mute", &["main"], &[1]);
        hall.tick(0);
        hall.printers.edit(|p| p.mute = true);
        hall.tick(3);
        assert_eq!(hall.server.ends(), []);
    }

    #[test]
    fn a_pinned_job_matches_only_the_printer_of_its_name() {
        let main = PrinterCfg {
            os_id: Some("HP_1".into()),
            ..printer("main")
        };
        assert!(printer_matches(&main, &job(1, None)));
        assert!(printer_matches(&main, &job(1, Some("main"))));
        assert!(!printer_matches(&main, &job(1, Some("HP_1"))));
        assert!(!printer_matches(&main, &job(1, Some("other"))));
    }
}
