//! Venue screens: the browsers on the hall's projectors, the lobby's TVs
//! and team machines, each paired once and then shown what its group, or
//! the screen itself, is assigned. Kept off wasm so it unit-tests on the
//! host.

use serde::{Deserialize, Serialize};

use crate::show::{SLATE, Shot};

/// The most screens a contest pairs: 200 teams and the hall.
pub const SCREENS_MAX: i64 = 300;

/// The most screens waiting to be paired at once. A new one past it
/// takes the place of the waiting screen unheard longest, so a machine
/// asking again and again can not keep a real screen from showing a code.
pub const WAITING_MAX: i64 = 30;

/// How long a waiting screen stays listed after it was last heard, in
/// seconds: it asks every few seconds while it shows its code.
pub const WAITING_SECS: i32 = 120;

/// How long a paired screen's key waits for the screen to pick it up, in
/// seconds; past it the screen shows a new code and pairs again.
pub const KEY_PICKUP_SECS: i32 = 300;

/// How long a screen shows its name large once paired, or when staff ask
/// it to identify itself, in seconds.
pub const IDENTIFY_SECS: i32 = 10;

/// The most groups a contest has.
pub const GROUPS_MAX: usize = 24;

/// The longest group or screen name.
pub const NAME_MAX: usize = 40;

/// The longest group id.
const GROUP_ID_MAX: usize = 32;

/// How long a pairing code stands, in minutes: long enough to walk from
/// the projector to the studio.
pub const CODE_MINUTES: i32 = 15;

/// The letters a pairing code is written in: Crockford's base 32, with no
/// I, L, O or U to misread from across a hall.
const CODE_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// A pairing code's letters: 30 random bits, shown as `7K3-M9Q`.
const CODE_LEN: usize = 6;

/// What a screen shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "VenueItem"))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Item {
    /// The director's program graphics, drawn in the screen's browser:
    /// the stream's overlays and scenes, with no camera from the mixer and
    /// no sound.
    Program,
    /// One scene, or one slate (`slate` with `{ "slate": id }`), always.
    Shot { shot: Shot },
}

/// A set of screens shown the same thing, unless a screen has its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "VenueGroup"))]
#[serde(deny_unknown_fields)]
pub struct Group {
    /// `hall`, `lobby` and `teams` are the starting groups, which the
    /// studio names in the reader's language while `name` is empty.
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub item: Item,
}

/// A contest's groups, in the order the Screens page shows them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "VenuePlan"))]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub groups: Vec<Group>,
}

impl Default for Plan {
    /// The hall, the lobby and team machines, each showing Program.
    fn default() -> Self {
        let group = |id: &str| Group {
            id: id.into(),
            name: String::new(),
            item: Item::Program,
        };
        Self {
            groups: vec![group("hall"), group("lobby"), group("teams")],
        }
    }
}

impl Item {
    /// The item, or why it is refused.
    pub fn checked(self) -> Result<Self, String> {
        match self {
            Self::Program => Ok(self),
            Self::Shot { shot } => {
                let shot = shot.checked().map_err(|(_, reason)| reason)?;
                if shot.scene == SLATE && slate_of(&shot).is_none() {
                    return Err("A slate item names the slate by its id".into());
                }
                Ok(Self::Shot { shot })
            }
        }
    }
}

/// The slate a shot shows, when it shows one.
pub fn slate_of(shot: &Shot) -> Option<i64> {
    if shot.scene != SLATE {
        return None;
    }
    shot.params.get("slate").and_then(serde_json::Value::as_i64)
}

/// Whether `id` may name a group: 1 to 32 of a-z, 0-9 and '-'.
fn valid_group_id(id: &str) -> bool {
    (1..=GROUP_ID_MAX).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// A name trimmed, or why it is refused: at most [`NAME_MAX`] characters,
/// with no line breaks. `required` refuses an empty one.
pub fn checked_name(name: &str, required: bool) -> Result<String, String> {
    let name = name.trim();
    if required && name.is_empty() {
        return Err("A screen needs a name".into());
    }
    if name.chars().count() > NAME_MAX || name.chars().any(char::is_control) {
        return Err(format!(
            "A name is at most {NAME_MAX} characters on one line"
        ));
    }
    Ok(name.to_string())
}

impl Plan {
    /// The plan, or why it is refused.
    pub fn checked(self) -> Result<Self, String> {
        if self.groups.is_empty() || self.groups.len() > GROUPS_MAX {
            return Err(format!("A venue has 1 to {GROUPS_MAX} groups"));
        }
        let mut groups = Vec::with_capacity(self.groups.len());
        for group in self.groups {
            if !valid_group_id(&group.id) {
                return Err("A group id is 1 to 32 of a-z, 0-9 and '-'".into());
            }
            if groups.iter().any(|g: &Group| g.id == group.id) {
                return Err(format!("Group '{}' is listed twice", group.id));
            }
            groups.push(Group {
                name: checked_name(&group.name, false)?,
                item: group.item.checked()?,
                id: group.id,
            });
        }
        Ok(Self { groups })
    }

    /// What a screen in `group` shows: its own item, else its group's,
    /// else Program. A screen whose group was removed shows Program.
    pub fn resolve(&self, group: Option<&str>, own: Option<&Item>) -> Item {
        own.cloned()
            .or_else(|| {
                group
                    .and_then(|id| self.groups.iter().find(|g| g.id == id))
                    .map(|g| g.item.clone())
            })
            .unwrap_or(Item::Program)
    }
}

/// The pairing code written from a new secret's first hex digits:
/// `7K3-M9Q`. None when the secret is too short or not hex.
pub fn code_of(hex: &str) -> Option<String> {
    let bits = u32::from_str_radix(hex.get(..8)?, 16).ok()?;
    let chars: Vec<u8> = (0..CODE_LEN)
        .rev()
        .map(|i| CODE_ALPHABET[((bits >> (i * 5)) & 31) as usize])
        .collect();
    let (head, tail) = chars.split_at(CODE_LEN / 2);
    Some(format!(
        "{}-{}",
        String::from_utf8_lossy(head),
        String::from_utf8_lossy(tail)
    ))
}

/// The code a person typed, as it is stored: any case, with or without the
/// dash or spaces, and with O, I and L read as 0, 1 and 1. None when it is
/// not 6 of the code's letters.
pub fn normalize_code(typed: &str) -> Option<String> {
    let chars: Vec<u8> = typed
        .bytes()
        .filter(|b| !matches!(b, b'-' | b' ' | b'\t'))
        .map(|b| match b.to_ascii_uppercase() {
            b'O' => b'0',
            b'I' | b'L' => b'1',
            b => b,
        })
        .collect();
    if chars.len() != CODE_LEN || !chars.iter().all(|b| CODE_ALPHABET.contains(b)) {
        return None;
    }
    let (head, tail) = chars.split_at(CODE_LEN / 2);
    Some(format!(
        "{}-{}",
        String::from_utf8_lossy(head),
        String::from_utf8_lossy(tail)
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn shot(scene: &str, params: serde_json::Value) -> Item {
        Item::Shot {
            shot: serde_json::from_value(json!({ "scene": scene, "params": params })).unwrap(),
        }
    }

    #[test]
    fn a_screen_shows_its_own_item_then_its_groups_then_program() {
        let mut plan = Plan::default();
        plan.groups[0].item = shot("board", json!({}));
        let own = shot("slate", json!({ "slate": 4 }));
        assert_eq!(plan.resolve(Some("hall"), Some(&own)), own);
        assert_eq!(plan.resolve(Some("hall"), None), shot("board", json!({})));
        assert_eq!(plan.resolve(Some("lobby"), None), Item::Program);
        assert_eq!(plan.resolve(Some("gone"), None), Item::Program);
        assert_eq!(plan.resolve(None, None), Item::Program);
    }

    #[test]
    fn a_plan_is_refused_for_bad_ids_twins_long_names_and_slates_without_an_id() {
        let mut twins = Plan::default();
        twins.groups[1].id = "hall".into();
        assert!(twins.checked().is_err());
        let mut bad_id = Plan::default();
        bad_id.groups[0].id = "Hall".into();
        assert!(bad_id.checked().is_err());
        let mut long = Plan::default();
        long.groups[0].name = "x".repeat(NAME_MAX + 1);
        assert!(long.checked().is_err());
        let mut nameless_slate = Plan::default();
        nameless_slate.groups[0].item = shot("slate", json!({}));
        assert!(nameless_slate.checked().is_err());
        assert!(Plan { groups: vec![] }.checked().is_err());
        let mut fine = Plan::default();
        fine.groups[0].name = "  Main hall ".into();
        assert_eq!(fine.checked().unwrap().groups[0].name, "Main hall");
    }

    #[test]
    fn a_pairing_code_reads_back_however_it_is_typed() {
        let code = code_of("0123abcd99").unwrap();
        assert_eq!(code.len(), 7);
        assert_eq!(normalize_code(&code), Some(code.clone()));
        assert_eq!(
            normalize_code(&code.to_lowercase().replace('-', " ")),
            Some(code)
        );
        assert_eq!(normalize_code("o1l-abc").as_deref(), Some("011-ABC"));
        assert_eq!(normalize_code("12345"), None);
        assert_eq!(normalize_code("UUUUUU"), None);
    }

    #[test]
    fn an_item_reads_as_the_screens_page_writes_it() {
        let item: Item = serde_json::from_value(json!({ "kind": "program" })).unwrap();
        assert_eq!(item, Item::Program);
        let item: Item = serde_json::from_value(
            json!({ "kind": "shot", "shot": { "scene": "slate", "params": { "slate": 7 } } }),
        )
        .unwrap();
        let Item::Shot { shot } = &item else { panic!() };
        assert_eq!(slate_of(shot), Some(7));
        assert!(serde_json::from_value::<Item>(json!({ "kind": "nope" })).is_err());
    }
}
