//! The awards ceremony as it stands on air: the board a presenter's last
//! press shows, built from the ceremony's own steps and nothing past them.
//!
//! A ceremony pins the [`Resolution`] it started from ([`Pinned`]), so a
//! rejudge during it never reshuffles the board on air; only a restart takes
//! a new one. The presenter moves it by [`Cursor`] writes, ordered by the
//! presenter's own sequence number so a step back lands, and a second
//! presenter takes over only by saying so.

use std::collections::HashMap;

use broccoli_server_sdk::board_feed::{BoardProblem, BoardRow};
use broccoli_server_sdk::ceremony_feed::{Award, CeremonyFeed, CeremonyFocus, CeremonyRow, Moment};
use serde::{Deserialize, Serialize};

use crate::resolver::{Resolution, Step};
use crate::standings::{ProblemCell, Score, board_cell};

/// The storage key of a contest's pinned ceremony ([`Pinned`]) by its id
/// ([`pin_id`]): written once when that ceremony starts and named by the
/// cursor that moves it.
pub fn pin_key(contest_id: i32, pin: &str) -> String {
    format!("ceremony_pin:{contest_id}:{pin}")
}

/// The id of the pin a start writes: its generation and the write that
/// started it. A presenter numbers every write afresh, so no two starts
/// share one: a start racing another, or one that died before its cursor
/// landed, never writes over a pin on air or blocks the next.
pub fn pin_id(generation: u64, presenter: &str, seq: u64) -> String {
    format!("{generation}-{presenter}-{seq}")
}

/// Whether `presenter` may name a presenter: it goes into a storage key.
pub fn presenter_ok(presenter: &str) -> bool {
    (1..=64).contains(&presenter.len())
        && presenter
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The storage key of a contest's cursor ([`Stored`]), written on every
/// press: small, so a press rewrites only it.
pub fn cursor_key(contest_id: i32) -> String {
    format!("ceremony_cursor:{contest_id}")
}

/// A team taking part, as the ceremony started with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PinnedTeam {
    pub user_id: i32,
    pub username: String,
    pub display_name: String,
}

/// How many places each award goes to, from the top: the first `gold`
/// places, then `silver`, then `bronze`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Medals {
    pub gold: usize,
    pub silver: usize,
    pub bronze: usize,
}

impl Medals {
    /// The award of final place `rank` (1-based), held by a team that solved
    /// `solved` problems: none for a team that solved nothing. The champion's
    /// medal is announced as the championship. The stage's own copy is
    /// `medalFor` in `frontend/src/results/board.ts`, pinned by
    /// `the_medals_are_the_stages` here and "medals go by final rank" there.
    pub fn award(&self, rank: usize, solved: usize) -> Option<Award> {
        let (id, tier) = if rank == 0 || solved == 0 {
            return None;
        } else if rank <= self.gold {
            ("gold", 1)
        } else if rank <= self.gold + self.silver {
            ("silver", 2)
        } else if rank <= self.gold + self.silver + self.bronze {
            ("bronze", 3)
        } else {
            return None;
        };
        Some(Award {
            id: id.into(),
            tier,
            label_key: award_label(if rank == 1 { "champion" } else { id }),
        })
    }

    /// What a team's award beat announces: its medal, or, for a team without
    /// one, what the stage's card honours it for (the championship of a
    /// contest without gold medals, or a problem solved `first`).
    fn announced(&self, rank: usize, solved: usize, first: bool) -> Option<Award> {
        self.award(rank, solved).or_else(|| {
            let (id, tier) = if rank == 1 && solved > 0 {
                ("champion", 1)
            } else if first {
                ("first_solve", 4)
            } else {
                return None;
            };
            Some(Award {
                id: id.into(),
                tier,
                label_key: award_label(id),
            })
        })
    }
}

/// The translation key of an award's name.
fn award_label(id: &str) -> String {
    format!("icpc.ceremony.award.{id}")
}

/// The ceremony a presenter started: the board and steps it reveals, pinned
/// as they were.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pinned {
    /// Counts the ceremonies of the contest, so a cursor names the one it
    /// moves.
    pub generation: u64,
    pub frozen_since_ms: i64,
    pub teams: Vec<PinnedTeam>,
    pub problem_ids: Vec<i32>,
    pub problem_labels: Vec<String>,
    pub resolution: Resolution,
    pub medals: Medals,
}

/// Which part of a step a press showed, as the presenter's beats split them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Beat {
    /// The cell a reveal step opens, lit but still closed.
    Arm,
    /// A reveal step done.
    Resolve,
    /// A finalize step done.
    Finalize,
    /// A finalized team's award announced.
    Award,
}

/// Where the ceremony stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "at", rename_all = "snake_case")]
pub enum Spot {
    /// The frozen board, nothing revealed.
    Start,
    /// At `beat` of step `step`.
    Beat { step: usize, beat: Beat },
    /// Every step done: the final board.
    End,
}

impl Spot {
    /// How many of `total` steps are done here.
    pub fn applied(self, total: usize) -> usize {
        match self {
            Spot::Start => 0,
            Spot::End => total,
            Spot::Beat { step, beat } => match beat {
                Beat::Arm => step,
                Beat::Resolve | Beat::Finalize | Beat::Award => step + 1,
            }
            .min(total),
        }
    }

    /// Whether this spot names a beat its step has: an arm or resolve on a
    /// reveal step, a finalize or award on a finalize step.
    pub fn fits(self, steps: &[Step]) -> bool {
        match self {
            Spot::Start | Spot::End => true,
            Spot::Beat { step, beat } => matches!(
                (steps.get(step), beat),
                (Some(Step::Reveal { .. }), Beat::Arm | Beat::Resolve)
                    | (Some(Step::Finalize { .. }), Beat::Finalize | Beat::Award)
            ),
        }
    }
}

/// The presenter driving the ceremony and its last write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Cursor {
    /// The presenter's window, which names itself when it opens.
    pub presenter: String,
    /// The presenter's own count of its writes: a later write has a larger
    /// one, whichever way it moves.
    pub seq: u64,
    pub spot: Spot,
}

/// A contest's cursor as stored, with the ceremony it moves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    /// The [`Pinned::generation`] it moves.
    pub generation: u64,
    /// The [`pin_id`] of the pin it moves.
    pub pin: String,
    pub cursor: Cursor,
}

impl Pinned {
    /// Whether the board as it stands now calls for another ceremony than
    /// this one: other results, or other teams or problems behind the
    /// indices the steps name.
    pub fn differs(
        &self,
        frozen_since_ms: i64,
        teams: &[PinnedTeam],
        problem_ids: &[i32],
        resolution: &Resolution,
    ) -> bool {
        self.resolution != *resolution
            || self.frozen_since_ms != frozen_since_ms
            || self.problem_ids != problem_ids
            || !self
                .teams
                .iter()
                .map(|t| t.user_id)
                .eq(teams.iter().map(|t| t.user_id))
    }
}

/// A contest's ceremony: what it reveals and where it stands.
#[derive(Debug, Clone, PartialEq)]
pub struct Ceremony {
    pub pinned: Pinned,
    pub cursor: Cursor,
}

/// Why a cursor write is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Another presenter drives the ceremony.
    Taken,
    /// The spot names no beat of the pinned steps.
    NoSuchSpot,
}

/// What a write did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    /// The cursor moved to the write's spot.
    Moved,
    /// An earlier write of the same presenter, arriving late: the cursor
    /// stays.
    Stale,
}

impl Ceremony {
    /// Moves the cursor by `write`. The presenter driving the ceremony
    /// moves it with any later write; another one only with `take_over`.
    pub fn write(&mut self, write: Cursor, take_over: bool) -> Result<Moved, Refused> {
        if !write.spot.fits(&self.pinned.resolution.steps) {
            return Err(Refused::NoSuchSpot);
        }
        if write.presenter != self.cursor.presenter {
            if !take_over {
                return Err(Refused::Taken);
            }
        } else if write.seq <= self.cursor.seq {
            return Ok(Moved::Stale);
        }
        self.cursor = write;
        Ok(Moved::Moved)
    }

    /// The board on air at the cursor, from the pinned steps up to it and
    /// none past: `rows` gives each team its metadata by user id.
    pub fn feed(&self, problems: Vec<BoardProblem>, rows: &HashMap<i32, BoardRow>) -> CeremonyFeed {
        let pinned = &self.pinned;
        let steps = &pinned.resolution.steps;
        let spot = self.cursor.spot;
        let applied = spot.applied(steps.len());

        let mut order: Vec<usize> = pinned.resolution.initial.iter().map(|r| r.team).collect();
        let mut cells: Vec<Vec<Option<ProblemCell>>> = vec![Vec::new(); pinned.teams.len()];
        let mut scores: Vec<Score> = vec![Score::default(); pinned.teams.len()];
        for row in &pinned.resolution.initial {
            cells[row.team] = row.cells.clone();
            scores[row.team] = row.score.clone();
        }
        let mut placed: HashMap<usize, usize> = HashMap::new();
        for step in &steps[..applied] {
            match step {
                Step::Reveal {
                    team,
                    problem,
                    from,
                    to,
                    cell,
                    score,
                } => {
                    cells[*team][*problem] = cell.clone();
                    scores[*team] = score.clone();
                    let moved = order.remove(*from);
                    order.insert(*to, moved);
                }
                Step::Finalize { team, rank, .. } => {
                    placed.insert(*team, *rank);
                }
            }
        }

        // A team placed by the press shown has its award announced only by
        // its award beat, the press after.
        let awaiting = match spot {
            Spot::Beat {
                step,
                beat: Beat::Finalize,
            } => match steps.get(step) {
                Some(Step::Finalize { team, .. }) => Some(*team),
                _ => None,
            },
            _ => None,
        };

        // The team whose award the press shown announces.
        let announced = match spot {
            Spot::Beat {
                step,
                beat: Beat::Award,
            } => match steps.get(step) {
                Some(Step::Finalize { team, .. }) => Some(*team),
                _ => None,
            },
            _ => None,
        };

        // Where each team stands as revealed so far, ranked as the live
        // board ranks.
        let positions = crate::standings::ranks_by_score(
            &order
                .iter()
                .map(|&team| (team, scores[team].clone()))
                .collect(),
        );
        let feed_rows = order
            .iter()
            .filter_map(|&team| {
                let user_id = pinned.teams[team].user_id;
                let meta = rows.get(&user_id)?;
                let rank = placed.get(&team).copied();
                let score = &scores[team];
                Some(CeremonyRow {
                    row: BoardRow {
                        rank: rank.and_then(|r| u32::try_from(r).ok()),
                        solved: u32::try_from(score.solved).ok(),
                        penalty_minutes: Some(i64::from(score.penalty)),
                        disqualified: false,
                        cells: cells[team].iter().map(|c| board_cell(c.as_ref())).collect(),
                        ..meta.clone()
                    },
                    position: positions.get(&team).and_then(|&p| u32::try_from(p).ok()),
                    award: rank.filter(|_| awaiting != Some(team)).and_then(|r| {
                        let solved = usize::try_from(score.solved).unwrap_or(0);
                        if announced == Some(team) {
                            let first = cells[team]
                                .iter()
                                .flatten()
                                .any(|c| c.solved && c.first_solve == Some(true));
                            pinned.medals.announced(r, solved, first)
                        } else {
                            pinned.medals.award(r, solved)
                        }
                    }),
                })
            })
            .collect();

        let focus = match spot {
            Spot::Beat { step, beat } => steps.get(step).map(|s| match *s {
                Step::Reveal { team, problem, .. } => CeremonyFocus {
                    user_id: pinned.teams[team].user_id,
                    moment: if beat == Beat::Arm {
                        Moment::Armed
                    } else {
                        Moment::Revealed
                    },
                    problem: Some(problem),
                },
                Step::Finalize { team, .. } => CeremonyFocus {
                    user_id: pinned.teams[team].user_id,
                    moment: if beat == Beat::Award {
                        Moment::Awarded
                    } else {
                        Moment::Placed
                    },
                    problem: None,
                },
            }),
            Spot::Start | Spot::End => None,
        };

        CeremonyFeed {
            started: true,
            ended: applied == steps.len() && spot != Spot::Start,
            problems,
            rows: feed_rows,
            focus,
        }
    }
}

#[cfg(test)]
mod tests {
    use broccoli_server_sdk::board_feed::CellStatus;
    use broccoli_server_sdk::prelude::{SubmissionLifecycle, Verdict};

    use super::*;
    use crate::resolver::{ResolverInput, ResolverTeam, resolve};
    use crate::standings::SealedSubmission;

    const FREEZE: i64 = 240 * 60_000;

    fn sub(
        id: i32,
        user_id: i32,
        problem_id: i32,
        minute: i64,
        verdict: Verdict,
    ) -> SealedSubmission {
        SealedSubmission::judged_as(
            id,
            user_id,
            problem_id,
            minute * 60_000,
            SubmissionLifecycle::Judged,
            Some(verdict),
        )
    }

    /// Three teams, two problems. Before the freeze: ana solved 1 at 10,
    /// ben solved 1 at 20, cam nothing. In the freeze: cam solves 1 and 2,
    /// ben fails 2, ana solves 2.
    fn ceremony() -> Ceremony {
        let teams = ["ana", "ben", "cam"]
            .iter()
            .enumerate()
            .map(|(i, name)| ResolverTeam {
                user_id: i as i32 + 1,
                username: (*name).into(),
            })
            .collect::<Vec<_>>();
        let submissions = vec![
            sub(1, 1, 1, 10, Verdict::Accepted),
            sub(2, 2, 1, 20, Verdict::Accepted),
            sub(3, 3, 1, 250, Verdict::Accepted),
            sub(4, 3, 2, 255, Verdict::Accepted),
            sub(5, 2, 2, 260, Verdict::WrongAnswer),
            sub(6, 1, 2, 270, Verdict::Accepted),
        ];
        let resolution = resolve(&ResolverInput {
            teams: &teams,
            problem_ids: &[1, 2],
            submissions: &submissions,
            freeze_start_ms: FREEZE,
            count_compile_error: false,
            penalty_minutes: 20,
        });
        Ceremony {
            pinned: Pinned {
                generation: 1,
                frozen_since_ms: 0,
                teams: teams
                    .iter()
                    .map(|t| PinnedTeam {
                        user_id: t.user_id,
                        username: t.username.clone(),
                        display_name: t.username.clone(),
                    })
                    .collect(),
                problem_ids: vec![1, 2],
                problem_labels: vec!["A".into(), "B".into()],
                resolution,
                medals: Medals {
                    gold: 1,
                    silver: 1,
                    bronze: 0,
                },
            },
            cursor: Cursor {
                presenter: "p1".into(),
                seq: 0,
                spot: Spot::Start,
            },
        }
    }

    fn meta() -> HashMap<i32, BoardRow> {
        (1..=3)
            .map(|id| {
                (
                    id,
                    BoardRow {
                        rank: Some(99),
                        user_id: id,
                        username: format!("u{id}"),
                        display_name: format!("Team {id}"),
                        members: vec![],
                        organization: None,
                        short_name: None,
                        logo_hash: None,
                        photo_hash: None,
                        solved: Some(99),
                        penalty_minutes: Some(99),
                        score: None,
                        disqualified: false,
                        cells: vec![],
                    },
                )
            })
            .collect()
    }

    fn at(ceremony: &Ceremony, spot: Spot) -> CeremonyFeed {
        let mut c = ceremony.clone();
        c.cursor.spot = spot;
        c.feed(vec![], &meta())
    }

    fn opened(feed: &CeremonyFeed) -> usize {
        feed.rows
            .iter()
            .flat_map(|r| &r.row.cells)
            .filter(|c| c.status != CellStatus::Pending && c.status != CellStatus::Untried)
            .count()
    }

    fn reveals(c: &Ceremony) -> Vec<usize> {
        c.pinned
            .resolution
            .steps
            .iter()
            .enumerate()
            .filter(|(_, s)| matches!(s, Step::Reveal { .. }))
            .map(|(i, _)| i)
            .collect()
    }

    #[test]
    fn before_the_first_press_the_board_is_the_frozen_one() {
        let c = ceremony();
        let feed = at(&c, Spot::Start);
        assert!(feed.started && !feed.ended && feed.focus.is_none());
        let frozen: Vec<_> = c.pinned.resolution.initial.iter().map(|r| r.team).collect();
        let shown: Vec<_> = feed.rows.iter().map(|r| r.row.user_id - 1).collect();
        assert_eq!(shown, frozen.iter().map(|&t| t as i32).collect::<Vec<_>>());
        // Opened cells are those solved before the freeze, and nothing has
        // a place or an award.
        assert_eq!(opened(&feed), 2);
        for row in &feed.rows {
            assert_eq!(row.row.rank, None);
            assert_eq!(row.award, None);
        }
    }

    #[test]
    fn each_resolve_opens_exactly_one_more_cell_and_an_arm_opens_none() {
        let c = ceremony();
        let base = opened(&at(&c, Spot::Start));
        for (k, &step) in reveals(&c).iter().enumerate() {
            let armed = at(
                &c,
                Spot::Beat {
                    step,
                    beat: Beat::Arm,
                },
            );
            assert_eq!(opened(&armed), base + k, "arm of step {step}");
            let focus = armed.focus.expect("focus");
            assert_eq!(focus.moment, Moment::Armed);
            let resolved = at(
                &c,
                Spot::Beat {
                    step,
                    beat: Beat::Resolve,
                },
            );
            assert_eq!(opened(&resolved), base + k + 1, "resolve of step {step}");
        }
    }

    #[test]
    fn an_unplaced_row_has_no_rank_no_award_and_a_pending_cell_no_time() {
        let c = ceremony();
        let steps = &c.pinned.resolution.steps;
        for step in 0..steps.len() {
            for beat in [Beat::Arm, Beat::Resolve, Beat::Finalize, Beat::Award] {
                let spot = Spot::Beat { step, beat };
                if !spot.fits(steps) {
                    continue;
                }
                let feed = at(&c, spot);
                let placed: Vec<i32> = steps[..spot.applied(steps.len())]
                    .iter()
                    .filter_map(|s| match s {
                        Step::Finalize { team, .. } => Some(c.pinned.teams[*team].user_id),
                        Step::Reveal { .. } => None,
                    })
                    .collect();
                for row in &feed.rows {
                    if !placed.contains(&row.row.user_id) {
                        assert_eq!(row.row.rank, None, "{spot:?}");
                        assert_eq!(row.award, None, "{spot:?}");
                    }
                    for cell in &row.row.cells {
                        if cell.status == CellStatus::Pending {
                            assert_eq!(cell.solved_minute, None, "{spot:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn every_row_stands_at_its_position_as_revealed_and_the_end_makes_it_its_rank() {
        let c = ceremony();
        let steps = &c.pinned.resolution.steps;
        let mut spots = vec![Spot::Start];
        for step in 0..steps.len() {
            for beat in [Beat::Arm, Beat::Resolve, Beat::Finalize, Beat::Award] {
                let spot = Spot::Beat { step, beat };
                if spot.fits(steps) {
                    spots.push(spot);
                }
            }
        }
        for spot in spots {
            let feed = at(&c, spot);
            let positions: Vec<u32> = feed
                .rows
                .iter()
                .map(|r| r.position.expect("every row has a position"))
                .collect();
            // Down the board: one more than its place, or the place above
            // it shares.
            for (i, &p) in positions.iter().enumerate() {
                let own = u32::try_from(i + 1).unwrap();
                assert!(
                    p == own || (i > 0 && p == positions[i - 1]),
                    "{spot:?}: {positions:?}"
                );
            }
        }
        let end = at(&c, Spot::End);
        for row in &end.rows {
            assert_eq!(row.position, row.row.rank, "{}", row.row.user_id);
        }
    }

    #[test]
    fn an_award_shows_only_from_its_own_beat() {
        let c = ceremony();
        let steps = &c.pinned.resolution.steps;
        let (first, team) = steps
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, s)| match s {
                Step::Finalize { team, rank: 1, .. } => Some((i, *team)),
                _ => None,
            })
            .expect("a champion");
        let user = c.pinned.teams[team].user_id;
        let row = |feed: &CeremonyFeed| {
            feed.rows
                .iter()
                .find(|r| r.row.user_id == user)
                .cloned()
                .unwrap()
        };
        let placed = at(
            &c,
            Spot::Beat {
                step: first,
                beat: Beat::Finalize,
            },
        );
        assert_eq!(row(&placed).row.rank, Some(1));
        assert_eq!(row(&placed).award, None);
        let awarded = at(
            &c,
            Spot::Beat {
                step: first,
                beat: Beat::Award,
            },
        );
        assert_eq!(row(&awarded).award.map(|a| a.id), Some("gold".into()));
        assert_eq!(awarded.focus.map(|f| f.moment), Some(Moment::Awarded));
        // The other teams' awards come from their own earlier beats only.
        let silver = awarded
            .rows
            .iter()
            .filter(|r| r.award.as_ref().is_some_and(|a| a.id == "silver"))
            .count();
        assert_eq!(silver, 1);
    }

    #[test]
    fn another_team_behind_the_same_steps_is_another_ceremony() {
        let pinned = ceremony().pinned;
        let differs = |teams: &[PinnedTeam], problems: &[i32]| {
            pinned.differs(pinned.frozen_since_ms, teams, problems, &pinned.resolution)
        };
        assert!(!differs(&pinned.teams, &pinned.problem_ids));
        let mut teams = pinned.teams.clone();
        teams[2].user_id = 9;
        assert!(differs(&teams, &pinned.problem_ids));
        assert!(differs(&pinned.teams, &[2, 1]));
        // A new display name changes no result.
        let mut renamed = pinned.teams.clone();
        renamed[0].display_name = "Ana II".into();
        assert!(!differs(&renamed, &pinned.problem_ids));
    }

    /// The same cases as "medals go by final rank" in
    /// `frontend/src/results/board.test.ts`.
    #[test]
    fn the_medals_are_the_stages() {
        let medals = Medals {
            gold: 1,
            silver: 2,
            bronze: 1,
        };
        for (rank, solved, medal) in [
            (1, 3, Some("gold")),
            (2, 3, Some("silver")),
            (3, 3, Some("silver")),
            (4, 1, Some("bronze")),
            (5, 1, None),
            (1, 0, None),
            (4, 0, None),
        ] {
            assert_eq!(
                medals.award(rank, solved).map(|a| a.id).as_deref(),
                medal,
                "rank {rank}, {solved} solved"
            );
        }
        let champion = medals.award(1, 3).expect("a gold medal");
        assert_eq!(champion.label_key, "icpc.ceremony.award.champion");
    }

    #[test]
    fn a_team_that_solved_nothing_is_fed_no_medal() {
        let mut c = ceremony();
        c.pinned.medals.bronze = 5;
        for row in &mut c.pinned.resolution.initial {
            row.score = Score::default();
        }
        c.pinned.resolution.steps = c
            .pinned
            .resolution
            .initial
            .iter()
            .enumerate()
            .rev()
            .map(|(position, row)| Step::Finalize {
                team: row.team,
                position,
                rank: 1,
            })
            .collect();
        assert!(at(&c, Spot::End).rows.iter().all(|r| r.award.is_none()));
    }

    #[test]
    fn an_award_beat_without_a_medal_says_what_it_honours() {
        let mut c = ceremony();
        c.pinned.medals = Medals::default();
        let steps = c.pinned.resolution.steps.clone();
        for (step, s) in steps.iter().enumerate() {
            let Step::Finalize { team, rank, .. } = *s else {
                continue;
            };
            let user = c.pinned.teams[team].user_id;
            let award_of = |feed: &CeremonyFeed| {
                feed.rows
                    .iter()
                    .find(|r| r.row.user_id == user)
                    .and_then(|r| r.award.clone())
                    .map(|a| a.id)
            };
            let beat = Beat::Award;
            // ana wins, cam was first on B, and ben
            // was first on nothing.
            let honours = match (rank, team) {
                (1, _) => Some("champion"),
                (_, 2) => Some("first_solve"),
                _ => None,
            };
            assert_eq!(
                award_of(&at(&c, Spot::Beat { step, beat })).as_deref(),
                honours
            );
            // Its own beat says it; no row keeps an award it has no medal for.
            assert_eq!(award_of(&at(&c, Spot::End)), None);
        }
    }

    #[test]
    fn the_end_is_the_final_board() {
        let c = ceremony();
        let feed = at(&c, Spot::End);
        assert!(feed.ended);
        assert!(feed.rows.iter().all(|r| r.row.rank.is_some()));
        let ranks: Vec<u32> = feed.rows.iter().filter_map(|r| r.row.rank).collect();
        assert!(ranks.windows(2).all(|w| w[0] <= w[1]), "{ranks:?}");
        assert_eq!(ranks[0], 1);
        assert!(
            feed.rows
                .iter()
                .flat_map(|r| &r.row.cells)
                .all(|c| c.status != CellStatus::Pending)
        );
    }

    #[test]
    fn the_metadata_rows_never_lend_their_rank_or_score() {
        let feed = at(&ceremony(), Spot::Start);
        assert!(
            feed.rows
                .iter()
                .all(|r| r.row.rank.is_none() && r.row.solved != Some(99))
        );
    }

    #[test]
    fn writes_follow_the_presenters_sequence_and_another_presenter_must_take_over() {
        let mut c = ceremony();
        let step = reveals(&c)[0];
        let at = |presenter: &str, seq, spot| Cursor {
            presenter: presenter.into(),
            seq,
            spot,
        };
        let forward = Spot::Beat {
            step,
            beat: Beat::Resolve,
        };
        assert_eq!(c.write(at("p1", 2, forward), false), Ok(Moved::Moved));
        // A step back with a later number lands.
        assert_eq!(c.write(at("p1", 3, Spot::Start), false), Ok(Moved::Moved));
        assert_eq!(c.cursor.spot, Spot::Start);
        // A late write of the same presenter changes nothing.
        assert_eq!(c.write(at("p1", 2, forward), false), Ok(Moved::Stale));
        assert_eq!(c.cursor.spot, Spot::Start);
        // A second presenter is refused until it takes over.
        assert_eq!(c.write(at("p2", 1, forward), false), Err(Refused::Taken));
        assert_eq!(c.write(at("p2", 1, forward), true), Ok(Moved::Moved));
        assert_eq!(
            c.write(at("p1", 4, Spot::Start), false),
            Err(Refused::Taken)
        );
        // A beat its step does not have is refused.
        assert_eq!(
            c.write(
                at(
                    "p2",
                    2,
                    Spot::Beat {
                        step,
                        beat: Beat::Award
                    }
                ),
                false
            ),
            Err(Refused::NoSuchSpot)
        );
    }
}
