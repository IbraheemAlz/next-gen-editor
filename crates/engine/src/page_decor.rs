//! Issue #328 — the page-level decorations a `<w:sectPr>` declares and
//! the paragraph frame a drop cap uses, typed so layout can paint them.
//!
//! - [`PageBorders`] — `<w:pgBorders>` (ECMA-376 §17.6.10).
//! - [`LineNumbering`] — `<w:lnNumType>` (§17.6.8).
//! - [`DropCap`] — `<w:framePr w:dropCap w:lines>` (§17.3.1.11), read from
//!   the paragraph's `<w:pPr>` grab bag (the bytes stay the truth: the
//!   writer replays them, nothing is re-serialized).
//!
//! The section fields are parsed from the same `<w:sectPr>` bytes the
//! writer's verified passthrough replays, so a zero-edit save stays
//! byte-identical; a regenerated `<w:sectPr>` re-emits them from these
//! typed values.

use serde::{Deserialize, Serialize};

use crate::border_line::BorderLine;
use crate::{BorderStroke, BorderStyle, GrabBag, SectionScope};

/// `<w:pgBorders w:offsetFrom>` — what the `w:space` of each edge is
/// measured from.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PageBorderOffset {
    /// `text` (the default): `w:space` points OUTWARD from the text
    /// margins.
    #[default]
    Text,
    /// `page`: `w:space` points INWARD from the page edge.
    Page,
}

/// `<w:pgBorders w:display>` — which pages of the section show the
/// borders.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PageBorderDisplay {
    #[default]
    AllPages,
    FirstPage,
    NotFirstPage,
}

/// `<w:pgBorders>` — one section's page border box.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct PageBorders {
    pub top: Option<BorderStroke>,
    pub left: Option<BorderStroke>,
    pub bottom: Option<BorderStroke>,
    pub right: Option<BorderStroke>,
    pub offset_from: PageBorderOffset,
    pub display: PageBorderDisplay,
    /// `w:zOrder="back"` — painted beneath the text (the default `front`
    /// paints over it).
    pub z_back: bool,
    /// An edge carried a `w:art` preset (artwork borders are painted as
    /// a plain single line and reported).
    pub has_art: bool,
}

impl PageBorders {
    /// `true` when at least one edge paints something.
    pub fn is_visible(&self) -> bool {
        [&self.top, &self.left, &self.bottom, &self.right]
            .into_iter()
            .flatten()
            .any(|s| !matches!(s.style, crate::BorderStyle::None))
    }

    /// Whether the section's `page_in_section`-th page (0-based) shows
    /// the borders under `w:display`.
    pub fn shows_on(&self, page_in_section: usize) -> bool {
        match self.display {
            PageBorderDisplay::AllPages => true,
            PageBorderDisplay::FirstPage => page_in_section == 0,
            PageBorderDisplay::NotFirstPage => page_in_section > 0,
        }
    }
}

/// Issue #865 — which of the four sides a page border has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BorderSides {
    pub top: bool,
    pub left: bool,
    pub bottom: bool,
    pub right: bool,
}

impl BorderSides {
    pub const ALL: BorderSides = BorderSides {
        top: true,
        left: true,
        bottom: true,
        right: true,
    };

    fn any(self) -> bool {
        self.top || self.left || self.bottom || self.right
    }
}

/// Issue #865 — Word's "Apply to": the pages a page-border command is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PageBorderScope {
    /// Every page of the document.
    #[default]
    Document,
    /// Only the document's first page: its first section shows the borders
    /// on its first page, the sections after it have none.
    FirstPage,
    /// Every page but the document's first.
    AllButFirstPage,
    /// The section the caret is in, on the pages it shows them on already
    /// (desktop Word's "This section").
    Section,
}

/// Issue #865 — what one page-border command changes; `None` leaves a value
/// as it is.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PageBordersPatch {
    /// The sides that carry a line afterwards (none = no page border).
    /// `None`: the ones that do now, or all four of a page without a border,
    /// so choosing only a width or a colour draws the box.
    pub sides: Option<BorderSides>,
    pub style: Option<BorderStyle>,
    pub size_eighth_pt: Option<u16>,
    /// `Some(None)` = automatic.
    pub color: Option<Option<[u8; 4]>>,
}

/// The width of a new page border: 1 pt, as Word for the web draws it.
const NEW_BORDER_EIGHTH_PT: u16 = 8;

/// Word's distance of a page border measured from the page's edge.
const FROM_PAGE_PT: u16 = 24;

fn drawn(edge: &Option<BorderStroke>) -> Option<&BorderStroke> {
    edge.as_ref().filter(|s| s.style != BorderStyle::None)
}

impl PageBorders {
    /// The sides in `<w:pgBorders>` order.
    fn edges(&self) -> [&Option<BorderStroke>; 4] {
        [&self.top, &self.left, &self.bottom, &self.right]
    }

    /// The sides that paint a line.
    pub fn sides(&self) -> BorderSides {
        let [top, left, bottom, right] = self.edges().map(|e| drawn(e).is_some());
        BorderSides {
            top,
            left,
            bottom,
            right,
        }
    }

    /// Same lines on the same sides, wherever they stand and whatever pages
    /// show them.
    pub fn same_lines(&self, other: &PageBorders) -> bool {
        self.edges().iter().zip(other.edges()).all(|(a, b)| {
            let line = |e| {
                drawn(e).map(|s| {
                    let color = (s.color, &s.color_theme);
                    (&s.style, s.size_eighth_pt, color, s.shadow, s.frame)
                })
            };
            line(a) == line(b)
        })
    }

    /// Issue #865 — the "Apply to" choice that describes a document whose
    /// `sections`, in document order, have these page borders:
    /// [`PageBorderScope::Section`] when they disagree.
    pub fn scope_of<'a>(
        sections: impl IntoIterator<Item = Option<&'a PageBorders>>,
    ) -> PageBorderScope {
        use PageBorderDisplay as Display;
        let mut sections = sections.into_iter().map(|b| b.filter(|b| b.is_visible()));
        let first = sections.next().flatten();
        /* Do the sections after the first all have none, or all have the
        first one's lines on every page? */
        let (mut none, mut same) = (true, true);
        for b in sections {
            none &= b.is_none();
            same &= b
                .zip(first)
                .is_some_and(|(b, first)| b.display == Display::AllPages && b.same_lines(first));
        }
        match first.map(|b| b.display) {
            None if none => PageBorderScope::Document,
            Some(Display::AllPages) if same => PageBorderScope::Document,
            Some(Display::FirstPage) if none => PageBorderScope::FirstPage,
            Some(Display::NotFirstPage) if same => PageBorderScope::AllButFirstPage,
            _ => PageBorderScope::Section,
        }
    }

    /// Issue #865 — the borders the menu shows and a change starts from: the
    /// caret section's `own`, or, while one "Apply to" choice describes the
    /// whole document, the ones another of its `sections` shows (the caret
    /// may be past the only page that has them).
    pub fn in_scope<'a>(
        own: Option<&'a PageBorders>,
        sections: impl IntoIterator<Item = Option<&'a PageBorders>>,
        scope: PageBorderScope,
    ) -> Option<&'a PageBorders> {
        let visible = |b: Option<&'a PageBorders>| b.filter(|b| b.is_visible());
        visible(own).or_else(|| match scope {
            PageBorderScope::Section => None,
            _ => sections.into_iter().find_map(visible),
        })
    }

    /// The lines `patch` makes of a section's borders (`None` = it has
    /// none), before their distances ([`Self::at_distances_of`]); `None` =
    /// no side is left with a line.
    fn patched(current: Option<&PageBorders>, patch: &PageBordersPatch) -> Option<PageBorders> {
        let mut next = current
            .filter(|b| b.is_visible())
            .cloned()
            .unwrap_or_default();
        let now = next.sides();
        let sides = patch
            .sides
            .unwrap_or(if now.any() { now } else { BorderSides::ALL });
        if !sides.any() {
            return None;
        }
        /* A side that gains a line takes the one its neighbours have. */
        let pen = next
            .edges()
            .into_iter()
            .find_map(drawn)
            .cloned()
            .unwrap_or(BorderStroke {
                size_eighth_pt: NEW_BORDER_EIGHTH_PT,
                ..Default::default()
            });
        let line = |edge: &mut Option<BorderStroke>, on: bool| {
            if !on {
                /* An explicit `none` edge of the file says the same. */
                if drawn(edge).is_some() {
                    *edge = None;
                }
                return;
            }
            let mut stroke = drawn(edge).unwrap_or(&pen).clone();
            if let Some(style) = &patch.style {
                stroke.style = style.clone();
            }
            if let Some(size) = patch.size_eighth_pt {
                stroke.size_eighth_pt = size;
            }
            if let Some(color) = patch.color {
                stroke.color = color;
                stroke.color_theme = None;
            }
            *edge = Some(stroke);
        };
        line(&mut next.top, sides.top);
        line(&mut next.left, sides.left);
        line(&mut next.bottom, sides.bottom);
        line(&mut next.right, sides.right);
        let art = |s: &BorderStroke| s.style.line() == BorderLine::Art;
        let has_art = next.edges().into_iter().flatten().any(art);
        Some(PageBorders { has_art, ..next })
    }

    /// These lines where `own` stands: what each side is measured from, its
    /// distance and whether the text covers it are the section's own. A side
    /// it does not have takes the distance of the side across from it, else
    /// of any other; a section without borders gets Word's (24 pt from the
    /// page's edge).
    fn at_distances_of(mut self, own: Option<&PageBorders>) -> PageBorders {
        let own = own.filter(|b| b.is_visible());
        self.offset_from = own.map_or(PageBorderOffset::Page, |o| o.offset_from);
        self.z_back = own.is_some_and(|o| o.z_back);
        let spaces = own.map(|o| o.edges().map(|e| drawn(e).map(|s| s.space_pt)));
        let distance = |side: usize| match spaces {
            Some(spaces) => {
                let across = (side + 2) % 4;
                spaces[side]
                    .or(spaces[across])
                    .or_else(|| spaces.into_iter().flatten().next())
                    .unwrap_or(None)
            }
            None => Some(FROM_PAGE_PT),
        };
        for (side, edge) in [
            &mut self.top,
            &mut self.left,
            &mut self.bottom,
            &mut self.right,
        ]
        .into_iter()
        .enumerate()
        {
            if let Some(stroke) = edge.as_mut().filter(|s| s.style != BorderStyle::None) {
                stroke.space_pt = distance(side);
            }
        }
        self
    }
}

impl crate::DocumentTree {
    /// Issue #865 — Word's Page Borders: `patch` the borders a caret in the
    /// first section of `at` sees ([`PageBorders::in_scope`]) and give the
    /// result to the pages `scope` names; "this section" is every section of
    /// `at` with a patch of its own borders (issue #998). The distances stay
    /// each section's own ([`PageBorders::at_distances_of`]).
    /// `None` when every page has them already.
    pub fn try_set_page_borders_at(
        &self,
        at: impl Into<SectionScope>,
        patch: &PageBordersPatch,
        scope: PageBorderScope,
    ) -> Option<Self> {
        use PageBorderDisplay as Display;
        let at = at.into();
        let (first, _) = self.blocks_of_scope(&at);
        let own = self.section_props_at(&crate::LogicalPos::new(crate::BlockPath::top(first), 0));
        let here = PageBorders::in_scope(
            own.1.page_borders.as_ref(),
            self.section_props().map(|s| s.page_borders.as_ref()),
            scope,
        );
        let lines = PageBorders::patched(here, patch);
        self.try_update_sections(&at, |section, props| {
            let display = match scope {
                PageBorderScope::Document => Display::AllPages,
                PageBorderScope::FirstPage if section.index > 0 => {
                    return clear_page_borders(&mut props.page_borders);
                }
                PageBorderScope::FirstPage => Display::FirstPage,
                PageBorderScope::AllButFirstPage if section.index == 0 => Display::NotFirstPage,
                PageBorderScope::AllButFirstPage => Display::AllPages,
                PageBorderScope::Section if !section.selected => return,
                PageBorderScope::Section => props
                    .page_borders
                    .as_ref()
                    .map_or(Display::AllPages, |b| b.display),
            };
            let own = props.page_borders.as_ref().filter(|b| b.is_visible());
            let lines = match scope {
                PageBorderScope::Section => PageBorders::patched(own, patch),
                _ => lines.clone(),
            };
            let Some(lines) = lines else {
                return clear_page_borders(&mut props.page_borders);
            };
            props.page_borders = Some(PageBorders {
                display,
                ..lines.at_distances_of(own.or(here))
            });
        })
    }

    /// Issue #865 — number the lines of the sections of `at`
    /// (`<w:lnNumType>`), or stop (`None`). `None` when they already are
    /// like that.
    pub fn try_set_line_numbering_at(
        &self,
        at: impl Into<SectionScope>,
        patch: Option<LineNumberingPatch>,
    ) -> Option<Self> {
        self.try_update_sections_in(&at.into(), |props| {
            props.line_numbering = patch.map(|p| p.applied_to(props.line_numbering));
        })
    }

    /// Issue #865 — keep every paragraph the range reaches out of the line
    /// numbering, or count them again: the paragraph's own
    /// `<w:suppressLineNumbers>`, written only where it says something its
    /// style does not. `None` when they all are like that.
    pub fn try_suppress_line_numbers(
        &self,
        start: crate::LogicalPos,
        end: crate::LogicalPos,
        suppress: bool,
    ) -> Option<Self> {
        self.try_format_range_paragraphs(start, end, |para| {
            if paragraph_suppresses_line_numbers(&para.props) == suppress {
                return;
            }
            let by_style = para.props.suppress_line_numbers == Some(true);
            let element: Option<&[u8]> = match (by_style == suppress, suppress) {
                (true, _) => None,
                (false, true) => Some(b"<w:suppressLineNumbers/>"),
                (false, false) => Some(b"<w:suppressLineNumbers w:val=\"0\"/>"),
            };
            for props in [&mut para.props, &mut para.direct_overrides] {
                replace_in_bag(&mut props.grab_bag, "w:suppressLineNumbers", element);
            }
        })
    }
}

/// `element` as the bag's only `qname` child (`None` = the bag has none).
pub(crate) fn replace_in_bag(bag: &mut Option<Box<GrabBag>>, qname: &str, element: Option<&[u8]>) {
    if let Some(b) = bag.as_deref_mut() {
        b.fragments
            .retain(|f| !std::str::from_utf8(f).is_ok_and(|s| is_element(s.trim_start(), qname)));
    }
    if let Some(element) = element {
        GrabBag::push_into(bag, element.to_vec());
    }
    if bag.as_deref().is_some_and(GrabBag::is_empty) {
        *bag = None;
    }
}

/// No page border. A `<w:pgBorders>` that paints nothing already says so and
/// keeps its bytes.
fn clear_page_borders(borders: &mut Option<PageBorders>) {
    if borders.as_ref().is_some_and(PageBorders::is_visible) {
        *borders = None;
    }
}

/// `<w:lnNumType w:restart>`.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineNumberRestart {
    /// `newPage` (the schema default): numbering restarts on every page.
    #[default]
    NewPage,
    /// `newSection`: restarts at the section's start.
    NewSection,
    /// `continuous`: carries on from the previous section.
    Continuous,
}

/// `<w:lnNumType>` — one section's line numbering. Present only when
/// the element is and `w:countBy` ≥ 1 (Word shows no numbers without
/// it).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Default)]
#[serde(default)]
pub struct LineNumbering {
    /// `w:countBy` — only multiples of this are shown (every line is
    /// still counted).
    pub count_by: u32,
    /// `w:start` as written. Word's attribute is zero-based: its "Start
    /// at: N" dialog writes `N - 1`, so a (re)started count shows
    /// `start + 1` first ([`Self::first_number`]).
    pub start: u32,
    /// `w:distance` in points (`None` = automatic, 0.25 in).
    pub distance_pt: Option<f32>,
    pub restart: LineNumberRestart,
}

/// Issue #865 — what one line-numbering command sets; `None` keeps what the
/// section has (a section without numbers: every line, from 1, at the
/// automatic distance, restarting on every page).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LineNumberingPatch {
    pub restart: Option<LineNumberRestart>,
    pub count_by: Option<u32>,
    /// The first number shown (Word's "Start at").
    pub start_at: Option<u32>,
    /// Points between the numbers and the text; `0` = automatic.
    pub distance_pt: Option<f32>,
}

impl LineNumberingPatch {
    fn applied_to(self, current: Option<LineNumbering>) -> LineNumbering {
        let now = current.unwrap_or(LineNumbering {
            count_by: 1,
            ..Default::default()
        });
        LineNumbering {
            count_by: self.count_by.unwrap_or(now.count_by),
            start: self.start_at.map_or(now.start, |n| n.saturating_sub(1)),
            distance_pt: self
                .distance_pt
                .map_or(now.distance_pt, |d| (d > 0.0).then_some(d)),
            restart: self.restart.unwrap_or(now.restart),
        }
    }
}

impl LineNumbering {
    /// The largest `w:countBy` / first number Word's dialog takes.
    pub const MAX_COUNT_BY: u32 = 100;
    pub const MAX_START_AT: u32 = 32_767;

    /// The automatic `w:distance` Word uses when the attribute is absent
    /// (0.25 in).
    pub const AUTO_DISTANCE_PT: f32 = 18.0;

    pub fn distance(&self) -> f32 {
        self.distance_pt.unwrap_or(Self::AUTO_DISTANCE_PT)
    }

    /// The first number a (re)started count shows.
    pub fn first_number(&self) -> u32 {
        self.start.saturating_add(1)
    }
}

/// `<w:framePr w:dropCap>`.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropCapKind {
    /// `drop` — inside the text column, the following lines indented
    /// around it.
    Drop,
    /// `margin` — hangs in the margin left of the text column.
    Margin,
}

/// A drop-cap frame: the paragraph holding it is laid out as a float
/// `lines` line pitches tall, anchored to the next paragraph.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DropCap {
    pub kind: DropCapKind,
    /// `w:lines` (default 3, clamped 1..=10 like Word's dialog).
    pub lines: u8,
    /// `w:hSpace` in points: the gap between the cap and the text.
    pub h_space_pt: f32,
}

/// Value of attribute `name` in the start tag that opens `xml`
/// (`name="…"` or `name='…'`) — the plain ASCII values these attributes
/// take need no unescaping.
pub(crate) fn attr_in_tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let end = xml.find('>')?;
    let tag = &xml[..end];
    let mut from = 0;
    while let Some(i) = tag[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        let before_ok = at > 0 && tag.as_bytes()[at - 1].is_ascii_whitespace();
        let rest = tag[from..].trim_start();
        if !before_ok || !rest.starts_with('=') {
            continue;
        }
        let rest = rest[1..].trim_start();
        let quote = rest.chars().next()?;
        if quote != '"' && quote != '\'' {
            return None;
        }
        let body = &rest[1..];
        let close = body.find(quote)?;
        return Some(&body[..close]);
    }
    None
}

fn on_off(v: Option<&str>) -> bool {
    !matches!(v.map(str::trim), Some("0" | "false" | "off"))
}

/// `true` when `frag` is an element named `qname` (start tag or empty).
fn is_element(frag: &str, qname: &str) -> bool {
    frag.strip_prefix('<')
        .and_then(|s| s.strip_prefix(qname))
        .and_then(|s| s.chars().next())
        .is_some_and(|c| c == '/' || c == '>' || c.is_ascii_whitespace())
}

/// The `<w:framePr>` drop cap a paragraph's `<w:pPr>` grab bag carries,
/// if any (`w:dropCap="drop" | "margin"`; `none` and absent mean no
/// drop cap).
pub fn drop_cap_from_bag(bag: &Option<Box<GrabBag>>) -> Option<DropCap> {
    for frag in GrabBag::fragments_of(bag) {
        let Ok(s) = std::str::from_utf8(frag) else {
            continue;
        };
        let s = s.trim_start();
        if !is_element(s, "w:framePr") {
            continue;
        }
        let kind = match attr_in_tag(s, "w:dropCap").map(str::trim) {
            Some("drop") => DropCapKind::Drop,
            Some("margin") => DropCapKind::Margin,
            _ => return None,
        };
        let lines = attr_in_tag(s, "w:lines")
            .and_then(|v| v.trim().parse::<u32>().ok())
            .unwrap_or(3)
            .clamp(1, 10) as u8;
        let h_space_pt = attr_in_tag(s, "w:hSpace")
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .map_or(0.0, |tw| (tw / 20.0).clamp(0.0, 1584.0));
        return Some(DropCap {
            kind,
            lines,
            h_space_pt,
        });
    }
    None
}

/// `true` when a paragraph's `<w:pPr>` grab bag carries an ON
/// `<w:suppressLineNumbers>`.
pub fn suppresses_line_numbers(bag: &Option<Box<GrabBag>>) -> bool {
    suppress_line_numbers_in_bag(bag) == Some(true)
}

/// What a paragraph's own `<w:pPr>` grab bag says about
/// `<w:suppressLineNumbers>`: `Some(on)` for an explicit element (its
/// `w:val` honoured), `None` when it is absent.
fn suppress_line_numbers_in_bag(bag: &Option<Box<GrabBag>>) -> Option<bool> {
    GrabBag::fragments_of(bag).iter().find_map(|frag| {
        let s = std::str::from_utf8(frag).ok()?.trim_start();
        is_element(s, "w:suppressLineNumbers").then(|| on_off(attr_in_tag(s, "w:val")))
    })
}

/// Issue #487 — whether a paragraph's RESOLVED properties keep it out
/// of the line numbering: the paragraph's own `<w:suppressLineNumbers>`
/// (the grab-bag element, a `w:val="0"` switching it off) wins, else the
/// style cascade's value (`ParaProperties::suppress_line_numbers`, the
/// `basedOn` chain folded) — the same precedence as every other pPr
/// toggle.
pub fn paragraph_suppresses_line_numbers(props: &crate::ParaProperties) -> bool {
    suppress_line_numbers_in_bag(&props.grab_bag)
        .unwrap_or_else(|| props.suppress_line_numbers == Some(true))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bag(frags: &[&str]) -> Option<Box<GrabBag>> {
        let mut b = None;
        for f in frags {
            GrabBag::push_into(&mut b, f.as_bytes().to_vec());
        }
        b
    }

    #[test]
    fn drop_cap_reads_kind_lines_and_hspace() {
        let b = bag(&[
            r#"<w:framePr w:dropCap="drop" w:lines="2" w:wrap="around" w:vAnchor="text" w:hAnchor="text" w:hSpace="144"/>"#,
        ]);
        assert_eq!(
            drop_cap_from_bag(&b),
            Some(DropCap {
                kind: DropCapKind::Drop,
                lines: 2,
                h_space_pt: 7.2
            })
        );
        let m = bag(&[r#"<w:framePr w:dropCap="margin"/>"#]);
        assert_eq!(
            drop_cap_from_bag(&m).map(|d| (d.kind, d.lines)),
            Some((DropCapKind::Margin, 3))
        );
        assert_eq!(
            drop_cap_from_bag(&bag(&[r#"<w:framePr w:w="2000"/>"#])),
            None
        );
        assert_eq!(
            drop_cap_from_bag(&bag(&[r#"<w:framePr w:dropCap="none"/>"#])),
            None
        );
    }

    #[test]
    fn style_cascade_value_applies_unless_the_paragraph_overrides_it() {
        let mut props = crate::ParaProperties {
            suppress_line_numbers: Some(true),
            ..Default::default()
        };
        assert!(paragraph_suppresses_line_numbers(&props));
        /* A direct `w:val="0"` beats the style's ON. */
        props.grab_bag = bag(&[r#"<w:suppressLineNumbers w:val="0"/>"#]);
        assert!(!paragraph_suppresses_line_numbers(&props));
        /* A direct ON with no style value. */
        let direct = crate::ParaProperties {
            grab_bag: bag(&["<w:suppressLineNumbers/>"]),
            ..Default::default()
        };
        assert!(paragraph_suppresses_line_numbers(&direct));
        assert!(!paragraph_suppresses_line_numbers(&Default::default()));
    }

    #[test]
    fn suppress_line_numbers_honours_val() {
        assert!(suppresses_line_numbers(&bag(&["<w:suppressLineNumbers/>"])));
        assert!(!suppresses_line_numbers(&bag(&[
            r#"<w:suppressLineNumbers w:val="0"/>"#
        ])));
        assert!(!suppresses_line_numbers(&bag(&["<w:keepNext/>"])));
    }

    #[test]
    fn page_border_display_rules() {
        let mut b = PageBorders::default();
        assert!(b.shows_on(0) && b.shows_on(3));
        b.display = PageBorderDisplay::FirstPage;
        assert!(b.shows_on(0) && !b.shows_on(1));
        b.display = PageBorderDisplay::NotFirstPage;
        assert!(!b.shows_on(0) && b.shows_on(1));
    }
}
