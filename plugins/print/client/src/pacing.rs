//! When each printer takes the next job, decided from what the operating
//! system says about it and from the jobs the station sent it.
//!
//! In normal running nothing waits: a printer takes a job whenever fewer than
//! [`MAX_WAITING`] of the station's jobs still wait in its queue, so the
//! printer that empties its queue first takes the next job and the load
//! follows each printer's real speed. A printer backs off only when it is in
//! trouble: the system reports it jammed, out of paper, offline or stopped,
//! or its oldest job makes no progress for [`stall_after`]. It then leaves
//! rotation at once; once the trouble has lasted [`RETURN_AFTER`], the jobs
//! still waiting in its queue are cancelled there and handed back, so another
//! printer prints them. When it reports ready again it rests for the cooling
//! pause before it takes work, which gives an overheated printer time to
//! recover. A printer that would not take a job ([`Pacer::fault`]) is in error
//! for the same pause whatever the system says of it, then is tried again. The
//! clock is passed in, so every decision is a pure function of
//! what the station has seen.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::health::{Probe, State};

/// The station's jobs one printer may hold waiting in its queue: one
/// printing and one ready behind it, so it never idles between jobs and never
/// holds a stack that a jam would trap.
pub const MAX_WAITING: usize = 2;

/// How long trouble lasts before the printer's waiting jobs go elsewhere: a
/// door opened to clear a jam or a tray refilled at once keeps its jobs.
pub const RETURN_AFTER: Duration = Duration::from_secs(30);

/// How long a printer with jobs waiting may show no progress before it counts
/// as stuck: two minutes, plus fifteen seconds a page of the oldest job, so a
/// slow printer on a long listing is never mistaken for a stuck one.
pub fn stall_after(pages: u32) -> Duration {
    Duration::from_secs(120 + 15 * u64::from(pages))
}

/// How long CUPS may be opening the connection to a printer before that is
/// trouble: it says so at the start of every job to a network printer.
pub const CONNECT_GRACE: Duration = Duration::from_secs(30);

/// One claim the station holds. A job sent again by staff is claimed anew, so
/// a claim, never a job, is what a report is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    /// The server the job came from, as `ServerCfg::key` names it.
    pub server: String,
    pub job_id: i64,
    pub claim_id: String,
}

/// A job the station sent to the printer that has not left its queue yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    pub claim: Claim,
    /// The job's id in the system's queue.
    pub os_job: String,
    pub pages: u32,
    /// The claim is void: the job is only waiting to be taken off the queue,
    /// and nothing is reported about it.
    #[serde(default)]
    pub void: bool,
}

/// Whether the printer takes work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rotation {
    In,
    /// In trouble since `since`, for `reason`.
    Out {
        since: Instant,
        reason: String,
    },
    /// Ready again, resting until `until`.
    Cooling {
        until: Instant,
    },
}

/// What the station must do after a printer's reading.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Actions {
    /// Jobs that left the queue: printed, unless the system says otherwise.
    pub left: Vec<Waiting>,
    /// Jobs to cancel in the system's queue and hand back to their server,
    /// with the reason to give. A void job is nobody's to hand back: it stays
    /// in [`Pacer::waiting`] until it is off the queue.
    pub returned: Vec<(Waiting, String)>,
}

/// Why a printer would not take a job, and until when it rests.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Fault {
    reason: String,
    until: Instant,
}

/// One printer's pacing.
#[derive(Debug, Clone)]
pub struct Pacer {
    pub cooldown: Duration,
    pub rotation: Rotation,
    pub waiting: Vec<Waiting>,
    /// When the printer last showed progress: a job of ours left its queue,
    /// or it took one while empty.
    pub progress_at: Instant,
    /// The jobs waiting in its queue, as the system last counted them.
    pub os_queue: Option<usize>,
    pub state: State,
    pub reason: Option<String>,
    fault: Option<Fault>,
    connecting_since: Option<Instant>,
}

impl Pacer {
    pub fn new(now: Instant, cooldown: Duration) -> Self {
        Self {
            cooldown,
            rotation: Rotation::In,
            waiting: Vec::new(),
            progress_at: now,
            os_queue: None,
            state: State::Unknown,
            reason: None,
            fault: None,
            connecting_since: None,
        }
    }

    /// The printer would not take a job, for `reason`. It rests at least as
    /// long as trouble lasts before its jobs go elsewhere, so a print system
    /// that is down is tried now and then and not with every job.
    pub fn fault(&mut self, reason: String, now: Instant) {
        self.state = State::Error;
        self.reason = Some(reason.clone());
        self.fault = Some(Fault {
            reason,
            until: now + self.cooldown.max(RETURN_AFTER),
        });
    }

    /// Takes in a reading made at `now`, and says what to do about it.
    pub fn observe(&mut self, probe: &Probe, now: Instant) -> Actions {
        let mut actions = Actions::default();
        self.os_queue = probe.queued;

        // Jobs no longer in the queue are done with.
        if let Some(ids) = &probe.queued_ids {
            let (gone, still): (Vec<Waiting>, Vec<Waiting>) = std::mem::take(&mut self.waiting)
                .into_iter()
                .partition(|w| !ids.contains(&w.os_job));
            if !gone.is_empty() {
                self.progress_at = now;
            }
            self.waiting = still;
            actions.left = gone;
        }
        if self.waiting.is_empty() {
            self.progress_at = now;
        }

        let stuck = self
            .waiting
            .first()
            .filter(|oldest| now.duration_since(self.progress_at) >= stall_after(oldest.pages))
            .map(|_| "no progress on its oldest job".to_string());
        self.connecting_since = probe
            .connecting
            .then(|| self.connecting_since.unwrap_or(now));
        let unreachable = self
            .connecting_since
            .filter(|since| now.duration_since(*since) >= CONNECT_GRACE)
            .map(|_| "connecting-to-device".to_string());
        let trouble = match probe.state {
            State::Error => Some(probe.reason.clone().unwrap_or_else(|| "error".into())),
            _ => unreachable.or(stuck),
        };
        self.fault = self.fault.take().filter(|fault| now < fault.until);
        self.reason = trouble
            .clone()
            .or_else(|| self.fault.as_ref().map(|fault| fault.reason.clone()));
        self.state = if self.reason.is_some() {
            State::Error
        } else {
            probe.state
        };

        match (&self.rotation, trouble) {
            (Rotation::Out { since, .. }, Some(reason)) => {
                let since = *since;
                if now.duration_since(since) >= RETURN_AFTER {
                    let (void, held): (Vec<Waiting>, Vec<Waiting>) =
                        std::mem::take(&mut self.waiting)
                            .into_iter()
                            .partition(|w| w.void);
                    self.waiting = void;
                    actions.returned = held.into_iter().map(|w| (w, reason.clone())).collect();
                }
                self.rotation = Rotation::Out { since, reason };
            }
            (_, Some(reason)) => {
                self.rotation = Rotation::Out { since: now, reason };
            }
            (Rotation::Out { .. }, None) => {
                self.rotation = Rotation::Cooling {
                    until: now + self.cooldown,
                };
                self.progress_at = now;
            }
            (Rotation::Cooling { until }, None) if now >= *until => {
                self.rotation = Rotation::In;
            }
            (_, None) => {}
        }
        actions
    }

    /// Whether the printer takes another job now.
    pub fn takes_work(&self) -> bool {
        self.rotation == Rotation::In
            && self.fault.is_none()
            && self.waiting.len() < MAX_WAITING
            && self.os_queue.is_none_or(|n| n < MAX_WAITING)
    }

    /// How busy the printer is, to hand the next job to the least busy.
    pub fn load(&self) -> usize {
        self.waiting.len().max(self.os_queue.unwrap_or(0))
    }

    /// Records a job sent to the printer and still in its queue.
    pub fn sent(&mut self, waiting: Waiting, now: Instant) {
        if self.waiting.is_empty() {
            self.progress_at = now;
        }
        self.waiting.push(waiting);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(state: State, queued: &[&str]) -> Probe {
        Probe {
            state,
            reason: (state == State::Error).then(|| "media-jam-error".to_string()),
            queued: Some(queued.len()),
            queued_ids: Some(queued.iter().map(|s| s.to_string()).collect()),
            connecting: false,
        }
    }

    fn job(id: i64, os: &str) -> Waiting {
        Waiting {
            claim: Claim {
                server: "http://judge".into(),
                job_id: id,
                claim_id: format!("c{id}"),
            },
            os_job: os.into(),
            pages: 10,
            void: false,
        }
    }

    const COOL: Duration = Duration::from_secs(60);

    #[test]
    fn a_healthy_printer_takes_work_until_two_jobs_wait_and_never_pauses() {
        let t0 = Instant::now();
        let mut pacer = Pacer::new(t0, COOL);
        pacer.observe(&probe(State::Ready, &[]), t0);
        assert!(pacer.takes_work());
        pacer.sent(job(1, "HP-1"), t0);
        pacer.sent(job(2, "HP-2"), t0);
        pacer.observe(
            &probe(State::Busy, &["HP-1", "HP-2"]),
            t0 + Duration::from_secs(3),
        );
        assert!(!pacer.takes_work(), "two waiting: the printer is fed");

        let actions = pacer.observe(&probe(State::Busy, &["HP-2"]), t0 + Duration::from_secs(40));
        assert_eq!(actions.left, [job(1, "HP-1")]);
        assert!(pacer.takes_work(), "a job printed: take the next at once");
        assert_eq!(pacer.rotation, Rotation::In);
    }

    #[test]
    fn a_jam_takes_the_printer_out_and_hands_its_jobs_back_after_the_grace() {
        let t0 = Instant::now();
        let mut pacer = Pacer::new(t0, COOL);
        pacer.sent(job(1, "HP-1"), t0);
        pacer.sent(job(2, "HP-2"), t0);
        let jam = probe(State::Error, &["HP-1", "HP-2"]);

        let actions = pacer.observe(&jam, t0 + Duration::from_secs(5));
        assert!(
            actions.returned.is_empty(),
            "a jam cleared at once keeps its jobs"
        );
        assert!(!pacer.takes_work());
        assert_eq!(pacer.state, State::Error);

        let actions = pacer.observe(&jam, t0 + Duration::from_secs(5) + RETURN_AFTER);
        let returned: Vec<i64> = actions
            .returned
            .iter()
            .map(|(w, _)| w.claim.job_id)
            .collect();
        assert_eq!(returned, [1, 2]);
        assert_eq!(actions.returned[0].1, "media-jam-error");
        assert!(pacer.waiting.is_empty());
    }

    #[test]
    fn a_recovered_printer_cools_before_it_takes_work_again() {
        let t0 = Instant::now();
        let mut pacer = Pacer::new(t0, COOL);
        pacer.observe(&probe(State::Error, &[]), t0);
        let back = t0 + Duration::from_secs(10);
        pacer.observe(&probe(State::Ready, &[]), back);
        assert!(!pacer.takes_work(), "resting");
        pacer.observe(
            &probe(State::Ready, &[]),
            back + COOL - Duration::from_secs(1),
        );
        assert!(!pacer.takes_work());
        pacer.observe(&probe(State::Ready, &[]), back + COOL);
        assert!(pacer.takes_work());
    }

    #[test]
    fn a_printer_that_shows_no_progress_counts_as_stuck() {
        let t0 = Instant::now();
        let mut pacer = Pacer::new(t0, COOL);
        pacer.sent(job(1, "HP-1"), t0);
        let quiet = probe(State::Busy, &["HP-1"]);
        pacer.observe(&quiet, t0 + stall_after(10) - Duration::from_secs(1));
        assert!(matches!(pacer.rotation, Rotation::In), "slow is not stuck");
        pacer.observe(&quiet, t0 + stall_after(10));
        assert!(matches!(pacer.rotation, Rotation::Out { .. }));
        assert_eq!(pacer.state, State::Error);
    }

    #[test]
    fn a_printer_the_system_cannot_describe_is_always_used() {
        let t0 = Instant::now();
        let mut pacer = Pacer::new(t0, COOL);
        pacer.observe(&Probe::unknown(), t0);
        assert!(pacer.takes_work());
    }

    #[test]
    fn a_printer_that_would_not_take_a_job_is_in_error_until_it_is_tried_again() {
        let t0 = Instant::now();
        for unseen in [Probe::unknown(), probe(State::Ready, &[])] {
            let mut pacer = Pacer::new(t0, COOL);
            pacer.fault("lp: no such printer".into(), t0);
            assert!(!pacer.takes_work(), "the next job goes elsewhere at once");
            pacer.observe(&unseen, t0 + COOL - Duration::from_secs(1));
            assert!(!pacer.takes_work());
            assert_eq!(pacer.state, State::Error);
            assert_eq!(pacer.reason.as_deref(), Some("lp: no such printer"));
            pacer.observe(&unseen, t0 + COOL);
            assert!(pacer.takes_work(), "rested: tried again");
            assert_eq!(pacer.state, unseen.state);
        }
    }

    #[test]
    fn a_fault_rests_the_printer_even_with_no_cooldown_and_keeps_its_queue() {
        let t0 = Instant::now();
        let mut pacer = Pacer::new(t0, Duration::ZERO);
        pacer.sent(job(1, "HP-1"), t0);
        pacer.fault("lp failed".into(), t0);
        let now = t0 + RETURN_AFTER - Duration::from_secs(1);
        let actions = pacer.observe(&probe(State::Busy, &["HP-1"]), now);
        assert!(!pacer.takes_work());
        assert_eq!(actions, Actions::default(), "a job in the queue may print");
    }

    #[test]
    fn connecting_to_a_printer_is_trouble_only_once_it_lasts() {
        let t0 = Instant::now();
        let mut pacer = Pacer::new(t0, COOL);
        let connecting = Probe {
            connecting: true,
            ..probe(State::Busy, &[])
        };
        pacer.observe(&connecting, t0);
        pacer.observe(&connecting, t0 + CONNECT_GRACE - Duration::from_secs(1));
        assert!(pacer.takes_work(), "every network print starts this way");
        pacer.observe(&probe(State::Busy, &[]), t0 + CONNECT_GRACE);
        pacer.observe(&connecting, t0 + CONNECT_GRACE);
        assert!(pacer.takes_work(), "a new connection starts a new count");
        pacer.observe(&connecting, t0 + 2 * CONNECT_GRACE);
        assert!(!pacer.takes_work());
        assert_eq!(pacer.reason.as_deref(), Some("connecting-to-device"));
    }

    #[test]
    fn a_queue_the_system_only_counts_still_limits_what_waits() {
        let t0 = Instant::now();
        let mut pacer = Pacer::new(t0, COOL);
        let counted = Probe {
            state: State::Busy,
            reason: None,
            queued_ids: None,
            queued: Some(2),
            connecting: false,
        };
        pacer.observe(&counted, t0);
        assert!(!pacer.takes_work());
        assert_eq!(pacer.load(), 2);
    }
}
