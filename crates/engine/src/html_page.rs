//! Issue #1173 — how the paragraphs of an exported file look: what
//! [`crate::html_para_look`] and [`crate::html_cell_text`] are for the
//! clipboard, for a page only browsers read.
//!
//! Everything is said once. The page's sheet ([`PageLook::sheet`]) says how
//! the document's default paragraph and its text look, for every element a
//! paragraph can be. A paragraph's element says what is different there, what
//! its style and its table's give its text included ([`PageLook::paragraph`]);
//! a run says what is different from its element ([`WrittenText`]). The sheet
//! names the elements themselves, so a paragraph of a text box that stands in
//! a heading starts from the defaults like any other.
//!
//! A line under or through the text, a colour behind it and its place on the
//! line are said by the runs alone: in CSS nothing inside an element takes
//! back what the element draws.
//!
//! The rules are the page's (`.claude/rules/render.md`): the larger of two
//! gaps (a browser's margins do that by themselves), none towards a paragraph
//! of the same style where that is asked for, equal boxes that touch are one
//! box with the gap inside, lines and shading stand outside the text.

use std::borrow::Cow;

use crate::format_painter::{beyond, spelled};
use crate::html::{CellText, color_to_hex, twips_to_css_pt};
use crate::html_para::push_alignment;
use crate::html_run::{Css, page_look};
use crate::html_table::border_css;
use crate::text_ground::{NO_COLOR, automatic_text_color};
use crate::{
    Alignment, Block, BorderStroke, BorderStyle, CellBorders, DocumentTree, FontFamily, Indent,
    LineHeight, ParaProperties, Paragraph, Section, SpanStyle, StyleCascade, UnderlineStyle,
    VertAlign,
};

/// The elements a paragraph is written as; `p` is the class of a `<div>` that
/// is one.
const PARAGRAPHS: &str = "p,.p,h1,h2,h3,h4,h5,h6,li";
/// `w:line` of one line in 240ths.
const SINGLE: i32 = 240;
/// How far shading without lines reaches past its text, in twips.
const SHADE_ROOM: i32 = 30;
/// The widest text the page is made for, in points.
const MAX_WIDTH: f32 = 1584.0;

/// Where a paragraph of the file stands.
#[derive(Clone, Copy, Debug, Default)]
pub struct PagePlace<'p> {
    /// What is right above it and right below it in its story or its cell.
    pub around: [Option<&'p Block>; 2],
    /// What the table's style gives it (issue #836).
    pub cell: Option<&'p CellText>,
    /// The colour of the cell or the page it stands on; `None`: white paper.
    pub ground: Option<[u8; 4]>,
    /// It runs from the right.
    pub rtl: bool,
    /// An item: how far in its list puts its items, in twips.
    pub item: Option<i32>,
}

/// What the runs of a paragraph have to say where its element says the rest.
#[derive(Clone, Debug, Default)]
pub struct WrittenText {
    /// One for each of its runs.
    pub(crate) runs: Vec<SpanStyle>,
    /// The text that is in none.
    pub(crate) plain: SpanStyle,
}

/// A paragraph of the file.
#[derive(Clone, Debug, Default)]
pub struct PageParagraph {
    /// The CSS of its element.
    pub css: String,
    pub text: WrittenText,
}

/// How the paragraphs of a document look on a page of HTML.
pub struct PageLook<'d> {
    doc: &'d DocumentTree,
    cascade: StyleCascade<'d>,
    /// The text of a default paragraph, as the sheet says it.
    text: SpanStyle,
    align: Alignment,
    gaps: [i32; 2],
    line: String,
}

/// What stands beside a paragraph in its story.
#[derive(Clone, Copy)]
enum Beside<'p> {
    Nothing,
    Table,
    Text(&'p Paragraph),
}

impl<'p> Beside<'p> {
    fn of(block: Option<&'p Block>) -> Self {
        match block {
            None => Beside::Nothing,
            Some(Block::Table(_)) => Beside::Table,
            Some(Block::Paragraph(p)) => Beside::Text(p),
        }
    }

    /// The level of the list item it is.
    fn level(self) -> Option<u8> {
        match self {
            Beside::Text(p) => p.list_item.map(|item| item.ilvl),
            _ => None,
        }
    }
}

/// The lines around a paragraph and what is behind it.
struct Frame {
    /// Those that are drawn.
    lines: CellBorders,
    lined: bool,
    shade: Option<[u8; 4]>,
    /// Where the box starts and ends, the first line further out included.
    sides: [i32; 2],
}

impl Frame {
    /// Two that touch are one box, or one ground.
    fn is_one_with(&self, next: &Frame) -> bool {
        self.sides == next.sides
            && self.lines == next.lines
            && (self.lined || self.shade.is_some() && next.shade.is_some())
    }
}

impl<'d> PageLook<'d> {
    pub fn new(doc: &'d DocumentTree) -> Self {
        let cascade = doc.style_cascade();
        let shown = cascade.para(&doc.style_defaults, None);
        let mut page = PageLook {
            doc,
            cascade,
            text: SpanStyle::default(),
            align: shown.alignment.unwrap_or(Alignment::Start),
            gaps: [0; 2],
            line: String::new(),
        };
        let gaps = shown.gaps_twips(doc.settings.no_html_auto_spacing);
        page.gaps = [gaps.before_twips, gaps.after_twips];
        let own = SpanStyle {
            rtl: page.is_rtl().then_some(true),
            ..SpanStyle::default()
        };
        let base = cascade.run(&doc.style_run_defaults, None);
        let text = cascade.text_style(&base, Some(&own));
        page.text = said_by_element(page.flat(&text, "", page.ground()));
        page.line = line_css(shown.line_height, &page.text);
        page
    }

    /// Whether the document runs from the right.
    pub fn is_rtl(&self) -> bool {
        self.cascade.direction(None) == Some(crate::TextDirection::Rtl)
    }

    /// The colour of its pages, `None` for white paper.
    pub fn ground(&self) -> Option<[u8; 4]> {
        let [r, g, b] = self.doc.settings.shown_page_color()?;
        Some([r, g, b, 255])
    }

    /// The language of its text for `<html lang>`, where it names one.
    pub fn language(&self) -> Option<String> {
        let shown = self.cascade.run(&self.doc.style_run_defaults, None);
        let lang = *shown.lang?;
        let tag = match self.is_rtl() {
            true => lang.bidi.or(lang.val),
            false => lang.val,
        }?;
        let told = !tag.eq_ignore_ascii_case("x-none");
        let is_tag = (2..=35).contains(&tag.len())
            && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        (told && is_tag).then_some(tag)
    }

    /// The page's sheet: as wide as the text of a page, in the document's
    /// default look.
    pub fn sheet(&self) -> String {
        let mut css = String::new();
        let mut rule = |of: &str, says: &str| {
            css.push_str(&format!("{of}{{{says}}}\n"));
        };
        if let Some(color) = self.ground() {
            rule("html", &format!("background-color:{}", color_to_hex(color)));
        }
        let sections = self.doc.effective_sections();
        let page = sections.first().map(Section::page_geometry);
        let width = page.map_or(0.0, |g| g.width - g.margin_left - g.margin_right);
        if width > 0.0 {
            let width = width.min(MAX_WIDTH);
            rule(
                "body",
                &format!("max-width:{width}pt;margin:0 auto;padding:24pt"),
            );
        }
        let theme = self.doc.theme.as_deref();
        let mut text = page_look(&self.text, theme);
        /* Black as nobody chose it, so an editor that opens the file has it
        change with the ground. */
        let base = self.cascade.run(&self.doc.style_run_defaults, None);
        let named = self.cascade.text_style(&base, None).resolve_color(theme);
        if named.is_none() && self.text.color == Some(automatic_text_color(None)) {
            text = text.replacen("color:#000000;", "color:windowtext;", 1);
        }
        rule(&format!("body,{PARAGRAPHS}"), &text);
        let mut block = Css::default();
        let [above, below] = self.gaps.map(twips_to_css_pt);
        block.push("margin", &format!("{above} 0 {below}"));
        block.push("text-indent", "0");
        block.push("line-height", &self.line);
        if self.align != Alignment::Start {
            push_alignment(&mut block, self.align);
        }
        rule(PARAGRAPHS, &block.0);
        /* What stands in a centred paragraph is not centred for that. */
        rule("aside", "text-align:start");
        rule("li>ol,li>ul", "text-align:start");
        rule("ul,ol", "margin:0;padding:0");
        rule("sup,sub", "font-size:65%;line-height:0");
        /* A picture that floats keeps to the text it is in. */
        rule("header,footer", "display:flow-root");
        rule("header,footer,[role^=doc-]", "clear:both");
        /* The number of a note stands in front of its text. */
        rule(
            "[role=doc-footnote]>sup,[role=doc-endnotes] li>sup",
            "float:inline-start;margin-inline-end:.4em;line-height:normal",
        );
        rule("[role=doc-endnotes] ol", "list-style:none");
        /* A family is the author's text: nothing in it ends the sheet. */
        css.replace('<', "\\3c ")
    }

    /// What `p` says itself at `at`, and what is left for its runs.
    pub fn paragraph(&self, p: &Paragraph, at: PagePlace<'_>) -> PageParagraph {
        let shown = self.shown(p, at.cell);
        let theme = self.doc.theme.as_deref();
        let ground = shown.shade(theme).map(|s| s.rgba).or(at.ground);
        let layer = at.cell.map(CellText::layer);
        let cascade: StyleCascade<'_> = self.cascade;
        let base = cascade
            .in_table_cell(layer)
            .run(&self.doc.style_run_defaults, p.style_id.as_deref());
        let look = |own: Option<&SpanStyle>, text: &str| {
            self.flat(&self.cascade.text_style(&base, own), text, ground)
        };
        let piece = |r: &crate::StyleRun| {
            let (lo, hi) = (p.snap_offset(r.start), p.snap_offset(r.end));
            p.text.get(lo as usize..hi as usize).unwrap_or_default()
        };
        let mut runs: Vec<SpanStyle> = p
            .spans
            .iter()
            .map(|r| look(Some(&r.style), piece(r)))
            .collect();
        let mut plain = look(None, &p.text);
        /* The set all of its text shows is the paragraph's. */
        let all_marked = !p.spans.is_empty()
            && covers_all(p)
            && p.spans.iter().all(|r| r.style.forces_complex_script());
        let mark = SpanStyle {
            rtl: Some(true),
            ..SpanStyle::default()
        };
        let mut element = said_by_element(match (&p.mark_style, p.text.is_empty()) {
            (Some(own), true) => look(Some(own), ""),
            _ if all_marked => look(Some(&mark), &p.text),
            _ => plain.clone(),
        });
        /* A line is at least as high as the element's own text would be: that
        is the smallest text in it. */
        let mut size = element.font_size;
        let mut largest = size.unwrap_or(0.0);
        for (run, of) in runs.iter().zip(&p.spans) {
            if let Some(pt) = run.font_size.filter(|_| !piece(of).is_empty()) {
                size = size.map(|least| least.min(pt));
                largest = largest.max(pt);
            }
        }
        (element.font_size, element.font_size_cs) = (size, size);
        let mut css = self.block(p, &shown, at, &element, largest);
        css.0
            .push_str(&page_look(&beyond(element.clone(), &self.text), theme));
        for run in runs.iter_mut().chain([&mut plain]) {
            *run = beyond(std::mem::take(run), &element);
        }
        PageParagraph {
            css: css.0,
            text: WrittenText { runs, plain },
        }
    }

    /// Everything but its text.
    fn block(
        &self,
        p: &Paragraph,
        shown: &ParaProperties,
        at: PagePlace<'_>,
        text: &SpanStyle,
        largest: f32,
    ) -> Css {
        let mut css = Css::default();
        let align = shown.alignment.unwrap_or(Alignment::Start);
        if align != self.align {
            push_alignment(&mut css, align);
            if self.align == Alignment::Distribute {
                css.push("text-align-last", "auto");
            }
        }
        let indent = indent_of(p, shown);
        let beside = at.around.map(Beside::of);
        let [mut above, mut below] = self.gaps_at(p, shown, beside, at);
        /* Of the sides of the text; `room` and `lines` go around the page's:
        top, right, bottom, left. */
        let mut margins = [indent.start_twips, indent.end_twips];
        if let Some(list) = at.item {
            margins[0] -= list;
        }
        if let Some(frame) = self.frame(p, shown) {
            let [over, under] = beside.map(|b| self.joined(p, &frame, b, at.cell));
            let between = &frame.lines.inside_h;
            let lines = [
                match over {
                    Some(_) => between,
                    None => &frame.lines.top,
                },
                &frame.lines.right,
                match under {
                    Some(_) => &None,
                    None => &frame.lines.bottom,
                },
                &frame.lines.left,
            ];
            let mut room = lines.map(space);
            if !frame.lined {
                (room[1], room[3]) = (SHADE_ROOM, SHADE_ROOM);
            }
            let (start, end) = if at.rtl { (1, 3) } else { (3, 1) };
            if p.list_item.is_none() {
                room[start] += (-first_line(&indent)).max(0);
            }
            for (margin, side) in [(0, start), (1, end)] {
                margins[margin] -= room[side] + lines[side].as_ref().map_or(0, width);
            }
            if over.is_some() {
                above = 0;
            }
            if let Some((next, theirs)) = &under {
                let beside = [Beside::Text(p), Beside::Nothing];
                let [theirs, _] = self.gaps(next, theirs, beside);
                room[2] = below.max(theirs) + space(between);
                below = 0;
            }
            for (name, line) in ["top", "right", "bottom", "left"].iter().zip(lines) {
                if let Some(line) = line {
                    css.push(&format!("border-{name}"), &border_css(line, false));
                }
            }
            if room != [0; 4] {
                css.push("padding", &room.map(twips_to_css_pt).join(" "));
            }
            if let Some(color) = frame.shade {
                css.push("background-color", &color_to_hex(color));
            }
        }
        let sides = if at.rtl {
            ["margin-right", "margin-left"]
        } else {
            ["margin-left", "margin-right"]
        };
        for (name, twips) in sides.into_iter().zip(margins) {
            if twips != 0 {
                css.push(name, &twips_to_css_pt(twips));
            }
        }
        for (name, twips, plain) in [
            ("margin-top", above, self.gaps[0]),
            ("margin-bottom", below, self.gaps[1]),
        ] {
            if twips != plain {
                css.push(name, &twips_to_css_pt(twips));
            }
        }
        let first = first_line(&indent);
        if at.item.is_none() && first != 0 || first > 0 {
            css.push("text-indent", &twips_to_css_pt(first));
        } else if at.item.is_some() && first == 0 && indent.start_twips < SINGLE {
            /* No room in front of the text: its number begins the line. */
            css.push("list-style-position", "inside");
        }
        let line = match shown.line_height {
            Some(LineHeight::AtLeast { twips })
                if f64::from(twips) / 20.0 <= f64::from(largest) * natural_line(text) =>
            {
                line_css(None, text)
            }
            line => line_css(line, text),
        };
        if line != self.line {
            css.push("line-height", &line);
        }
        for (on, name, value) in [
            (shown.keep_next_on(), "page-break-after", "avoid"),
            (shown.keep_lines_on(), "page-break-inside", "avoid"),
            (shown.page_break_before_on(), "page-break-before", "always"),
        ] {
            if on {
                css.push(name, value);
            }
        }
        css
    }

    /// What `p` shows in a cell of the table `cell` is of.
    fn shown<'p>(&self, p: &'p Paragraph, cell: Option<&CellText>) -> Cow<'p, ParaProperties> {
        let cascade: StyleCascade<'_> = self.cascade;
        let in_cell = cascade.in_table_cell(cell.map(CellText::layer));
        match in_cell.cell_props(p, &self.doc.style_defaults) {
            Some(shown) => Cow::Owned(shown),
            None => Cow::Borrowed(&p.props),
        }
    }

    fn frame(&self, p: &Paragraph, shown: &ParaProperties) -> Option<Frame> {
        let theme = self.doc.theme.as_deref();
        let drawn = |line: Option<BorderStroke>| line.filter(|l| l.style != BorderStyle::None);
        let all = shown.borders.clone().unwrap_or_default().in_theme(theme);
        let lines = CellBorders {
            top: drawn(all.top),
            right: drawn(all.right),
            bottom: drawn(all.bottom),
            left: drawn(all.left),
            inside_h: drawn(all.inside_h),
            ..CellBorders::default()
        };
        let edges = [&lines.top, &lines.right, &lines.bottom, &lines.left];
        let lined = edges.iter().any(|line| line.is_some());
        let shade = shown.shade(theme).map(|s| s.rgba);
        let indent = indent_of(p, shown);
        let out = first_line(&indent).min(0);
        (lined || shade.is_some()).then(|| Frame {
            lined,
            lines,
            shade,
            sides: [indent.start_twips + out, indent.end_twips],
        })
    }

    /// The paragraph `beside` `p` that is in one box with it, and what it
    /// shows. An item of a list has its own.
    fn joined<'p>(
        &self,
        p: &Paragraph,
        frame: &Frame,
        beside: Beside<'p>,
        cell: Option<&CellText>,
    ) -> Option<(&'p Paragraph, Cow<'p, ParaProperties>)> {
        let Beside::Text(q) = beside else { return None };
        if p.list_item.is_some() || q.list_item.is_some() {
            return None;
        }
        let shown = self.shown(q, cell);
        let one = self.frame(q, &shown)?.is_one_with(frame);
        one.then_some((q, shown))
    }

    /// The gaps `p` asks for above and below.
    fn gaps(&self, p: &Paragraph, shown: &ParaProperties, beside: [Beside<'_>; 2]) -> [i32; 2] {
        let no_auto = self.doc.settings.no_html_auto_spacing;
        let all = shown.gaps_twips(no_auto);
        let auto = shown.auto_spacing;
        let close = shown.contextual_spacing == Some(true);
        let gap = |twips: i32, auto: bool, beside: Beside<'_>| {
            let Beside::Text(q) = beside else {
                return twips;
            };
            let alike = |a: &Paragraph, b: &Paragraph| {
                self.cascade
                    .same_style(a.style_id.as_deref(), b.style_id.as_deref())
            };
            let in_one_list = p
                .list_item
                .zip(q.list_item)
                .is_some_and(|(a, b)| a.num_id == b.num_id);
            if close && alike(p, q) || auto && !no_auto && in_one_list {
                0
            } else {
                twips
            }
        };
        let [over, under] = beside;
        let above = match over {
            /* An automatic gap needs something above it. */
            Beside::Nothing if auto.before_on() && !no_auto => 0,
            _ => gap(all.before_twips, auto.before_on(), over),
        };
        [above, gap(all.after_twips, auto.after_on(), under)]
    }

    /// [`Self::gaps`] as margins. A deeper item stands INSIDE the one above
    /// it: the gap between the two is the deeper one's alone, and the upper
    /// one's own would come behind all that is in it.
    fn gaps_at(
        &self,
        p: &Paragraph,
        shown: &ParaProperties,
        beside: [Beside<'_>; 2],
        at: PagePlace<'_>,
    ) -> [i32; 2] {
        let [mut above, mut below] = self.gaps(p, shown, beside);
        let Some(level) = p.list_item.map(|item| item.ilvl) else {
            return [above, below];
        };
        let [over, under] = beside;
        if at.item.is_some() {
            if let Beside::Text(q) = over
                && over.level().is_some_and(|l| l < level)
            {
                let beside = [Beside::Nothing, Beside::Text(p)];
                let [_, theirs] = self.gaps(q, &self.shown(q, at.cell), beside);
                above = above.max(theirs);
            }
            if under.level().is_some_and(|l| l > level) {
                below = 0;
            }
        }
        [above, below]
    }

    /// `look` in words CSS has, all of them: the one set and the one font
    /// `text` shows, and its colour as it is painted on `ground`.
    fn flat(&self, look: &SpanStyle, text: &str, ground: Option<[u8; 4]>) -> SpanStyle {
        let theme = self.doc.theme.as_deref();
        let font = look.font_of(theme, text).or_else(|| {
            let shipped = self.text.font_family.clone();
            shipped.filter(|_| look.forces_complex_script())
        });
        let ink = look
            .resolve_color(theme)
            .unwrap_or_else(|| automatic_text_color(look.fill(theme).or(ground)));
        let mut s = spelled(&self.doc.style_run_defaults, look.clone().shown_set());
        (s.color, s.color_theme) = (Some(ink), None);
        (s.raw_font_family, s.font_theme, s.font_bindings) = (None, None, None);
        (s.font_family_cs, s.font_family) = (font.clone(), font);
        (s.font_size_cs, s.bold_cs, s.italic_cs) = (s.font_size, s.bold, s.italic);
        /* No element says these (`said_by_element`), so off needs no word;
        hidden text is not in the file at all. */
        s.vanish = None;
        s.strike = s.strike.filter(|on| *on);
        s.underline = s.underline.filter(|line| *line != UnderlineStyle::None);
        s.vert_align = s.vert_align.filter(|at| *at != VertAlign::Baseline);
        s.highlight = s.highlight.filter(|c| *c != NO_COLOR);
        s.bg_color = s.bg_color.filter(|c| *c != NO_COLOR);
        s.advanced.position_half_pt = s.advanced.position_half_pt.filter(|half| *half != 0);
        s.advanced.scale_pct = s.advanced.scale_pct.filter(|pct| *pct != 100);
        s.letters = look.letters.clone().drawn(theme);
        s
    }
}

/// How far in a list puts what is in it, `twips` further than the list around
/// it.
pub fn list_room(twips: i32) -> String {
    format!("padding-inline-start:{}", twips_to_css_pt(twips))
}

/// The indent `p` shows; of a numbered paragraph the list's, too.
fn indent_of(p: &Paragraph, shown: &ParaProperties) -> Indent {
    match p.list_item {
        Some(_) => p.shown_indent(),
        None => shown.indent,
    }
}

/// How much further in the first line starts; below 0, further out.
fn first_line(i: &Indent) -> i32 {
    i.first_line_twips.saturating_sub(i.hanging_twips)
}

/// How far a line stands from the text, in twips.
fn space(line: &Option<BorderStroke>) -> i32 {
    let space = line.as_ref().and_then(|l| l.space_pt);
    i32::from(space.unwrap_or(0)) * 20
}

/// How wide a line is, in twips.
fn width(line: &BorderStroke) -> i32 {
    i32::from(line.size_eighth_pt) * 20 / 8
}

/// Whether every character of `p` is in a run.
fn covers_all(p: &Paragraph) -> bool {
    let mut to = 0;
    for run in &p.spans {
        if run.start > to {
            return false;
        }
        to = to.max(run.end);
    }
    to as usize >= p.text.len()
}

/// `s` without what a run in it could not take back (module docs).
fn said_by_element(mut s: SpanStyle) -> SpanStyle {
    (s.underline, s.strike, s.vert_align) = (None, None, None);
    (s.bg_color, s.bg_pattern, s.highlight) = (None, None, None);
    (s.advanced.position_half_pt, s.advanced.scale_pct) = (None, None);
    s.letters = Default::default();
    s
}

/// A `line-height`. A multiple counts from the font's own line, for which CSS
/// has a word (`normal`) but no sums.
fn line_css(line: Option<LineHeight>, text: &SpanStyle) -> String {
    match line {
        None | Some(LineHeight::Auto { twips: SINGLE }) => "normal".to_owned(),
        Some(LineHeight::Auto { twips }) => {
            let lines = f64::from(twips) / f64::from(SINGLE) * natural_line(text);
            let lines = format!("{lines:.2}");
            lines.trim_end_matches('0').trim_end_matches('.').to_owned()
        }
        Some(LineHeight::Exact { twips } | LineHeight::AtLeast { twips }) => twips_to_css_pt(twips),
    }
}

/// How high a line of `text` is by itself, of its size.
fn natural_line(text: &SpanStyle) -> f64 {
    let name = text.font_family.as_ref().map(FontFamily::display_name);
    let name = name.unwrap_or_default();
    if let Some(m) = text_pipeline::published_line_metrics(name) {
        let high = f64::from(m.ascent) + f64::from(m.descent) + f64::from(m.line_gap);
        return high / f64::from(m.units_per_em.max(1));
    }
    match name {
        "Amiri" => 1.76,
        "Noto Naskh Arabic" => 1.7,
        "Calibri" | "Calibri Light" => 1.22,
        /* Arial's, Times New Roman's and most others'. */
        _ => 1.15,
    }
}
