//! The on-air broadcast sources that need an operator, for the operations
//! alerts (`services::ops_alerts`).
//!
//! Sources of kind [`ON_AIR_KIND`] are watched: what a stream shows. So is
//! any source that asks to be in its heartbeat, such as the media relay
//! the overlays play team feeds from. A check page, a tablet or a console
//! going quiet is its own person's to notice. A watched source that reports
//! itself degraded for [`DEGRADED_ALERT_AFTER`] alerts too: the source
//! decides what degraded means for it.
//!
//! The stream is watched per contest, not per source: a backup encoder
//! standing by, or the main one before anyone starts streaming, is normal.
//! A contest's stream is off once one of its sources has streamed in the
//! watch window and none has for [`STREAM_OFF_ALERT_AFTER`]. A backup taking
//! over keeps it on; an encoder whose own page went quiet counts as not
//! streaming, since nothing says it still does. The thresholds are longer than the director's live list uses
//! (`handlers::contest::broadcast_sources`), so a reload or a slow read never
//! pages anyone, and only contests from [`WATCH_BEFORE_START`] before their
//! start until their end are watched, so a forgotten test overlay of last
//! week stays quiet. Forgetting a source removes it, and its alert with it.

use std::collections::{BTreeMap, HashMap, HashSet};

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
/// A watched source degraded this long alerts, so a brief dip pages no
/// one.
pub const DEGRADED_ALERT_AFTER: Duration = Duration::seconds(30);
/// A contest's stream off this long alerts, so a reconnect that recovers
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
    /// Watched sources reporting, degraded for [`DEGRADED_ALERT_AFTER`].
    pub degraded: u64,
    /// The contest, when every degraded source is in one.
    pub degraded_contest: Option<i32>,
    /// Sources reporting, with data at least [`BEHIND_ALERT_MS`] old.
    pub behind: u64,
    /// The contest, when every source behind is in one.
    pub behind_contest: Option<i32>,
    /// Contests whose stream has been off for [`STREAM_OFF_ALERT_AFTER`],
    /// after streaming in their watch window.
    pub not_streaming: u64,
    /// The contest, when there is one.
    pub not_streaming_contest: Option<i32>,
}

/// Whether a contest starting at `start` has its sources watched at `now`:
/// from [`WATCH_BEFORE_START`] before it until it has `ended` (its end as
/// its pauses and overtime move it, `contest_phase`).
pub fn watched(start: DateTime<Utc>, ended: bool, now: DateTime<Utc>) -> bool {
    !ended && now >= start - WATCH_BEFORE_START
}

/// How the sources of `sources` in the `watching` contests (each with when
/// its watch began) stand at `now`.
pub fn assess(
    sources: &[broadcast_source::Model],
    watching: &HashMap<i32, DateTime<Utc>>,
    now: DateTime<Utc>,
) -> OnAir {
    let mut silent = Vec::new();
    let mut degraded = Vec::new();
    let mut behind = Vec::new();
    // Each contest's latest stream report in its watch window.
    let mut streamed: BTreeMap<i32, DateTime<Utc>> = BTreeMap::new();
    for source in sources {
        let Some(&from) = watching.get(&source.contest_id) else {
            continue;
        };
        if let Some(at) = source.last_streamed_at.filter(|&at| at >= from) {
            let latest = streamed.entry(source.contest_id).or_insert(at);
            *latest = (*latest).max(at);
        }
        if source.kind != ON_AIR_KIND && !source.watched {
            continue;
        }
        if now - source.last_seen_at >= SILENT_ALERT_AFTER {
            silent.push(source.contest_id);
            continue;
        }
        // A source both degraded and behind counts for each: old data on
        // air is the worse fault and must not hide behind the other.
        if source
            .degraded_since
            .is_some_and(|since| now - since >= DEGRADED_ALERT_AFTER)
        {
            degraded.push(source.contest_id);
        }
        if source.kind == ON_AIR_KIND
            && source.data_age_ms.is_some_and(|age| age >= BEHIND_ALERT_MS)
        {
            behind.push(source.contest_id);
        }
    }
    let not_streaming: Vec<i32> = streamed
        .into_iter()
        .filter(|&(_, at)| now - at >= STREAM_OFF_ALERT_AFTER)
        .map(|(contest, _)| contest)
        .collect();
    OnAir {
        silent: silent.len() as u64,
        silent_contest: one_contest(&silent),
        degraded: degraded.len() as u64,
        degraded_contest: one_contest(&degraded),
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
                .add(broadcast_source::Column::Watched.eq(true))
                .add(broadcast_source::Column::LastStreamedAt.is_not_null()),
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
        .map(|c| (c.id, c.start_time - WATCH_BEFORE_START))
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
            last_streamed_at: None,
            watched: false,
            degraded_since: None,
        }
    }

    fn watching(ids: &[i32]) -> HashMap<i32, DateTime<Utc>> {
        ids.iter().map(|&id| (id, at(0))).collect()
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

    /// An encoder of contest 1 that reports at `seen`, last streaming at
    /// `streamed`.
    #[test]
    fn a_source_that_asks_is_watched_for_silence_and_lasting_degradation() {
        let now = at(1_000);
        let relay = |seen: i64, degraded: Option<i64>, watched: bool| broadcast_source::Model {
            watched,
            degraded_since: degraded.map(at),
            ..source(1, "relay", seen, Some(0))
        };
        // Unwatched, it never alerts.
        let quiet = assess(&[relay(0, Some(0), false)], &watching(&[1]), now);
        assert_eq!(quiet, OnAir::default());
        // Watched, its silence alerts as an overlay's does.
        let silent = assess(&[relay(0, None, true)], &watching(&[1]), now);
        assert_eq!((silent.silent, silent.silent_contest), (1, Some(1)));
        // A dip shorter than the threshold pages no one; one that lasts does.
        let dip = assess(
            &[relay(1_000, Some(1_000 - 29), true)],
            &watching(&[1]),
            now,
        );
        assert_eq!(dip, OnAir::default());
        let lasting = assess(
            &[relay(1_000, Some(1_000 - 30), true)],
            &watching(&[1]),
            now,
        );
        assert_eq!((lasting.degraded, lasting.degraded_contest), (1, Some(1)));
        // Old data is an overlay's measure only.
        let aged = broadcast_source::Model {
            data_age_ms: Some(BEHIND_ALERT_MS),
            ..relay(1_000, None, true)
        };
        assert_eq!(assess(&[aged], &watching(&[1]), now), OnAir::default());
    }

    #[test]
    fn a_degraded_overlay_that_is_also_behind_alerts_as_both() {
        let now = at(1_000);
        let overlay = broadcast_source::Model {
            degraded_since: Some(at(0)),
            ..source(1, ON_AIR_KIND, 1_000, Some(BEHIND_ALERT_MS))
        };
        let on_air = assess(&[overlay], &watching(&[1]), now);
        assert_eq!((on_air.degraded, on_air.behind), (1, 1));
    }

    fn encoder(seen: i64, streamed: Option<i64>) -> broadcast_source::Model {
        broadcast_source::Model {
            last_streamed_at: streamed.map(at),
            ..source(1, "encoder", seen, None)
        }
    }

    fn off(sources: &[broadcast_source::Model]) -> (u64, Option<i32>) {
        let on_air = assess(sources, &watching(&[1]), at(1_000));
        (on_air.not_streaming, on_air.not_streaming_contest)
    }

    #[test]
    fn nobody_streaming_yet_is_not_an_alert() {
        // Main and backup reporting, neither started: before the start.
        assert_eq!(
            off(&[encoder(1_000, None), encoder(1_000, None)]),
            (0, None)
        );
    }

    #[test]
    fn a_backup_taking_over_keeps_the_stream_on() {
        // Main stopped long ago; backup streams now.
        let main = encoder(1_000, Some(400));
        let backup = encoder(1_000, Some(1_000));
        assert_eq!(off(&[main, backup]), (0, None));
        // A backup standing by while the main one streams: no alert either.
        assert_eq!(
            off(&[encoder(1_000, Some(1_000)), encoder(1_000, None)]),
            (0, None)
        );
    }

    #[test]
    fn a_stream_dropping_with_nothing_in_its_place_alerts_once_it_lasts() {
        // A reconnect that recovers within the threshold pages no one.
        assert_eq!(
            off(&[encoder(1_000, Some(971)), encoder(1_000, None)]),
            (0, None)
        );
        assert_eq!(
            off(&[encoder(1_000, Some(970)), encoder(1_000, None)]),
            (1, Some(1))
        );
        // An encoder gone quiet with it: nothing says it still streams.
        assert_eq!(off(&[encoder(900, Some(900))]), (1, Some(1)));
    }

    #[test]
    fn any_source_streaming_again_clears_it() {
        assert_eq!(
            off(&[encoder(1_000, Some(500)), encoder(1_000, Some(999))]),
            (0, None)
        );
    }

    #[test]
    fn only_streams_in_the_watch_window_count() {
        // A rehearsal stream before the window opened at 600.
        let rehearsal = encoder(1_000, Some(100));
        let window = HashMap::from([(1, at(600))]);
        assert_eq!(
            assess(std::slice::from_ref(&rehearsal), &window, at(1_000)),
            OnAir::default()
        );
        // Not a watched contest at all.
        assert_eq!(
            assess(&[rehearsal], &watching(&[2]), at(1_000)),
            OnAir::default()
        );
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
