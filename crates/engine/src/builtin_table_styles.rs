//! Issue #864 — Word's BUILT-IN table styles, materialized on first use
//! like the paragraph styles of [`crate::builtin_styles`] (#785).
//!
//! Word knows 105 of them whether or not a document defines one: Table
//! Grid, Table Grid Light, Plain Table 1–5, and Grid Table 1–7 / List
//! Table 1–7, each neutral and in the six accents. They are fifteen
//! patterns over one palette, so they are written here as patterns
//! ([`pattern`]) over [`Tone`]s; [`builtin_table_style`] and
//! [`builtin_table_style_xml`] are the model and the `<w:style>` element
//! of the same description (a `format-docx` test reads the second back
//! into the first, for every id).
//!
//! The definitions are what Word for the web saves (24 December 2026). It
//! drops the theme link of borders; desktop Word writes it, and so do we,
//! next to the value the document's theme gives the colour.

use crate::{
    Alignment, Block, BorderStroke, BorderStyle, CellBorders, CellMargins, DocumentTheme,
    DocumentTree, FontBinding, LineHeight, ParaProperties, RunFontBindings, ShadingPattern,
    SpanStyle, StyledTableProps, TableRegion, TableStyle, TableStylePart, ThemeColorRef, theme,
};
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;

/// Where a gallery lists a style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TableStyleSection {
    Plain,
    Grid,
    List,
}

/// The table style of a table that names none, and the parent of every
/// built-in one.
pub const TABLE_NORMAL: &str = "TableNormal";
const TABLE_NORMAL_NAME: &str = "Normal Table";
/// The style Word gives a table it inserts.
pub const TABLE_GRID: &str = "TableGrid";

/// A colour of the palette, as a function of the accent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    /// The accent itself; `text1` in a neutral style.
    Main,
    /// The accent (or `text1`) tinted.
    Tint(u8),
    /// The accent's darker shade for coloured text; `text1` when neutral.
    Dark,
    /// `background1`.
    White,
    /// `text1` / `background1` greys, whatever the accent.
    TextTint(u8),
    BackShade(u8),
    Auto,
}

const T99: Tone = Tone::Tint(0x99);
const T66: Tone = Tone::Tint(0x66);
const T33: Tone = Tone::Tint(0x33);
const G7F: Tone = Tone::TextTint(0x80);
const GBF: Tone = Tone::BackShade(0xBF);
const GF2: Tone = Tone::BackShade(0xF2);

/// The colours a neutral style and accents 1–6 are drawn in when the
/// document has no theme: the current Office theme.
const OFFICE_MAIN: [[u8; 3]; 7] = [
    [0x00, 0x00, 0x00],
    [0x15, 0x60, 0x82],
    [0xE9, 0x71, 0x32],
    [0x19, 0x6B, 0x24],
    [0x0F, 0x9E, 0xD5],
    [0xA0, 0x2B, 0x93],
    [0x4E, 0xA7, 0x2E],
];

impl Tone {
    /// `None` for `auto`.
    fn reference(self, accent: u8) -> Option<ThemeColorRef> {
        let main = if accent == 0 {
            "text1".to_owned()
        } else {
            format!("accent{accent}")
        };
        let hex = |v: u8| Some(format!("{v:02X}"));
        let (color, tint, shade) = match self {
            Tone::Auto => return None,
            Tone::Main => (main, None, None),
            Tone::Tint(t) => (main, hex(t), None),
            Tone::Dark if accent == 0 => (main, None, None),
            Tone::Dark => (main, None, hex(0xBF)),
            Tone::White => ("background1".to_owned(), None, None),
            Tone::TextTint(t) => ("text1".to_owned(), hex(t), None),
            Tone::BackShade(s) => ("background1".to_owned(), None, hex(s)),
        };
        Some(ThemeColorRef { color, tint, shade })
    }

    fn rgba(self, accent: u8, theme: Option<&DocumentTheme>) -> Option<[u8; 4]> {
        let reference = self.reference(accent)?;
        if let Some(c) = theme.and_then(|t| t.resolve_color(&reference)) {
            return Some(c);
        }
        let main = OFFICE_MAIN[usize::from(accent.min(6))];
        let [r, g, b] = match self {
            Tone::Auto => return None,
            Tone::Main => main,
            Tone::Tint(t) => theme::apply_theme_tint(main, t),
            Tone::Dark if accent == 0 => main,
            Tone::Dark => theme::apply_theme_shade(main, 0xBF),
            Tone::White => [0xFF; 3],
            Tone::TextTint(t) => theme::apply_theme_tint([0; 3], t),
            Tone::BackShade(s) => theme::apply_theme_shade([0xFF; 3], s),
        };
        Some([r, g, b, 0xFF])
    }
}

/// The edges of a region, in the order `<w:tcBorders>` lists them.
const TOP: u8 = 1;
const LEFT: u8 = 2;
const BOTTOM: u8 = 4;
const RIGHT: u8 = 8;
const IN_H: u8 = 16;
const IN_V: u8 = 32;
const OUTER: u8 = TOP | LEFT | BOTTOM | RIGHT;
const ALL: u8 = OUTER | IN_H | IN_V;
const EDGES: [(u8, &str); 6] = [
    (TOP, "top"),
    (LEFT, "left"),
    (BOTTOM, "bottom"),
    (RIGHT, "right"),
    (IN_H, "insideH"),
    (IN_V, "insideV"),
];

#[derive(Debug, Clone, Copy)]
enum Line {
    Single(u16, Tone),
    Double(u16, Tone),
    Nil,
}

/// What one region (or the whole table) of a pattern sets.
#[derive(Debug, Clone, Default)]
struct Look {
    lines: Vec<(u8, Line)>,
    fill: Option<Tone>,
    text: Option<Tone>,
    bold: bool,
    italic: bool,
    caps: bool,
    /// The heading font at 13 pt, italic (Plain Table 5, List Table 7).
    display: bool,
    end_aligned: bool,
}

impl Look {
    fn line(mut self, edges: u8, line: Line) -> Self {
        self.lines.push((edges, line));
        self
    }
    /// A thin (½ pt) single line.
    fn thin(self, edges: u8, tone: Tone) -> Self {
        self.line(edges, Line::Single(4, tone))
    }
    fn nil(self, edges: u8) -> Self {
        self.line(edges, Line::Nil)
    }
    fn fill(mut self, tone: Tone) -> Self {
        self.fill = Some(tone);
        self
    }
    fn text(mut self, tone: Tone) -> Self {
        self.text = Some(tone);
        self
    }
    fn bold(mut self) -> Self {
        self.bold = true;
        self
    }
    fn italic(mut self) -> Self {
        self.italic = true;
        self
    }
    fn caps(mut self) -> Self {
        self.caps = true;
        self
    }
    fn display(mut self) -> Self {
        self.display = true;
        self.italic = true;
        self
    }
    fn end_aligned(mut self) -> Self {
        self.end_aligned = true;
        self
    }
}

fn look() -> Look {
    Look::default()
}

/// One of the fifteen-odd shapes, before its accent.
#[derive(Debug, Clone, Default)]
struct Pattern {
    /// The table's own borders (`<w:tblBorders>`), base shading and text.
    base: Look,
    parts: Vec<(TableRegion, Look)>,
    banded: bool,
}

/// Which built-in an id names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Builtin {
    kind: Kind,
    accent: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Grid,
    GridLight,
    Plain(u8),
    GridTable(u8),
    ListTable(u8),
}

impl Kind {
    /// The id, name and priority of this kind (no accent).
    fn describe(self) -> (String, String, u32) {
        let variant = |family: &str, n: u8| {
            let (tag, word) = match n {
                1 => ("Light", " Light"),
                5 => ("Dark", " Dark"),
                6 | 7 => ("Colorful", " Colorful"),
                _ => ("", ""),
            };
            (
                format!("{family}Table{n}{tag}"),
                format!("{family} Table {n}{word}"),
                45 + u32::from(n),
            )
        };
        match self {
            Kind::Grid => (TABLE_GRID.into(), "Table Grid".into(), 39),
            Kind::GridLight => ("TableGridLight".into(), "Grid Table Light".into(), 40),
            Kind::Plain(n) => (
                format!("PlainTable{n}"),
                format!("Plain Table {n}"),
                40 + u32::from(n),
            ),
            Kind::GridTable(n) => variant("Grid", n),
            Kind::ListTable(n) => variant("List", n),
        }
    }

    fn section(self) -> TableStyleSection {
        match self {
            Kind::Grid | Kind::GridLight | Kind::Plain(_) => TableStyleSection::Plain,
            Kind::GridTable(_) => TableStyleSection::Grid,
            Kind::ListTable(_) => TableStyleSection::List,
        }
    }

    fn has_accents(self) -> bool {
        self.section() != TableStyleSection::Plain
    }

    /// Every kind, in the order a gallery shows them.
    fn all() -> impl Iterator<Item = Kind> {
        [Kind::Grid, Kind::GridLight]
            .into_iter()
            .chain((1..=5).map(Kind::Plain))
            .chain((1..=7).map(Kind::GridTable))
            .chain((1..=7).map(Kind::ListTable))
    }
}

impl Builtin {
    fn parse(id: &str) -> Option<Self> {
        Self::find(id, "-Accent", |k, stem| k.describe().0 == stem)
    }

    /// The built-in Word calls `name`.
    fn named(name: &str) -> Option<Self> {
        Self::find(name, " Accent ", |k, stem| {
            k.describe().1.eq_ignore_ascii_case(stem)
        })
    }

    fn find(text: &str, accent: &str, is: impl Fn(Kind, &str) -> bool) -> Option<Self> {
        let (stem, accent) = match text.split_once(accent) {
            Some((stem, n)) => (stem, n.parse::<u8>().ok().filter(|n| (1..=6).contains(n))?),
            None => (text, 0),
        };
        let kind = Kind::all().find(|k| is(*k, stem))?;
        (accent == 0 || kind.has_accents()).then_some(Self { kind, accent })
    }

    fn id(self) -> String {
        let (stem, _, _) = self.kind.describe();
        match self.accent {
            0 => stem,
            n => format!("{stem}-Accent{n}"),
        }
    }

    fn name(self) -> String {
        let (_, name, _) = self.kind.describe();
        match self.accent {
            0 => name,
            n => format!("{name} Accent {n}"),
        }
    }
}

/// Bands, and bold first / last rows and columns: what most patterns share.
fn banded(tone: Tone) -> Vec<(TableRegion, Look)> {
    vec![
        (TableRegion::Band1Vert, look().fill(tone)),
        (TableRegion::Band1Horz, look().fill(tone)),
    ]
}

fn bold_columns() -> Vec<(TableRegion, Look)> {
    vec![
        (TableRegion::FirstCol, look().bold()),
        (TableRegion::LastCol, look().bold()),
    ]
}

fn pattern(kind: Kind) -> Pattern {
    use TableRegion as R;
    let mut p = Pattern {
        banded: !matches!(kind, Kind::Grid | Kind::GridLight),
        ..Pattern::default()
    };
    match kind {
        Kind::Grid => p.base = look().thin(ALL, Tone::Auto),
        Kind::GridLight => p.base = look().thin(ALL, GBF),
        Kind::Plain(1) => {
            p.base = look().thin(ALL, GBF);
            p.parts = banded(GF2);
            p.parts.extend(bold_columns());
            p.parts.push((R::FirstRow, look().bold()));
            p.parts
                .push((R::LastRow, look().bold().line(TOP, Line::Double(4, GBF))));
        }
        Kind::Plain(2) => {
            p.base = look().thin(TOP | BOTTOM, G7F);
            p.parts = vec![
                (R::Band1Vert, look().thin(LEFT | RIGHT, G7F)),
                (R::Band2Vert, look().thin(LEFT | RIGHT, G7F)),
                (R::Band1Horz, look().thin(TOP | BOTTOM, G7F)),
                (R::FirstRow, look().bold().thin(BOTTOM, G7F)),
                (R::LastRow, look().bold().thin(TOP, G7F)),
            ];
            p.parts.extend(bold_columns());
        }
        Kind::Plain(3) => {
            p.parts = banded(GF2);
            p.parts.extend([
                (R::FirstRow, look().bold().caps().thin(BOTTOM, G7F)),
                (R::LastRow, look().bold().caps().nil(TOP)),
                (R::FirstCol, look().bold().caps().thin(RIGHT, G7F)),
                (R::LastCol, look().bold().caps().nil(LEFT)),
                (R::NeCell, look().nil(LEFT)),
                (R::NwCell, look().nil(RIGHT)),
            ]);
        }
        Kind::Plain(4) => {
            p.parts = banded(GF2);
            p.parts.extend(bold_columns());
            p.parts.push((R::FirstRow, look().bold()));
            p.parts.push((R::LastRow, look().bold()));
        }
        Kind::Plain(_) => {
            p.parts = banded(GF2);
            p.parts.extend(display_edges(G7F));
        }
        Kind::GridTable(1) => {
            p.base = look().thin(ALL, T66);
            p.parts = vec![
                (
                    R::FirstRow,
                    look().bold().line(BOTTOM, Line::Single(12, T99)),
                ),
                (R::LastRow, look().bold().line(TOP, Line::Double(2, T99))),
            ];
            p.parts.extend(bold_columns());
        }
        Kind::GridTable(2) => {
            p.base = look().line(TOP | BOTTOM | IN_H | IN_V, Line::Single(2, T99));
            p.parts = banded(T33);
            p.parts.extend(bold_columns());
            p.parts.extend([
                (
                    R::FirstRow,
                    look()
                        .bold()
                        .nil(TOP | IN_H | IN_V)
                        .line(BOTTOM, Line::Single(12, T99))
                        .fill(Tone::White),
                ),
                (
                    R::LastRow,
                    look()
                        .bold()
                        .line(TOP, Line::Double(2, T99))
                        .nil(BOTTOM | IN_H | IN_V)
                        .fill(Tone::White),
                ),
            ]);
        }
        Kind::GridTable(3) => {
            p.base = look().thin(ALL, T99);
            p.parts = banded(T33);
            p.parts.extend(open_edges());
        }
        Kind::GridTable(4) => {
            p.base = look().thin(ALL, T99);
            p.parts = banded(T33);
            p.parts.extend(bold_columns());
            p.parts.extend([
                (
                    R::FirstRow,
                    look()
                        .bold()
                        .text(Tone::White)
                        .thin(OUTER, Tone::Main)
                        .nil(IN_H | IN_V)
                        .fill(Tone::Main),
                ),
                (
                    R::LastRow,
                    look().bold().line(TOP, Line::Double(4, Tone::Main)),
                ),
            ]);
        }
        Kind::GridTable(5) => {
            let solid = |edges: u8, none: u8| {
                look()
                    .bold()
                    .text(Tone::White)
                    .thin(edges, Tone::White)
                    .nil(none)
                    .fill(Tone::Main)
            };
            p.base = look().thin(ALL, Tone::White).fill(T33);
            p.parts = banded(T66);
            p.parts.extend([
                (R::FirstRow, solid(TOP | LEFT | RIGHT, IN_H | IN_V)),
                (R::LastRow, solid(LEFT | BOTTOM | RIGHT, IN_H | IN_V)),
                (R::FirstCol, solid(TOP | LEFT | BOTTOM, IN_V)),
                (R::LastCol, solid(TOP | BOTTOM | RIGHT, IN_V)),
            ]);
        }
        Kind::GridTable(6) => {
            p.base = look().thin(ALL, T99).text(Tone::Dark);
            p.parts = banded(T33);
            p.parts.extend(bold_columns());
            p.parts.extend([
                (
                    R::FirstRow,
                    look().bold().line(BOTTOM, Line::Single(12, T99)),
                ),
                (R::LastRow, look().bold().line(TOP, Line::Double(4, T99))),
            ]);
        }
        Kind::GridTable(_) => {
            p.base = look().thin(ALL, T99).text(Tone::Dark);
            p.parts = banded(T33);
            p.parts.extend(open_edges());
        }
        Kind::ListTable(1) => {
            p.parts = banded(T33);
            p.parts.extend(bold_columns());
            p.parts.extend([
                (R::FirstRow, look().bold().thin(BOTTOM, T99)),
                (R::LastRow, look().bold().thin(TOP, T99)),
            ]);
        }
        Kind::ListTable(2) => {
            p.base = look().thin(TOP | BOTTOM | IN_H, T99);
            p.parts = banded(T33);
            p.parts.extend(bold_columns());
            p.parts.push((R::FirstRow, look().bold()));
            p.parts.push((R::LastRow, look().bold()));
        }
        Kind::ListTable(3) => {
            let double = Line::Double(4, Tone::Main);
            p.base = look().thin(OUTER, Tone::Main);
            p.parts = vec![
                (R::Band1Vert, look().thin(LEFT | RIGHT, Tone::Main)),
                (
                    R::Band1Horz,
                    look().thin(TOP | BOTTOM, Tone::Main).nil(IN_H),
                ),
                (
                    R::FirstRow,
                    look().bold().text(Tone::White).fill(Tone::Main),
                ),
                (
                    R::LastRow,
                    look().bold().line(TOP, double).fill(Tone::White),
                ),
                (R::FirstCol, look().bold().nil(RIGHT).fill(Tone::White)),
                (R::LastCol, look().bold().nil(LEFT).fill(Tone::White)),
                (R::NeCell, look().nil(LEFT | BOTTOM)),
                (R::NwCell, look().nil(BOTTOM | RIGHT)),
                (R::SeCell, look().line(TOP, double).nil(LEFT)),
                (R::SwCell, look().line(TOP, double).nil(RIGHT)),
            ];
        }
        Kind::ListTable(4) => {
            p.base = look().thin(OUTER | IN_H, T99);
            p.parts = banded(T33);
            p.parts.extend(bold_columns());
            p.parts.extend([
                (
                    R::FirstRow,
                    look()
                        .bold()
                        .text(Tone::White)
                        .thin(OUTER, Tone::Main)
                        .nil(IN_H)
                        .fill(Tone::Main),
                ),
                (R::LastRow, look().bold().line(TOP, Line::Double(4, T99))),
            ]);
        }
        Kind::ListTable(5) => {
            let white = Tone::White;
            p.base = look()
                .line(OUTER, Line::Single(24, Tone::Main))
                .fill(Tone::Main)
                .text(white);
            p.parts = vec![
                (R::Band1Vert, look().thin(LEFT | RIGHT, white)),
                (R::Band2Vert, look().thin(LEFT | RIGHT, white)),
                (R::Band1Horz, look().thin(TOP | BOTTOM, white)),
                (
                    R::FirstRow,
                    look().bold().line(BOTTOM, Line::Single(18, white)),
                ),
                (R::LastRow, look().bold().thin(TOP, white)),
                (R::FirstCol, look().bold().thin(RIGHT, white)),
                (R::LastCol, look().bold().thin(LEFT, white)),
                (R::NeCell, look().nil(LEFT)),
                (R::NwCell, look().nil(RIGHT)),
                (R::SeCell, look().nil(TOP | LEFT)),
                (R::SwCell, look().nil(TOP | RIGHT)),
            ];
        }
        Kind::ListTable(6) => {
            p.base = look().thin(TOP | BOTTOM, Tone::Main).text(Tone::Dark);
            p.parts = banded(T33);
            p.parts.extend(bold_columns());
            p.parts.extend([
                (R::FirstRow, look().bold().thin(BOTTOM, Tone::Main)),
                (
                    R::LastRow,
                    look().bold().line(TOP, Line::Double(4, Tone::Main)),
                ),
            ]);
        }
        Kind::ListTable(_) => {
            p.base = look().text(Tone::Dark);
            p.parts = banded(T33);
            p.parts.extend(display_edges(Tone::Main));
        }
    }
    crate::sort::by_key(&mut p.parts, |(region, _)| *region);
    p
}

/// Plain Table 5 / List Table 7: the edges set in the heading font, one
/// line towards the body, no lines where two of them meet.
fn display_edges(tone: Tone) -> [(TableRegion, Look); 8] {
    use TableRegion as R;
    let edge = |side: u8| look().display().thin(side, tone).fill(Tone::White);
    [
        (R::FirstRow, edge(BOTTOM)),
        (R::LastRow, edge(TOP)),
        (R::FirstCol, edge(RIGHT).end_aligned()),
        (R::LastCol, edge(LEFT)),
        (R::NeCell, look().nil(LEFT)),
        (R::NwCell, look().nil(RIGHT)),
        (R::SeCell, look().nil(LEFT)),
        (R::SwCell, look().nil(RIGHT)),
    ]
}

/// Grid Table 3 / 7: the first and last rows and columns stand outside the
/// grid.
fn open_edges() -> [(TableRegion, Look); 8] {
    use TableRegion as R;
    let open = |edges: u8| look().nil(edges | IN_H | IN_V).fill(Tone::White);
    [
        (R::FirstRow, open(TOP | LEFT | RIGHT).bold()),
        (R::LastRow, open(LEFT | BOTTOM | RIGHT).bold()),
        (
            R::FirstCol,
            open(TOP | LEFT | BOTTOM).italic().end_aligned(),
        ),
        (R::LastCol, open(TOP | BOTTOM | RIGHT).italic()),
        (R::NeCell, look().thin(BOTTOM, T99)),
        (R::NwCell, look().thin(BOTTOM, T99)),
        (R::SeCell, look().thin(TOP, T99)),
        (R::SwCell, look().thin(TOP, T99)),
    ]
}

/// A `Look` as the model holds it.
struct Lower<'t> {
    accent: u8,
    theme: Option<&'t DocumentTheme>,
}

impl Lower<'_> {
    fn borders(&self, look: &Look) -> Option<CellBorders> {
        if look.lines.is_empty() {
            return None;
        }
        let mut out = CellBorders::default();
        for (edges, line) in &look.lines {
            let stroke = match *line {
                Line::Single(size, tone) | Line::Double(size, tone) => BorderStroke {
                    style: if matches!(line, Line::Double(..)) {
                        BorderStyle::Double
                    } else {
                        BorderStyle::Single
                    },
                    size_eighth_pt: size,
                    color: tone.rgba(self.accent, self.theme),
                    color_theme: tone.reference(self.accent).map(Box::new),
                    space_pt: Some(0),
                    ..BorderStroke::default()
                },
                Line::Nil => BorderStroke {
                    style: BorderStyle::None,
                    /* What an element without `w:sz` reads back as. */
                    size_eighth_pt: 4,
                    ..BorderStroke::default()
                },
            };
            let CellBorders {
                top,
                left,
                bottom,
                right,
                inside_h,
                inside_v,
                /* None of these styles draws a line across a cell. */
                tl2br: _,
                tr2bl: _,
            } = &mut out;
            for (bit, slot) in [
                (TOP, top),
                (LEFT, left),
                (BOTTOM, bottom),
                (RIGHT, right),
                (IN_H, inside_h),
                (IN_V, inside_v),
            ] {
                if edges & bit != 0 {
                    *slot = Some(stroke.clone());
                }
            }
        }
        Some(out)
    }

    fn run(&self, look: &Look) -> SpanStyle {
        let on = |b: bool| b.then_some(true);
        let mut run = SpanStyle {
            bold: on(look.bold),
            bold_cs: on(look.bold),
            italic: on(look.italic),
            italic_cs: on(look.italic),
            caps: on(look.caps),
            color: look.text.and_then(|t| t.rgba(self.accent, self.theme)),
            color_theme: look
                .text
                .and_then(|t| t.reference(self.accent))
                .map(Box::new),
            ..SpanStyle::default()
        };
        if look.display {
            let theme = |v: &str| Some(FontBinding::Theme(v.to_owned()));
            run.font_size = Some(13.0);
            run.font_size_cs = Some(13.0);
            run.font_theme = Some("majorHAnsi".to_owned());
            run.font_bindings = Some(Box::new(RunFontBindings {
                ascii: theme("majorHAnsi"),
                h_ansi: theme("majorHAnsi"),
                east_asia: theme("majorEastAsia"),
                cs: theme("majorBidi"),
                ..RunFontBindings::default()
            }));
        }
        run
    }

    fn part(&self, look: &Look) -> TableStylePart {
        TableStylePart {
            para: ParaProperties {
                alignment: look.end_aligned.then_some(Alignment::End),
                ..ParaProperties::default()
            },
            run: self.run(look),
            shading: look.fill.and_then(|t| t.rgba(self.accent, self.theme)),
            shading_pattern: look
                .fill
                .and_then(|t| t.reference(self.accent))
                .map(|fill| Box::new(ShadingPattern::of_theme(fill))),
            borders: self.borders(look),
            ..TableStylePart::default()
        }
    }
}

/// Every built-in table style in gallery order, for one accent (`0` is
/// the neutral set): `(id, name, section)`. The plain ones have no accent
/// and are always listed.
pub fn builtin_table_gallery(accent: u8) -> Vec<(String, String, TableStyleSection)> {
    Kind::all()
        .map(|kind| {
            let accent = if kind.has_accents() { accent.min(6) } else { 0 };
            let b = Builtin { kind, accent };
            (b.id(), b.name(), kind.section())
        })
        .collect()
}

/// The display name of built-in `id`.
pub fn builtin_table_style_name(id: &str) -> Option<String> {
    Builtin::parse(id).map(Builtin::name)
}

/// The id of the built-in Word calls `name`.
pub fn builtin_table_style_named(name: &str) -> Option<String> {
    Builtin::named(name).map(Builtin::id)
}

/// Whether one of the built-in table styles is named `name`.
pub(crate) fn is_builtin_table_name(name: &str) -> bool {
    name.eq_ignore_ascii_case(TABLE_NORMAL_NAME) || Builtin::named(name).is_some()
}

/// The accent `id` is drawn in (`0`: neutral), for a built-in that comes
/// in accents.
pub fn builtin_table_accent(id: &str) -> Option<u8> {
    Builtin::parse(id)
        .filter(|b| b.kind.has_accents())
        .map(|b| b.accent)
}

/// The same built-in in another accent (`None` for one without accents).
pub fn builtin_table_in_accent(id: &str, accent: u8) -> Option<String> {
    Builtin::parse(id)
        .filter(|b| b.kind.has_accents() && accent <= 6)
        .map(|b| Builtin { accent, ..b }.id())
}

/// The swatches of the "Table colour" row: neutral, then accents 1–6.
pub fn builtin_table_swatches(theme: Option<&DocumentTheme>) -> Vec<[u8; 4]> {
    (0..=6).filter_map(|a| Tone::Main.rgba(a, theme)).collect()
}

/// Word's definition of built-in table style `id` in `theme`'s colours;
/// `None` for an id Word has no built-in for.
pub fn builtin_table_style(id: &str, theme: Option<&DocumentTheme>) -> Option<TableStyle> {
    if id == TABLE_NORMAL {
        return Some(TableStyle {
            id: id.to_owned(),
            name: TABLE_NORMAL_NAME.to_owned(),
            is_default: true,
            props: StyledTableProps {
                indent_twips: Some(0),
                cell_margins: CellMargins {
                    top_twips: Some(0),
                    bottom_twips: Some(0),
                    ..CellMargins::STOCK
                },
                ..StyledTableProps::default()
            },
            ..TableStyle::default()
        });
    }
    let builtin = Builtin::parse(id)?;
    let pattern = pattern(builtin.kind);
    let lower = Lower {
        accent: builtin.accent,
        theme,
    };
    let mut parts: BTreeMap<TableRegion, TableStylePart> = BTreeMap::new();
    /* The table's own lines are `<w:tblBorders>`, not a cell's. */
    parts.insert(
        TableRegion::WholeTable,
        TableStylePart {
            para: ParaProperties {
                spacing_zero: crate::SpacingZero {
                    before: false,
                    after: true,
                },
                line_height: Some(LineHeight::Auto { twips: 240 }),
                ..ParaProperties::default()
            },
            borders: None,
            ..lower.part(&pattern.base)
        },
    );
    for (region, look) in &pattern.parts {
        parts.insert(*region, lower.part(look));
    }
    let band = pattern.banded.then_some(1);
    Some(TableStyle {
        id: id.to_owned(),
        name: builtin.name(),
        based_on: Some(TABLE_NORMAL.to_owned()),
        is_default: false,
        table_borders: lower.borders(&pattern.base),
        row_band_size: band,
        col_band_size: band,
        bidi_visual: None,
        props: StyledTableProps::default(),
        parts,
        source_xml: None,
    })
}

/// The `<w:style>` element of built-in `id`: what
/// [`builtin_table_style`] describes, as Word spells it.
pub fn builtin_table_style_xml(id: &str, theme: Option<&DocumentTheme>) -> Option<String> {
    if id == TABLE_NORMAL {
        return Some(
            "<w:style w:type=\"table\" w:default=\"1\" w:styleId=\"TableNormal\">\
             <w:name w:val=\"Normal Table\"/><w:uiPriority w:val=\"99\"/><w:semiHidden/>\
             <w:unhideWhenUsed/><w:tblPr><w:tblInd w:w=\"0\" w:type=\"dxa\"/><w:tblCellMar>\
             <w:top w:w=\"0\" w:type=\"dxa\"/><w:left w:w=\"108\" w:type=\"dxa\"/>\
             <w:bottom w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"108\" w:type=\"dxa\"/>\
             </w:tblCellMar></w:tblPr></w:style>"
                .to_owned(),
        );
    }
    let builtin = Builtin::parse(id)?;
    let pattern = pattern(builtin.kind);
    let ink = Ink {
        accent: builtin.accent,
        theme,
    };
    let mut x = String::with_capacity(2048);
    let (_, _, priority) = builtin.kind.describe();
    /* Infallible: the sink is a String. */
    let _ = write!(
        x,
        "<w:style w:type=\"table\" w:styleId=\"{id}\"><w:name w:val=\"{}\"/>\
         <w:basedOn w:val=\"{TABLE_NORMAL}\"/><w:uiPriority w:val=\"{priority}\"/>\
         <w:pPr><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr>",
        builtin.name()
    );
    x.push_str(&ink.run(&pattern.base));
    x.push_str("<w:tblPr>");
    if pattern.banded {
        x.push_str("<w:tblStyleRowBandSize w:val=\"1\"/><w:tblStyleColBandSize w:val=\"1\"/>");
    }
    x.push_str(&ink.borders("w:tblBorders", &pattern.base));
    x.push_str("</w:tblPr>");
    if let Some(fill) = pattern.base.fill {
        let _ = write!(x, "<w:tcPr>{}</w:tcPr>", ink.shading(fill));
    }
    for (region, look) in &pattern.parts {
        let _ = write!(
            x,
            "<w:tblStylePr w:type=\"{}\">",
            region_name(*region).unwrap_or("wholeTable")
        );
        if look.end_aligned {
            x.push_str("<w:pPr><w:jc w:val=\"right\"/></w:pPr>");
        }
        x.push_str(&ink.run(look));
        let borders = ink.borders("w:tcBorders", look);
        let shading = look.fill.map(|t| ink.shading(t)).unwrap_or_default();
        if !borders.is_empty() || !shading.is_empty() {
            let _ = write!(x, "<w:tblPr/><w:tcPr>{borders}{shading}</w:tcPr>");
        }
        x.push_str("</w:tblStylePr>");
    }
    x.push_str("</w:style>");
    Some(x)
}

/// The `w:type` of a conditional part.
fn region_name(region: TableRegion) -> Option<&'static str> {
    [
        "wholeTable",
        "band1Vert",
        "band2Vert",
        "band1Horz",
        "band2Horz",
        "firstCol",
        "lastCol",
        "firstRow",
        "lastRow",
        "neCell",
        "nwCell",
        "seCell",
        "swCell",
    ]
    .into_iter()
    .find(|n| TableRegion::from_ooxml(n) == Some(region))
}

/// A `Look` as XML.
struct Ink<'t> {
    accent: u8,
    theme: Option<&'t DocumentTheme>,
}

impl Ink<'_> {
    /// `(hex, theme attributes)` with the attribute names of `slot`:
    /// `w:theme{slot}`, `w:theme{prefix}Tint`, `w:theme{prefix}Shade`.
    fn color(&self, tone: Tone, slot: &str, prefix: &str) -> (String, String) {
        let hex = match tone.rgba(self.accent, self.theme) {
            Some([r, g, b, _]) => format!("{r:02X}{g:02X}{b:02X}"),
            None => "auto".to_owned(),
        };
        let mut attrs = String::new();
        if let Some(r) = tone.reference(self.accent) {
            let _ = write!(attrs, " w:theme{slot}=\"{}\"", r.color);
            if let Some(t) = r.tint {
                let _ = write!(attrs, " w:theme{prefix}Tint=\"{t}\"");
            }
            if let Some(s) = r.shade {
                let _ = write!(attrs, " w:theme{prefix}Shade=\"{s}\"");
            }
        }
        (hex, attrs)
    }

    fn borders(&self, element: &str, look: &Look) -> String {
        if look.lines.is_empty() {
            return String::new();
        }
        let mut x = format!("<{element}>");
        for (bit, name) in EDGES {
            let Some((_, line)) = look.lines.iter().rev().find(|(edges, _)| edges & bit != 0)
            else {
                continue;
            };
            let (val, size, tone) = match *line {
                Line::Single(size, tone) => ("single", size, tone),
                Line::Double(size, tone) => ("double", size, tone),
                Line::Nil => {
                    let _ = write!(x, "<w:{name} w:val=\"nil\"/>");
                    continue;
                }
            };
            let (hex, attrs) = self.color(tone, "Color", "");
            let _ = write!(
                x,
                "<w:{name} w:val=\"{val}\" w:sz=\"{size}\" w:space=\"0\" w:color=\"{hex}\"{attrs}/>"
            );
        }
        let _ = write!(x, "</{element}>");
        x
    }

    fn shading(&self, tone: Tone) -> String {
        let (hex, attrs) = self.color(tone, "Fill", "Fill");
        format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{hex}\"{attrs}/>")
    }

    fn run(&self, look: &Look) -> String {
        let mut x = String::new();
        if look.display {
            x.push_str(
                "<w:rFonts w:asciiTheme=\"majorHAnsi\" w:eastAsiaTheme=\"majorEastAsia\" \
                 w:hAnsiTheme=\"majorHAnsi\" w:cstheme=\"majorBidi\"/>",
            );
        }
        if look.bold {
            x.push_str("<w:b/><w:bCs/>");
        }
        if look.italic {
            x.push_str("<w:i/><w:iCs/>");
        }
        if look.caps {
            x.push_str("<w:caps/>");
        }
        if let Some(tone) = look.text {
            let (hex, attrs) = self.color(tone, "Color", "");
            let _ = write!(x, "<w:color w:val=\"{hex}\"{attrs}/>");
        }
        if look.display {
            x.push_str("<w:sz w:val=\"26\"/><w:szCs w:val=\"26\"/>");
        }
        if x.is_empty() {
            x
        } else {
            format!("<w:rPr>{x}</w:rPr>")
        }
    }
}

impl DocumentTree {
    /// The id this document has table style `id` under: `id` itself, or for
    /// a built-in the id of the style with Word's name for it. Word stores
    /// built-in names in English whatever its language, but not the ids (an
    /// Arabic Word's `Table Grid` is `a3`), as with paragraph styles
    /// ([`Self::with_style_for`], issue #785). `None`: it lacks the style.
    pub fn table_style_for(&self, id: &str) -> Option<&str> {
        if let Some((own, _)) = self.table_styles.get_key_value(id) {
            return Some(own);
        }
        let first = |is: &dyn Fn(&TableStyle) -> bool| {
            let ids = self.table_styles.values().filter(|s| is(s));
            ids.map(|s| s.id.as_str()).min()
        };
        if id == TABLE_NORMAL {
            /* Whatever its name, the default is what a table without a
            style shows. */
            return first(&|s| s.name.eq_ignore_ascii_case(TABLE_NORMAL_NAME))
                .or_else(|| first(&|s| s.is_default));
        }
        let name = builtin_table_style_name(id)?;
        first(&|s| s.name.eq_ignore_ascii_case(&name))
    }

    /// The built-in this document's table style `id` is, if any: the inverse
    /// of [`Self::table_style_for`].
    pub fn builtin_table_style_of(&self, id: &str) -> Option<String> {
        if builtin_table_style_name(id).is_some() {
            return Some(id.to_owned());
        }
        builtin_table_style_named(&self.table_styles.get(id)?.name)
    }

    /// Issue #864 — `self` with table style `id` defined: as it is when the
    /// document has it ([`Self::table_style_for`] says under which id), with
    /// Word's definition added (and the default table style it is based on)
    /// when it is a built-in the document lacks. `None` for an id nobody
    /// defines. Issue #925 — a document that has tables but no default table
    /// style does not get one: it would give all of them the cell margins of
    /// Word's, which they were not laid out with. Issue #1331 — nor does a
    /// table that names the built-in undefined, and shows without it, get it
    /// this way: the definition stands under a free id then (`TableGrid1`),
    /// so ask [`Self::table_style_for`] what to name.
    pub fn with_table_style(&self, id: &str) -> Option<Self> {
        if self.table_style_for(id).is_some() {
            return Some(self.clone());
        }
        let theme = self.theme.as_deref();
        let mut def = builtin_table_style(id, theme)?;
        if id != TABLE_NORMAL && self.named_table_styles().contains(id) {
            def.id = self.own_style_id(id);
        }
        let mut out = self.clone();
        out.define_table_style(def);
        Some(out)
    }

    /// Every table style some table of the document names, or named before a
    /// tracked change, defined or not.
    pub(crate) fn named_table_styles(&self) -> HashSet<&str> {
        let mut named = HashSet::new();
        self.for_each_block_anywhere(&mut |block| {
            if let Block::Table(t) = block {
                let before = t.props.change.as_ref().map(|c| &c.before);
                let states = [Some(&t.props), before].into_iter().flatten();
                named.extend(states.filter_map(|p| p.table_style_id.as_deref()));
            }
        });
        named
    }

    /// Issue #1331 — a story of `document` as an edit left it (`self`), whose
    /// tree knew the tables of the story alone: a style it defined under a
    /// name that a table elsewhere has undefined goes to a free id.
    pub(crate) fn beside_undefined_names(&self, document: &DocumentTree) -> Option<Self> {
        if self.table_styles.same(&document.table_styles) {
            return None;
        }
        let named = document.named_table_styles();
        let new =
            |id: &&String| !document.table_styles.contains_key(*id) && named.contains(id.as_str());
        let new: Vec<String> = self.table_styles.keys().filter(new).cloned().collect();
        let mut out = (!new.is_empty()).then(|| self.clone())?;
        for id in new {
            let free = document.own_style_id(&id);
            if let Some(mut def) = out.table_styles.remove(&id) {
                def.id.clone_from(&free);
                out.table_styles.insert(free.clone(), def);
            }
            for block in &mut out.blocks {
                name_table_style(block, &id, &free);
            }
        }
        Some(out)
    }

    fn define_table_style(&mut self, mut def: TableStyle) {
        if def.based_on.is_some() {
            def.based_on = self.base_of_table_styles();
        }
        self.table_styles.insert(def.id.clone(), def);
        self.styles_dirty = true;
    }

    /// What a table style that comes into the document is based on: its
    /// default one, or Word's where there is no table yet that it would change
    /// (issue #925).
    pub(crate) fn base_of_table_styles(&mut self) -> Option<String> {
        if let Some(own) = self.table_style_for(TABLE_NORMAL) {
            return Some(own.to_owned());
        }
        let is_table = |b: &&Block| matches!(b, Block::Table(_));
        if self.stories().iter().any(|(_, b)| b.iter().any(is_table)) {
            return None;
        }
        let normal = builtin_table_style(TABLE_NORMAL, None)?;
        let id = normal.id.clone();
        self.table_styles.insert(id.clone(), normal);
        self.styles_dirty = true;
        Some(id)
    }

    /// Issue #864 — give the table at `table_path` the style `style_id`
    /// (`None`: none, "Clear"), with Word's definition added to the document
    /// when it lacks it. Only `<w:tblStyle>` changes: the options
    /// (`<w:tblLook>`) and what the cells set themselves stay, as in Word.
    /// A table that already names it changes too when nobody had defined it
    /// (now it shows). `None` when nothing changed, the path addresses no
    /// table or nobody defines the style.
    pub fn try_apply_table_style(
        &self,
        table_path: &crate::BlockPath,
        style_id: Option<&str>,
    ) -> Option<Self> {
        let base = match style_id {
            Some(id) => self.with_table_style(id)?,
            None => self.clone(),
        };
        let style = style_id.and_then(|id| base.table_style_for(id));
        base.try_mutate_table(table_path.clone(), |t| {
            if t.props.table_style_id.as_deref() == style {
                return false;
            }
            t.props.table_style_id = style.map(str::to_owned);
            true
        })
    }
}

/// The tables of `block` in the style `from`, at any depth, in the style `to`.
fn name_table_style(block: &mut Block, from: &str, to: &str) {
    let Block::Table(t) = block else { return };
    if t.props.table_style_id.as_deref() == Some(from) {
        t.props.table_style_id = Some(to.to_owned());
    }
    for cell in t.rows.iter_mut().flat_map(|row| &mut row.cells) {
        for inner in &mut cell.blocks {
            name_table_style(inner, from, to);
        }
    }
}
