//! The engine: one read of the feeds in, the ranked list out.

use std::collections::HashMap;

use broccoli_server_sdk::board_feed::BoardFeed;
use broccoli_server_sdk::run_feed::RunFeed;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::stories::{self, CLIMB_FRESH_SECONDS, FRESH_SECONDS, Reason, Scene, Stakes, Story, TOP};

/// The most suggestions a list holds: what a director can weigh at a glance
/// and take with the keys 1 to 5.
pub const MAX_SUGGESTIONS: usize = 5;

/// The shot a suggestion puts on air, in the show's own shape.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shot {
    pub scene: &'static str,
    pub params: Map<String, Value>,
}

impl From<&Scene> for Shot {
    fn from(scene: &Scene) -> Self {
        let (scene, params) = match scene {
            Scene::Team(team) => ("team", json!({ "team": team })),
            Scene::FirstSolve(problem) => ("first-solve", json!({ "problem": problem })),
            Scene::Board => ("board", json!({})),
        };
        Shot {
            scene,
            params: params.as_object().cloned().unwrap_or_default(),
        }
    }
}

/// One entry of the list.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Suggestion {
    /// Stable while the story lasts, so a reader keeps its place and the
    /// log can follow it from shown to taken or expired.
    pub id: String,
    pub shot: Shot,
    pub reason: Reason,
    pub stakes: Stakes,
    /// Contest seconds after which the story is no news.
    pub expires_at_seconds: i64,
}

/// A story that began at one read and lasts while it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Since(i64);

/// What one read keeps for the next: the stories that are news because
/// something changed between reads.
#[derive(Debug, Clone, Default)]
pub struct Engine {
    /// Whether the engine has read a board yet. A change needs a before:
    /// an engine started mid-contest finds no new leader and no climb on its
    /// first read.
    read: bool,
    /// The last team that led alone, and since when, while it still leads.
    leader: Option<(i32, Option<Since>)>,
    /// Each ranked team's place at the last read, once it has a result.
    places: HashMap<i32, u32>,
    /// Teams that climbed into the top ten, and since when.
    climbs: HashMap<i32, Since>,
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads the board and runs at `now`, contest seconds, and returns the
    /// list, best first.
    pub fn read(&mut self, board: &BoardFeed, runs: &RunFeed, now: i64) -> Vec<Suggestion> {
        let mut found = Vec::new();
        found.extend(stories::first_solves(runs, now));
        found.extend(self.new_leader(board, now));
        found.extend(stories::solves_after_misses(board, runs, now));
        found.extend(stories::freeze_soon(board, now));
        found.extend(self.top_ten(board, now));
        found.extend(stories::about_to_pass(board, now));
        found.extend(stories::waiting(board, runs, now));
        found.extend(stories::many_tries(board, runs, now));
        self.read = true;
        rank(found)
    }

    fn new_leader(&mut self, board: &BoardFeed, now: i64) -> Option<Story> {
        if let Some(row) = stories::leader(board) {
            let team = row.user_id;
            match self.leader {
                Some((last, _)) if last == team => {}
                // A tie on top in between ends no lead: the same team alone
                // again is no news.
                _ if !self.read => self.leader = Some((team, None)),
                _ => self.leader = Some((team, Some(Since(now)))),
            }
        }
        let (team, Some(Since(since))) = self.leader? else {
            return None;
        };
        let still = stories::leader(board).is_some_and(|row| row.user_id == team);
        (still && now - since <= FRESH_SECONDS).then(|| Story {
            reason: Reason::NewLeader { team },
            stakes: Stakes::High,
            scene: Scene::Team(team),
            weight: 0,
            until_seconds: since + FRESH_SECONDS,
        })
    }

    fn top_ten(&mut self, board: &BoardFeed, now: i64) -> Vec<Story> {
        let places: HashMap<i32, u32> = stories::ranked(board)
            .filter_map(|row| stories::place(row).map(|p| (row.user_id, p)))
            .collect();
        if self.read {
            for (&team, &place) in &places {
                let climbed = place <= TOP && self.places.get(&team).is_some_and(|&was| was > TOP);
                if climbed {
                    self.climbs.insert(team, Since(now));
                }
            }
        }
        self.climbs.retain(|team, Since(since)| {
            now - *since <= CLIMB_FRESH_SECONDS && places.get(team).is_some_and(|&p| p <= TOP)
        });
        self.places = places;
        let mut found: Vec<Story> = self
            .climbs
            .iter()
            .map(|(&team, &Since(since))| {
                let place = self.places[&team];
                Story {
                    reason: Reason::TopTen { team, place },
                    stakes: Stakes::Normal,
                    scene: Scene::Team(team),
                    // Higher up first.
                    weight: -i64::from(place),
                    until_seconds: since + CLIMB_FRESH_SECONDS,
                }
            })
            .collect();
        found.sort_by_key(|s| (-s.weight, s.reason.team()));
        found.truncate(stories::PER_KIND);
        found
    }
}

/// A story's id: its kind and what it is about, which hold while it lasts.
fn id(reason: &Reason) -> String {
    match reason {
        Reason::FirstSolve { problem, .. } => format!("first-solve:{problem}"),
        Reason::NewLeader { team } => format!("new-leader:{team}"),
        Reason::SolveAfterMisses { team, problem, .. } => {
            format!("solve-after-misses:{team}:{problem}")
        }
        Reason::TopTen { team, .. } => format!("top-ten:{team}"),
        Reason::FreezeSoon { .. } => "freeze-soon".to_string(),
        Reason::AboutToPass { team, problem, .. } => format!("about-to-pass:{team}:{problem}"),
        Reason::Waiting { team, problem } => format!("waiting:{team}:{problem}"),
        Reason::ManyTries { team, problem, .. } => format!("many-tries:{team}:{problem}"),
    }
}

/// Orders the stories by stakes, then kind, then weight, then id, so one
/// read always gives one list. A team's shot is suggested once, for its best
/// story; a first solve shows the problem, so it stands beside its team's
/// own story. At most `MAX_SUGGESTIONS`.
fn rank(found: Vec<Story>) -> Vec<Suggestion> {
    let mut found: Vec<(String, Story)> = found.into_iter().map(|s| (id(&s.reason), s)).collect();
    found.sort_by(|(a_id, a), (b_id, b)| {
        a.stakes
            .cmp(&b.stakes)
            .then(a.reason.order().cmp(&b.reason.order()))
            .then(b.weight.cmp(&a.weight))
            .then(a_id.cmp(b_id))
    });
    let mut teams = Vec::new();
    let mut list = Vec::new();
    for (id, story) in found {
        if let Scene::Team(team) = story.scene {
            if teams.contains(&team) {
                continue;
            }
            teams.push(team);
        }
        list.push(Suggestion {
            id,
            shot: Shot::from(&story.scene),
            reason: story.reason,
            stakes: story.stakes,
            expires_at_seconds: story.until_seconds,
        });
        if list.len() == MAX_SUGGESTIONS {
            break;
        }
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stories::tests::{board, runs};

    const UNTRIED: (&str, u32, u32) = ("untried", 0, 0);
    const SOLVED: (&str, u32, u32) = ("solved", 0, 0);

    fn none() -> RunFeed {
        runs(false, &[])
    }

    #[test]
    fn an_engine_started_mid_contest_finds_no_change_on_its_first_read() {
        let mut engine = Engine::new();
        let b = board(
            false,
            &[
                (1, 2, &[SOLVED, SOLVED, UNTRIED]),
                (2, 1, &[SOLVED, UNTRIED, UNTRIED]),
            ],
        );
        assert!(engine.read(&b, &none(), 3000).is_empty());
        assert!(engine.read(&b, &none(), 3001).is_empty(), "nothing changed");
    }

    #[test]
    fn a_new_leader_is_news_while_it_leads_for_ten_minutes() {
        let mut engine = Engine::new();
        let before = board(
            false,
            &[
                (1, 2, &[SOLVED, SOLVED, UNTRIED]),
                (2, 1, &[SOLVED, UNTRIED, UNTRIED]),
            ],
        );
        engine.read(&before, &none(), 3000);
        // Team 101 now leads: rows come in board order.
        let after: BoardFeed = {
            let mut b = board(
                false,
                &[(1, 3, &[SOLVED; 3]), (2, 2, &[SOLVED, SOLVED, UNTRIED])],
            );
            b.rows[0].user_id = 101;
            b.rows[1].user_id = 100;
            b
        };
        let list = engine.read(&after, &none(), 3100);
        assert_eq!(list[0].reason, Reason::NewLeader { team: 101 });
        assert_eq!(list[0].id, "new-leader:101");
        assert_eq!(list[0].shot.scene, "team");
        assert_eq!(list[0].shot.params.get("team"), Some(&json!(101)));
        assert_eq!(list[0].expires_at_seconds, 3100 + FRESH_SECONDS);
        assert_eq!(engine.read(&after, &none(), 3100 + FRESH_SECONDS).len(), 1);
        assert!(
            engine
                .read(&after, &none(), 3101 + FRESH_SECONDS)
                .is_empty()
        );
    }

    #[test]
    fn a_tie_on_top_between_two_leads_of_one_team_is_no_new_lead() {
        let mut engine = Engine::new();
        let alone = board(
            false,
            &[
                (1, 2, &[SOLVED, SOLVED, UNTRIED]),
                (2, 1, &[SOLVED, UNTRIED, UNTRIED]),
            ],
        );
        let tied = board(
            false,
            &[
                (1, 2, &[SOLVED, SOLVED, UNTRIED]),
                (1, 2, &[SOLVED, SOLVED, UNTRIED]),
            ],
        );
        engine.read(&alone, &none(), 3000);
        assert!(engine.read(&tied, &none(), 3100).is_empty());
        assert!(engine.read(&alone, &none(), 3200).is_empty());
    }

    #[test]
    fn a_climb_into_the_top_ten_is_news_for_five_minutes_while_it_holds() {
        let rows = |eleventh: u32| -> BoardFeed {
            board(
                false,
                &[
                    (1, 3, &[SOLVED; 3]),
                    (eleventh, 1, &[SOLVED, UNTRIED, UNTRIED]),
                ],
            )
        };
        let mut engine = Engine::new();
        engine.read(&rows(11), &none(), 3000);
        let list = engine.read(&rows(9), &none(), 3060);
        assert_eq!(list.len(), 1);
        assert_eq!(
            list[0].reason,
            Reason::TopTen {
                team: 101,
                place: 9
            }
        );
        assert_eq!(list[0].stakes, Stakes::Normal);
        assert_eq!(list[0].expires_at_seconds, 3060 + CLIMB_FRESH_SECONDS);
        // The place follows the board while the climb is news.
        assert_eq!(
            engine.read(&rows(7), &none(), 3120)[0].reason,
            Reason::TopTen {
                team: 101,
                place: 7
            }
        );
        assert!(
            engine.read(&rows(12), &none(), 3180).is_empty(),
            "it fell out"
        );
        assert!(
            engine.read(&rows(10), &none(), 3240).len() == 1,
            "and climbed again"
        );
        assert!(
            engine
                .read(&rows(10), &none(), 3241 + CLIMB_FRESH_SECONDS)
                .is_empty()
        );
    }

    #[test]
    fn a_first_result_in_the_top_ten_is_no_climb() {
        let mut engine = Engine::new();
        engine.read(
            &board(
                false,
                &[(1, 1, &[SOLVED, UNTRIED, UNTRIED]), (1, 0, &[UNTRIED; 3])],
            ),
            &none(),
            600,
        );
        let b = board(
            false,
            &[
                (1, 1, &[SOLVED, UNTRIED, UNTRIED]),
                (1, 1, &[SOLVED, UNTRIED, UNTRIED]),
            ],
        );
        assert!(engine.read(&b, &none(), 700).is_empty());
    }

    #[test]
    fn the_list_is_ordered_by_stakes_then_kind_one_shot_a_team_at_most_five() {
        let b = board(
            false,
            &[
                (1, 2, &[("solved", 4, 0), SOLVED, ("rejected", 6, 0)]),
                (2, 1, &[SOLVED, UNTRIED, UNTRIED]),
                (30, 0, &[("rejected", 5, 0), UNTRIED, UNTRIED]),
                (31, 0, &[("rejected", 7, 0), UNTRIED, UNTRIED]),
                (32, 0, &[("rejected", 8, 0), UNTRIED, UNTRIED]),
            ],
        );
        let feed = runs(
            false,
            &[
                (1, 100, "B", 3000, "judged", true, true),
                (2, 100, "A", 3100, "judged", true, false),
                (3, 100, "C", 3150, "judged", false, false),
                (4, 101, "A", 2950, "judged", true, true),
                (5, 102, "A", 3150, "judged", false, false),
                (6, 103, "A", 3150, "judged", false, false),
                (7, 104, "A", 3150, "judged", false, false),
            ],
        );
        let list = Engine::new().read(&b, &feed, 3200);
        let ids: Vec<&str> = list.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                // High: first solves, newest first; then team 100's solve
                // after four misses, beside its first solve of B.
                "first-solve:B",
                "first-solve:A",
                "solve-after-misses:100:A",
                // Filler: the most tried first. Team 100's many tries on C
                // are left out: its shot is already on the list.
                "many-tries:104:A",
                "many-tries:103:A",
            ]
        );
        assert_eq!(list[0].shot.scene, "first-solve");
        assert_eq!(list[0].shot.params.get("problem"), Some(&json!("B")));
        assert_eq!(list[4].stakes, Stakes::Filler);
    }

    #[test]
    fn one_read_always_gives_one_list() {
        let b = board(
            false,
            &[
                (20, 0, &[("rejected", 5, 0), UNTRIED, UNTRIED]),
                (20, 0, &[("rejected", 5, 0), UNTRIED, UNTRIED]),
            ],
        );
        let feed = runs(
            false,
            &[
                (1, 100, "A", 3000, "judged", false, false),
                (2, 101, "A", 3000, "judged", false, false),
            ],
        );
        let first = Engine::new().read(&b, &feed, 3100);
        assert_eq!(first, Engine::new().read(&b, &feed, 3100));
        assert_eq!(first[0].id, "many-tries:100:A", "equal stories go by id");
    }

    #[test]
    fn a_suggestion_serializes_as_readers_take_it() {
        let feed = runs(false, &[(1, 100, "A", 600, "judged", true, true)]);
        let list = Engine::new().read(&board(false, &[]), &feed, 700);
        assert_eq!(
            serde_json::to_value(&list[0]).unwrap(),
            json!({
                "id": "first-solve:A",
                "shot": { "scene": "first-solve", "params": { "problem": "A" } },
                "reason": { "key": "first-solve", "team": 100, "problem": "A" },
                "stakes": "high",
                "expires_at_seconds": 1200,
            })
        );
    }
}
