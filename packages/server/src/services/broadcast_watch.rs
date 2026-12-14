//! The on-air broadcast sources that need an operator, for the operations
//! alerts (`services::ops_alerts`).
//!
//! Only sources of kind [`ON_AIR_KIND`] count as on air: what a stream
//! shows. A check page, a tablet or a console going quiet is its own
//! person's to notice. A source of any kind that sends the stream itself and
//! reports it off for [`STREAM_OFF_ALERT_AFTER`] counts too, while it still
//! reports: the stream is what the audience sees. The thresholds are longer than the director's live list uses
//! (`handlers::contest::broadcast_sources`), so a reload or a slow read never
//! pages anyone, and only contests from [`WATCH_BEFORE_START`] before their
//! start until their end are watched, so a forgotten test overlay of last
//! week stays quiet. Forgetting a source removes it, and its alert with it.

use std::collections::HashSet;

use chrono::{DateTime, Duration, Utc};
use sea_orm::{ColumnTrait, Condition, ConnectionTrait, DbErr, EntityTrait, QueryFilter};

use crate::entity::{broadcast_source, contest};
use crate::utils::contest::contest_phase;
use crate::utils::soft_delete::SoftDeletable;

/// The source kind that goes on air.
pub const ON_AIR_KIND: &str = "overlay";
/// A source silent this long alerts.
pub const SILENT_ALERT_AFTER: Duration = Duration::seconds(30);
/// A source whose data is this old alerts: it has been behind the feed
/// (more than `BEHIND_AFTER_MS`) for most of this time.
pub const BEHIND_ALERT_MS: i32 = 15_000;
/// A stream reported off this long alerts, so a reconnect that recovers
/// pages no one.
pub const STREAM_OFF_ALERT_AFTER: Duration = Duration::seconds(30);
/// How long before a contest's start its sources are watched.
pub const WATCH_BEFORE_START: Duration = Duration::minutes(30);

/// The on-air sources that need an operator.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OnAir {
    /// Sources silent for [`SILENT_ALERT_AFTER`].
    pub silent: u64,
    /// The contest, when every silent source is in one.
    pub silent_contest: Option<i32>,
    /// Sources reporting, with data at least [`BEHIND_ALERT_MS`] old.
    pub behind: u64,
    /// The contest, when every source behind is in one.
    pub behind_contest: Option<i32>,
    /// Sources still reporting whose stream has been off for
    /// [`STREAM_OFF_ALERT_AFTER`].
    pub not_streaming: u64,
    /// The contest, when every source not streaming is in one.
    pub not_streaming_contest: Option<i32>,
}

/// Whether a contest starting at `start` has its sources watched at `now`:
/// from [`WATCH_BEFORE_START`] before it until it has `ended` (its end as
/// its pauses and overtime move it, `contest_phase`).
pub fn watched(start: DateTime<Utc>, ended: bool, now: DateTime<Utc>) -> bool {
    !ended && now >= start - WATCH_BEFORE_START
}

/// How the on-air sources of `sources` in the `watching` contests stand at
/// `now`.
pub fn assess(
    sources: &[broadcast_source::Model],
    watching: &HashSet<i32>,
    now: DateTime<Utc>,
) -> OnAir {
    let mut silent = Vec::new();
    let mut behind = Vec::new();
    let mut not_streaming = Vec::new();
    for source in sources.iter().filter(|s| watching.contains(&s.contest_id)) {
        let reporting = now - source.last_seen_at < SILENT_ALERT_AFTER;
        if reporting
            && source
                .not_streaming_since
                .is_some_and(|since| now - since >= STREAM_OFF_ALERT_AFTER)
        {
            not_streaming.push(source.contest_id);
        }
        if source.kind != ON_AIR_KIND {
            continue;
        }
        if now - source.last_seen_at >= SILENT_ALERT_AFTER {
            silent.push(source.contest_id);
        } else if source.data_age_ms.is_some_and(|age| age >= BEHIND_ALERT_MS) {
            behind.push(source.contest_id);
        }
    }
    OnAir {
        silent: silent.len() as u64,
        silent_contest: one_contest(&silent),
        behind: behind.len() as u64,
        behind_contest: one_contest(&behind),
        not_streaming: not_streaming.len() as u64,
        not_streaming_contest: one_contest(&not_streaming),
    }
}

fn one_contest(contests: &[i32]) -> Option<i32> {
    let first = *contests.first()?;
    contests.iter().all(|&c| c == first).then_some(first)
}

/// How the on-air sources and streams of the contests watched at `now`
/// stand.
pub async fn read<C: ConnectionTrait>(db: &C, now: DateTime<Utc>) -> Result<OnAir, DbErr> {
    let sources = broadcast_source::Entity::find()
        .filter(
            Condition::any()
                .add(broadcast_source::Column::Kind.eq(ON_AIR_KIND))
                .add(broadcast_source::Column::NotStreamingSince.is_not_null()),
        )
        .all(db)
        .await?;
    if sources.is_empty() {
        return Ok(OnAir::default());
    }
    let ids: HashSet<i32> = sources.iter().map(|s| s.contest_id).collect();
    let watching = contest::Entity::find_active()
        .filter(contest::Column::Id.is_in(ids))
        .all(db)
        .await?
        .into_iter()
        .filter(|c| watched(c.start_time, contest_phase(c, now).has_ended(), now))
        .map(|c| c.id)
        .collect();
    Ok(assess(&sources, &watching, now))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: i64) -> DateTime<Utc> {
        DateTime::UNIX_EPOCH + Duration::seconds(secs)
    }

    fn source(contest_id: i32, kind: &str, seen: i64, age: Option<i32>) -> broadcast_source::Model {
        broadcast_source::Model {
            id: 0,
            contest_id,
            key_id: 1,
            source: "obs".into(),
            kind: kind.into(),
            showing: String::new(),
            show_version: None,
            data_age_ms: age,
            release: String::new(),
            address: None,
            first_seen_at: at(0),
            last_seen_at: at(seen),
            not_streaming_since: None,
        }
    }

    fn watching(ids: &[i32]) -> HashSet<i32> {
        ids.iter().copied().collect()
    }

    #[test]
    fn only_on_air_sources_count() {
        let now = at(1_000);
        let quiet = |kind| source(1, kind, 0, None);
        let sources = [quiet("check"), quiet("mc"), quiet("console")];
        assert_eq!(assess(&sources, &watching(&[1]), now), OnAir::default());
        let on_air = assess(&[quiet(ON_AIR_KIND)], &watching(&[1]), now);
        assert_eq!(on_air.silent, 1);
    }

    #[test]
    fn silence_alerts_only_past_its_longer_threshold() {
        let now = at(1_000);
        let quiet_for = |secs: i64| source(1, ON_AIR_KIND, 1_000 - secs, Some(0));
        // Silent on the director's list from 10 s; an alert only from 30.
        let early = assess(&[quiet_for(29)], &watching(&[1]), now);
        assert_eq!(early, OnAir::default());
        let late = assess(&[quiet_for(30)], &watching(&[1]), now);
        assert_eq!((late.silent, late.silent_contest), (1, Some(1)));
    }

    #[test]
    fn being_behind_alerts_only_once_it_lasts() {
        let now = at(1_000);
        let aged = |ms| source(1, ON_AIR_KIND, 1_000, Some(ms));
        // Behind on the director's list from 2 s; an alert only from 15.
        assert_eq!(
            assess(&[aged(BEHIND_ALERT_MS - 1)], &watching(&[1]), now),
            OnAir::default()
        );
        let behind = assess(&[aged(BEHIND_ALERT_MS)], &watching(&[1]), now);
        assert_eq!((behind.behind, behind.behind_contest), (1, Some(1)));
        // Caught up again, the alert is gone.
        assert_eq!(assess(&[aged(200)], &watching(&[1]), now), OnAir::default());
    }

    #[test]
    fn a_silent_source_counts_once_however_old_its_data() {
        let now = at(1_000);
        let gone = source(1, ON_AIR_KIND, 0, Some(60_000));
        let on_air = assess(&[gone], &watching(&[1]), now);
        assert_eq!((on_air.silent, on_air.behind), (1, 0));
    }

    #[test]
    fn only_watched_contests_count_and_one_contest_is_named() {
        let now = at(1_000);
        let quiet = |contest| source(contest, ON_AIR_KIND, 0, None);
        let sources = [quiet(1), quiet(2), quiet(3)];
        let one = assess(&sources, &watching(&[2]), now);
        assert_eq!((one.silent, one.silent_contest), (1, Some(2)));
        let two = assess(&sources, &watching(&[1, 2]), now);
        assert_eq!((two.silent, two.silent_contest), (2, None));
    }

    #[test]
    fn a_stream_off_alerts_once_it_lasts_and_only_while_its_source_reports() {
        let now = at(1_000);
        let off_for = |secs: i64, seen: i64| broadcast_source::Model {
            not_streaming_since: Some(at(1_000 - secs)),
            ..source(1, "encoder", seen, None)
        };
        // A reconnect that recovers within the threshold pages no one.
        assert_eq!(
            assess(&[off_for(29, 1_000)], &watching(&[1]), now),
            OnAir::default()
        );
        let off = assess(&[off_for(30, 1_000)], &watching(&[1]), now);
        assert_eq!((off.not_streaming, off.not_streaming_contest), (1, Some(1)));
        // Its own page gone quiet, the source cannot say: not counted.
        assert_eq!(
            assess(&[off_for(600, 900)], &watching(&[1]), now),
            OnAir::default()
        );
        // Not in a watched contest.
        assert_eq!(
            assess(&[off_for(600, 1_000)], &watching(&[2]), now),
            OnAir::default()
        );
        // Sending again.
        let sending = source(1, "encoder", 1_000, None);
        assert_eq!(assess(&[sending], &watching(&[1]), now), OnAir::default());
    }

    #[test]
    fn a_contest_is_watched_from_half_an_hour_before_its_start_to_its_end() {
        let start = at(10_000);
        let early = start - WATCH_BEFORE_START - Duration::seconds(1);
        assert!(!watched(start, false, early));
        assert!(watched(start, false, start - WATCH_BEFORE_START));
        assert!(watched(start, false, start + Duration::hours(4)));
        assert!(!watched(start, true, start + Duration::hours(6)));
    }
}
