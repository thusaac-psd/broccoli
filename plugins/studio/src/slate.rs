//! A slate: a full frame laid out by staff (a holding slate, a sponsor
//! board, a schedule), drawn by the overlays as the `slate` scene. Kept off
//! wasm so its checks unit-test on the host.
//!
//! A slate never styles itself freely: text picks a role, an alignment, a
//! weight and a colour role, and the theme it names draws each of them. So
//! a slate made before the look changes still looks finished after.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The canvas every slate is laid out on, in pixels. Screens of another
/// shape show it fitted whole; the background fills the rest.
pub const CANVAS_W: i32 = 1920;
pub const CANVAS_H: i32 = 1080;
/// The most blocks a slate holds.
pub const BLOCKS_MAX: usize = 40;
/// The most bytes a slate takes, as JSON.
pub const BODY_MAX_BYTES: usize = 64 * 1024;
/// The longest slate name.
pub const NAME_MAX: usize = 80;
/// The most characters a text block holds.
pub const TEXT_MAX: usize = 500;
/// The longest address a QR code opens.
pub const URL_MAX: usize = 500;
/// The smallest side a block may have.
pub const SIDE_MIN: i32 = 8;
/// The longest block id.
pub const ID_MAX: usize = 32;
/// The themes this plugin draws.
pub const THEMES: &[&str] = &["default"];

/// A slate as stored and drawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct Slate {
    pub theme: String,
    pub background: Background,
    /// The list order is the drawing order: the last is on top.
    pub blocks: Vec<Block>,
}

/// What fills the frame behind the blocks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct Background {
    pub source: BackgroundSource,
    /// A picture's hash, for `source: asset`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub asset: Option<String>,
    pub fit: Fit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum BackgroundSource {
    /// The theme's own.
    Theme,
    /// The brand kit's background.
    Kit,
    /// One of the contest's broadcast pictures.
    Asset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    Cover,
    Contain,
}

/// One block on the canvas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct Block {
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    #[serde(default)]
    #[cfg_attr(test, ts(as = "Option<bool>", optional))]
    pub locked: bool,
    #[serde(default)]
    #[cfg_attr(test, ts(as = "Option<bool>", optional))]
    pub hidden: bool,
    pub kind: String,
    /// What the block draws; checked against `kind`.
    #[serde(default)]
    #[cfg_attr(test, ts(type = "Record<string, unknown>"))]
    pub props: Map<String, Value>,
}

/// How text is set. The theme draws each role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Display,
    Title,
    Kicker,
    Body,
    Small,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Start,
    Center,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weight {
    Regular,
    Bold,
}

/// A colour by its role: the theme's, the kit's, or plain white or black.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Colour {
    Paper,
    Muted,
    Accent,
    Secondary,
    White,
    Black,
}

/// How a run of text is set, in every block that sets text. Its fields sit
/// among the block's other props, which `check_props` lists for each kind.
#[derive(Deserialize)]
struct TypeFields {
    #[serde(rename = "role")]
    _role: Role,
    #[serde(rename = "align")]
    _align: Align,
    #[serde(rename = "weight")]
    _weight: Weight,
    #[serde(rename = "colour")]
    _colour: Colour,
    /// Up to two steps smaller (-2) or larger (2) than the role, on the
    /// theme's five-step scale.
    #[serde(default)]
    step: i8,
}

/// A picture: one of the contest's, or one the brand kit names.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImageProps {
    asset: String,
    #[serde(rename = "fit")]
    _fit: Fit,
    /// 0 to 100.
    #[serde(default = "opaque")]
    opacity: u8,
}

const fn opaque() -> u8 {
    100
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum ClockMode {
    /// The contest clock as the bar shows it.
    Contest,
    /// Counts down to the start.
    ToStart,
    /// Counts down to the end.
    ToEnd,
    /// The venue's time of day.
    Local,
}

/// The moment a text block leaves the slate at.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Until {
    /// The contest's start: a countdown's label.
    Start,
    /// The contest's end.
    End,
}

/// How a clock block draws its time.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum ClockStyle {
    /// One line of digits.
    Digits,
    /// Hours, minutes and seconds apart, each named beneath.
    Units,
    /// Digits inside a ring that empties as the time runs out.
    Ring,
}

/// The minutes a ring counting down to the start empties over.
const RING_MINUTES: std::ops::RangeInclusive<u64> = 1..=240;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stat {
    Teams,
    Problems,
    Length,
}

/// How long a rotating sponsors block shows each logo, in seconds.
const SPONSOR_SECONDS: std::ops::RangeInclusive<u64> = 2..=60;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum SponsorLayout {
    Strip,
    Grid,
    Rotate,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum LiveFeed {
    Bar,
    Ticker,
    Top,
}

/// How long a tile scoreboard shows each page, in seconds.
const TILE_SECONDS: std::ops::RangeInclusive<u64> = 2..=60;

/// A test pattern for checking the picture and the sound before going live.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Pattern {
    Bars,
    Safe,
    Tone,
    Grid,
    Sync,
    Motion,
}

/// A chart of the contest so far, drawn from the public board.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Chart {
    Solves,
    Problems,
    Leaders,
}

/// The longest a floor map's pasted grid is, in bytes: room for a few
/// hundred seats named by hostname.
const FLOOR_GRID_BYTES: usize = 16_000;

/// A floor map's layout: a room (or every room) in rows and columns, with
/// aisles after the columns named, or a grid pasted from a spreadsheet.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Floor {
    room: String,
    rows: u16,
    cols: u16,
    aisles: Vec<u16>,
    grid: String,
    /// The plugin whose delivery feed the map draws; empty for none.
    #[serde(default)]
    deliveries: String,
    /// The desk's row and column, from 1; 0 for no desk.
    #[serde(default)]
    desk_row: u16,
    #[serde(default)]
    desk_col: u16,
}

/// What a block's props are checked as, by kind.
fn check_props(kind: &str, props: &Map<String, Value>) -> Result<(), String> {
    let value = Value::Object(props.clone());
    let typed = |value: &Value| -> Result<(), String> {
        let fields: TypeFields =
            serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
        if !(-2..=2).contains(&fields.step) {
            return Err("step is -2 to 2".into());
        }
        Ok(())
    };
    let only = |allowed: &[&str]| -> Result<(), String> {
        match props.keys().find(|k| !allowed.contains(&k.as_str())) {
            Some(k) => Err(format!("unknown field `{k}`")),
            None => Ok(()),
        }
    };
    const TYPE: [&str; 5] = ["role", "align", "weight", "colour", "step"];
    fn with_type(extra: &[&'static str]) -> Vec<&'static str> {
        TYPE.iter().copied().chain(extra.iter().copied()).collect()
    }
    match kind {
        "text" => {
            only(&with_type(&["text", "until"]))?;
            let text = props.get("text").and_then(Value::as_str).unwrap_or("");
            if text.trim().is_empty() {
                return Err("a text block needs some text".into());
            }
            if text.chars().count() > TEXT_MAX {
                return Err(format!("a text block holds at most {TEXT_MAX} characters"));
            }
            if let Some(until) = props.get("until") {
                serde_json::from_value::<Until>(until.clone())
                    .map_err(|e| format!("until: {e}"))?;
            }
            typed(&value)
        }
        "image" => {
            let image: ImageProps = serde_json::from_value(value).map_err(|e| e.to_string())?;
            check_picture(&image.asset)?;
            if image.opacity > 100 {
                return Err("opacity is 0 to 100".into());
            }
            Ok(())
        }
        "clock" => {
            only(&with_type(&["mode", "style", "span", "after"]))?;
            if let Some(after) = props.get("after") {
                let words = after.as_str().ok_or("after: words")?;
                if words.trim().is_empty() || words.chars().count() > TEXT_MAX {
                    return Err(format!("after: 1 to {TEXT_MAX} characters"));
                }
            }
            let mode = props.get("mode").cloned().unwrap_or(Value::Null);
            serde_json::from_value::<ClockMode>(mode).map_err(|e| format!("mode: {e}"))?;
            if let Some(style) = props.get("style") {
                serde_json::from_value::<ClockStyle>(style.clone())
                    .map_err(|e| format!("style: {e}"))?;
            }
            if let Some(span) = props.get("span") {
                match span.as_u64() {
                    Some(m) if RING_MINUTES.contains(&m) => {}
                    _ => {
                        return Err(format!(
                            "span: a whole number of minutes from {} to {}",
                            RING_MINUTES.start(),
                            RING_MINUTES.end()
                        ));
                    }
                }
            }
            typed(&value)
        }
        "title" => {
            only(&TYPE)?;
            typed(&value)
        }
        "stats" => {
            only(&with_type(&["items"]))?;
            let items = props.get("items").cloned().unwrap_or(Value::Null);
            let items: Vec<Stat> =
                serde_json::from_value(items).map_err(|e| format!("items: {e}"))?;
            if items.is_empty() || items.len() > 3 {
                return Err("a stats block shows one to three figures".into());
            }
            typed(&value)
        }
        "sponsors" => {
            only(&["layout", "seconds"])?;
            let layout = props.get("layout").cloned().unwrap_or(Value::Null);
            serde_json::from_value::<SponsorLayout>(layout).map_err(|e| format!("layout: {e}"))?;
            if let Some(seconds) = props.get("seconds") {
                match seconds.as_u64() {
                    Some(s) if SPONSOR_SECONDS.contains(&s) => {}
                    _ => {
                        return Err(format!(
                            "seconds: a whole number from {} to {}",
                            SPONSOR_SECONDS.start(),
                            SPONSOR_SECONDS.end()
                        ));
                    }
                }
            }
            Ok(())
        }
        "qr" => {
            only(&["url"])?;
            let url = props.get("url").and_then(Value::as_str).unwrap_or("");
            let url_ok = (url.starts_with("https://") || url.starts_with("http://"))
                && url.len() <= URL_MAX
                && !url.chars().any(char::is_whitespace);
            if !url_ok {
                return Err(format!(
                    "a QR code opens an http or https address of at most {URL_MAX} characters"
                ));
            }
            Ok(())
        }
        "live" => {
            only(&["feed"])?;
            let feed = props.get("feed").cloned().unwrap_or(Value::Null);
            serde_json::from_value::<LiveFeed>(feed).map_err(|e| format!("feed: {e}"))?;
            Ok(())
        }
        "floor" => {
            let floor: Floor = serde_json::from_value(value).map_err(|e| format!("floor: {e}"))?;
            if floor.room.chars().count() > 100 {
                return Err("floor: a room name is at most 100 characters".into());
            }
            if floor.rows > 60 || floor.cols > 60 {
                return Err("floor: at most 60 rows and 60 columns".into());
            }
            if floor.aisles.len() > 20 || floor.aisles.iter().any(|&a| a == 0 || a >= 60) {
                return Err("floor: aisles follow columns 1 to 59, at most 20".into());
            }
            if floor.deliveries.len() > 64
                || !floor
                    .deliveries
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
            {
                return Err("floor: deliveries names a plugin by its id".into());
            }
            if floor.desk_row > 60 || floor.desk_col > 60 {
                return Err("floor: the desk is in rows and columns 1 to 60".into());
            }
            if floor.grid.len() > FLOOR_GRID_BYTES {
                return Err(format!(
                    "floor: a pasted grid is at most {FLOOR_GRID_BYTES} bytes"
                ));
            }
            Ok(())
        }
        "tiles" => {
            only(&["seconds", "top_hold"])?;
            if let Some(seconds) = props.get("seconds") {
                match seconds.as_u64() {
                    Some(s) if TILE_SECONDS.contains(&s) => {}
                    _ => {
                        return Err(format!(
                            "seconds: a whole number from {} to {}",
                            TILE_SECONDS.start(),
                            TILE_SECONDS.end()
                        ));
                    }
                }
            }
            if let Some(hold) = props.get("top_hold")
                && !matches!(hold.as_u64(), Some(1 | 2))
            {
                return Err("top_hold: 1 or 2".into());
            }
            Ok(())
        }
        "chart" => {
            only(&["chart"])?;
            let chart = props.get("chart").cloned().unwrap_or(Value::Null);
            serde_json::from_value::<Chart>(chart).map_err(|e| format!("chart: {e}"))?;
            Ok(())
        }
        "pattern" => {
            only(&["pattern"])?;
            let pattern = props.get("pattern").cloned().unwrap_or(Value::Null);
            serde_json::from_value::<Pattern>(pattern).map_err(|e| format!("pattern: {e}"))?;
            Ok(())
        }
        other => Err(format!("unknown kind `{other}`")),
    }
}

/// A picture's reference: a broadcast picture's hash, or a brand kit slot.
pub fn check_picture(asset: &str) -> Result<(), String> {
    if matches!(asset, "kit:logo" | "kit:wordmark" | "kit:background") || is_hash(asset) {
        Ok(())
    } else {
        Err(
            "a picture is a broadcast picture's hash, or kit:logo, kit:wordmark or kit:background"
                .into(),
        )
    }
}

/// A content hash as the host names broadcast pictures: 64 lowercase hex.
pub fn is_hash(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Slate {
    /// A new slate: the theme's background and nothing on it.
    pub fn empty() -> Self {
        Self {
            theme: THEMES[0].into(),
            background: Background {
                source: BackgroundSource::Theme,
                asset: None,
                fit: Fit::Cover,
            },
            blocks: Vec::new(),
        }
    }

    /// The broadcast pictures the slate draws, by hash, each once.
    pub fn pictures(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut add = |hash: &str| {
            if is_hash(hash) && !out.iter().any(|h| h == hash) {
                out.push(hash.to_owned());
            }
        };
        if let Some(asset) = &self.background.asset {
            add(asset);
        }
        for block in &self.blocks {
            if let Some(asset) = block.props.get("asset").and_then(Value::as_str) {
                add(asset);
            }
        }
        out
    }

    /// Why the slate cannot be saved, if it cannot.
    pub fn check(&self) -> Result<(), String> {
        if !THEMES.contains(&self.theme.as_str()) {
            return Err(format!("unknown theme `{}`", self.theme));
        }
        match (self.background.source, &self.background.asset) {
            (BackgroundSource::Asset, Some(hash)) if is_hash(hash) => {}
            (BackgroundSource::Asset, _) => {
                return Err("an asset background names a broadcast picture's hash".into());
            }
            (_, Some(_)) => return Err("only an asset background names a picture".into()),
            (_, None) => {}
        }
        if self.blocks.len() > BLOCKS_MAX {
            return Err(format!("a slate holds at most {BLOCKS_MAX} blocks"));
        }
        let size = serde_json::to_vec(self).map_or(usize::MAX, |b| b.len());
        if size > BODY_MAX_BYTES {
            return Err(format!("a slate is at most {} KiB", BODY_MAX_BYTES / 1024));
        }
        for (i, block) in self.blocks.iter().enumerate() {
            let id_ok = (1..=ID_MAX).contains(&block.id.len())
                && block
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            if !id_ok {
                return Err(format!(
                    "block {}: an id is 1 to {ID_MAX} of a-z, 0-9 and '-'",
                    i + 1
                ));
            }
            if self.blocks[..i].iter().any(|b| b.id == block.id) {
                return Err(format!("block `{}` appears twice", block.id));
            }
            let fits = block.w >= SIDE_MIN
                && block.h >= SIDE_MIN
                && block.x >= 0
                && block.y >= 0
                && block.x + block.w <= CANVAS_W
                && block.y + block.h <= CANVAS_H;
            if !fits {
                return Err(format!(
                    "block `{}` must lie on the {CANVAS_W}x{CANVAS_H} canvas, at least {SIDE_MIN} px a side",
                    block.id
                ));
            }
            check_props(&block.kind, &block.props)
                .map_err(|e| format!("block `{}`: {e}", block.id))?;
        }
        Ok(())
    }
}

/// A slate's name, trimmed, or why it is refused.
pub fn checked_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > NAME_MAX {
        return Err(format!("a slate's name is 1 to {NAME_MAX} characters"));
    }
    Ok(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn slate(blocks: Value) -> Result<Slate, String> {
        let slate: Slate = serde_json::from_value(json!({
            "theme": "default",
            "background": { "source": "theme", "fit": "cover" },
            "blocks": blocks,
        }))
        .map_err(|e| e.to_string())?;
        slate.check()?;
        Ok(slate)
    }

    fn text_block(id: &str, text: &str) -> Value {
        json!({
            "id": id, "kind": "text", "x": 96, "y": 54, "w": 800, "h": 120,
            "props": { "text": text, "role": "title", "align": "start",
                       "weight": "bold", "colour": "paper" }
        })
    }

    #[test]
    fn every_kind_checks_its_props() {
        let hash = "a".repeat(64);
        let blocks = json!([
            text_block("headline", "下一场：决赛颁奖"),
            { "id": "logo", "kind": "image", "x": 0, "y": 0, "w": 200, "h": 100,
              "props": { "asset": "kit:logo", "fit": "contain" } },
            { "id": "photo", "kind": "image", "x": 0, "y": 0, "w": 200, "h": 100,
              "props": { "asset": hash, "fit": "cover", "opacity": 60 } },
            { "id": "clock", "kind": "clock", "x": 0, "y": 0, "w": 400, "h": 100,
              "props": { "mode": "to_start", "role": "display", "align": "center",
                         "weight": "bold", "colour": "accent", "step": 1 } },
            { "id": "title", "kind": "title", "x": 0, "y": 0, "w": 400, "h": 100,
              "props": { "role": "kicker", "align": "end", "weight": "regular",
                         "colour": "muted" } },
            { "id": "stats", "kind": "stats", "x": 0, "y": 0, "w": 400, "h": 100,
              "props": { "items": ["teams", "problems"], "role": "body",
                         "align": "start", "weight": "regular", "colour": "white" } },
            { "id": "sponsors", "kind": "sponsors", "x": 0, "y": 900, "w": 1920, "h": 180,
              "props": { "layout": "strip" } },
            { "id": "qr", "kind": "qr", "x": 0, "y": 0, "w": 200, "h": 200,
              "props": { "url": "https://contest.example/board" } },
            { "id": "bar", "kind": "live", "x": 0, "y": 0, "w": 1920, "h": 100,
              "props": { "feed": "ticker" } },
            { "id": "bars", "kind": "chart", "x": 0, "y": 0, "w": 960, "h": 540,
              "props": { "chart": "problems" } },
            { "id": "leaders", "kind": "chart", "x": 0, "y": 540, "w": 960, "h": 540,
              "props": { "chart": "leaders" } },
            { "id": "floor", "kind": "floor", "x": 0, "y": 0, "w": 1920, "h": 1080,
              "props": { "room": "Hall A", "rows": 8, "cols": 12, "aisles": [4, 8], "grid": "" } },
            { "id": "tone", "kind": "pattern", "x": 0, "y": 0, "w": 1920, "h": 1080,
              "props": { "pattern": "tone" } },
            { "id": "tiles", "kind": "tiles", "x": 0, "y": 0, "w": 1920, "h": 1080,
              "props": { "seconds": 10, "top_hold": 1 } },
        ]);
        let slate = slate(blocks).unwrap();
        assert_eq!(slate.pictures(), vec!["a".repeat(64)]);
    }

    /// The templates the console ships (`frontend/src/slate/templates`),
    /// once "Use" has put words in place of each text key, are slates this
    /// server stores.
    #[test]
    fn every_shipped_template_is_a_slate_the_server_stores() {
        let templates = [
            include_str!("../frontend/src/slate/templates/starting-soon.json"),
            include_str!("../frontend/src/slate/templates/countdown.json"),
            include_str!("../frontend/src/slate/templates/break.json"),
            include_str!("../frontend/src/slate/templates/technical-pause.json"),
            include_str!("../frontend/src/slate/templates/sponsors.json"),
            include_str!("../frontend/src/slate/templates/award-title.json"),
            include_str!("../frontend/src/slate/templates/thank-you.json"),
            include_str!("../frontend/src/slate/templates/test-bars.json"),
            include_str!("../frontend/src/slate/templates/safe-area.json"),
            include_str!("../frontend/src/slate/templates/audio-check.json"),
            include_str!("../frontend/src/slate/templates/so-far.json"),
            include_str!("../frontend/src/slate/templates/floor.json"),
            include_str!("../frontend/src/slate/templates/standings.json"),
        ];
        for raw in templates {
            let mut template: Value = serde_json::from_str(raw).unwrap();
            let id = template["id"].clone();
            for block in template["slate"]["blocks"].as_array_mut().unwrap() {
                let props = block["props"].as_object_mut().unwrap();
                if let Some(key) = props.remove("textKey") {
                    props.insert(
                        "text".into(),
                        json!(format!("{}的文字", key.as_str().unwrap())),
                    );
                }
            }
            let slate: Slate = serde_json::from_value(template["slate"].clone()).unwrap();
            slate
                .check()
                .unwrap_or_else(|e| panic!("template {id}: {e}"));
        }
    }

    #[test]
    fn unknown_kinds_props_and_values_are_refused() {
        let unknown_kind = json!([{ "id": "a", "kind": "video", "x": 0, "y": 0,
                                     "w": 10, "h": 10, "props": {} }]);
        assert!(slate(unknown_kind).unwrap_err().contains("unknown kind"));
        let mut extra = text_block("a", "Hi");
        extra["props"]["font"] = json!("Comic Sans");
        assert!(
            slate(json!([extra]))
                .unwrap_err()
                .contains("unknown field `font`")
        );
        let mut hex = text_block("a", "Hi");
        hex["props"]["colour"] = json!("#ff0000");
        assert!(slate(json!([hex])).is_err());
        let mut big = text_block("a", "Hi");
        big["props"]["step"] = json!(3);
        assert!(slate(json!([big])).unwrap_err().contains("step"));
        let svg = json!([{ "id": "a", "kind": "image", "x": 0, "y": 0, "w": 10, "h": 10,
                           "props": { "asset": "https://cdn.example/a.svg", "fit": "cover" } }]);
        assert!(slate(svg).unwrap_err().contains("picture"));
        let noise = json!([{ "id": "a", "kind": "pattern", "x": 0, "y": 0, "w": 10, "h": 10,
                             "props": { "pattern": "noise" } }]);
        assert!(slate(noise).unwrap_err().contains("pattern"));
        let turn = |seconds: Value| {
            json!([{ "id": "a", "kind": "sponsors", "x": 0, "y": 0, "w": 10, "h": 10,
                     "props": { "layout": "rotate", "seconds": seconds } }])
        };
        assert!(slate(turn(json!(5))).is_ok());
        assert!(slate(turn(json!(1))).unwrap_err().contains("seconds"));
        assert!(slate(turn(json!(2.5))).unwrap_err().contains("seconds"));
        let clock = |extra: Value| {
            let mut props = json!({ "mode": "to_start", "role": "display", "align": "center",
                                    "weight": "bold", "colour": "paper" });
            props
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            json!([{ "id": "a", "kind": "clock", "x": 0, "y": 0, "w": 10, "h": 10, "props": props }])
        };
        assert!(slate(clock(json!({ "style": "ring", "span": 15 }))).is_ok());
        assert!(slate(clock(json!({ "style": "units" }))).is_ok());
        assert!(slate(clock(json!({ "after": "Under way" }))).is_ok());
        assert!(
            slate(clock(json!({ "after": " " })))
                .unwrap_err()
                .contains("after")
        );
        assert!(
            slate(clock(json!({ "after": 3 })))
                .unwrap_err()
                .contains("after")
        );
        let label = |until: Value| {
            json!([{ "id": "a", "kind": "text", "x": 0, "y": 0, "w": 10, "h": 10,
                     "props": { "text": "Starting soon", "role": "kicker", "align": "center",
                                "weight": "bold", "colour": "paper", "until": until } }])
        };
        assert!(slate(label(json!("start"))).is_ok());
        assert!(slate(label(json!("end"))).is_ok());
        assert!(slate(label(json!("freeze"))).unwrap_err().contains("until"));
        assert!(
            slate(clock(json!({ "style": "flip" })))
                .unwrap_err()
                .contains("style")
        );
        assert!(
            slate(clock(json!({ "span": 0 })))
                .unwrap_err()
                .contains("span")
        );
        assert!(
            slate(clock(json!({ "span": 241 })))
                .unwrap_err()
                .contains("span")
        );
        let tiles = |props: Value| json!([{ "id": "a", "kind": "tiles", "x": 0, "y": 0, "w": 10, "h": 10, "props": props }]);
        assert!(slate(tiles(json!({}))).is_ok());
        assert!(
            slate(tiles(json!({ "seconds": 61 })))
                .unwrap_err()
                .contains("seconds")
        );
        assert!(
            slate(tiles(json!({ "top_hold": 3 })))
                .unwrap_err()
                .contains("top_hold")
        );
        assert!(
            slate(tiles(json!({ "rows": 3 })))
                .unwrap_err()
                .contains("unknown field")
        );
        let pie = json!([{ "id": "a", "kind": "chart", "x": 0, "y": 0, "w": 10, "h": 10,
                           "props": { "chart": "pie" } }]);
        assert!(slate(pie).unwrap_err().contains("chart"));
        let floor = |props: Value| json!([{ "id": "a", "kind": "floor", "x": 0, "y": 0, "w": 10, "h": 10, "props": props }]);
        let wide = floor(json!({ "room": "", "rows": 0, "cols": 61, "aisles": [], "grid": "" }));
        assert!(slate(wide).unwrap_err().contains("60 columns"));
        let aisle = floor(json!({ "room": "", "rows": 0, "cols": 0, "aisles": [0], "grid": "" }));
        assert!(slate(aisle).unwrap_err().contains("aisles"));
        let big = floor(json!({ "room": "", "rows": 0, "cols": 0, "aisles": [],
                                "grid": "x".repeat(FLOOR_GRID_BYTES + 1) }));
        assert!(slate(big).unwrap_err().contains("bytes"));
        let runs = floor(
            json!({ "room": "Hall A", "rows": 0, "cols": 0, "aisles": [], "grid": "",
                                 "deliveries": "venue-desk", "desk_row": 1, "desk_col": 12 }),
        );
        assert!(slate(runs).is_ok());
        let path = floor(
            json!({ "room": "", "rows": 0, "cols": 0, "aisles": [], "grid": "",
                                 "deliveries": "../studio" }),
        );
        assert!(slate(path).unwrap_err().contains("deliveries"));
        let far = floor(
            json!({ "room": "", "rows": 0, "cols": 0, "aisles": [], "grid": "",
                                "desk_row": 61 }),
        );
        assert!(slate(far).unwrap_err().contains("desk"));
        let mut stray = text_block("a", "Hi");
        stray["colour"] = json!("red");
        assert!(slate(json!([stray])).is_err());
    }

    #[test]
    fn blocks_stay_on_the_canvas_with_unique_ids() {
        let mut off = text_block("a", "Hi");
        off["x"] = json!(1900);
        assert!(slate(json!([off])).unwrap_err().contains("canvas"));
        let mut tiny = text_block("a", "Hi");
        tiny["h"] = json!(4);
        assert!(slate(json!([tiny])).is_err());
        let twice = json!([text_block("a", "One"), text_block("a", "Two")]);
        assert!(slate(twice).unwrap_err().contains("twice"));
        let mut bad_id = text_block("A b", "Hi");
        bad_id["id"] = json!("A b");
        assert!(slate(json!([bad_id])).is_err());
    }

    #[test]
    fn a_slate_is_bounded_in_blocks_and_text() {
        let many: Vec<Value> = (0..=BLOCKS_MAX)
            .map(|i| text_block(&format!("b{i}"), "Hi"))
            .collect();
        assert!(slate(json!(many)).unwrap_err().contains("at most"));
        let long = text_block("a", &"字".repeat(TEXT_MAX + 1));
        assert!(slate(json!([long])).is_err());
        let fits = text_block("a", &"字".repeat(TEXT_MAX));
        assert!(slate(json!([fits])).is_ok());
        assert!(slate(json!([text_block("a", "   ")])).is_err());
    }

    #[test]
    fn a_background_names_a_picture_only_as_an_asset() {
        let mut slate = Slate::empty();
        slate.background.source = BackgroundSource::Asset;
        assert!(slate.check().is_err());
        slate.background.asset = Some("b".repeat(64));
        assert!(slate.check().is_ok());
        assert_eq!(slate.pictures(), vec!["b".repeat(64)]);
        slate.background.source = BackgroundSource::Kit;
        assert!(slate.check().is_err());
        slate.theme = "neon".into();
        slate.background.asset = None;
        assert!(slate.check().unwrap_err().contains("theme"));
    }

    #[test]
    fn names_are_trimmed_and_bounded() {
        assert_eq!(checked_name("  Holding  ").unwrap(), "Holding");
        assert!(checked_name(" ").is_err());
        assert!(checked_name(&"名".repeat(NAME_MAX + 1)).is_err());
    }
}
