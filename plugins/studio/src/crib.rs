//! The MC's crib: what the board does not carry and the people on the desk
//! need to talk about it. For each team, how to say its name (the roster's
//! pronunciation); for each problem, its title and the notes staff write
//! for the desk (a one-line idea and a setter's note). Read with a broadcast
//! key or by the contest's staff, like the show: the notes may tell how a
//! problem is solved, so no contestant or spectator reads them.

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;
use broccoli_server_sdk::types::{BroadcastScope, ContestPhase};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The most characters a problem's one-line idea holds.
pub const IDEA_MAX: usize = 200;
/// The most characters a setter's note holds.
pub const NOTE_MAX: usize = 2000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TeamCrib {
    pub user_id: i32,
    pub pronunciation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProblemCrib {
    pub problem_id: i32,
    pub label: String,
    /// Absent until the contest starts, for a reader who is not staff: a
    /// title can give a problem away before its statement is out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub title: Option<String>,
    pub idea: String,
    pub note: String,
}

/// How long a note's fields may be, served so the editor holds to them.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct NoteLimits {
    pub idea: usize,
    pub note: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Crib {
    /// Teams that have a pronunciation, by user id.
    pub teams: Vec<TeamCrib>,
    /// Every problem of the contest, in its order.
    pub problems: Vec<ProblemCrib>,
    pub limits: NoteLimits,
}

/// Who reads the crib: the contest's staff, or a broadcast key of a scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reader {
    Staff,
    Key(BroadcastScope),
}

/// What of the crib a reader is served.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    /// How to say each team's name.
    pub pronunciations: bool,
    /// Each problem's title.
    pub titles: bool,
    /// Each problem's idea and note.
    pub notes: bool,
}

impl View {
    /// Staff read everything. A desk key, the presenters', reads how to say
    /// each team's name, and a problem's title and notes once the contest
    /// has started: a title or a solution sketch can give a problem away
    /// before its statement is out. An overlay key's address sits in every
    /// on-air source, so it reads the labels and, from the start, the
    /// titles, as the public does, and never the desk's material.
    pub fn of(reader: Reader, phase: ContestPhase) -> Self {
        let started = !matches!(phase, ContestPhase::Unactivated | ContestPhase::Upcoming);
        match reader {
            Reader::Staff => Self {
                pronunciations: true,
                titles: true,
                notes: true,
            },
            Reader::Key(BroadcastScope::Desk) => Self {
                pronunciations: true,
                titles: started,
                notes: started,
            },
            // A relay key serves media, a display key draws a screen in
            // public view and a director key proposes shots: none reads the
            // crib further than an overlay key.
            Reader::Key(
                BroadcastScope::Overlay
                | BroadcastScope::Relay
                | BroadcastScope::Display
                | BroadcastScope::Director,
            ) => Self {
                pronunciations: false,
                titles: started,
                notes: false,
            },
        }
    }
}

/// `contest_id`'s crib, as much of it as `view` serves.
pub fn read(host: &Host, contest_id: i32, view: View) -> Result<Crib, SdkError> {
    let teams: Vec<TeamCrib> = if view.pronunciations {
        host.db.query_with_args(
            "SELECT user_id, pronunciation FROM contest_user \
             WHERE contest_id = $1 AND btrim(coalesce(pronunciation, '')) <> '' \
             ORDER BY user_id",
            &[Value::from(contest_id)],
        )?
    } else {
        Vec::new()
    };
    let mut problems: Vec<ProblemCrib> = host.db.query_with_args(
        "SELECT cp.problem_id, cp.label, p.title, \
                coalesce(n.idea, '') AS idea, coalesce(n.note, '') AS note \
         FROM contest_problem cp \
         JOIN problem p ON p.id = cp.problem_id \
         LEFT JOIN studio_problem_note n \
           ON n.contest_id = cp.contest_id AND n.problem_id = cp.problem_id \
         WHERE cp.contest_id = $1 \
         ORDER BY cp.position, cp.label",
        &[Value::from(contest_id)],
    )?;
    for problem in &mut problems {
        if !view.titles {
            problem.title = None;
        }
        if !view.notes {
            problem.idea.clear();
            problem.note.clear();
        }
    }
    Ok(Crib {
        teams,
        problems,
        limits: NoteLimits {
            idea: IDEA_MAX,
            note: NOTE_MAX,
        },
    })
}

/// One problem's notes for the desk, as sent and as saved.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DeskNote {
    pub idea: String,
    pub note: String,
}

impl DeskNote {
    /// The note trimmed, or which field is too long.
    pub fn checked(self) -> Result<Self, (&'static str, usize)> {
        let idea = self.idea.trim().to_owned();
        let note = self.note.trim().to_owned();
        if idea.chars().count() > IDEA_MAX {
            return Err(("idea", IDEA_MAX));
        }
        if note.chars().count() > NOTE_MAX {
            return Err(("note", NOTE_MAX));
        }
        Ok(Self { idea, note })
    }
}

/// Writes `problem_id`'s notes in `contest_id`; empty notes remove the row.
pub fn write_note(
    host: &Host,
    contest_id: i32,
    problem_id: i32,
    note: &DeskNote,
    by: &str,
) -> Result<(), SdkError> {
    if note.idea.is_empty() && note.note.is_empty() {
        host.db.execute_with_args(
            "DELETE FROM studio_problem_note WHERE contest_id = $1 AND problem_id = $2",
            &[Value::from(contest_id), Value::from(problem_id)],
        )?;
        return Ok(());
    }
    host.db.execute_with_args(
        "INSERT INTO studio_problem_note \
           (contest_id, problem_id, idea, note, changed_at, changed_by) \
         VALUES ($1, $2, $3, $4, now(), $5) \
         ON CONFLICT (contest_id, problem_id) DO UPDATE \
           SET idea = EXCLUDED.idea, note = EXCLUDED.note, \
               changed_at = EXCLUDED.changed_at, changed_by = EXCLUDED.changed_by",
        &[
            Value::from(contest_id),
            Value::from(problem_id),
            Value::from(note.idea.as_str()),
            Value::from(note.note.as_str()),
            Value::from(by),
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_is_trimmed_and_capped_by_characters() {
        let ok = DeskNote {
            idea: "  二分答案  ".into(),
            note: "题".repeat(NOTE_MAX),
        }
        .checked()
        .unwrap();
        assert_eq!(ok.idea, "二分答案");
        let long = DeskNote {
            idea: "x".repeat(IDEA_MAX + 1),
            note: String::new(),
        };
        assert_eq!(long.checked().unwrap_err(), ("idea", IDEA_MAX));
    }

    #[test]
    fn only_staff_and_a_desk_key_read_the_desks_material() {
        use ContestPhase::*;
        let all = View {
            pronunciations: true,
            titles: true,
            notes: true,
        };
        for phase in [Unactivated, Upcoming, Running, Ended, Deactivated] {
            assert_eq!(View::of(Reader::Staff, phase), all, "{phase:?}");
        }
        let desk = |phase| View::of(Reader::Key(BroadcastScope::Desk), phase);
        let overlay = |phase| View::of(Reader::Key(BroadcastScope::Overlay), phase);
        for phase in [Unactivated, Upcoming] {
            assert_eq!(
                desk(phase),
                View {
                    pronunciations: true,
                    titles: false,
                    notes: false,
                },
                "{phase:?}"
            );
            assert_eq!(
                overlay(phase),
                View {
                    pronunciations: false,
                    titles: false,
                    notes: false,
                },
                "{phase:?}"
            );
        }
        for phase in [Running, Ended, Deactivated] {
            assert_eq!(desk(phase), all, "{phase:?}");
            assert_eq!(
                overlay(phase),
                View {
                    pronunciations: false,
                    titles: true,
                    notes: false,
                },
                "{phase:?}"
            );
        }
        // A screen in public view reads what an overlay reads, never the
        // desk's notes.
        for phase in [Unactivated, Upcoming, Running, Ended, Deactivated] {
            assert_eq!(
                View::of(Reader::Key(BroadcastScope::Display), phase),
                overlay(phase),
                "{phase:?}"
            );
        }
    }
}
