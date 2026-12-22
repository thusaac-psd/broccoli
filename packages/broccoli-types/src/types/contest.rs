use serde::{Deserialize, Serialize};

/// Where a contest is at one instant. The host derives it from the contest's
/// timeline with one function, on the platform clock, and hands it to plugins
/// wherever they act on a contest; a plugin never derives it itself.
///
/// The activation window is `[activate_time, deactivate_time)` and the
/// contest runs during `[start_time, end_time)`. Timelines satisfy
/// `activate_time <= start_time < end_time <= deactivate_time`, so the phases
/// follow each other in declaration order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ContestPhase {
    /// `activate_time` is unset or in the future. Only `contest:manage` sees
    /// the contest.
    Unactivated,
    /// Activated, before `start_time`.
    Upcoming,
    /// From `start_time` until just before `end_time`.
    Running,
    /// From `end_time` until the contest is deactivated.
    Ended,
    /// `deactivate_time` has passed. Only `contest:manage` sees the contest.
    Deactivated,
}

impl ContestPhase {
    /// Whether the contest is inside its activation window, i.e. visible to
    /// users without `contest:manage`.
    pub fn is_active(self) -> bool {
        matches!(self, Self::Upcoming | Self::Running | Self::Ended)
    }

    /// Whether the contest is active and has started (running or ended).
    pub fn has_started(self) -> bool {
        matches!(self, Self::Running | Self::Ended)
    }

    /// Whether the contest's end time has passed: ended, or deactivated
    /// after it ended.
    pub fn has_ended(self) -> bool {
        matches!(self, Self::Ended | Self::Deactivated)
    }

    /// The stage a scoreboard shows.
    pub fn stage(self) -> ContestStage {
        match self {
            Self::Unactivated | Self::Upcoming => ContestStage::Before,
            Self::Running => ContestStage::During,
            Self::Ended | Self::Deactivated => ContestStage::After,
        }
    }
}

/// The three stages of a contest that decide which results show: before its
/// start (or its activation), while it runs, and after its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ContestStage {
    Before,
    During,
    After,
}

/// The contest a plugin route addresses, resolved and checked by the host
/// before the plugin runs (see the route's `contest` key in `plugin.toml`).
/// The caller may read this contest, and it has the route's `contest_type`
/// when the route declares one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteContest {
    pub id: i32,
    pub contest_type: Option<String>,
    pub is_public: bool,
    pub phase: ContestPhase,
    /// Whether the caller is registered in the contest.
    pub participant: bool,
    /// The scope of the broadcast key the caller reads through, if any: an
    /// organizer's read-only credential for this contest's spectator view,
    /// for a broadcast. Such a caller is a spectator (no user, no
    /// participant, not staff) the host admits whether or not the contest
    /// publishes its results, so a route shows them what it shows a
    /// spectator while the contest publishes them. Every scope reads the
    /// same results; the scope tells a route who holds the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broadcast: Option<BroadcastScope>,
    /// Whether the contest's results are held now, for a route that asks
    /// (`results_held = true`); absent on every other route. `Unknown`
    /// reads as held to anything shown only while results are public.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub results_held: Option<super::ResultsHeld>,
    /// The rule `results_held` was worked out from, as the contest type
    /// declares it, for a route that asks; absent when it asks of a type
    /// that declares none or cannot answer. A route says from it when
    /// results will be held (`UntilEnd`: until the end), where the value
    /// says only whether they are held now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub results_hold: Option<super::ResultsHold>,
}

/// Who a broadcast key is for, chosen when it is made. The host reads the
/// same contest for every scope: what the public sees once the contest
/// publishes its results. A route may show a desk key the broadcast's own
/// material (notes for the people presenting it), which an overlay key,
/// whose address sits in every on-air source, never reads; and may take a
/// relay key, held by the machine that serves the broadcast's media, for
/// what only that machine does. A display key is held by a screen in
/// public view, where anyone in the room reads it: a route shows it what it
/// shows an overlay key at most, and may show it less. A director key is
/// held by a program that proposes what goes on air: it reads what an
/// overlay key reads, draws nothing, and a route may take its proposals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[cfg_attr(
    feature = "sea-orm",
    derive(sea_orm::DeriveValueType),
    sea_orm(value_type = "String")
)]
#[serde(rename_all = "snake_case")]
pub enum BroadcastScope {
    /// The on-air sources: overlays in OBS and their check cards.
    #[default]
    Overlay,
    /// The people presenting the broadcast, on their own screens.
    Desk,
    /// The machine that serves the broadcast's media to its sources.
    Relay,
    /// A screen in public view: a projector in the hall, a lobby TV, a
    /// contestant's own machine.
    Display,
    /// A program that proposes what goes on air.
    Director,
}

impl BroadcastScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Overlay => "overlay",
            Self::Desk => "desk",
            Self::Relay => "relay",
            Self::Display => "display",
            Self::Director => "director",
        }
    }
}

impl std::fmt::Display for BroadcastScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A scope name that is not `overlay`, `desk`, `relay`, `display` or
/// `director`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownBroadcastScope(pub String);

impl std::fmt::Display for UnknownBroadcastScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unknown broadcast key scope '{}'", self.0)
    }
}

impl std::error::Error for UnknownBroadcastScope {}

impl std::str::FromStr for BroadcastScope {
    type Err = UnknownBroadcastScope;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "overlay" => Ok(Self::Overlay),
            "desk" => Ok(Self::Desk),
            "relay" => Ok(Self::Relay),
            "display" => Ok(Self::Display),
            "director" => Ok(Self::Director),
            _ => Err(UnknownBroadcastScope(s.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broadcast_scope_reads_back_as_written() {
        for scope in [
            BroadcastScope::Overlay,
            BroadcastScope::Desk,
            BroadcastScope::Relay,
            BroadcastScope::Display,
            BroadcastScope::Director,
        ] {
            assert_eq!(scope.as_str().parse::<BroadcastScope>(), Ok(scope));
            assert_eq!(
                serde_json::to_string(&scope).unwrap(),
                format!("\"{scope}\"")
            );
        }
        assert!("Desk".parse::<BroadcastScope>().is_err());
    }

    #[test]
    fn phase_uses_snake_case_on_the_wire() {
        assert_eq!(
            serde_json::to_string(&ContestPhase::Unactivated).unwrap(),
            r#""unactivated""#
        );
        let back: ContestPhase = serde_json::from_str(r#""running""#).unwrap();
        assert_eq!(back, ContestPhase::Running);
    }

    #[test]
    fn phase_predicates_follow_the_timeline() {
        use ContestPhase::*;
        let cases = [
            (Unactivated, false, false, false, ContestStage::Before),
            (Upcoming, true, false, false, ContestStage::Before),
            (Running, true, true, false, ContestStage::During),
            (Ended, true, true, true, ContestStage::After),
            (Deactivated, false, false, true, ContestStage::After),
        ];
        for (phase, active, started, ended, stage) in cases {
            assert_eq!(phase.is_active(), active, "{phase:?}");
            assert_eq!(phase.has_started(), started, "{phase:?}");
            assert_eq!(phase.has_ended(), ended, "{phase:?}");
            assert_eq!(phase.stage(), stage, "{phase:?}");
        }
    }
}
