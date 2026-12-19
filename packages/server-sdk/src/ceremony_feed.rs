//! An awards ceremony's reveal as broadcast overlays read it: the board as
//! revealed so far, and where the presenter stands, in one shape whatever
//! the contest's rules, beside the plugin's board ([`crate::board_feed`]).
//!
//! The plugin builds it from the presenter's last press and nothing later,
//! so an overlay reading it can never show a result before it is revealed
//! on stage.

use serde::{Deserialize, Serialize};

use crate::board_feed::{BoardProblem, BoardRow};

/// A contest's ceremony, as revealed so far.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CeremonyFeed {
    /// A presenter has started the ceremony. Until then `rows` is the
    /// board the ceremony would start from, or empty when there is none.
    pub started: bool,
    /// Every result is revealed: `rows` is the final board.
    pub ended: bool,
    /// The contest's problems, in board order.
    pub problems: Vec<BoardProblem>,
    /// Every team taking part, in the order the board stands at now.
    pub rows: Vec<CeremonyRow>,
    /// What the last press showed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<CeremonyFocus>,
}

/// One team's row of a [`CeremonyFeed`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CeremonyRow {
    /// The row as the board draws it now. Its `rank` is set only once its
    /// place is final.
    #[serde(flatten)]
    pub row: BoardRow,
    /// Where the row stands on the board as revealed so far, 1-based, rows
    /// level by the contest's rules sharing it: a place the row order
    /// already shows, not a final one. Absent for a row with no place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<u32>,
    /// The award its final place earns, once the place is final.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub award: Option<Award>,
}

/// An award a final place earns, as the plugin names it: the feed assumes no
/// set of awards.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Award {
    /// The award's id among the plugin's awards.
    pub id: String,
    /// Its standing among them: 1 is the highest.
    pub tier: u32,
    /// The plugin's translation key for its name, which an overlay shows in
    /// the viewer's language.
    pub label_key: String,
}

/// The team the last press was about, and what it showed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CeremonyFocus {
    pub user_id: i32,
    pub moment: Moment,
    /// The problem, by its index in [`CeremonyFeed::problems`], for a cell
    /// about to open or just opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<usize>,
}

/// What a press showed of its team.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Moment {
    /// A cell is about to open: still pending on the board.
    Armed,
    /// The cell opened, and the team moved to its new place.
    Revealed,
    /// The team's place is final.
    Placed,
    /// The team's award is announced.
    Awarded,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board_feed::BoardCell;

    #[test]
    fn a_ceremony_puts_its_rows_flat_and_says_only_what_it_knows() {
        let feed = CeremonyFeed {
            started: true,
            ended: false,
            problems: vec![BoardProblem {
                id: 10,
                label: "A".into(),
                name: None,
                max_score: None,
            }],
            rows: vec![CeremonyRow {
                row: BoardRow {
                    rank: Some(3),
                    user_id: 7,
                    username: "ana".into(),
                    display_name: "Ana".into(),
                    members: vec![],
                    organization: None,
                    short_name: None,
                    logo_hash: None,
                    photo_hash: None,
                    solved: Some(0),
                    penalty_minutes: Some(0),
                    score: None,
                    disqualified: false,
                    cells: vec![BoardCell::untried()],
                },
                position: Some(3),
                award: Some(Award {
                    id: "third".into(),
                    tier: 3,
                    label_key: "plugin.award.third".into(),
                }),
            }],
            focus: Some(CeremonyFocus {
                user_id: 7,
                moment: Moment::Awarded,
                problem: None,
            }),
        };
        assert_eq!(
            serde_json::to_value(&feed).unwrap(),
            serde_json::json!({
                "started": true,
                "ended": false,
                "problems": [{ "id": 10, "label": "A" }],
                "rows": [{
                    "rank": 3,
                    "user_id": 7,
                    "username": "ana",
                    "display_name": "Ana",
                    "solved": 0,
                    "penalty_minutes": 0,
                    "cells": [{ "status": "untried" }],
                    "position": 3,
                    "award": { "id": "third", "tier": 3, "label_key": "plugin.award.third" },
                }],
                "focus": { "user_id": 7, "moment": "awarded" },
            })
        );
    }
}
