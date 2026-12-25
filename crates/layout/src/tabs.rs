//! Tab stops: which stop a tab goes to, and how much room it takes
//! (issues #639 / #807 / #808).
//!
//! ONE model for the two readers of a tab. The line filler
//! ([`crate::line_fill`]) needs a tab's real advance WHILE it fills a line:
//! it resolves every tab it puts on a line ([`TabRules::reach`]) and records
//! the answer ([`PlacedTab`]). The tab pass ([`apply_placed_tabs`]) turns
//! those records into glyph advances once the line is shaped; it never
//! resolves a stop again, so what is painted is what was measured.
//!
//! # The rule
//!
//! Positions run along the READING direction from the leading margin (`0`);
//! a right-to-left paragraph mirrors the whole picture. A line starts at its
//! own leading edge (the start indent, plus / minus the first-line /
//! hanging indent on the first line — `LineWidths::offset`, #760 — or a
//! float's edge) and ends at the trailing indent.
//!
//! 1. **The next stop** (ECMA-376 §17.3.3.32): the nearest custom stop past
//!    the tab's own position, wherever it is; a hanging indent is one more
//!    left stop at the start indent (§17.3.1.12). Only when every custom
//!    stop is behind the tab, the next multiple of the document's
//!    `<w:defaultTabStop>` counted from the margin (§17.15.1.25). In front
//!    of the margin (a negative indent) a multiple the tab already stands on
//!    holds it.
//! 2. **Reach.** An automatic stop lies on the line up to the trailing
//!    indent, a custom one up to the trailing MARGIN (such a line then runs
//!    to the margin). A center / right / decimal stop past the margin is a
//!    right stop at the trailing indent.
//! 3. **No stop in reach.** The tab starts the next line. When it is the
//!    first thing on its line already, it takes the whole line and the text
//!    behind it goes on below.
//! 4. **A word that does not fit behind a tab** stays with it: a line never
//!    ends between the two. They start the next line together, however long
//!    the word is; where the tab is the first thing on its line already,
//!    the word is cut at the end of that line, whether or not a line of its
//!    own would hold it. Only a tab that leaves no room for one letter has
//!    its line to itself. (Text in front of the tab never goes along.)
//! 5. **An aligned tab** (center / right / decimal) gives way to its text:
//!    it is as wide as the alignment asks, never less than nothing, and
//!    never pushes the text past the end of the line.
//! 6. **A decimal stop** has the text's first number end its integer part
//!    there: at the document's decimal sign, else behind the last digit; a
//!    text without a digit ends there. Numbers run left to right in every
//!    script, so "end" is their right end in a right-to-left line too.
//! 7. **A column of numbers.** In a table cell a decimal stop that is the
//!    paragraph's only stop takes every line of it, as if each started with
//!    a tab nobody typed ([`TabRules::leading`]). It takes part in the
//!    line's alignment like a typed one, and a typed one goes on from it.
//! 8. **The number of a list item** ([`crate::marker`]) opens the paragraph's
//!    first line, and the line leads in with it and with what its level puts
//!    behind it: a tab like any other, from the number's end on (so to the
//!    hanging indent's stop, or past a number that outgrew it to the next
//!    one), a space, or nothing.
//!
//! The standard defines (1) and, for a positional tab (`<w:ptab>`,
//! §17.3.3.23), that a location behind the tab is taken on the next line;
//! it says nothing about a plain tab past the last stop or a word that does
//! not fit behind one. (2) to (8) are what Word was measured to do
//! (compatibility mode 15); two pages of it, printed by Word, are the
//! fixtures `format_docx::test_fixtures::word_tabs_docx` and
//! `word_tab_wraps_docx`, compared with ours in engine-wasm's
//! `tab_layout_tests` and `tab_detail_tests`.

use crate::boxes::{LineBox, TabFill, TabLeaderKind};
use crate::marker::MarkerLead;
use crate::paragraph::{
    InlineObjectInfo, InlineObjectInfoKind, ParagraphConfig, SENTINEL_LEN, ink_end, line_advance,
};
use engine::numbering::LvlSuffix;
use text_pipeline::{FontStack, ShapingDirection};

/// L2.1 (#6) — geometric kind of a single custom tab stop. Mirrors
/// `engine::TabKind` minus `Clear` and `Bar`, which are no stops (the
/// engine-wasm adapter strips them before reaching the layout pass). Kept
/// local to the layout crate so `engine` does not leak into
/// `ParagraphConfig`'s public API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TabKind {
    /// Tab cursor jumps to the stop; the following text lands flush
    /// against its left edge. Word's default and the only kind honoured
    /// before L2.1.
    #[default]
    Left,
    /// Following text's midpoint lands at the stop.
    Center,
    /// Following text's right edge lands at the stop.
    Right,
    /// The decimal sign of the following text's number lands at the stop,
    /// or the end of a number without one (rule 6 of the module docs).
    Decimal {
        /// Issue #881 — the document's decimal sign (`1,234.50` or
        /// `1.234,50`). U+066B is one in every document.
        sign: char,
        /// Issue #882 — the stop leads the paragraph's lines (rule 7).
        leads: bool,
    },
}

impl TabKind {
    /// A decimal stop of a document that writes `3.14`.
    pub const DECIMAL_POINT: TabKind = TabKind::Decimal {
        sign: '.',
        leads: false,
    };
}

/// One custom tab stop at the layout boundary: position (layout px from the
/// leading margin), geometric kind, and — issue #81 — the optional leader
/// the renderer fills the tab's advance with.
pub type TabStopPx = (f32, TabKind, Option<TabLeaderKind>);

/// Audit gap A.M3 — the automatic tab grid of a document that sets none, in
/// points: `<w:defaultTabStop>` defaults to 720 twips = 36 pt = ½ inch.
/// Issue #639 — a caller passes the DOCUMENT's distance, in layout px like
/// every other measure ([`ParagraphConfig::default_tab_px`]); this is what
/// a paragraph laid out at 1 px per point takes, and the fallback for a
/// distance that is no usable grid (zero, negative, not finite).
pub const DEFAULT_TAB_GRID_PT: f32 = 36.0;

/// A tab this close to a stop stands ON it: its next stop is the one after.
const ON_STOP_PX: f32 = 0.01;

/// A stop this far past the end of the line is still on it: stops and
/// edges are rounded separately on their way from twips to px.
const EDGE_SLACK_PX: f32 = 0.05;

/// One tab of a paragraph's text: a U+0009, or a `<w:ptab>`'s U+FFFC.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TabAt {
    /// Its bytes in the paragraph.
    pub at: usize,
    pub end: usize,
    /// A positional tab's entry in the paragraph's inline objects.
    positional: Option<usize>,
}

/// Every tab of a paragraph, in reading order. Empty (and free) for the
/// paragraphs that hold none.
pub(crate) fn tabs_of(text: &str, objects: &[InlineObjectInfo]) -> Vec<TabAt> {
    let mut tabs: Vec<TabAt> = text
        .match_indices('\u{0009}')
        .map(|(at, tab)| TabAt {
            at,
            end: at + tab.len(),
            positional: None,
        })
        .collect();
    let plain = tabs.len();
    tabs.extend(objects.iter().enumerate().filter_map(|(i, o)| {
        let at = o.at as usize;
        let here = matches!(o.kind, InlineObjectInfoKind::PositionalTab { .. })
            && text.get(at..).is_some_and(|t| t.starts_with('\u{FFFC}'));
        here.then_some(TabAt {
            at,
            end: at + SENTINEL_LEN as usize,
            positional: Some(i),
        })
    }));
    if tabs.len() > plain {
        engine::sort::by_key(&mut tabs, |t| t.at);
        tabs.dedup_by_key(|t| t.at);
    }
    tabs
}

/// One line as the tab rules see it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LineFrame {
    /// The line's leading edge, from the leading margin.
    pub base: f32,
    /// Its width: up to the trailing indent, or to the float that cuts it.
    pub width: f32,
    /// Its width up to the trailing MARGIN: how far a custom stop past the
    /// trailing indent can take it. A line beside a float has no such room
    /// (`== width`).
    pub to_margin: f32,
    /// It opens the paragraph: a list item's number stands on it.
    pub first: bool,
}

/// A tab as the filler put it on a line. Distances are the line's own: `0`
/// is its leading edge ([`LineFrame::base`]). The tab a line leads in with
/// (rules 7 and 8) has no bytes: `at == end`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PlacedTab {
    /// The tab's bytes in the paragraph.
    pub at: usize,
    pub end: usize,
    /// Where the tab starts.
    pub pen: f32,
    /// Its stop, and how the text behind it lies there.
    stop: f32,
    kind: TabKind,
    leader: Option<TabLeaderKind>,
    /// Where the line ends once this tab is on it.
    pub limit: f32,
}

/// What a tab resolves to on the line being filled.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Reach {
    /// It goes to a stop of this line.
    Stop(PlacedTab),
    /// No stop of this line is in reach: the tab belongs on the next line.
    /// `alone` is how it lies when it is the first thing on its line, where
    /// no other line would hold it better.
    Beyond { alone: PlacedTab },
}

/// The stops a paragraph's tabs choose from.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TabRules<'a> {
    /// The paragraph's own stops, any order. A NaN position is never one.
    custom: &'a [TabStopPx],
    /// Issue #807 — the stop a hanging indent adds at the start indent.
    hanging: Option<f32>,
    /// Issue #639 — the distance between automatic stops: finite, > 0.
    grid: f32,
    /// What a positional tab aligns against: its own entry, the indents
    /// (start, end) and the trailing margin.
    objects: &'a [InlineObjectInfo],
    indents: (f32, f32),
    margin: f32,
    /// The number the first line opens with (rule 8).
    number: Option<MarkerLead>,
}

impl<'a> TabRules<'a> {
    pub(crate) fn of(cfg: &ParagraphConfig<'a>, number: Option<MarkerLead>) -> Self {
        let start = cfg.indent_start_px;
        TabRules {
            custom: cfg.tab_stops_px,
            /* A stop the paragraph sets there itself says how the text
            lies. */
            hanging: (cfg.hanging_indent_px > 0.0).then_some(start).filter(|h| {
                cfg.tab_stops_px
                    .iter()
                    .all(|(p, _, _)| (p - h).abs() > ON_STOP_PX)
            }),
            grid: if cfg.default_tab_px.is_finite() && cfg.default_tab_px > 0.0 {
                cfg.default_tab_px
            } else {
                DEFAULT_TAB_GRID_PT
            },
            objects: cfg.inline_objects,
            indents: (start, cfg.max_width - cfg.indent_end_px),
            margin: cfg.max_width,
            number,
        }
    }

    /// The width of the paragraph's lines but its first.
    pub(crate) fn text_width(&self) -> f32 {
        self.indents.1 - self.indents.0
    }

    /// Rules 1 to 3 (module docs): where the tab `tab` goes from `pen` on
    /// the line `line`, which ends at `width` so far.
    pub(crate) fn reach(&self, tab: TabAt, pen: f32, line: LineFrame, width: f32) -> Reach {
        let place =
            |stop: f32, kind: TabKind, leader: Option<TabLeaderKind>, limit: f32| PlacedTab {
                at: tab.at,
                end: tab.end,
                pen,
                stop,
                kind,
                leader,
                limit,
            };
        /* Alone on its line a tab takes the rest of it. */
        let beyond = |leader| Reach::Beyond {
            alone: place(width.max(pen), TabKind::Left, leader, width),
        };
        let from = line.base + pen;
        let found = match tab.positional {
            Some(object) => match self.positional_stop(object, from) {
                Some(stop) => Some(stop),
                /* A location behind the tab is taken on the next line; on
                a fresh line there is no better one: the tab is nothing. */
                None => {
                    return Reach::Beyond {
                        alone: place(pen, TabKind::Left, None, width),
                    };
                }
            },
            None => self.next_custom(from),
        };
        let Some((stop, kind, leader)) = found else {
            let stop = self.next_automatic(from) - line.base;
            return if stop <= width + EDGE_SLACK_PX {
                Reach::Stop(place(stop, TabKind::Left, None, width))
            } else {
                beyond(None)
            };
        };
        match on_line(stop - line.base, kind, pen, line, width) {
            Some((stop, kind, limit)) => Reach::Stop(place(stop, kind, leader, limit)),
            None => beyond(leader),
        }
    }

    /// The number the line `line` opens with.
    pub(crate) fn number_on(&self, line: LineFrame) -> Option<MarkerLead> {
        self.number.filter(|_| line.first)
    }

    /// The tab the line `line` leads in with at byte `at`, where its text
    /// starts: behind the paragraph's number (rule 8), else in a column of
    /// numbers (rule 7).
    pub(crate) fn leading(&self, at: usize, line: LineFrame) -> Option<Reach> {
        match self.number_on(line) {
            Some(number) => Some(self.behind(number, at, line)),
            None => self.in_column(at, line).map(Reach::Stop),
        }
    }

    /// Rule 8 — what stands between `number` and the text of the line `line`.
    fn behind(&self, number: MarkerLead, at: usize, line: LineFrame) -> Reach {
        let pen = number.pen;
        let to = |stop: f32| PlacedTab {
            at,
            end: at,
            pen,
            stop,
            kind: TabKind::Left,
            leader: None,
            limit: line.width,
        };
        let tab = TabAt {
            at,
            end: at,
            positional: None,
        };
        let placed = match number.suffix {
            LvlSuffix::Tab => match self.reach(tab, pen, line, line.width) {
                Reach::Stop(placed) => Some(placed),
                Reach::Beyond { .. } => None,
            },
            LvlSuffix::Space => Some(to(pen + number.space)),
            LvlSuffix::Nothing => Some(to(pen)),
        };
        match placed.filter(|tab| tab.text_from() <= tab.limit + EDGE_SLACK_PX) {
            Some(placed) => Reach::Stop(placed),
            None => Reach::Beyond { alone: to(pen) },
        }
    }

    /// Rule 7. `None` when the paragraph is no column of numbers, or the line
    /// starts behind the stop.
    fn in_column(&self, at: usize, line: LineFrame) -> Option<PlacedTab> {
        let leads = |kind: &TabKind| matches!(kind, TabKind::Decimal { leads: true, .. });
        let &(stop, kind, _) = self.custom.iter().find(|(_, kind, _)| leads(kind))?;
        let stop = stop - line.base;
        if stop.is_nan() || stop <= ON_STOP_PX {
            return None;
        }
        let (stop, kind, limit) = on_line(stop, kind, 0.0, line, line.width)?;
        Some(PlacedTab {
            at,
            end: at,
            pen: 0.0,
            stop,
            kind,
            leader: None,
            limit,
        })
    }

    /// The nearest custom stop past `from`, the hanging indent's included.
    fn next_custom(&self, from: f32) -> Option<TabStopPx> {
        self.custom
            .iter()
            .copied()
            .chain(self.hanging.map(|p| (p, TabKind::Left, None)))
            .filter(|&(p, _, _)| p > from + ON_STOP_PX)
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// The next automatic stop: the first multiple of the grid past `from`.
    /// In front of the margin the first one at or past it. (`f64`: the grid
    /// may be a single twip and `from` a wide page's.)
    fn next_automatic(&self, from: f32) -> f32 {
        let (from, grid, on) = (f64::from(from), f64::from(self.grid), f64::from(ON_STOP_PX));
        let step = if from < -on {
            ((from - on) / grid).ceil()
        } else {
            ((from + on) / grid).floor() + 1.0
        };
        (step * grid) as f32
    }

    /// Issue #357 — the stop of a positional tab (`<w:ptab>`): `left` /
    /// `right` are the leading / trailing edge, `center` their midpoint,
    /// of the text between the margins or the indents (`w:relativeTo`).
    /// `None` when `from` is past it.
    fn positional_stop(&self, object: usize, from: f32) -> Option<TabStopPx> {
        use engine::run_content::{PTabAlignment, PTabLeader, PTabRelativeTo};
        let InlineObjectInfoKind::PositionalTab {
            alignment,
            relative_to,
            leader,
        } = &self.objects.get(object)?.kind
        else {
            return None;
        };
        let (lo, hi) = match relative_to {
            PTabRelativeTo::Margin => (0.0, self.margin),
            PTabRelativeTo::Indent => self.indents,
        };
        let (stop, kind) = match alignment {
            PTabAlignment::Left => (lo, TabKind::Left),
            PTabAlignment::Center => ((lo + hi) / 2.0, TabKind::Center),
            PTabAlignment::Right => (hi, TabKind::Right),
        };
        let leader = match leader {
            PTabLeader::None => None,
            PTabLeader::Dot => Some(TabLeaderKind::Dot),
            PTabLeader::Hyphen => Some(TabLeaderKind::Hyphen),
            PTabLeader::Underscore => Some(TabLeaderKind::Underscore),
            PTabLeader::MiddleDot => Some(TabLeaderKind::MiddleDot),
        };
        (from <= stop + ON_STOP_PX).then_some((stop, kind, leader))
    }
}

/// Rule 2 for a custom stop of kind `kind`, `stop` from the leading edge of
/// the line `line` that ends at `width` so far: where a tab from `pen` finds
/// it, how the text lies there and where the line then ends; `None` out of
/// reach.
fn on_line(
    stop: f32,
    kind: TabKind,
    pen: f32,
    line: LineFrame,
    width: f32,
) -> Option<(f32, TabKind, f32)> {
    let to_margin = line.to_margin.max(width);
    if stop <= width + EDGE_SLACK_PX {
        Some((stop, kind, width))
    } else if stop <= to_margin + EDGE_SLACK_PX {
        Some((stop, kind, to_margin))
    } else {
        let gives_way = kind != TabKind::Left && pen < width - ON_STOP_PX;
        gives_way.then_some((width, TabKind::Right, width))
    }
}

impl PlacedTab {
    /// `true` for the tab a line leads in with (rules 7 and 8): no text
    /// holds it.
    pub(crate) fn is_leading(&self) -> bool {
        self.at == self.end
    }

    /// Where a tab with nothing behind it ends.
    pub(crate) fn alone(&self) -> f32 {
        self.pen + self.advance(self.pen, TabText::default())
    }

    /// The tab with no room of its own: a list item's number that has its
    /// line to itself.
    pub(crate) fn nothing(self) -> Self {
        PlacedTab {
            stop: self.pen,
            kind: TabKind::Left,
            leader: None,
            ..self
        }
    }

    /// `true` for a center / right / decimal stop: the text behind it is
    /// moved against the stop, so the tab's advance depends on it.
    pub(crate) fn is_aligned(&self) -> bool {
        self.kind != TabKind::Left
    }

    /// Where the text behind the tab starts at the earliest — what the
    /// filler measures from. An aligned tab gives way to its text (rule 5).
    pub(crate) fn text_from(&self) -> f32 {
        if self.is_aligned() {
            self.pen
        } else {
            self.stop.max(self.pen)
        }
    }

    /// The tab's advance from `pen` in front of `text` (rule 5).
    fn advance(&self, pen: f32, text: TabText) -> f32 {
        let wanted = self.stop - pen - text.anchor;
        if self.is_aligned() {
            wanted.min(self.limit - pen - text.ink).max(0.0)
        } else {
            wanted.max(0.0)
        }
    }
}

/// The text behind a tab, up to the next tab or the end of the line.
#[derive(Debug, Clone, Copy, Default)]
struct TabText {
    /// Its whole advance.
    advance: f32,
    /// Its advance without the white space the line ends with (#702).
    ink: f32,
    /// The point that lies on the stop, along the reading direction from
    /// the start of the text; `0` for a left stop.
    anchor: f32,
}

/// One glyph of a line in reading order.
#[derive(Debug, Clone, Copy)]
struct GlyphAt {
    /// Its source byte in the paragraph.
    at: usize,
    run: usize,
    glyph: usize,
}

/// Every glyph of `line` in READING order. Clusters are paragraph bytes and
/// monotonic with reading position, so sorting by them undoes the visual
/// reordering across BiDi runs (issue #20: a tab in a right-to-left line
/// measured the text visually, not logically, before it). The sort is
/// stable: glyphs that share a cluster keep their order in the run.
fn reading_order(line: &LineBox) -> Vec<GlyphAt> {
    let mut order: Vec<GlyphAt> = line
        .runs
        .iter()
        .enumerate()
        .flat_map(|(run, r)| {
            let start = r.source_range.start as usize;
            r.glyphs.iter().enumerate().map(move |(glyph, g)| GlyphAt {
                at: start + g.cluster as usize,
                run,
                glyph,
            })
        })
        .collect();
    engine::sort::by_key(&mut order, |g| g.at);
    order
}

fn advance_of(line: &LineBox, g: &GlyphAt) -> f32 {
    line.runs[g.run].glyphs[g.glyph].x_advance
}

/// Where the integer part of a number ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IntegerEnd {
    /// In front of the decimal sign, this character.
    Sign(usize),
    /// Behind this character, the number's last digit: it has no decimals.
    Digit(usize),
}

/// Issue #881 — the first number in `chars` (reading order) and where its
/// integer part ends, in a document whose decimal sign is `sign`. The number
/// starts at a digit or at a sign with a digit behind it (`.5`), and goes on
/// over digits and over the marks that group them (`1,234`, `1 234` with a
/// no-break space); `None` without a digit.
fn integer_end(chars: &[char], sign: char) -> Option<IntegerEnd> {
    let is_sign = |c: char| c == sign || c == '\u{066B}';
    let is_digit =
        |c: char| matches!(c, '0'..='9' | '\u{0660}'..='\u{0669}' | '\u{06F0}'..='\u{06F9}');
    let groups = |c: char| {
        matches!(
            c,
            '.' | ',' | '\'' | '\u{2019}' | '\u{00A0}' | '\u{202F}' | '\u{066C}'
        )
    };
    let digit_at = |i: usize| chars.get(i).is_some_and(|&c| is_digit(c));
    let start =
        (0..chars.len()).find(|&i| digit_at(i) || (is_sign(chars[i]) && digit_at(i + 1)))?;
    let mut end = IntegerEnd::Digit(start);
    for (i, &c) in chars.iter().enumerate().skip(start) {
        if is_sign(c) {
            return Some(IntegerEnd::Sign(i));
        }
        if is_digit(c) {
            end = IntegerEnd::Digit(i);
        } else if !(groups(c) && digit_at(i + 1)) {
            break;
        }
    }
    Some(end)
}

/// Measure `glyphs` (reading order, a contiguous stretch of `line`) as the
/// text behind a stop of kind `kind`. White space from `ink_end` on ends the
/// line; where it `hangs` (a wrapped line) it takes no part in the
/// alignment.
///
/// `Right` puts the text's end on the stop, `Center` its middle, `Decimal`
/// the end of its number's integer part ([`integer_end`]). That one is an
/// INTERIOR point of a number that runs left to right whatever the line does
/// (issue #20: in `3.5` inside Arabic text the digits visually left of the
/// point come logically first), so it is measured from the text's left edge
/// and mirrored for a right-to-left paragraph.
fn tab_text(
    line: &LineBox,
    glyphs: &[GlyphAt],
    text: &str,
    kind: TabKind,
    ink_end: usize,
    hangs: bool,
    base: ShapingDirection,
) -> TabText {
    let ink_glyphs = &glyphs[..glyphs.partition_point(|g| g.at < ink_end)];
    let sum = |of: &[GlyphAt]| of.iter().map(|g| advance_of(line, g)).sum::<f32>();
    let advance = sum(glyphs);
    let ink = if ink_glyphs.len() == glyphs.len() {
        advance
    } else {
        sum(ink_glyphs)
    };
    let (aligned, width) = if hangs {
        (ink_glyphs, ink)
    } else {
        (glyphs, advance)
    };
    let anchor = match kind {
        TabKind::Left => 0.0,
        TabKind::Center => width / 2.0,
        TabKind::Right => width,
        TabKind::Decimal { sign, .. } => {
            let visual = |g: &GlyphAt| (g.run, g.glyph);
            let left_of = |on: &dyn Fn(&GlyphAt) -> bool| {
                let left = aligned.iter().filter(|&g| on(g));
                left.map(|g| advance_of(line, g)).sum::<f32>()
            };
            let chars: Vec<char> = aligned
                .iter()
                .filter_map(|g| text.get(g.at..)?.chars().next())
                .collect();
            let left = match integer_end(&chars, sign) {
                Some(IntegerEnd::Sign(i)) => left_of(&|g| visual(g) < visual(&aligned[i])),
                Some(IntegerEnd::Digit(i)) => left_of(&|g| visual(g) <= visual(&aligned[i])),
                None => width,
            };
            match base {
                ShapingDirection::Ltr => left,
                ShapingDirection::Rtl => width - left,
            }
        }
    };
    TabText {
        advance,
        ink,
        anchor,
    }
}

/// The exact position of the tab at byte `to`, given the last tab in front
/// of it. `piece` is the text between them, shaped the way the finished line
/// shapes it, both tabs included. Summing the filler's measured words would
/// be a hair off, and a hair decides whether a tab stands on a stop or in
/// front of it.
pub(crate) fn pen_at(
    piece: &LineBox,
    last: Option<&PlacedTab>,
    to: usize,
    text: &str,
    base: ShapingDirection,
) -> f32 {
    let order = reading_order(piece);
    let from = last.map_or(0, |t| t.end);
    let between =
        &order[order.partition_point(|g| g.at < from)..order.partition_point(|g| g.at < to)];
    let kind = last.map_or(TabKind::Left, |t| t.kind);
    let behind = tab_text(piece, between, text, kind, to, false, base);
    match last {
        None => behind.advance,
        Some(tab) => tab.pen + tab.advance(tab.pen, behind) + behind.advance,
    }
}

/// The tab pass: give the tabs of a shaped line their advances and leaders.
/// `tabs` are the line's tabs as the filler placed them, in reading order;
/// `wrapped` says the line ended at a break, where its trailing white space
/// hangs (#702). The renderer lays the glyphs out in visual order; because
/// every advance was computed along the reading direction, the text behind a
/// tab starts (ends, is centred) at its stop in both directions.
///
/// Answers how far the line leads in: where its leading tab ends (rules 7 and
/// 8), which no glyph carries.
pub(crate) fn apply_placed_tabs(
    line: &mut LineBox,
    text: &str,
    tabs: &[PlacedTab],
    wrapped: bool,
    base: ShapingDirection,
    fonts: &FontStack,
) -> f32 {
    let mut lead = 0.0_f32;
    if tabs.is_empty() {
        return lead;
    }
    let order = reading_order(line);
    let start = line.source_start as usize;
    let end = line
        .runs
        .iter()
        .map(|r| r.source_range.end as usize)
        .max()
        .unwrap_or(start)
        .max(start);
    let ink = ink_end(text, start, end);
    let mut pen = 0.0_f32;
    let mut next = 0;
    for (i, tab) in tabs.iter().enumerate() {
        let own = next + order[next..].partition_point(|g| g.at < tab.at);
        pen += order[next..own]
            .iter()
            .map(|g| advance_of(line, g))
            .sum::<f32>();
        let behind = own + order[own..].partition_point(|g| g.at < tab.end);
        let to = tabs.get(i + 1).map_or(usize::MAX, |t| t.at);
        let stop = behind + order[behind..].partition_point(|g| g.at < to);
        let following = tab_text(
            line,
            &order[behind..stop],
            text,
            tab.kind,
            ink,
            wrapped,
            base,
        );
        if tab.is_leading() {
            lead = tab.pen + tab.advance(tab.pen, following);
            pen = lead;
            continue;
        }
        let advance = tab.advance(pen, following);
        /* A tab shapes as one space; a mark typed right behind it shares
        its cluster and keeps its own (zero) advance. */
        let glyph = order[own..behind]
            .iter()
            .max_by(|a, b| advance_of(line, a).total_cmp(&advance_of(line, b)));
        if let Some(g) = glyph {
            let run = &mut line.runs[g.run];
            let fill = |kind| TabFill::new(kind, fonts.face(&run.font));
            let leader = tab.leader.map(fill);
            let glyph = &mut run.glyphs[g.glyph];
            glyph.x_advance = advance;
            glyph.leader = leader;
        }
        pen += order[own..behind]
            .iter()
            .map(|g| advance_of(line, g))
            .sum::<f32>();
        next = behind;
    }
    line.width = line_advance(&line.runs);
    lead
}

/// Give the room of the aligned tab `tab` back to the line: on a justified
/// line its text, which wrapped, is stretched instead of moved.
pub(crate) fn collapse(line: &mut LineBox, tab: &PlacedTab) {
    for run in &mut line.runs {
        let start = run.source_range.start as usize;
        for glyph in &mut run.glyphs {
            if (tab.at..tab.end).contains(&(start + glyph.cluster as usize)) {
                glyph.x_advance = 0.0;
            }
        }
    }
    line.width = line_advance(&line.runs);
}

/// Resolve and apply every tab of an already shaped line that has all the
/// room it wants: the rule without a filler, for the unit tests that hand-
/// build their lines.
#[cfg(test)]
pub(crate) fn apply_tabs_unbounded(
    line: &mut LineBox,
    text: &str,
    stops: &[TabStopPx],
    leading_edge: f32,
    base: ShapingDirection,
) {
    let rules = TabRules {
        custom: stops,
        hanging: None,
        grid: DEFAULT_TAB_GRID_PT,
        objects: &[],
        indents: (leading_edge, f32::MAX),
        margin: f32::MAX,
        number: None,
    };
    let frame = LineFrame {
        base: leading_edge,
        width: 1.0e6,
        to_margin: 1.0e6,
        first: false,
    };
    let mut placed: Vec<PlacedTab> = Vec::new();
    for tab in tabs_of(text, &[]) {
        let pen = pen_at(line, placed.last(), tab.at, text, base);
        placed.push(match rules.reach(tab, pen, frame, frame.width) {
            Reach::Stop(tab) | Reach::Beyond { alone: tab } => tab,
        });
    }
    let no_fonts = FontStack::from_faces(Default::default(), "none");
    apply_placed_tabs(line, text, &placed, false, base, &no_fonts);
}
