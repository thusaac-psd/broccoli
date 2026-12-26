//! PDF drawing via printpdf with an embedded Sarasa Fixed SC font. Latin glyphs
//! are half-width and CJK full-width, so display-width layout prints CJK, Greek,
//! Cyrillic, and accents cleanly rather than Windows-1252 only.

use std::io::{BufWriter, Cursor, Write};

use anyhow::Result;
use printpdf::{
    BuiltinFont, Color, IndirectFontRef, Line, Mm, PdfDocument, PdfLayerReference, Point, Rgb,
};
use unicode_width::UnicodeWidthChar;

use super::layout::VisualLine;

const FONT_BYTES: &[u8] = include_bytes!("../../assets/SarasaFixedSC-Regular.ttf");

const PT_TO_MM: f64 = 0.352_777_8;
/// One layout column equals the font's half-width advance.
const CELL_EM: f64 = 0.5;

/// Layout columns for a char, where CJK is 2 and combining marks are 0.
pub fn char_cols(c: char) -> usize {
    UnicodeWidthChar::width(c).unwrap_or(0)
}

fn display_cols(s: &str) -> usize {
    s.chars().map(char_cols).sum()
}

/// Shown in the header and footer bands.
pub struct DocMeta {
    pub banner: String,
    pub problem_label: Option<String>,
    /// The team's name.
    pub who: String,
    /// The team's login, when it differs from its name: printed small.
    pub username: String,
    /// The team's seat, printed large in the header so the page is sorted
    /// and handed over without looking anyone up.
    pub seat: String,
    pub filename: String,
    pub when: String,
    pub job_id: i64,
}

pub struct PageGeom {
    pub w: f64,
    pub h: f64,
    pub margin_left: f64,
    pub text_left: f64,
    pub margin_right: f64,
    pub first_baseline: f64,
    pub line_h: f64,
    pub char_w: f64,
    pub max_cols: usize,
    pub lines_per_page: usize,
}

/// A paper size: what CUPS calls it, and its width and height in mm.
pub struct Paper {
    pub media: &'static str,
    w: f64,
    h: f64,
}

impl Paper {
    /// The paper the config's `paper` names, A4 when it names none known.
    pub fn named(paper: &str) -> Self {
        let (media, w, h) = match paper.trim().to_ascii_uppercase().as_str() {
            "LETTER" => ("Letter", 215.9, 279.4),
            "LEGAL" => ("Legal", 215.9, 355.6),
            _ => ("A4", 210.0, 297.0),
        };
        Self { media, w, h }
    }
}

pub fn geometry(paper: &str, font_size: f64) -> PageGeom {
    let Paper { w, h, .. } = Paper::named(paper);
    let char_w = CELL_EM * font_size * PT_TO_MM;
    let line_h = 1.32 * font_size * PT_TO_MM;
    let margin_left = 14.0;
    let text_left = margin_left + 6.0 * char_w + 2.0; // leaves room for the gutter
    let margin_right = 12.0;
    let margin_top = 18.0;
    let margin_bottom = 14.0;
    let first_baseline = h - margin_top;
    let min_baseline = margin_bottom + 2.0;
    let usable = w - text_left - margin_right;
    let max_cols = ((usable / char_w).floor() as i64).max(20) as usize;
    let lines_per_page =
        (((first_baseline - min_baseline) / line_h).floor() as i64).max(1) as usize;
    PageGeom {
        w,
        h,
        margin_left,
        text_left,
        margin_right,
        first_baseline,
        line_h,
        char_w,
        max_cols,
        lines_per_page,
    }
}

fn mm(v: f64) -> Mm {
    Mm(v as f32)
}

fn rgb(c: (u8, u8, u8)) -> Color {
    Color::Rgb(Rgb::new(
        c.0 as f32 / 255.0,
        c.1 as f32 / 255.0,
        c.2 as f32 / 255.0,
        None,
    ))
}

fn gray(v: f32) -> Color {
    Color::Rgb(Rgb::new(v, v, v, None))
}

fn text_width(s: &str, char_w: f64) -> f64 {
    display_cols(s) as f64 * char_w
}

fn draw_rule(layer: &PdfLayerReference, x1: f64, x2: f64, y: f64) {
    let line = Line {
        points: vec![
            (Point::new(mm(x1), mm(y)), false),
            (Point::new(mm(x2), mm(y)), false),
        ],
        is_closed: false,
    };
    layer.set_outline_thickness(0.4);
    layer.set_outline_color(gray(0.8));
    layer.add_line(line);
}

/// The advance widths of the embedded font.
struct Metrics<'a>(Option<ttf_parser::Face<'a>>);

impl Metrics<'static> {
    fn embedded() -> Self {
        Self(ttf_parser::Face::parse(FONT_BYTES, 0).ok())
    }
}

impl Metrics<'_> {
    /// The width of `s` in mm at `size` points.
    fn width(&self, s: &str, size: f64) -> f64 {
        let em: f64 = match &self.0 {
            Some(face) => {
                let units: u64 = s
                    .chars()
                    .map(|c| face.glyph_index(c).unwrap_or_default())
                    .map(|glyph| u64::from(face.glyph_hor_advance(glyph).unwrap_or(0)))
                    .sum();
                units as f64 / f64::from(face.units_per_em())
            }
            // The fallback font's advance.
            None => s.chars().count() as f64 * 0.6,
        };
        em * size * PT_TO_MM
    }

    /// `s`, or as much of its start as fits `room` mm with an ellipsis; empty
    /// when not even one character does.
    fn fit(&self, s: &str, size: f64, room: f64) -> String {
        if self.width(s, size) <= room {
            return s.to_string();
        }
        let mut end = s.len();
        while let Some((at, _)) = s[..end].char_indices().next_back() {
            end = at;
            let cut = format!("{}\u{2026}", s[..end].trim_end());
            if end > 0 && self.width(&cut, size) <= room {
                return cut;
            }
        }
        String::new()
    }
}

/// One text of the header line.
#[derive(Debug, PartialEq)]
struct HeaderText {
    text: String,
    x: f64,
    width: f64,
    size: f64,
    gray: f32,
}

/// The header line: banner, problem and file name, team, seat. They share one
/// line, so each gets the room the more important ones leave: the seat, which
/// the runner reads, is placed first, then the team, the file name and the
/// banner, each trimmed to fit.
fn header_texts(geom: &PageGeom, meta: &DocMeta, metrics: &Metrics, size: f64) -> Vec<HeaderText> {
    let gap = 2.0 * CELL_EM * size * PT_TO_MM;
    let left = geom.margin_left;
    let mut right = geom.w - geom.margin_right;
    let mut texts = Vec::new();
    let mut put = |text: String, x: f64, size: f64, gray: f32| {
        let width = metrics.width(&text, size);
        if !text.is_empty() {
            texts.push(HeaderText {
                text,
                x,
                width,
                size,
                gray,
            });
        }
    };

    if !meta.seat.is_empty() {
        let seat_size = size * 1.6;
        let seat = metrics.fit(&meta.seat, seat_size, right - left);
        let x = right - metrics.width(&seat, seat_size);
        put(seat, x, seat_size, 0.0);
        right = x - gap;
    }

    let file = match &meta.problem_label {
        Some(l) if !l.is_empty() => format!("{l}  \u{b7}  {}", meta.filename),
        _ => meta.filename.clone(),
    };
    let needs = |s: &str| match s.is_empty() {
        true => 0.0,
        false => metrics.width(s, size) + gap,
    };
    // The team takes what the file name and banner leave over, or just under
    // half the line when all are long.
    let room = right - left;
    let spare = room - needs(&file) - needs(&meta.banner);
    let team_room = spare.max(room * 0.45);
    let small = size * 0.75;
    // The login names the team when its name is cut, so it keeps its room.
    let login = match meta.username.is_empty() || meta.username == meta.who {
        true => String::new(),
        false => metrics.fit(&meta.username, small, team_room * 0.35),
    };
    let login_needs = match login.is_empty() {
        true => 0.0,
        false => metrics.width(&login, small) + gap / 2.0,
    };
    let who = metrics.fit(&meta.who, size, team_room - login_needs);
    let who_width = metrics.width(&who, size);
    if !login.is_empty() {
        let x = right - metrics.width(&login, small);
        put(login, x, small, 0.45);
        right = x - gap / 2.0;
    }
    if !who.is_empty() {
        let x = right - who_width;
        put(who, x, size, 0.12);
        right = x - gap;
    }

    let room = right - left;
    let file_room = (room - needs(&meta.banner)).max(room * 0.6);
    let file = metrics.fit(&file, size, file_room);
    let banner_room = room - needs(&file);
    let banner = metrics.fit(&meta.banner, size, banner_room);
    let file_left = left + needs(&banner);
    let file_width = metrics.width(&file, size);
    // Centered on the page where that leaves its neighbours clear.
    let centered = (geom.w - file_width) / 2.0;
    let x = centered.min(right - file_width).max(file_left);
    put(file, x, size, 0.12);
    put(banner, left, size, 0.45);
    texts
}

fn draw_header(
    layer: &PdfLayerReference,
    font: &IndirectFontRef,
    geom: &PageGeom,
    texts: &[HeaderText],
) {
    for t in texts {
        layer.set_fill_color(gray(t.gray));
        layer.use_text(
            t.text.as_str(),
            t.size as f32,
            mm(t.x),
            mm(geom.h - 10.0),
            font,
        );
    }
    draw_rule(
        layer,
        geom.margin_left,
        geom.w - geom.margin_right,
        geom.h - 13.0,
    );
}

fn draw_footer(
    layer: &PdfLayerReference,
    font: &IndirectFontRef,
    geom: &PageGeom,
    meta: &DocMeta,
    page: usize,
    total: usize,
    font_size: f64,
) {
    let fs = (font_size - 1.0).max(7.0);
    let fsf = fs as f32;
    let fw = CELL_EM * fs * PT_TO_MM;
    let y = 8.0;
    layer.set_fill_color(gray(0.55));

    layer.use_text(
        "broccoli \u{b7} print",
        fsf,
        mm(geom.margin_left),
        mm(y),
        font,
    );

    let center = format!("#{}  \u{b7}  {}", meta.job_id, meta.when);
    let cx = ((geom.w - display_cols(&center) as f64 * fw) / 2.0).max(geom.margin_left);
    layer.use_text(center.as_str(), fsf, mm(cx), mm(y), font);

    let right = format!("page {page} of {total}");
    let rx = geom.w - geom.margin_right - display_cols(&right) as f64 * fw;
    layer.use_text(
        right.as_str(),
        fsf,
        mm(rx.max(geom.margin_left)),
        mm(y),
        font,
    );

    draw_rule(layer, geom.margin_left, geom.w - geom.margin_right, 12.0);
}

fn draw_row(
    layer: &PdfLayerReference,
    font: &IndirectFontRef,
    geom: &PageGeom,
    row: &VisualLine,
    y: f64,
    font_size: f64,
) {
    let fsf = font_size as f32;
    if let Some(n) = row.number {
        let s = n.to_string();
        let x = (geom.text_left - 2.5 - text_width(&s, geom.char_w)).max(2.0);
        layer.set_fill_color(gray(0.62));
        layer.use_text(s.as_str(), fsf, mm(x), mm(y), font);
    }
    let mut x = geom.text_left;
    for span in &row.spans {
        if !span.text.trim().is_empty() {
            layer.set_fill_color(rgb(span.color));
            layer.use_text(span.text.as_str(), fsf, mm(x), mm(y), font);
        }
        x += text_width(&span.text, geom.char_w);
    }
}

pub fn render_pages(
    pages: &[Vec<VisualLine>],
    geom: &PageGeom,
    meta: &DocMeta,
    font_size: f64,
) -> Result<Vec<u8>> {
    let title = format!("print-{}", meta.job_id);
    let (doc, page1, layer1) = PdfDocument::new(&title, mm(geom.w), mm(geom.h), "code");
    // Fall back to Courier so a bad font asset still yields Latin output.
    let font = match doc.add_external_font(Cursor::new(FONT_BYTES)) {
        Ok(f) => f,
        Err(_) => doc.add_builtin_font(BuiltinFont::Courier)?,
    };
    let total = pages.len().max(1);
    let header = header_texts(geom, meta, &Metrics::embedded(), font_size.max(9.0));

    for (pi, rows) in pages.iter().enumerate() {
        let layer = if pi == 0 {
            doc.get_page(page1).get_layer(layer1)
        } else {
            let (p, l) = doc.add_page(mm(geom.w), mm(geom.h), "code");
            doc.get_page(p).get_layer(l)
        };

        draw_header(&layer, &font, geom, &header);
        draw_footer(&layer, &font, geom, meta, pi + 1, total, font_size);

        let mut y = geom.first_baseline;
        for row in rows {
            draw_row(&layer, &font, geom, row, y, font_size);
            y -= geom.line_h;
        }
    }

    let mut bytes = Vec::new();
    {
        let mut writer = BufWriter::new(&mut bytes);
        doc.save(&mut writer)?;
        writer.flush()?;
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_is_sane_for_a4() {
        let g = geometry("A4", 9.0);
        assert!(g.max_cols >= 90 && g.max_cols <= 140);
        assert!(g.lines_per_page >= 40 && g.lines_per_page <= 80);
    }

    #[test]
    fn cjk_is_double_width() {
        assert_eq!(char_cols('a'), 1);
        assert_eq!(char_cols('好'), 2);
        assert_eq!(display_cols("a好b"), 4);
    }

    fn header(meta: DocMeta) -> Vec<HeaderText> {
        header_texts(&geometry("A4", 9.0), &meta, &Metrics::embedded(), 9.0)
    }

    fn doc_meta() -> DocMeta {
        DocMeta {
            banner: "Regionals 2026".into(),
            problem_label: Some("A".into()),
            who: "Team Alpha".into(),
            username: "team01".into(),
            seat: "B10 \u{b7} Hall B".into(),
            filename: "main.cpp".into(),
            when: String::new(),
            job_id: 7,
        }
    }

    #[test]
    fn a_short_header_prints_whole_with_the_login_beside_the_name() {
        let texts = header(doc_meta());
        let all: Vec<&str> = texts.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(
            all,
            [
                "B10 \u{b7} Hall B",
                "team01",
                "Team Alpha",
                "A  \u{b7}  main.cpp",
                "Regionals 2026"
            ]
        );
        assert!(texts[1].size < texts[2].size, "the login is smaller");

        let mut same = doc_meta();
        same.username = same.who.clone();
        let count = header(same)
            .iter()
            .filter(|t| t.text == "Team Alpha")
            .count();
        assert_eq!(count, 1);
    }

    /// The runner reads the seat, so nothing prints over it.
    #[test]
    fn long_header_texts_are_trimmed_and_never_overlap() {
        let long = "北京大学 Peking University 清华大学 ".repeat(8);
        let geom = geometry("A4", 9.0);
        let mut metas = vec![DocMeta {
            banner: long.clone(),
            who: long.clone(),
            username: long.clone(),
            filename: long.clone(),
            ..doc_meta()
        }];
        for field in 0..4 {
            let mut m = doc_meta();
            *[&mut m.banner, &mut m.who, &mut m.username, &mut m.filename][field] = long.clone();
            metas.push(m);
        }
        metas.push(DocMeta {
            seat: long.clone(),
            ..doc_meta()
        });
        for meta in metas {
            let long_seat = meta.seat == long;
            let login: String = meta.username.chars().take(6).collect();
            let mut texts = header(meta);
            if !long_seat {
                assert_eq!(texts[0].text, "B10 \u{b7} Hall B", "the seat is whole");
                assert!(texts.iter().any(|t| t.text.starts_with("A  ")), "{texts:?}");
                assert!(
                    texts.iter().any(|t| t.text.starts_with(&login)),
                    "{texts:?}"
                );
            }
            texts.sort_by(|a, b| a.x.total_cmp(&b.x));
            assert!(texts[0].x >= geom.margin_left - 1e-6, "{texts:?}");
            let last = texts.last().unwrap();
            assert!(last.x + last.width <= geom.w - geom.margin_right + 1e-6);
            for pair in texts.windows(2) {
                assert!(pair[0].x + pair[0].width < pair[1].x, "{pair:?}");
            }
        }
    }

    #[test]
    fn letter_is_shorter_than_a4() {
        assert!(geometry("Letter", 9.0).lines_per_page <= geometry("A4", 9.0).lines_per_page);
    }
}
