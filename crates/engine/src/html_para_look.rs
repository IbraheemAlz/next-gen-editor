//! Issue #1085 — what a paragraph looks like apart from its text, in both
//! directions of a copy: how far in it stands, the space around it and
//! between its lines, the lines around it, its tab stops.
//!
//! Every program gets all of it as CSS, spelled the way Word spells it.
//! `data-nge-own` beside it lists what the paragraph has directly, value by
//! value: where our own paste finds the paragraph's style (and its table's)
//! it takes these alone, so what the styles gave follows the styles there. A
//! style the target lacks leaves its look behind, as direct formatting. The
//! list is among them (`list:style`, issue #1301): a heading that its style
//! numbered has here the number its style gives it here, or none.
//!
//! Other programs' markup says how the paragraph ends up; what its style does
//! not give it here becomes direct formatting. Only programs that write
//! documents are asked for it ([`Origin`]): the gaps and the line height of a
//! web page are the page's.

use std::rc::Rc;

use crate::border_line::BorderLine;
use crate::bounds_repair::repair_para_props;
use crate::html::{
    color_to_hex, css_color_value, css_length_to_twips, css_tokens, push_attr, twips_to_css_pt,
};
use crate::html_css::declarations;
use crate::html_grid::{declared_borders, four, parse_border};
use crate::html_para::push_alignment;
use crate::html_run::Css;
use crate::html_table::{align_token, border_css, entries, push_lines_css, read_align};
use crate::html_tags::attr;
use crate::text_ground::NO_COLOR;
use crate::{
    BorderStroke, BorderStyle, CellBorders, DocumentTheme, Indent, LineHeight, ParaProperties,
    Paragraph, TabKind, TabLeader, TabStop,
};

const OWN: &str = "data-nge-own";
/// In [`OWN`]: the list the paragraph is in, or that it is in none, is its
/// style's doing.
const LIST: &str = "list";
const STYLE_S: &str = "style";
/// Tab stops read from one paragraph.
const MAX_TABS: usize = 64;
/// `w:line` of one line in 240ths.
const SINGLE: i32 = 240;
/// The highest line Word takes, 1584 pt.
const MAX_LINE: i32 = 31_680;
/// `w:outlineLvl` of a paragraph that is in no outline.
const BODY_TEXT: u8 = 9;
/// How much closer Google Docs puts its lines than it says: its "single" is
/// `line-height:1.2`, its 1.15 is 1.38.
const GOOGLE_LINE: f64 = 1.2;

/* ---- writing ----------------------------------------------------------- */

/// Where a paragraph stands, as far as its look goes.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Standing<'t> {
    /// It runs from the right.
    pub rtl: bool,
    /// Its document has no automatic gaps
    /// ([`crate::DocumentSettings::no_html_auto_spacing`]).
    pub no_auto: bool,
    /// A paragraph of its own style is right above, right below.
    pub alike: [bool; 2],
    /// The colours its lines and its shading name (issue #1060).
    pub theme: Option<&'t DocumentTheme>,
}

/// The look of `p`, which shows `shown` where it stands (what a table's style
/// gives it included), as attributes of its element.
pub(crate) fn push_look(p: &Paragraph, shown: &ParaProperties, at: Standing<'_>, out: &mut String) {
    let mut css = Css::default();
    if let Some(a) = shown.alignment {
        push_alignment(&mut css, a);
    }
    let indent = if p.list_item.is_some() {
        /* The list puts its items where they stand: a margin goes on top. */
        let (own, list) = (p.shown_indent(), p.indent_beneath(shown.indent));
        Indent {
            start_twips: own.start_twips.saturating_sub(list.start_twips),
            end_twips: own.end_twips.saturating_sub(list.end_twips),
            ..Indent::default()
        }
    } else {
        shown.indent
    };
    let (start, end) = if at.rtl {
        ("margin-right", "margin-left")
    } else {
        ("margin-left", "margin-right")
    };
    for (name, twips) in [
        (start, indent.start_twips),
        (end, indent.end_twips),
        ("text-indent", indent.first_line()),
    ] {
        if twips != 0 {
            css.push(name, &twips_to_css_pt(twips));
        }
    }
    let gaps = shown.gaps_twips(at.no_auto);
    let auto = shown.auto_spacing;
    let close = shown.contextual_spacing == Some(true);
    for (side, twips, auto, alike) in [
        ("top", gaps.before_twips, auto.before_on(), at.alike[0]),
        ("bottom", gaps.after_twips, auto.after_on(), at.alike[1]),
    ] {
        let twips = if close && alike { 0 } else { twips };
        css.push(&format!("margin-{side}"), &twips_to_css_pt(twips));
        if auto && twips != 0 && !at.no_auto {
            css.push(&format!("mso-margin-{side}-alt"), "auto");
        }
    }
    match shown.line_height {
        Some(LineHeight::Auto { twips }) => {
            let percent = format!("{:.4}", f64::from(twips) / f64::from(SINGLE) * 100.0);
            let percent = percent.trim_end_matches('0').trim_end_matches('.');
            css.push("line-height", &format!("{percent}%"));
        }
        Some(LineHeight::Exact { twips }) => {
            css.push("line-height", &twips_to_css_pt(twips));
            css.push("mso-line-height-rule", "exactly");
        }
        Some(LineHeight::AtLeast { twips }) => {
            css.push("line-height", &twips_to_css_pt(twips));
        }
        None => {}
    }
    if let Some(lines) = shown.borders.clone().map(|b| b.in_theme(at.theme)) {
        push_lines_css(&lines, false, &mut css.0);
        let room = [&lines.top, &lines.right, &lines.bottom, &lines.left].map(|line| {
            let drawn = line.as_ref().filter(|l| l.style != BorderStyle::None);
            format!("{}pt", drawn.and_then(|l| l.space_pt).unwrap_or(0))
        });
        css.push("padding", &room.join(" "));
        if let Some(between) = &lines.inside_h {
            css.push("mso-border-between", &border_css(between, true));
        }
    }
    if let Some(shade) = shown.shade(at.theme) {
        css.push("background-color", &color_to_hex(shade.rgba));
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
    /* Issue #1103 — what only Word has words for. */
    if close {
        css.push("mso-add-space", "auto");
    }
    let (widow, lines) = (shown.widow_control, shown.keep_lines_on());
    if widow.is_some() || lines {
        let pages = match (widow.unwrap_or(true), lines) {
            (true, true) => "widow-orphan lines-together",
            (true, false) => "widow-orphan",
            (false, true) => "lines-together",
            (false, false) => "none",
        };
        css.push("mso-pagination", pages);
    }
    match shown.outline_level {
        Some(level) if level < BODY_TEXT => {
            css.push("mso-outline-level", &(level + 1).to_string());
        }
        Some(_) => css.push("mso-outline-level", "body-text"),
        None => {}
    }
    let tabs: Vec<String> = shown.tab_stops.iter().filter_map(tab_css).collect();
    if !tabs.is_empty() {
        css.push("tab-stops", &tabs.join(" "));
    }
    push_attr(out, "style", &css.0);
    let mut own = own_list(&p.direct_overrides, at);
    if p.style_id.is_some() && p.direct_list_binding().is_none() {
        own.push(LIST, STYLE_S);
    }
    push_attr(out, OWN, &own.0);
}

/// A tab stop as Word writes it: `right dotted 453.5pt`.
fn tab_css(tab: &TabStop) -> Option<String> {
    let kind = match tab.kind {
        TabKind::Left => "",
        TabKind::Center => "center ",
        TabKind::Right => "right ",
        TabKind::Decimal => "decimal ",
        TabKind::Bar => "bar ",
        TabKind::Clear => return None,
    };
    let leader = match tab.leader {
        TabLeader::None => "",
        TabLeader::Dot => "dotted ",
        TabLeader::Hyphen => "dashed ",
        TabLeader::Underscore => "lined ",
        TabLeader::Heavy => "heavy ",
        TabLeader::MiddleDot => "middot ",
    };
    Some(format!("{kind}{leader}{}pt", tab.position_pt))
}

/// What the paragraph has directly, as `data-nge-own` lists it.
fn own_list(direct: &ParaProperties, at: Standing<'_>) -> Css {
    let mut list = Css::default();
    if let Some(a) = direct.alignment {
        list.push("align", align_token(a));
    }
    let i = &direct.indent;
    let auto = |on: Option<bool>| on.map(i32::from);
    for (name, value) in [
        ("start", i.names_start().then_some(i.start_twips)),
        ("end", i.names_end().then_some(i.end_twips)),
        ("first", i.names_first_line().then_some(i.first_line())),
        (
            "before",
            direct
                .names_space_before()
                .then_some(direct.spacing.before_twips),
        ),
        (
            "after",
            direct
                .names_space_after()
                .then_some(direct.spacing.after_twips),
        ),
        ("auto-before", auto(direct.auto_spacing.before)),
        ("auto-after", auto(direct.auto_spacing.after)),
        ("keep-next", auto(direct.keep_next)),
        ("keep-lines", auto(direct.keep_lines)),
        ("page-break", auto(direct.page_break_before)),
        ("contextual", auto(direct.contextual_spacing)),
        ("widow", auto(direct.widow_control)),
        ("outline", direct.outline_level.map(i32::from)),
    ] {
        if let Some(value) = value {
            list.push(name, &value.to_string());
        }
    }
    if let Some(line) = direct.line_height {
        let (rule, twips) = match line {
            LineHeight::Auto { twips } => ("auto", twips),
            LineHeight::Exact { twips } => ("exact", twips),
            LineHeight::AtLeast { twips } => ("atLeast", twips),
        };
        list.push("line", &format!("{rule} {twips}"));
    }
    if let Some(shade) = direct.own_shade(at.theme) {
        let color = match shade.rgba {
            NO_COLOR => NOTHING.to_owned(),
            color => color_to_hex(color),
        };
        list.push("shading", &color);
    }
    let edges = direct.clone().oriented_borders(at.rtl).borders;
    let edges = edges.map(|b| b.in_theme(at.theme));
    for (name, edge) in EDGES.iter().zip(edges.iter().flat_map(edges_of)) {
        if let Some(line) = edge {
            list.push(name, &line_value(line));
        }
    }
    if !direct.tab_stops.is_empty() {
        let tab = |t: &TabStop| {
            let leader = t.leader.as_ooxml();
            format!("{} {} {leader}", t.position_pt, tab_kind(t.kind))
        };
        let tabs: Vec<String> = direct.tab_stops.iter().map(tab).collect();
        list.push("tabs", &tabs.join(","));
    }
    list
}

/// A shading that is none on purpose, over the one of a style.
const NOTHING: &str = "transparent";

const EDGES: [&str; 5] = ["top", "left", "bottom", "right", "between"];

fn edges_of(b: &CellBorders) -> [&Option<BorderStroke>; 5] {
    [&b.top, &b.left, &b.bottom, &b.right, &b.inside_h]
}

fn edge_mut<'b>(b: &'b mut CellBorders, name: &str) -> &'b mut Option<BorderStroke> {
    match name {
        "top" => &mut b.top,
        "left" => &mut b.left,
        "bottom" => &mut b.bottom,
        "right" => &mut b.right,
        _ => &mut b.inside_h,
    }
}

/// `double 6 #ff0000 4 shadow`: the line, eighths of a point, its colour
/// (`auto`), its distance from the text (`-`: not said), its effects.
fn line_value(line: &BorderStroke) -> String {
    let color = line.color.map_or("auto".to_owned(), color_to_hex);
    let space = line.space_pt.map_or("-".to_owned(), |pt| pt.to_string());
    let shadow = if line.shadow { " shadow" } else { "" };
    let frame = if line.frame { " frame" } else { "" };
    let (token, size) = (line.style.token(), line.size_eighth_pt);
    format!("{token} {size} {color} {space}{shadow}{frame}")
}

fn read_line(v: &str) -> Option<BorderStroke> {
    let mut words = v.split_ascii_whitespace();
    let style = BorderStyle::from_token(BorderLine::canonical_token(words.next()?)?);
    let size = words.next()?.parse().ok()?;
    let color = words.next().and_then(css_color_value).flatten();
    let space_pt = words.next().and_then(|pt| pt.parse().ok());
    let effects: Vec<&str> = words.take(2).collect();
    Some(BorderStroke {
        size_eighth_pt: crate::clamp_border_eighth_pt(&style, size),
        style,
        color,
        space_pt,
        shadow: effects.contains(&"shadow"),
        frame: effects.contains(&"frame"),
        ..BorderStroke::default()
    })
}

const TAB_KINDS: [(&str, TabKind); 6] = [
    ("left", TabKind::Left),
    ("center", TabKind::Center),
    ("right", TabKind::Right),
    ("decimal", TabKind::Decimal),
    ("bar", TabKind::Bar),
    ("clear", TabKind::Clear),
];

fn tab_kind(kind: TabKind) -> &'static str {
    let found = TAB_KINDS.iter().find(|(_, k)| *k == kind);
    found.map_or("left", |(name, _)| name)
}

/// The leader `word` names: in our list, or in Word's CSS.
fn tab_leader(word: &str) -> Option<TabLeader> {
    Some(match word {
        "none" => TabLeader::None,
        "dot" | "dotted" => TabLeader::Dot,
        "hyphen" | "dashed" => TabLeader::Hyphen,
        "underscore" | "lined" => TabLeader::Underscore,
        "heavy" => TabLeader::Heavy,
        "middleDot" | "middot" => TabLeader::MiddleDot,
        _ => return None,
    })
}

/// [`own_list`], read back.
fn own_properties(list: &str) -> ParaProperties {
    let mut p = ParaProperties::default();
    let mut lines = CellBorders::default();
    for (key, v) in entries(list) {
        let number = v.parse::<i32>().ok();
        let flag = match v {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        };
        match (key, number) {
            ("align", _) => p.alignment = read_align(v),
            ("start", Some(n)) => p.indent.set_start(n),
            ("end", Some(n)) => p.indent.set_end(n),
            ("first", Some(n)) => p.indent.set_first_line_to(n),
            ("before", Some(n)) => p.set_space_before(n),
            ("after", Some(n)) => p.set_space_after(n),
            ("auto-before", _) => p.auto_spacing.before = flag,
            ("auto-after", _) => p.auto_spacing.after = flag,
            ("keep-next", _) => p.keep_next = flag,
            ("keep-lines", _) => p.keep_lines = flag,
            ("page-break", _) => p.page_break_before = flag,
            ("contextual", _) => p.contextual_spacing = flag,
            ("widow", _) => p.widow_control = flag,
            ("outline", _) => p.outline_level = v.parse().ok().filter(|l| *l <= BODY_TEXT),
            ("line", _) => {
                let (rule, twips) = v.split_once(' ').unwrap_or_default();
                p.line_height = twips.parse().ok().and_then(|twips| match rule {
                    "auto" => Some(LineHeight::Auto { twips }),
                    "exact" => Some(LineHeight::Exact { twips }),
                    "atLeast" => Some(LineHeight::AtLeast { twips }),
                    _ => None,
                });
            }
            ("shading", _) if v == NOTHING => p.shading = Some(NO_COLOR),
            ("shading", _) => p.shading = css_color_value(v).flatten(),
            ("tabs", _) => {
                let tabs = v.split(',').take(MAX_TABS).filter_map(|tab| {
                    let mut words = tab.split_ascii_whitespace();
                    let position_pt = words.next()?.parse().ok()?;
                    let kind = words.next()?;
                    let (_, kind) = TAB_KINDS.iter().find(|(name, _)| *name == kind)?;
                    Some(TabStop {
                        position_pt,
                        kind: *kind,
                        leader: words.next().and_then(tab_leader).unwrap_or_default(),
                    })
                });
                p.tab_stops = tabs.collect();
            }
            (edge, _) if EDGES.contains(&edge) => *edge_mut(&mut lines, edge) = read_line(v),
            _ => {}
        }
    }
    p.borders = (lines != CellBorders::default()).then_some(lines);
    repair_para_props(&mut p);
    p
}

/* ---- reading ----------------------------------------------------------- */

/// What kind of program the markup is from, as far as the looks of its
/// paragraphs go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Origin {
    /// A web page or a mail: only what a single paragraph stands out by.
    #[default]
    Page,
    /// A program that writes documents.
    Document,
    /// Google Docs, which counts lines its own way ([`GOOGLE_LINE`]).
    Google,
}

impl Origin {
    /// By the names these programs give their elements, near its beginning.
    pub(crate) fn of(html: &str) -> Self {
        const DOCUMENTS: [&str; 8] = [
            "urn:schemas-microsoft-com:office",
            "class=Mso",
            "class=\"Mso",
            "class='Mso",
            "SCXW",
            "content=\"LibreOffice",
            "content=\"OpenOffice",
            "Cocoa HTML Writer",
        ];
        const LOOKED_AT: usize = 1 << 16;
        let html = &html[..crate::snap_offset(html, LOOKED_AT as u32) as usize];
        if html.contains("docs-internal-guid") {
            Origin::Google
        } else if DOCUMENTS.iter().any(|name| html.contains(name)) {
            Origin::Document
        } else {
            Origin::Page
        }
    }
}

/// A gap above or below, in twips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gap {
    Auto,
    Of(i32),
}

/// What the open block elements declare for the look of a paragraph in them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Declared {
    /// From the left and from the right: a block stands in the one around it.
    sides: [Option<i32>; 2],
    first_line: Option<i32>,
    /// Above and below: the innermost block's.
    gaps: [Option<Gap>; 2],
    line: Option<LineHeight>,
    /// Of the sides of the page, each with its distance from the text.
    borders: Option<Rc<CellBorders>>,
    tabs: Rc<[TabStop]>,
    keep_next: Option<bool>,
    keep_lines: Option<bool>,
    page_break: Option<bool>,
    /// Issue #1103: no gap towards its like, no line left alone on a page,
    /// its level in the outline.
    close: Option<bool>,
    widow: Option<bool>,
    outline: Option<u8>,
    /// Ours: what the paragraph itself has.
    own: Option<Rc<str>>,
}

/// The elements whose borders and margins are a paragraph's on a page, too.
fn is_paragraph(name: &str) -> bool {
    matches!(name, "p" | "blockquote" | "pre" | "dd")
        || matches!(name.as_bytes(), [b'h', b'1'..=b'6'])
}

/// A CSS length in twips, with its sign; `None`: it says none (`auto`, `1em`,
/// `5%`).
fn length(v: &str) -> Option<i32> {
    let v = v.trim();
    if v == "0" {
        return Some(0);
    }
    if !v.ends_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    match v.strip_prefix('-') {
        Some(v) => css_length_to_twips(v).map(i32::saturating_neg),
        None => css_length_to_twips(v),
    }
}

/// A CSS `line-height`, `exactly`: with Word's word for a fixed one.
fn line_height(v: &str, exactly: bool, origin: Origin) -> Option<LineHeight> {
    let lines = |n: f64| {
        let twips = (n * f64::from(SINGLE)).round();
        (twips >= 1.0 && twips <= f64::from(MAX_LINE)).then_some(LineHeight::Auto {
            twips: twips as i32,
        })
    };
    let v = v.trim();
    if v.eq_ignore_ascii_case("normal") {
        return lines(1.0);
    }
    if let Some(percent) = v.strip_suffix('%') {
        return lines(percent.trim().parse::<f64>().ok()? / 100.0);
    }
    if let Ok(n) = v.parse::<f64>() {
        let single = if origin == Origin::Google {
            GOOGLE_LINE
        } else {
            1.0
        };
        return lines(n / single);
    }
    let twips = length(v).filter(|t| (1..=MAX_LINE).contains(t))?;
    Some(if exactly {
        LineHeight::Exact { twips }
    } else {
        LineHeight::AtLeast { twips }
    })
}

/// Word's `mso-outline-level`: `1` to `9`, else the text's own.
fn outline_level(v: &str) -> Option<u8> {
    if v.trim().eq_ignore_ascii_case("body-text") {
        return Some(BODY_TEXT);
    }
    let level = v.trim().parse::<u8>().ok()?.checked_sub(1)?;
    (level < BODY_TEXT).then_some(level)
}

/// Word's `tab-stops:45.0pt right dotted 453.5pt`.
fn declared_tab_stops(v: &str) -> Rc<[TabStop]> {
    let mut stops: Vec<TabStop> = Vec::new();
    let mut next = TabStop::default();
    let mut skipped = false;
    for word in css_tokens(v) {
        if stops.len() == MAX_TABS {
            break;
        }
        let word = word.to_ascii_lowercase();
        if let Some(twips) = length(&word) {
            next.position_pt = twips as f32 / 20.0;
            /* `list`: the one behind a list's number, which is the list's. */
            if !std::mem::take(&mut skipped) {
                stops.push(next);
            }
            next = TabStop::default();
        } else if let Some((_, kind)) = TAB_KINDS.iter().find(|(name, _)| *name == word) {
            next.kind = *kind;
        } else if let Some(leader) = tab_leader(&word) {
            next.leader = leader;
        } else {
            skipped = true;
        }
    }
    stops.into()
}

impl Declared {
    /// Into the block element `name` (its tag `body`, its declarations `css`).
    pub(crate) fn enter(&mut self, name: &str, body: &str, css: &str, origin: Origin) {
        /* What these have is the page's, or the table's. */
        if matches!(
            name,
            "html"
                | "body"
                | "table"
                | "caption"
                | "thead"
                | "tbody"
                | "tfoot"
                | "tr"
                | "td"
                | "th"
        ) {
            return;
        }
        self.own = attr(body, OWN).map(|list| list.into());
        self.gaps = [None; 2];
        self.tabs = Rc::default();
        (self.keep_next, self.keep_lines, self.page_break) = (None, None, None);
        (self.close, self.widow, self.outline) = (None, None, None);
        if matches!(name, "ul" | "ol" | "menu" | "dir" | "li") {
            /* How far in an item stands is the list's. */
            (self.sides, self.first_line) = ([None; 2], None);
        }
        let page = origin == Origin::Page && self.own.is_none();
        if css.is_empty() || page && !is_paragraph(name) {
            return;
        }
        let mut sides = [None; 2];
        let mut line = None;
        let mut exactly = false;
        let mut room: [Option<i32>; 4] = [None; 4];
        for (property, v) in declarations(css) {
            let is = |word: &str| Some(v.trim().eq_ignore_ascii_case(word));
            let gap = || length(v).map(Gap::Of);
            match property.as_ref() {
                "margin" => {
                    let [top, right, bottom, left] = four(v).map(|v| v.and_then(length));
                    self.gaps = [top, bottom].map(|twips| twips.map(Gap::Of));
                    sides = [left, right];
                }
                "margin-left" => sides[0] = length(v),
                "margin-right" => sides[1] = length(v),
                "margin-top" => self.gaps[0] = gap(),
                "margin-bottom" => self.gaps[1] = gap(),
                "mso-margin-top-alt" if is("auto") == Some(true) => self.gaps[0] = Some(Gap::Auto),
                "mso-margin-bottom-alt" if is("auto") == Some(true) => {
                    self.gaps[1] = Some(Gap::Auto);
                }
                "text-indent" => self.first_line = length(v),
                "line-height" => line = Some(v),
                "mso-line-height-rule" => exactly = is("exactly") == Some(true),
                "padding" | "mso-padding-alt" => room = four(v).map(|v| v.and_then(length)),
                "padding-top" => room[0] = length(v),
                "padding-right" => room[1] = length(v),
                "padding-bottom" => room[2] = length(v),
                "padding-left" => room[3] = length(v),
                "tab-stops" => self.tabs = declared_tab_stops(v),
                "page-break-after" | "break-after" => self.keep_next = is("avoid"),
                "page-break-inside" | "break-inside" => self.keep_lines = is("avoid"),
                "page-break-before" => self.page_break = is("always"),
                "mso-pagination" => {
                    let has = |word| {
                        let mut words = v.split_ascii_whitespace();
                        Some(words.any(|w| w.eq_ignore_ascii_case(word)))
                    };
                    self.widow = has("widow-orphan");
                    self.keep_lines = has("lines-together");
                }
                "mso-outline-level" => self.outline = outline_level(v),
                "mso-add-space" => self.close = is("auto"),
                _ => {}
            }
        }
        if page {
            /* The page's gaps, lines and tab stops are the page's, and it
            writes out every margin it does not have. */
            self.gaps = [None; 2];
            self.tabs = Rc::default();
            (self.keep_next, self.keep_lines, self.page_break) = (None, None, None);
            (self.close, self.widow, self.outline) = (None, None, None);
            sides = sides.map(|twips| twips.filter(|t| *t > 0));
            self.first_line = self.first_line.filter(|t| *t > 0);
        } else if let Some(v) = line {
            self.line = line_height(v, exactly, origin);
        }
        for (all, own) in self.sides.iter_mut().zip(sides) {
            if let Some(own) = own {
                *all = Some(all.unwrap_or(0).saturating_add(own));
            }
        }
        if let Some(mut borders) = declared_borders(css) {
            for (edge, room) in [
                (&mut borders.top, room[0]),
                (&mut borders.right, room[1]),
                (&mut borders.bottom, room[2]),
                (&mut borders.left, room[3]),
            ] {
                if let Some(edge) = edge {
                    let points = room.map_or(0, |twips| (twips + 10) / 20);
                    edge.space_pt = u16::try_from(points).ok();
                }
            }
            borders.inside_h =
                crate::html_css::value_of(css, "mso-border-between").and_then(parse_border);
            /* A paragraph without any stands inside those around it, as in
            the `<div>` Word puts around a bordered one. */
            if borders != CellBorders::default() {
                self.borders = Some(Rc::new(borders));
            }
        }
    }

    /// The look of a paragraph our own copy wrote.
    pub(crate) fn is_own(&self) -> bool {
        self.own.is_some()
    }

    /// Whether its style said there what list it is in.
    pub(crate) fn is_listed_by_style(&self) -> bool {
        let own = self.own.as_deref().unwrap_or_default();
        entries(own).any(|entry| entry == (LIST, STYLE_S))
    }

    /// Word for the web keeps the height of the lines beside the text, not in
    /// the CSS of the paragraph: `props`, its `data-ccp-props`.
    pub(crate) fn read_word_web(&mut self, props: &str) {
        let number = |key: &str| {
            let (_, v) = props.split_once(key)?;
            let v = v.trim_start().strip_prefix(':')?.trim_start();
            let end = v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len());
            v[..end].parse::<i32>().ok()
        };
        let line = number("\"335559740\"").filter(|line| (1..=MAX_LINE).contains(line));
        if number("\"201341983\"").unwrap_or(0) == 0 {
            self.line = line.map(|twips| LineHeight::Auto { twips }).or(self.line);
        }
    }

    /// What `p` has directly for it to look like this where its style gives
    /// it `given`.
    ///
    /// `styled`: `p` gets here what its style and its table's gave it where
    /// it was copied, so what it had itself is all it needs. `in_list`: how
    /// far in it stands is the list's.
    pub(crate) fn direct(
        &self,
        rtl: bool,
        (styled, in_list): (bool, bool),
        given: &ParaProperties,
    ) -> ParaProperties {
        let own = self.own.as_deref().map(own_properties);
        if styled && let Some(own) = own {
            return own;
        }
        let look = beyond(self.properties(rtl, in_list), given);
        match own {
            Some(own) => look.merged_with(own),
            None => look,
        }
    }

    fn properties(&self, rtl: bool, in_list: bool) -> ParaProperties {
        let mut out = ParaProperties {
            line_height: self.line,
            borders: self.borders.as_deref().cloned(),
            tab_stops: self.tabs.to_vec(),
            keep_next: self.keep_next,
            keep_lines: self.keep_lines,
            page_break_before: self.page_break,
            /* Our gaps are the ones it shows among its neighbours there:
            towards others here it would lose them. */
            contextual_spacing: self.close.filter(|_| !self.is_own()),
            widow_control: self.widow,
            outline_level: self.outline,
            ..ParaProperties::default()
        };
        if !in_list {
            let [left, right] = self.sides;
            let (start, end) = if rtl { (right, left) } else { (left, right) };
            if let Some(twips) = start {
                out.indent.set_start(twips);
            }
            if let Some(twips) = end {
                out.indent.set_end(twips);
            }
            if let Some(twips) = self.first_line {
                out.indent.set_first_line_to(twips);
            }
        }
        let [above, below] = self.gaps;
        out.auto_spacing.before = above.map(|gap| gap == Gap::Auto);
        out.auto_spacing.after = below.map(|gap| gap == Gap::Auto);
        if let Some(Gap::Of(twips)) = above {
            out.set_space_before(twips);
        }
        if let Some(Gap::Of(twips)) = below {
            out.set_space_after(twips);
        }
        repair_para_props(&mut out);
        out
    }
}

/// Of `look`, what `given` does not have already.
fn beyond(mut look: ParaProperties, given: &ParaProperties) -> ParaProperties {
    let near = |a: i32, b: i32, by: i32| a.abs_diff(b) <= by.unsigned_abs();
    let (i, g) = (&mut look.indent, &given.indent);
    if near(i.start_twips, g.start_twips, 1) {
        (i.start_twips, i.zero.start) = (0, false);
    }
    if near(i.end_twips, g.end_twips, 1) {
        (i.end_twips, i.zero.end) = (0, false);
    }
    if near(i.first_line(), g.first_line(), 1) {
        (i.first_line_twips, i.hanging_twips, i.zero.first_line) = (0, 0, false);
    }
    /* A gap says both of its halves, or neither. */
    let auto = &mut look.auto_spacing;
    let is = given.auto_spacing;
    if auto.before == Some(is.before_on()) || auto.before.is_none() {
        auto.before = None;
        if near(look.spacing.before_twips, given.spacing.before_twips, 1) {
            (look.spacing.before_twips, look.spacing_zero.before) = (0, false);
        }
    }
    if auto.after == Some(is.after_on()) || auto.after.is_none() {
        auto.after = None;
        if near(look.spacing.after_twips, given.spacing.after_twips, 1) {
            (look.spacing.after_twips, look.spacing_zero.after) = (0, false);
        }
    }
    let single = LineHeight::Auto { twips: SINGLE };
    /* Word cuts its percents: `107%` is 259 of 240. */
    let same = match (look.line_height, given.line_height.unwrap_or(single)) {
        (Some(LineHeight::Auto { twips: a }), LineHeight::Auto { twips: b }) => near(a, b, 3),
        (Some(LineHeight::Exact { twips: a }), LineHeight::Exact { twips: b })
        | (Some(LineHeight::AtLeast { twips: a }), LineHeight::AtLeast { twips: b }) => {
            near(a, b, 1)
        }
        _ => false,
    };
    if same {
        look.line_height = None;
    }
    if let (Some(lines), Some(given)) = (&mut look.borders, &given.borders) {
        for name in EDGES {
            let of = edges_of(given)[EDGES.iter().position(|e| *e == name).unwrap_or(0)];
            let edge = edge_mut(lines, name);
            if edge == of {
                *edge = None;
            }
        }
    }
    look.borders = look.borders.filter(|b| *b != CellBorders::default());
    if look.keep_next == Some(given.keep_next_on()) {
        look.keep_next = None;
    }
    if look.keep_lines == Some(given.keep_lines_on()) {
        look.keep_lines = None;
    }
    if look.page_break_before == Some(given.page_break_before_on()) {
        look.page_break_before = None;
    }
    if look.contextual_spacing == Some(given.contextual_spacing == Some(true)) {
        look.contextual_spacing = None;
    }
    /* Where nothing says it, Word's pages leave no line alone. */
    if look.widow_control == Some(given.widow_control_on(true)) {
        look.widow_control = None;
    }
    if look.outline_level == Some(given.outline_level.unwrap_or(BODY_TEXT)) {
        look.outline_level = None;
    }
    /* Stops add up (issue #1073): the ones the style does not give, and a
    `Clear` for each of its own that the look lacks. A look that names none
    says nothing about them. */
    if !look.tab_stops.is_empty() {
        look.tab_stops = crate::tab_stops::own_for(&look.tab_stops, &given.tab_stops, &[]);
    }
    look
}
