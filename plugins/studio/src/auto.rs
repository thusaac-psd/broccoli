//! Auto: which move the server makes on the show when the director's
//! suggestions are posted, by the rules in the engine note's frozen set.
//! It runs once a post, and a post comes at least every heartbeat, so every
//! time here is met at the first post after it. Kept off wasm so it
//! unit-tests on the host with the clock in the test's hands.

use broccoli_studio_engine::Stakes;

use crate::show::{self, Move, STANDINGS, Shot, Show};
use crate::suggestions::Suggestion;

/// R1: the least a shot stays on air before a normal or filler story
/// replaces it.
pub const LEAST_ON_AIR_MS: i64 = 12_000;
/// R5: a high story replaces the standings, a normal or a filler shot once
/// it has run this long.
pub const FLICKER_MS: i64 = 3_000;
/// R5: and a high story's shot once it has run this long.
pub const HIGH_HOLD_MS: i64 = 8_000;
/// R2: a team or first-solve shot goes back to the standings after this.
pub const STORY_MAX_MS: i64 = 60_000;
/// R2: and a filler shot after this.
pub const FILLER_MAX_MS: i64 = 30_000;
/// R3: Auto leaves a team this long before a high story of it.
pub const RETURN_HIGH_MS: i64 = 90_000;
/// R3: and this long before a normal or filler story of it.
pub const RETURN_MS: i64 = 4 * 60_000;
/// R10: the standings run this long before a filler replaces them.
pub const FILLER_AFTER_MS: i64 = 30_000;
/// R10: with nothing served, the standings turn a page at most this often.
pub const PAGE_MS: i64 = 60_000;
/// The rows on a page of the standings, as the overlay draws them
/// (`BOARD_ROWS` in the frontend's `cells.ts`).
pub const BOARD_ROWS: usize = 13;
/// The most pages Auto turns through: the top of the standings.
pub const PAGES_MAX: u32 = 4;

/// The pages Auto turns through for a contest of `teams` teams.
pub fn pages(teams: usize) -> u32 {
    let all = teams.div_ceil(BOARD_ROWS).max(1);
    u32::try_from(all).unwrap_or(u32::MAX).min(PAGES_MAX)
}

/// How much the shot on air matters to Auto: the stakes of the story it
/// took the shot for; none for the standings; a team or first solve put on
/// air by hand counts as a normal story.
fn on_air_stakes(show: &Show) -> Option<Stakes> {
    let program = &show.program;
    if show.auto.own.as_ref() == Some(program) {
        return show.auto.own_stakes;
    }
    (program.scene != STANDINGS).then_some(Stakes::Normal)
}

/// Whether `shot` is on air as `program`: the same scene, with `program`
/// holding all of `shot`'s params (a team's view added on air still counts).
pub fn on_air(shot: &Shot, program: &Shot) -> bool {
    shot.scene == program.scene
        && shot
            .params
            .iter()
            .all(|(key, value)| program.params.get(key) == Some(value))
}

/// The move Auto makes at `now_ms` on `show`, from `served` (the list as
/// readers get it, best first: nothing expired, unshowable or told), for a
/// contest whose standings run to `pages` pages; none when Auto waits.
pub fn step(show: &Show, served: &[Suggestion], pages: u32, now_ms: i64) -> Option<Move> {
    show::auto_waits(show, now_ms).ok()?;
    let program = &show.program;
    let on_board = program.scene == STANDINGS;
    let stakes = on_air_stakes(show);
    let ran = show.on_air_at_ms.map_or(i64::MAX, |at| now_ms - at);
    let shown = |s: &Suggestion| s.team().and_then(|t| show.auto.shown_at(i64::from(t)));
    // R3, and nothing already on air.
    let passes = |s: &Suggestion| {
        if on_air(&s.shot, program) || (on_board && s.shot.scene == STANDINGS) {
            return false;
        }
        let window = if s.stakes == Stakes::High {
            RETURN_HIGH_MS
        } else {
            RETURN_MS
        };
        shown(s).is_none_or(|at| now_ms - at >= window)
    };
    let cut = |s: &Suggestion| Move::AutoCut {
        shot: s.shot.clone(),
        why: s.reason.clone(),
        stakes: s.stakes,
        verdict_at_ms: s.verdict_at_ms,
        screens: true,
    };
    // R5: a high story, after the standings, a normal or a filler shot has
    // run 3 s, and a high story's shot 8 s.
    if let Some(high) = served
        .iter()
        .find(|s| s.stakes == Stakes::High && passes(s))
    {
        let hold = if stakes == Some(Stakes::High) {
            HIGH_HOLD_MS
        } else {
            FLICKER_MS
        };
        if ran >= hold {
            return Some(cut(high));
        }
    }
    // R2: back to the standings.
    let longest = if stakes == Some(Stakes::Filler) {
        FILLER_MAX_MS
    } else {
        STORY_MAX_MS
    };
    if !on_board && ran >= longest {
        return Some(Move::AutoReturn);
    }
    // R4: a normal story replaces the standings or a filler shot after 12 s.
    // R10 and R6: a filler replaces the standings after 30 s, the team
    // shown least recently first, a team never shown before any.
    if ran >= LEAST_ON_AIR_MS && (on_board || stakes == Some(Stakes::Filler)) {
        if let Some(normal) = served
            .iter()
            .find(|s| s.stakes == Stakes::Normal && passes(s))
        {
            return Some(cut(normal));
        }
        if on_board && ran >= FILLER_AFTER_MS {
            let filler = served
                .iter()
                .filter(|s| s.stakes == Stakes::Filler && passes(s))
                .min_by_key(|s| shown(s).unwrap_or(i64::MIN));
            if let Some(filler) = filler {
                return Some(cut(filler));
            }
        }
    }
    // R10: with nothing served, the standings turn a page a minute, unless
    // the director centred them on a team, which no page shows.
    let centred = program.params.contains_key(show::AROUND);
    if on_board && !centred && served.is_empty() && pages > 1 {
        let since = show
            .auto
            .paged_at_ms
            .map_or(ran, |at| (now_ms - at).min(ran));
        if since >= PAGE_MS {
            let page = program
                .params
                .get(show::PAGE)
                .and_then(serde_json::Value::as_u64)
                .and_then(|page| u32::try_from(page).ok())
                .unwrap_or(0);
            return Some(Move::AutoPage((page + 1) % pages));
        }
    }
    None
}

/// How far ahead [`next_cut`] looks: past it, too much can change for a
/// feed to be worth holding open.
pub const NEXT_WITHIN_MS: i64 = 30_000;

/// The shot Auto cuts to next, if `show` and `served` stay as they are and
/// that cut comes within [`NEXT_WITHIN_MS`]; none when Auto waits longer or
/// goes back to the standings first. It asks [`step`] at each time one of
/// its rules comes due, so the two never disagree.
pub fn next_cut(show: &Show, served: &[Suggestion], pages: u32, now_ms: i64) -> Option<Shot> {
    let on_air_at = show.on_air_at_ms.unwrap_or(now_ms);
    let ran = [
        FLICKER_MS,
        HIGH_HOLD_MS,
        LEAST_ON_AIR_MS,
        FILLER_AFTER_MS,
        FILLER_MAX_MS,
        STORY_MAX_MS,
    ]
    .map(|wait| on_air_at + wait);
    let quiet = show.manual_at_ms.map(|at| at + show::MANUAL_QUIET_MS);
    let returns = served
        .iter()
        .filter_map(|s| show.auto.shown_at(i64::from(s.team()?)))
        .flat_map(|at| [at + RETURN_HIGH_MS, at + RETURN_MS]);
    let mut due: Vec<i64> = ran
        .into_iter()
        .chain(quiet)
        .chain(returns)
        .filter(|at| (now_ms..=now_ms + NEXT_WITHIN_MS).contains(at))
        .chain([now_ms])
        .collect();
    due.sort_unstable();
    due.into_iter()
        .find_map(|at| step(show, served, pages, at))
        .and_then(|mv| match mv {
            Move::AutoCut { shot, .. } => Some(shot),
            _ => None,
        })
}

/// `show` after Auto's `mv`, decided on the show at version `decided`: a
/// compare-and-set, so a move by hand that came first wins, and Auto makes
/// no move. A lost race or a wait is no error: the next post decides again.
pub fn made(current: &Show, decided: i64, mv: Move, now_ms: i64, by: &str) -> Option<Show> {
    show::apply(current, decided, mv, now_ms, by).ok()
}

#[cfg(test)]
mod tests {
    use broccoli_studio_engine::Reason;
    use serde_json::json;

    use super::*;
    use crate::show::{Note, standings};

    const S: i64 = 1000;

    fn team(id: i64) -> Shot {
        Shot {
            scene: "team".into(),
            params: json!({ "team": id }).as_object().cloned().unwrap(),
        }
    }

    fn story(id: &str, team_id: i32, stakes: Stakes) -> Suggestion {
        Suggestion {
            id: id.into(),
            shot: team(i64::from(team_id)),
            reason: Reason::Working {
                team: team_id,
                problem: "C".into(),
            },
            stakes,
            expires_at_seconds: 10_000,
            verdict_at_ms: None,
        }
    }

    fn high(team_id: i32) -> Suggestion {
        story(&format!("h{team_id}"), team_id, Stakes::High)
    }

    fn normal(team_id: i32) -> Suggestion {
        story(&format!("n{team_id}"), team_id, Stakes::Normal)
    }

    fn filler(team_id: i32) -> Suggestion {
        story(&format!("f{team_id}"), team_id, Stakes::Filler)
    }

    /// Auto on, the standings on air since time 0, nothing done by hand.
    fn on() -> Show {
        let show = Show {
            program: standings(0),
            on_air_at_ms: Some(0),
            ..Show::default()
        };
        show::apply(&show, 0, Move::AutoOn, 0, "dana").unwrap()
    }

    /// Runs Auto on `show` with `served` at `now`, making its move.
    fn run(show: &Show, served: &[Suggestion], now: i64) -> (Show, Option<Move>) {
        match step(show, served, 4, now) {
            Some(mv) => {
                let next = made(show, show.version, mv.clone(), now, "dana").unwrap();
                (next, Some(mv))
            }
            None => (show.clone(), None),
        }
    }

    fn on_team(show: &Show) -> Option<i64> {
        show::shot_team(&show.program)
    }

    #[test]
    fn a_high_story_interrupts_the_standings_after_3_seconds() {
        let show = Show {
            on_air_at_ms: Some(10 * S),
            ..on()
        };
        assert_eq!(run(&show, &[high(7)], 12_999).1, None);
        let (show, mv) = run(&show, &[high(7)], 13 * S);
        assert!(matches!(mv, Some(Move::AutoCut { .. })));
        assert_eq!(on_team(&show), Some(7));
        assert_eq!(show.auto.own_stakes, Some(Stakes::High));
        assert!(matches!(show.auto.last, Some(Note::Cut { .. })));
    }

    #[test]
    fn a_high_story_replaces_a_normal_or_filler_shot_after_3_seconds() {
        for stakes in [Stakes::Normal, Stakes::Filler] {
            let (show, _) = run(&on(), &[story("x", 5, stakes)], 40 * S);
            assert_eq!(on_team(&show), Some(5), "{stakes:?}");
            assert_eq!(run(&show, &[high(7)], 42_999).1, None, "{stakes:?}");
            let (show, _) = run(&show, &[high(7)], 43 * S);
            assert_eq!(on_team(&show), Some(7), "{stakes:?}");
        }
    }

    #[test]
    fn a_high_story_waits_8_seconds_on_another_high_shot() {
        let (show, _) = run(&on(), &[high(5)], 10 * S);
        assert_eq!(run(&show, &[high(7)], 17_999).1, None);
        let (show, _) = run(&show, &[high(7)], 18 * S);
        assert_eq!(on_team(&show), Some(7));
    }

    #[test]
    fn a_normal_story_takes_over_the_standings_after_12_seconds() {
        let show = Show {
            on_air_at_ms: Some(100 * S),
            ..on()
        };
        assert_eq!(run(&show, &[normal(7)], 111_999).1, None);
        let (show, _) = run(&show, &[normal(7)], 112 * S);
        assert_eq!(on_team(&show), Some(7));
        assert_eq!(show.auto.own_stakes, Some(Stakes::Normal));
    }

    #[test]
    fn a_normal_story_replaces_filler_but_never_a_normal_or_high_shot() {
        let (show, _) = run(&on(), &[filler(5)], 40 * S);
        assert_eq!(show.auto.own_stakes, Some(Stakes::Filler));
        assert_eq!(run(&show, &[normal(7)], 51_999).1, None);
        let (show, _) = run(&show, &[normal(7)], 52 * S);
        assert_eq!(on_team(&show), Some(7));
        // On a normal shot, another normal story waits until the standings.
        assert!(!matches!(
            run(&show, &[normal(8)], 100 * S).1,
            Some(Move::AutoCut { .. })
        ));
        let (show, _) = run(&on(), &[high(5)], 40 * S);
        assert_eq!(run(&show, &[normal(7)], 90 * S).1, None);
    }

    #[test]
    fn filler_takes_over_the_standings_only_after_30_seconds() {
        let show = Show {
            on_air_at_ms: Some(100 * S),
            ..on()
        };
        assert_eq!(run(&show, &[filler(7)], 129_999).1, None);
        let (show, _) = run(&show, &[filler(7)], 130 * S);
        assert_eq!(on_team(&show), Some(7));
        // Filler never replaces filler.
        assert!(!matches!(
            run(&show, &[filler(8)], 150 * S).1,
            Some(Move::AutoCut { .. })
        ));
    }

    #[test]
    fn filler_goes_to_the_team_shown_least_recently_never_shown_first() {
        let mut show = on();
        show.auto.shown = vec![
            show::Recent {
                team: 8,
                at_ms: -900 * S,
            },
            show::Recent {
                team: 7,
                at_ms: -600 * S,
            },
        ];
        let list = [filler(7), filler(8), filler(9)];
        assert_eq!(on_team(&run(&show, &list, 30 * S).0), Some(9));
        assert_eq!(on_team(&run(&show, &list[..2], 30 * S).0), Some(8));
    }

    /// The team of the cut `next_cut` names.
    fn next(show: &Show, served: &[Suggestion], now: i64) -> Option<i64> {
        next_cut(show, served, 4, now).and_then(|shot| show::shot_team(&shot))
    }

    #[test]
    fn the_next_cut_is_named_before_its_time_and_is_the_one_auto_makes() {
        for (stakes, wait) in [
            (Stakes::High, FLICKER_MS),
            (Stakes::Normal, LEAST_ON_AIR_MS),
            (Stakes::Filler, FILLER_AFTER_MS),
        ] {
            let list = [story("x", 7, stakes)];
            assert_eq!(next(&on(), &list, 0), Some(7), "{stakes:?}");
            assert_eq!(run(&on(), &list, wait - 1).1, None, "{stakes:?}");
            assert_eq!(on_team(&run(&on(), &list, wait).0), Some(7), "{stakes:?}");
        }
        // Of a filler and a normal story, the normal one comes due first.
        assert_eq!(next(&on(), &[filler(5), normal(7)], 0), Some(7));
    }

    #[test]
    fn no_next_cut_is_named_while_auto_would_wait_or_go_back_first() {
        assert_eq!(next(&on(), &[], 0), None);
        // On a high story, a normal one waits for the standings.
        let (show, _) = run(&on(), &[high(5)], 10 * S);
        assert_eq!(next(&show, &[normal(7)], 11 * S), None);
        assert_eq!(next(&show, &[normal(7)], 65 * S), None);
        // The next high story is named, after the 8 s of this one.
        assert_eq!(next(&show, &[high(7)], 11 * S), Some(7));
        // The team on air is not its own next cut.
        assert_eq!(next(&show, &[high(5)], 11 * S), None);
        let paused = show::apply(&on(), 1, Move::AutoPause(true), 0, "dana").unwrap();
        assert_eq!(next(&paused, &[high(7)], 0), None);
    }

    #[test]
    fn a_move_by_hand_or_a_team_just_shown_puts_the_next_cut_off() {
        let by_hand = Show {
            manual_at_ms: Some(5 * S),
            ..on()
        };
        assert_eq!(next(&by_hand, &[high(7)], 6 * S), Some(7));
        assert_eq!(run(&by_hand, &[high(7)], 24_999).1, None);
        let mut shown = on();
        shown.auto.shown = vec![show::Recent {
            team: 7,
            at_ms: -40 * S,
        }];
        // Due at 50 s: too far ahead at 19 s, named from 20 s.
        assert_eq!(next(&shown, &[high(7)], 19 * S), None);
        assert_eq!(next(&shown, &[high(7)], 20 * S), Some(7));
        assert_eq!(next(&shown, &[high(7), high(8)], 19 * S), Some(8));
    }

    #[test]
    fn auto_goes_back_to_the_standings_after_60_or_30_seconds() {
        let (show, _) = run(&on(), &[normal(7)], 20 * S);
        assert_eq!(run(&show, &[], 79_999).1, None);
        let (back, mv) = run(&show, &[], 80 * S);
        assert_eq!(mv, Some(Move::AutoReturn));
        assert_eq!(back.program, standings(0));
        assert_eq!(back.auto.own, None);
        assert_eq!(back.auto.last, Some(Note::Return { at_ms: 80 * S }));
        let (show, _) = run(&on(), &[filler(7)], 30 * S);
        assert_eq!(run(&show, &[], 59_999).1, None);
        assert_eq!(run(&show, &[], 60 * S).1, Some(Move::AutoReturn));
    }

    #[test]
    fn auto_leaves_a_team_90_seconds_before_a_high_story_and_4_minutes_before_others() {
        let (show, _) = run(&on(), &[high(7)], 10 * S);
        let (show, _) = run(&show, &[], 70 * S);
        assert_eq!(show.program, standings(0));
        let again = |stakes| story("again", 7, stakes);
        assert_eq!(run(&show, &[again(Stakes::High)], 99_999).1, None);
        assert_eq!(
            on_team(&run(&show, &[again(Stakes::High)], 100 * S).0),
            Some(7)
        );
        assert_eq!(run(&show, &[again(Stakes::Normal)], 249_999).1, None);
        assert_eq!(
            on_team(&run(&show, &[again(Stakes::Normal)], 250 * S).0),
            Some(7)
        );
    }

    #[test]
    fn auto_waits_20_seconds_after_a_move_by_hand_then_may_leave_any_team() {
        // The director takes a team by hand: Auto stays quiet 20 s, then
        // treats the shot as a normal story's.
        let mut show = on();
        show.preview = team(3);
        let show = show::apply(&show, show.version, Move::Take, 100 * S, "lee").unwrap();
        assert!(show.auto.driver.is_some(), "a take keeps Auto on");
        assert_eq!(run(&show, &[high(7)], 119_999).1, None);
        assert_eq!(on_team(&run(&show, &[high(7)], 120 * S).0), Some(7));
        assert_eq!(run(&show, &[], 159_999).1, None);
        assert_eq!(run(&show, &[], 160 * S).1, Some(Move::AutoReturn));
        // A team shown by hand counts for the return rule.
        assert_eq!(run(&show, &[normal(3)], 200 * S).1, Some(Move::AutoReturn));
    }

    #[test]
    fn auto_keeps_quiet_through_a_replay_by_hand_and_the_story_back_keeps_its_time() {
        // Auto cuts to a first solve whose verdict came 5 s before.
        let first_solve = Suggestion {
            reason: Reason::FirstSolve {
                team: 7,
                problem: "C".into(),
            },
            verdict_at_ms: Some(10 * S),
            ..high(7)
        };
        let (show, _) = run(&on(), &[first_solve], 15 * S);
        assert_eq!(on_team(&show), Some(7));
        // The director replays it by hand at 60 s.
        let replay = show.aired.as_ref().unwrap().replay();
        let show = show::apply(&show, show.version, Move::Preview(replay), 60 * S, "lee").unwrap();
        let replaying = show::apply(&show, show.version, Move::Take, 60 * S, "lee").unwrap();
        // Auto makes no move while it plays, a high story served included.
        assert_eq!(run(&replaying, &[high(8)], 65 * S).1, None);
        let mv = Move::ReplayEnd {
            at_ms: 60 * S,
            unavailable: false,
        };
        let back = show::apply(&replaying, replaying.version, mv, 70 * S, "overlay").unwrap();
        assert_eq!(on_team(&back), Some(7));
        assert_eq!(back.on_air_at_ms, Some(15 * S), "the story keeps its time");
        // Nor in the quiet after the take; the first post after it finds
        // the story over its minute and goes back to the standings.
        assert_eq!(run(&back, &[], 79_999).1, None);
        assert_eq!(run(&back, &[high(8)], 79_999).1, None);
        assert_eq!(run(&back, &[], 80 * S).1, Some(Move::AutoReturn));
    }

    #[test]
    fn a_pin_holds_the_shot_until_it_is_let_go() {
        let (show, _) = run(&on(), &[normal(7)], 20 * S);
        let pinned =
            show::apply(&show, show.version, Move::AutoPause(true), 21 * S, "lee").unwrap();
        assert_eq!(run(&pinned, &[high(8)], 30 * S).1, None);
        assert_eq!(run(&pinned, &[], 500 * S).1, None);
        let unpinned = show::apply(
            &pinned,
            pinned.version,
            Move::AutoPause(false),
            501 * S,
            "lee",
        )
        .unwrap();
        assert_eq!(run(&unpinned, &[], 501 * S).1, Some(Move::AutoReturn));
    }

    #[test]
    fn auto_never_leaves_a_shot_the_director_put_up_on_purpose() {
        for scene in ["slate", "hold", "ceremony", "split", "blank"] {
            let mut show = on();
            show.program = Shot {
                scene: scene.into(),
                params: Default::default(),
            };
            assert_eq!(step(&show, &[high(7)], 4, 600 * S), None, "{scene}");
        }
        let mut show = on();
        show.held = true;
        assert_eq!(step(&show, &[high(7)], 4, 600 * S), None);
        let off = show::apply(&on(), 1, Move::AutoOff, 0, "lee").unwrap();
        assert_eq!(step(&off, &[high(7)], 4, 600 * S), None);
    }

    #[test]
    fn a_first_solve_put_up_by_hand_is_left_after_the_quiet() {
        let mut show = on();
        show.preview = Shot {
            scene: "first-solve".into(),
            params: json!({ "problem": "C" }).as_object().cloned().unwrap(),
        };
        let show = show::apply(&show, show.version, Move::Take, 0, "lee").unwrap();
        assert_eq!(run(&show, &[], 59_999).1, None);
        assert_eq!(run(&show, &[], 60 * S).1, Some(Move::AutoReturn));
    }

    #[test]
    fn with_nothing_served_the_standings_turn_a_page_a_minute() {
        let show = on();
        assert_eq!(run(&show, &[], 59_999).1, None);
        let (show, mv) = run(&show, &[], 60 * S);
        assert_eq!(mv, Some(Move::AutoPage(1)));
        assert_eq!(show.program, standings(1));
        // A page is no cut: the standings' time on air goes on.
        assert_eq!(show.on_air_at_ms, Some(0));
        assert_eq!(show.auto.last, None);
        assert_eq!(run(&show, &[], 119_999).1, None);
        let (show, _) = run(&show, &[], 120 * S);
        let (show, _) = run(&show, &[], 180 * S);
        let (show, _) = run(&show, &[], 240 * S);
        assert_eq!(show.program, standings(0));
        // A filler is served: no page, and the filler goes up.
        assert_eq!(on_team(&run(&show, &[filler(7)], 300 * S).0), Some(7));
        // A board centred on a team stays there.
        let mut centred = on();
        centred.program.params.insert(show::AROUND.into(), json!(7));
        assert_eq!(step(&centred, &[], 4, 600 * S), None);
        // A contest of one page has nothing to turn.
        assert_eq!(step(&on(), &[], 1, 600 * S), None);
        assert_eq!(pages(13), 1);
        assert_eq!(pages(14), 2);
        assert_eq!(pages(758), PAGES_MAX);
    }

    #[test]
    fn nothing_already_on_air_is_cut_to_again() {
        let (show, _) = run(&on(), &[normal(7)], 20 * S);
        let mut same = high(7);
        same.shot = show.program.clone();
        assert_eq!(run(&show, &[same], 40 * S).1, None);
        // A board story is never taken over the standings.
        let board = Suggestion {
            id: "freeze-soon".into(),
            shot: standings(0),
            reason: Reason::FreezeSoon { minutes: 5 },
            stakes: Stakes::Normal,
            expires_at_seconds: 10_000,
            verdict_at_ms: None,
        };
        assert_eq!(run(&on(), std::slice::from_ref(&board), 40 * S).1, None);
        // From a filler shot, it is a way back that tells the story.
        let (show, _) = run(&on(), &[filler(7)], 30 * S);
        let (show, mv) = run(&show, &[board], 42 * S);
        assert!(matches!(mv, Some(Move::AutoCut { .. })));
        assert_eq!(show.program, standings(0));
    }

    #[test]
    fn a_move_by_hand_that_comes_first_wins_and_auto_makes_none() {
        let show = on();
        let decided = step(&show, &[high(7)], 4, 30 * S).unwrap();
        // The director takes a shot between Auto's read and its move.
        let mut hand = show.clone();
        hand.preview = team(3);
        let hand = show::apply(&hand, hand.version, Move::Take, 30 * S, "lee").unwrap();
        assert_eq!(made(&hand, show.version, decided, 30 * S, "dana"), None);
        assert_eq!(on_team(&hand), Some(3));
    }

    #[test]
    fn no_suggestions_for_a_minute_turn_auto_off_once_and_a_post_after_does_not_turn_it_on() {
        let show = on();
        // Heard at 10 s: on until 70 s.
        let (same, off) = show::settle(&show, 70 * S, Some(10 * S));
        assert!(!off.lapsed);
        assert_eq!(same, show);
        let (settled, off) = show::settle(&show, 70 * S + 1, Some(10 * S));
        assert!(off.lapsed && !off.replay_ended);
        assert_eq!(settled.auto.driver, None);
        assert_eq!(
            settled.auto.last,
            Some(Note::Off {
                reason: show::OffReason::Lapsed,
                by: "dana".into(),
                at_ms: 70 * S
            })
        );
        // Settled again, it is already off: nothing more to write.
        assert!(!show::settle(&settled, 90 * S, Some(80 * S)).1.any());
        assert_eq!(step(&settled, &[high(7)], 4, 90 * S), None);
        // Never heard since it turned on: a minute from turning on.
        assert!(!show::settle(&show, 60 * S, None).1.any());
        assert!(show::settle(&show, 60 * S + 1, None).1.lapsed);
    }
}
