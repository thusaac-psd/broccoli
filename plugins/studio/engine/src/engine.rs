//! The engine: one read of the feeds in, the ranked list out.

use std::collections::HashMap;

use broccoli_server_sdk::board_feed::{BoardFeed, BoardRow};
use broccoli_server_sdk::run_feed::RunFeed;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::stories::{
    self, CLIMB_FRESH_SECONDS, FRESH_SECONDS, PODIUM, Reason, Scene, Stakes, Story, TOP,
    TRIES_RECENT_SECONDS,
};

/// The longest the engine goes without posting its list: when nothing
/// changes it posts the same list again this often, so its readers know it
/// still runs.
pub const HEARTBEAT_MS: i64 = 2_000;

/// How long a list stands without a post: three heartbeats. Past it, readers
/// get no list and are told the suggestions stopped; one late or lost post
/// is not enough.
pub const STALE_MS: i64 = 3 * HEARTBEAT_MS;

/// The longest a suggestion's id is, in characters: what the studio plugin
/// takes.
pub const ID_MAX: usize = 64;

/// The most suggestions a list holds, one a team. The studio drops what
/// has expired, cannot be shown or was already taken, and serves the first
/// `SERVED` of the rest.
pub const MAX_SUGGESTIONS: usize = 12;

/// The suggestions a reader is served: what a director can weigh at a
/// glance and take with the keys 1 to 5.
pub const SERVED: usize = 5;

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
    /// When the verdict that made the story was given, epoch milliseconds
    /// on the server's clock, as the run feed says: what a replay of the
    /// team's reaction is cut around. None for a story no verdict made.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict_at_ms: Option<i64>,
}

/// How far back the engine reads runs: the longest any story drawn from
/// runs stays news, or looks back for a team's last try.
const KEEP_SECONDS: i64 = if FRESH_SECONDS > TRIES_RECENT_SECONDS {
    FRESH_SECONDS
} else {
    TRIES_RECENT_SECONDS
};

/// The oldest verdict worth sending with a story, in milliseconds: the engine
/// reads runs made in the last `KEEP_SECONDS`, and a run waits to be judged,
/// at worst, as long again and more. A story ages in contest time, which
/// stands still in a pause, so its verdict may be older on the clock: it is
/// still news, and its verdict too old to replay.
pub const VERDICT_MAX_AGE_MS: i64 = 3 * KEEP_SECONDS * 1000;

/// A team's move on the board that is news for a while.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Move {
    /// When the engine saw it, in contest seconds.
    since: i64,
    /// The place it moved up from inside the top ten; `None` for a climb in
    /// from outside it.
    from: Option<u32>,
}

/// How a team stood at one read.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Standing {
    /// Its place, once it has a result.
    place: Option<u32>,
    solved: u32,
    score: f64,
}

impl Standing {
    fn of(row: &BoardRow) -> Self {
        Self {
            place: stories::place(row),
            solved: row.solved.unwrap_or(0),
            score: row.score.unwrap_or(0.0),
        }
    }

    /// Whether the team did something itself since it stood at `was`: a team
    /// also moves up when others are disqualified or judged again, and that
    /// is no story of its own.
    fn improved_on(&self, was: &Self) -> bool {
        self.solved > was.solved || self.score > was.score
    }
}

/// What one read keeps for the next: how the teams stood, and the stories
/// that are news because something changed between reads.
#[derive(Debug, Clone, Default)]
pub struct Engine {
    /// Whether the engine has read a board yet. A change needs a before:
    /// an engine started mid-contest finds no new leader and no move on its
    /// first read.
    read: bool,
    /// The last team that led alone, and since when, while it still leads.
    leader: Option<(i32, Option<i64>)>,
    /// How each ranked team stood at the last read.
    standings: HashMap<i32, Standing>,
    /// Teams that moved into the top ten or up inside it.
    moves: HashMap<i32, Move>,
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads the board and every run of the contest at `now`, seconds on the
    /// contest's clock, which goes on past its end, and returns the list,
    /// best first.
    pub fn read(&mut self, board: &BoardFeed, runs: &RunFeed, now: i64) -> Vec<Suggestion> {
        let solving = stories::solving(runs);
        let runs = recent(runs, now);
        let standings = stories::ranked(board)
            .map(|row| (row.user_id, Standing::of(row)))
            .collect();
        let before = std::mem::replace(&mut self.standings, standings);
        let mut found = Vec::new();
        found.extend(stories::first_solves(&runs, now));
        found.extend(self.new_leader(board, &before, now));
        found.extend(stories::freeze_soon(board, now));
        found.extend(self.moves(board, &before, now));
        found.extend(stories::about_to_pass(board, &runs, now));
        found.extend(stories::waiting(board, &runs, now));
        found.extend(stories::many_tries(board, &runs, now));
        let told: Vec<i32> = found
            .iter()
            .filter(|s| {
                matches!(
                    s.reason,
                    Reason::FirstSolve { .. } | Reason::NewLeader { .. } | Reason::Overtake { .. }
                )
            })
            .filter_map(|s| s.reason.team())
            .collect();
        let solves = stories::solves(board, &runs, &solving, now)
            .into_iter()
            .filter(|s| s.reason.team().is_none_or(|team| !told.contains(&team)))
            .collect();
        found.extend(stories::best(solves));
        // Every other story of a team outranks its work.
        let busy: Vec<i32> = found.iter().filter_map(|s| s.reason.team()).collect();
        let working = stories::working(board, &runs, now)
            .into_iter()
            .filter(|s| s.reason.team().is_none_or(|team| !busy.contains(&team)))
            .collect();
        found.extend(stories::best(working));
        self.read = true;
        let mut list = rank(found);
        for suggestion in &mut list {
            suggestion.verdict_at_ms = stories::verdict_at_ms(&suggestion.reason, &runs, &solving);
        }
        list
    }

    /// Whether `team` stands better by its own doing than `before`; a team
    /// that did not rank at the last read has nothing to compare.
    fn improved(&self, team: i32, before: &HashMap<i32, Standing>) -> bool {
        self.standings
            .get(&team)
            .zip(before.get(&team))
            .is_some_and(|(now, was)| now.improved_on(was))
    }

    fn new_leader(
        &mut self,
        board: &BoardFeed,
        before: &HashMap<i32, Standing>,
        now: i64,
    ) -> Option<Story> {
        if let Some(row) = stories::leader(board) {
            let team = row.user_id;
            match self.leader {
                Some((last, _)) if last == team => {}
                // A tie on top in between ends no lead: the same team alone
                // again is no news.
                // Left on top by others falling, or already there on the
                // first read, it leads with no story.
                _ => self.leader = Some((team, self.improved(team, before).then_some(now))),
            }
        }
        let (team, Some(since)) = self.leader? else {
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

    /// Climbs into the top ten from outside it, and overtakes inside it:
    /// news for `CLIMB_FRESH_SECONDS` from the team's latest move up by its own
    /// doing, while
    /// it stays above where it came from. A further move while the story
    /// lasts keeps where the team came from.
    fn moves(
        &mut self,
        board: &BoardFeed,
        before: &HashMap<i32, Standing>,
        now: i64,
    ) -> Vec<Story> {
        let placed = |standings: &HashMap<i32, Standing>| -> HashMap<i32, u32> {
            standings
                .iter()
                .filter_map(|(&team, standing)| standing.place.map(|p| (team, p)))
                .collect()
        };
        let places = placed(&self.standings);
        let earlier = placed(before);
        let ranks = stories::ranks(board);
        if self.read && ranks {
            for (&team, &place) in &places {
                let Some(&was) = earlier.get(&team) else {
                    continue;
                };
                if place > TOP || place >= was || !self.improved(team, before) {
                    continue;
                }
                // A team still on the move keeps where it came from.
                let from = match self.moves.get(&team) {
                    Some(earlier) => earlier.from,
                    None => (was <= TOP).then_some(was),
                };
                self.moves.insert(team, Move { since: now, from });
            }
        }
        self.moves.retain(|team, step| {
            now - step.since <= CLIMB_FRESH_SECONDS
                && ranks
                && places
                    .get(team)
                    .is_some_and(|&p| p <= TOP && step.from.is_none_or(|from| p < from))
        });
        let (mut climbs, mut overtakes): (Vec<Story>, Vec<Story>) = self
            .moves
            .iter()
            .map(|(&team, step)| {
                let place = places[&team];
                let tied = places
                    .iter()
                    .any(|(&other, &p)| other != team && p == place);
                let (reason, stakes) = match step.from {
                    None => (Reason::TopTen { team, place }, Stakes::Normal),
                    Some(from) => (
                        Reason::Overtake {
                            team,
                            place,
                            from,
                            tied,
                        },
                        if place <= PODIUM {
                            Stakes::High
                        } else {
                            Stakes::Normal
                        },
                    ),
                };
                Story {
                    reason,
                    stakes,
                    scene: Scene::Team(team),
                    // Higher up first.
                    weight: -i64::from(place),
                    until_seconds: step.since + CLIMB_FRESH_SECONDS,
                }
            })
            .partition(|story| matches!(story.reason, Reason::TopTen { .. }));
        for kind in [&mut climbs, &mut overtakes] {
            kind.sort_by_key(|s| (-s.weight, s.reason.team()));
            kind.truncate(stories::PER_KIND);
        }
        climbs.extend(overtakes);
        climbs
    }
}

/// The runs of `feed` made in the last `KEEP_SECONDS`, latest first.
fn recent(feed: &RunFeed, now: i64) -> RunFeed {
    let mut runs: Vec<_> = feed
        .runs
        .iter()
        .filter(|run| now - run.at_seconds <= KEEP_SECONDS)
        .cloned()
        .collect();
    runs.sort_by_key(|run| std::cmp::Reverse(run.id));
    RunFeed {
        held_back: feed.held_back,
        runs,
        more: false,
    }
}

/// A story's id: its kind and what it is about, which hold while it lasts.
/// A story that is one event of a kind a team can have again (a lead, a
/// move, a run) ends with when it stops being news, `until`, so the next
/// such event is a new story. A problem's label goes in escaped, so the id has no space in it and its
/// parts stay apart; one past `ID_MAX` keeps its start and a hash of all of
/// it.
fn id(reason: &Reason, until: i64) -> String {
    let full = match reason {
        // With its team, so a first solve corrected to another team is news.
        Reason::FirstSolve { team, problem } => format!("first-solve:{team}:{}", label(problem)),
        Reason::NewLeader { team } => format!("new-leader:{team}:{until}"),
        Reason::Overtake { team, .. } => format!("overtake:{team}:{until}"),
        Reason::SolveAfterMisses { team, problem, .. } => {
            format!("solve-after-misses:{team}:{}", label(problem))
        }
        Reason::TopTen { team, .. } => format!("top-ten:{team}:{until}"),
        Reason::Solve { team, problem, .. } => format!("solve:{team}:{}", label(problem)),
        Reason::FreezeSoon { .. } => "freeze-soon".to_string(),
        Reason::AboutToPass { team, problem, .. } => {
            format!("about-to-pass:{team}:{}:{until}", label(problem))
        }
        Reason::Waiting { team, problem } => {
            format!("waiting:{team}:{}:{until}", label(problem))
        }
        Reason::Working { team, problem } => {
            format!("working:{team}:{}:{until}", label(problem))
        }
        Reason::ManyTries { team, problem, .. } => {
            format!("many-tries:{team}:{}", label(problem))
        }
    };
    if full.chars().count() <= ID_MAX {
        return full;
    }
    // FNV-1a: the same id on every read, with nothing to seed.
    let hash = full.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    let start: String = full.chars().take(ID_MAX - 17).collect();
    format!("{start}#{hash:016x}")
}

/// A problem's label as an id part: each byte of a space, a control
/// character, `%` or `:` written `%XX`, the rest as it is.
fn label(text: &str) -> String {
    let mut part = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_whitespace() || c.is_control() || c == '%' || c == ':' {
            let mut bytes = [0; 4];
            for b in c.encode_utf8(&mut bytes).bytes() {
                part.push_str(&format!("%{b:02X}"));
            }
        } else {
            part.push(c);
        }
    }
    part
}

/// Orders the stories by stakes, then kind, then weight, then id, so one
/// read always gives one list. A team's shot is suggested once, for its best
/// story; a first solve shows the problem, so it stands beside its team's
/// own story. At most `MAX_SUGGESTIONS`.
fn rank(found: Vec<Story>) -> Vec<Suggestion> {
    let mut found: Vec<(String, Story)> = found
        .into_iter()
        .map(|s| (id(&s.reason, s.until_seconds), s))
        .collect();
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
            verdict_at_ms: None,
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
    use crate::stories::tests::{Row, board, runs};

    const UNTRIED: (&str, u32, u32) = ("untried", 0, 0);
    const SOLVED: (&str, u32, u32) = ("solved", 0, 0);

    fn none() -> RunFeed {
        runs(false, &[])
    }

    /// The studio plugin's rule for an id.
    fn takes(id: &str) -> bool {
        !id.is_empty()
            && id.chars().count() <= ID_MAX
            && !id.chars().any(|c| c.is_whitespace() || c.is_control())
    }

    #[test]
    fn an_id_escapes_a_label_with_a_space_and_stays_one_per_story() {
        let waiting = |problem: &str| Reason::Waiting {
            team: 7,
            problem: problem.to_string(),
        };
        assert_eq!(id(&waiting("A"), 9), "waiting:7:A:9");
        assert_eq!(id(&waiting("甲"), 9), "waiting:7:甲:9");
        assert_eq!(id(&waiting("A 1"), 9), "waiting:7:A%201:9");
        assert_eq!(id(&waiting("A:1"), 9), "waiting:7:A%3A1:9");
        // `%` itself is escaped, so no label reads as another's escape.
        assert_eq!(id(&waiting("A%201"), 9), "waiting:7:A%25201:9");
        assert_eq!(id(&waiting("甲\u{3000}乙"), 9), "waiting:7:甲%E3%80%80乙:9");
        for problem in ["A 1", "B\t2", "A:1", "A%201", "甲\u{3000}乙"] {
            assert!(takes(&id(&waiting(problem), 9)), "{problem:?}");
        }
    }

    #[test]
    fn an_id_past_the_longest_keeps_its_start_and_a_hash_of_all_of_it() {
        // Eight wide spaces between two letters, ten characters: the longest
        // label a contest takes, 105 characters in the id once escaped.
        let wide = |last: &str| Reason::SolveAfterMisses {
            team: i32::MIN,
            problem: format!("A{}{last}", "\u{3000}".repeat(8)),
            misses: 3,
        };
        let (one, two) = (id(&wide("B"), 9), id(&wide("C"), 9));
        assert!(takes(&one) && takes(&two), "{one} {two}");
        assert_eq!(one.chars().count(), ID_MAX);
        assert!(one.starts_with("solve-after-misses:-2147483648:A%E3%80%80"));
        assert_ne!(one, two, "the hash tells them apart");
        assert_eq!(one, id(&wide("B"), 9), "the same on every read");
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
        assert_eq!(list[0].id, "new-leader:101:3700");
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
        let ids: Vec<String> = engine
            .read(&tied, &none(), 3100)
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(
            ids,
            ["overtake:101:3400"],
            "drawing level is a move up, not a lead"
        );
        let list = engine.read(&tied, &none(), 3110);
        assert_eq!(
            list[0].reason,
            Reason::Overtake {
                team: 101,
                place: 1,
                from: 2,
                tied: true
            }
        );
        assert_eq!(list[0].stakes, Stakes::High);
        assert!(engine.read(&alone, &none(), 3200).is_empty());
    }

    #[test]
    fn a_climb_into_the_top_ten_is_news_for_five_minutes_while_it_holds() {
        // Better placed, it solved more.
        let rows = |eleventh: u32| -> BoardFeed {
            board(
                false,
                &[
                    (1, 30, &[SOLVED; 3]),
                    (eleventh, 20 - eleventh, &[SOLVED, UNTRIED, UNTRIED]),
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
    fn the_newest_first_solve_leads_however_many_came_in_the_same_minute() {
        let b = board(false, &[]);
        let mut engine = Engine::new();
        let labels = ["A", "B", "C", "D", "E", "F", "G"];
        let mut feed = Vec::new();
        for (i, label) in labels.iter().enumerate() {
            let at = 1_500 + 5 * i as i64;
            feed.push((
                i as i32 + 1,
                100 + i as i32,
                *label,
                at,
                "judged",
                true,
                true,
            ));
            for now in [at + 1, at + 59] {
                let list = engine.read(&b, &runs(false, &feed), now);
                assert_eq!(
                    list[0].id,
                    format!("first-solve:{}:{label}", 100 + i),
                    "at {now}"
                );
            }
        }
    }

    #[test]
    fn a_first_solve_is_news_for_ten_minutes_and_ends_with_its_run() {
        let b = board(false, &[(1, 1, &[SOLVED, UNTRIED, UNTRIED])]);
        let feed = runs(false, &[(1, 100, "A", 600, "judged", true, true)]);
        let mut engine = Engine::new();
        assert_eq!(engine.read(&b, &feed, 600)[0].id, "first-solve:100:A");
        assert_eq!(engine.read(&b, &feed, 600 + FRESH_SECONDS).len(), 1);
        assert!(engine.read(&b, &feed, 601 + FRESH_SECONDS).is_empty());
        // Its problem withdrawn or its team removed, the run is on the feed
        // no more, and nothing names them.
        assert!(!engine.read(&b, &feed, 700).is_empty());
        assert!(engine.read(&b, &none(), 701).is_empty());
    }

    #[test]
    fn a_first_solve_corrected_to_another_team_is_a_new_story() {
        let b = board(false, &[]);
        let mut engine = Engine::new();
        let id = |engine: &mut Engine, team| {
            let feed = runs(false, &[(team, team, "A", 600, "judged", true, true)]);
            engine.read(&b, &feed, 610)[0].id.clone()
        };
        assert_ne!(id(&mut engine, 100), id(&mut engine, 101));
    }

    #[test]
    fn a_team_moved_up_by_others_falling_did_nothing_worth_a_story() {
        let one = &[SOLVED, UNTRIED, UNTRIED][..];
        let mut engine = Engine::new();
        let before = board(false, &[(1, 2, &[SOLVED, SOLVED, UNTRIED]), (4, 1, one)]);
        engine.read(&before, &none(), 3000);
        // The leader is disqualified: the next team leads, from fourth.
        let mut after = board(false, &[(1, 2, one), (1, 1, one)]);
        after.rows[0].disqualified = true;
        after.rows[0].rank = None;
        assert!(engine.read(&after, &none(), 3010).is_empty());
        // It solves one more: still the leader it was.
        after.rows[1].solved = Some(2);
        assert!(engine.read(&after, &none(), 3020).is_empty());
    }

    #[test]
    fn a_teams_bigger_story_outranks_its_solve() {
        let b = board(
            false,
            &[
                (1, 2, &[SOLVED, ("solved", 4, 0), UNTRIED]),
                (2, 1, &[SOLVED, UNTRIED, UNTRIED]),
                (3, 1, &[UNTRIED, UNTRIED, SOLVED]),
            ],
        );
        let feed = runs(
            false,
            &[
                (1, 100, "A", 500, "judged", true, false),
                (2, 100, "B", 560, "judged", true, false),
                (3, 101, "A", 570, "judged", true, false),
                (4, 102, "C", 580, "judged", true, true),
            ],
        );
        let ids: Vec<String> = Engine::new()
            .read(&b, &feed, 600)
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(
            ids,
            ["first-solve:102:C", "solve:101:A", "solve:100:B"],
            "102's first solve tells more than its solve; in the top ten every \
             solve is high, the newest first"
        );
    }

    #[test]
    fn a_result_ends_the_wait_for_it() {
        let frozen = board(
            true,
            &[
                (1, 2, &[SOLVED, SOLVED, UNTRIED]),
                (2, 1, &[SOLVED, ("pending", 0, 1), UNTRIED]),
            ],
        );
        let mut engine = Engine::new();
        let pending = runs(true, &[(9, 101, "B", 3000, "pending", false, false)]);
        assert_eq!(
            engine.read(&frozen, &pending, 3010)[0].id,
            "waiting:101:B:3120"
        );
        let judged = board(
            false,
            &[
                (1, 2, &[SOLVED, SOLVED, UNTRIED]),
                (2, 1, &[SOLVED, ("rejected", 1, 0), UNTRIED]),
            ],
        );
        let result = runs(false, &[(9, 101, "B", 3000, "judged", false, false)]);
        let ids: Vec<String> = engine
            .read(&judged, &result, 3020)
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(ids, ["working:101:B:3180"], "no wait, only the work");
    }

    #[test]
    fn teams_at_work_are_listed_newest_first_three_at_a_time() {
        let b = board(false, &[(1, 1, &[SOLVED, UNTRIED, UNTRIED])]);
        // Five teams below, each with a run in the last minutes.
        let feed = runs(
            false,
            &[
                (1, 900, "B", 560, "judged", false, false),
                (2, 901, "B", 580, "judged", false, false),
                (3, 902, "C", 590, "pending", false, false),
                (4, 903, "C", 570, "judged", false, false),
                (5, 904, "C", 550, "judged", false, false),
            ],
        );
        let list = Engine::new().read(&b, &feed, 600);
        let teams: Vec<i32> = list.iter().filter_map(|s| s.reason.team()).collect();
        assert_eq!(teams, [902, 901, 903]);
        assert!(list.iter().all(|s| s.stakes == Stakes::Filler));
        assert_eq!(
            list[0].reason,
            Reason::Working {
                team: 902,
                problem: "C".into()
            },
            "a run still waiting counts"
        );
    }

    #[test]
    fn places_at_the_top_count_once_ten_teams_have_a_result() {
        let b = crate::stories::tests::few(false, &[(1, 1, &[SOLVED, UNTRIED, UNTRIED])]);
        let feed = runs(false, &[(1, 100, "A", 590, "judged", true, false)]);
        let list = Engine::new().read(&b, &feed, 600);
        assert_eq!(list[0].reason.team(), Some(100));
        assert_eq!(list[0].stakes, Stakes::Filler, "first of one is no top ten");
        let full = board(false, &[(1, 1, &[SOLVED, UNTRIED, UNTRIED])]);
        assert_eq!(
            Engine::new().read(&full, &feed, 600)[0].stakes,
            Stakes::High
        );
    }

    #[test]
    fn a_move_up_inside_the_top_ten_is_an_overtake_high_into_the_top_three() {
        let at = |places: &[u32]| -> BoardFeed {
            // Better placed, it solved more.
            let rows: Vec<Row> = places
                .iter()
                .map(|&p| (p, 20 - p, &[SOLVED, UNTRIED, UNTRIED][..]))
                .collect();
            board(false, &rows)
        };
        let mut engine = Engine::new();
        assert!(engine.read(&at(&[1, 5, 7]), &none(), 3000).is_empty());
        let list = engine.read(&at(&[1, 2, 5]), &none(), 3060);
        assert_eq!(
            list.iter()
                .map(|s| (&s.reason, s.stakes))
                .collect::<Vec<_>>(),
            [
                (
                    &Reason::Overtake {
                        team: 101,
                        place: 2,
                        from: 5,
                        tied: false
                    },
                    Stakes::High
                ),
                (
                    &Reason::Overtake {
                        team: 102,
                        place: 5,
                        from: 7,
                        tied: false
                    },
                    Stakes::Normal
                ),
            ]
        );
        assert_eq!(list[0].id, "overtake:101:3360");
        // Falling back to where it came from ends the story.
        let list = engine.read(&at(&[1, 5, 4]), &none(), 3120);
        assert_eq!(list.len(), 1);
        assert_eq!(
            list[0].reason,
            Reason::Overtake {
                team: 102,
                place: 4,
                from: 7,
                tied: false
            }
        );
        // Its second move keeps where it came from and is news anew.
        assert_eq!(
            engine
                .read(&at(&[1, 5, 4]), &none(), 3120 + CLIMB_FRESH_SECONDS)
                .len(),
            1
        );
        assert!(
            engine
                .read(&at(&[1, 5, 4]), &none(), 3121 + CLIMB_FRESH_SECONDS)
                .is_empty()
        );
    }

    #[test]
    fn a_team_with_a_new_lead_is_suggested_once_for_its_best_story() {
        let mut engine = Engine::new();
        let before = board(
            false,
            &[
                (1, 2, &[SOLVED, SOLVED, UNTRIED]),
                (2, 1, &[SOLVED, UNTRIED, UNTRIED]),
            ],
        );
        engine.read(&before, &none(), 3000);
        let mut after = board(
            false,
            &[(1, 3, &[SOLVED; 3]), (2, 2, &[SOLVED, SOLVED, UNTRIED])],
        );
        after.rows[0].user_id = 101;
        after.rows[1].user_id = 100;
        let list = engine.read(&after, &none(), 3100);
        let ids: Vec<&str> = list.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(
            ids,
            ["new-leader:101:3700"],
            "its overtake from second is the same shot"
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
    fn the_list_is_ordered_by_stakes_then_kind_one_shot_a_team() {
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
                // High: first solves, newest first. Team 100's solve of A
                // is told by its first solve of B.
                "first-solve:100:B",
                "first-solve:101:A",
                // Normal: team 100, in the top ten, keeps trying C.
                "many-tries:100:C",
                // Filler: the most tried first.
                "many-tries:104:A",
                "many-tries:103:A",
                // Team 102's many tries are fourth of their kind, so it is
                // listed at work.
                "working:102:A:3330",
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
                "id": "first-solve:100:A",
                "shot": { "scene": "first-solve", "params": { "problem": "A" } },
                "reason": { "key": "first-solve", "team": 100, "problem": "A" },
                "stakes": "high",
                "expires_at_seconds": 1200,
                "verdict_at_ms": 600_500,
            })
        );
    }
}
