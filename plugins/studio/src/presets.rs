//! The desk's presets: lower thirds (a name and a role) and notices for the
//! bottom bar, saved once before the show so the director picks them with a
//! click instead of typing them on air. One list per contest, read and
//! replaced whole by the contest's staff; a save names the version it read,
//! so two consoles never drop each other's presets.

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The most presets of each kind a contest keeps.
pub const PRESETS_MAX: usize = 50;
/// The most characters a lower third's name or role holds, as the console's
/// fields do.
pub const LINE_MAX: usize = 80;
/// The most characters a notice holds, as the console's field does.
pub const NOTICE_MAX: usize = 200;

/// A lower third: who is on camera.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LowerThird {
    pub name: String,
    #[serde(default)]
    pub role: String,
}

/// A contest's presets.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Presets {
    #[serde(default)]
    pub lower_thirds: Vec<LowerThird>,
    #[serde(default)]
    pub notices: Vec<String>,
}

/// Why a list of presets is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Invalid {
    /// More than [`PRESETS_MAX`] of a kind.
    TooMany,
    /// A field longer than its maximum, given.
    TooLong(usize),
    /// A lower third with no name, or an empty notice.
    Empty,
}

impl Presets {
    /// The presets with each field trimmed and repeats dropped, or why they
    /// cannot be saved.
    pub fn checked(self) -> Result<Self, Invalid> {
        if self.lower_thirds.len() > PRESETS_MAX || self.notices.len() > PRESETS_MAX {
            return Err(Invalid::TooMany);
        }
        let fits = |text: &str, max: usize| {
            if text.chars().count() > max {
                Err(Invalid::TooLong(max))
            } else {
                Ok(())
            }
        };
        let mut lower_thirds: Vec<LowerThird> = Vec::new();
        for third in self.lower_thirds {
            let third = LowerThird {
                name: third.name.trim().to_owned(),
                role: third.role.trim().to_owned(),
            };
            if third.name.is_empty() {
                return Err(Invalid::Empty);
            }
            fits(&third.name, LINE_MAX)?;
            fits(&third.role, LINE_MAX)?;
            if !lower_thirds.contains(&third) {
                lower_thirds.push(third);
            }
        }
        let mut notices: Vec<String> = Vec::new();
        for notice in self.notices {
            let notice = notice.trim().to_owned();
            if notice.is_empty() {
                return Err(Invalid::Empty);
            }
            fits(&notice, NOTICE_MAX)?;
            if !notices.contains(&notice) {
                notices.push(notice);
            }
        }
        Ok(Self {
            lower_thirds,
            notices,
        })
    }
}

/// The presets at a version, which grows by one with every save: what a
/// console reads, and what it sends back to save over that version.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "Presets"))]
pub struct Versioned {
    /// 0 while the contest never saved any.
    pub version: i64,
    #[serde(flatten)]
    pub presets: Presets,
}

/// `contest_id`'s presets; none, at version 0, while nothing was saved.
pub fn read(host: &Host, contest_id: i32) -> Result<Versioned, SdkError> {
    #[derive(Deserialize)]
    struct Row {
        version: i64,
        presets: Presets,
    }
    let row: Option<Row> = host.db.query_one_with_args(
        "SELECT version, presets FROM studio_preset WHERE contest_id = $1",
        &[Value::from(contest_id)],
    )?;
    Ok(row.map_or_else(
        || Versioned {
            version: 0,
            presets: Presets::default(),
        },
        |r| Versioned {
            version: r.version,
            presets: r.presets,
        },
    ))
}

/// Saves `presets` (already checked) over the ones read at `expected`; None
/// when someone saved since.
pub fn save(
    host: &Host,
    contest_id: i32,
    expected: i64,
    presets: Presets,
    by: &str,
) -> Result<Option<Versioned>, SdkError> {
    let saved = host.db.execute_with_args(
        "INSERT INTO studio_preset (contest_id, version, presets, changed_at, changed_by) \
         VALUES ($1, $2::bigint + 1, $3, now(), $4) \
         ON CONFLICT (contest_id) DO UPDATE \
           SET version = EXCLUDED.version, presets = EXCLUDED.presets, \
               changed_at = EXCLUDED.changed_at, changed_by = EXCLUDED.changed_by \
           WHERE studio_preset.version = $2::bigint",
        &[
            Value::from(contest_id),
            Value::from(expected),
            serde_json::to_value(&presets)?,
            Value::from(by),
        ],
    )?;
    Ok((saved > 0).then(|| Versioned {
        version: expected + 1,
        presets,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn third(name: &str, role: &str) -> LowerThird {
        LowerThird {
            name: name.into(),
            role: role.into(),
        }
    }

    #[test]
    fn presets_are_trimmed_and_repeats_dropped_in_order() {
        let presets = Presets {
            lower_thirds: vec![
                third(" Li Hua ", "Head judge"),
                third("Wang Fang", ""),
                third("Li Hua", " Head judge"),
            ],
            notices: vec!["One hour to go".into(), " One hour to go ".into()],
        };
        assert_eq!(
            presets.checked(),
            Ok(Presets {
                lower_thirds: vec![third("Li Hua", "Head judge"), third("Wang Fang", "")],
                notices: vec!["One hour to go".into()],
            })
        );
    }

    #[test]
    fn a_nameless_third_an_empty_notice_or_a_long_field_is_refused() {
        let nameless = Presets {
            lower_thirds: vec![third("  ", "Host")],
            ..Default::default()
        };
        assert_eq!(nameless.checked(), Err(Invalid::Empty));
        let empty = Presets {
            notices: vec![" ".into()],
            ..Default::default()
        };
        assert_eq!(empty.checked(), Err(Invalid::Empty));
        let long = Presets {
            lower_thirds: vec![third(&"名".repeat(LINE_MAX + 1), "")],
            ..Default::default()
        };
        assert_eq!(long.checked(), Err(Invalid::TooLong(LINE_MAX)));
        let fits = Presets {
            notices: vec!["字".repeat(NOTICE_MAX)],
            ..Default::default()
        };
        assert!(fits.checked().is_ok());
    }

    #[test]
    fn a_contest_keeps_a_bounded_number_of_each() {
        let many = Presets {
            notices: (0..=PRESETS_MAX).map(|i| format!("Notice {i}")).collect(),
            ..Default::default()
        };
        assert_eq!(many.checked(), Err(Invalid::TooMany));
    }
}
