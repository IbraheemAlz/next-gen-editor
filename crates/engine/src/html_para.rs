//! A paragraph of pasted HTML or of a `.html` file: what the block elements
//! around it make of it ([`ParaLook`]), and its text while it is read
//! ([`Para`]).

use crate::bookmarks::BookmarkEnd;
use crate::clearing_break::BreakClear;
use crate::html::{HtmlTarget, NO_DIRECTION, css_background_color};
use crate::html_control::LineControls;
use crate::html_css::{declarations, value_of};
use crate::html_list_read::{ItemTag, ListTag};
use crate::html_para_look::{Declared, Origin};
use crate::html_reader::Look;
use crate::html_ruby::{NewGuides, OpenRuby};
use crate::html_run::{Css, settle};
use crate::html_tags::{attr, raw_attr};
use crate::html_text::{Ending, LINE_BREAK, LineText};
use crate::text_input::OBJECT_SENTINEL;
use crate::{
    Alignment, CommentAnchor, Field, FieldSource, FieldSpan, Hyperlink, InlineObject,
    ParaProperties, Paragraph, SectionProps, SpanStyle, StyleRun, TextDirection,
};
use std::rc::Rc;
use text_pipeline::{ShapingDirection, first_strong_direction};

/// What the markup says about the direction of a paragraph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dir {
    To(TextDirection),
    /// `dir="auto"` (issue #398): that of its own first strong character,
    /// whatever the elements around it say.
    Auto,
    /// None: our clipboard's word for a paragraph that says nothing itself
    /// ([`NO_DIRECTION`]).
    Unsaid,
}

impl Dir {
    /// The one direction it is, whatever the text.
    pub(crate) fn fixed(self) -> Option<TextDirection> {
        match self {
            Dir::To(d) => Some(d),
            Dir::Auto | Dir::Unsaid => None,
        }
    }
}

/// The direction of the first strong character of `text`.
fn first_strong(text: &str) -> Option<TextDirection> {
    first_strong_direction(text).map(|d| match d {
        ShapingDirection::Rtl => TextDirection::Rtl,
        ShapingDirection::Ltr => TextDirection::Ltr,
    })
}

/// What the open block elements declare for a paragraph in them; the
/// innermost one that says something wins.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ParaLook {
    /// `dir` / CSS `direction` (issue #339).
    pub dir: Option<Dir>,
    /// Issue #714 — CSS `text-align`, or the legacy `align` attribute.
    pub align: Option<CssAlign>,
    /// Issue #714 — `data-nge-style`.
    pub style: Option<PStyle>,
    /// A heading element's `HeadingN`, where the style is not known.
    pub heading: Option<Rc<str>>,
    /// Issue #749 — a Word list paragraph (`mso-list:l0 level2 lfo1`).
    pub mso_list: Option<MsoList>,
    /// What stands behind its text from margin to margin.
    pub shade: Option<[u8; 4]>,
    /// Where a table in it goes: `<div align="center">` moves one, CSS
    /// `text-align` only its text.
    pub tables: Option<CssAlign>,
    /// Issue #1085 — how far in it stands, its gaps, lines and tab stops.
    pub declared: Declared,
}

/// Issue #1085 — the paragraph style a copy of ours names: its id there, and
/// the name it goes by in every document.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PStyle {
    pub id: Rc<str>,
    pub name: Option<Rc<str>>,
}

impl ParaLook {
    /// The paragraphs in the block element `name` (its tag `body`, its
    /// declarations `css`).
    pub(crate) fn enter(&mut self, name: &str, body: &str, css: &str, origin: Origin) {
        self.declared.enter(name, body, css, origin);
        if raw_attr(body, NO_DIRECTION).is_some() {
            self.dir = Some(Dir::Unsaid);
        } else if let Some(dir) = declared_direction(body, css) {
            self.dir = Some(dir);
        }
        /* A header cell is centred where nothing around it says better. */
        if name == "center" || (name == "th" && self.align.is_none()) {
            self.align = Some(CssAlign::Center);
        }
        if let Some(align) = declared_alignment(body, css) {
            self.align = Some(align);
        }
        if name == "center" {
            self.tables = Some(CssAlign::Center);
        } else if let Some(side) = attr(body, "align").and_then(|v| CssAlign::parse(&v)) {
            self.tables = Some(side);
        }
        let heading = match name.as_bytes() {
            [b'h', d @ b'1'..=b'6'] => Some(format!("Heading{}", char::from(*d))),
            _ => None,
        };
        let style = attr(body, "data-nge-style").filter(|s| !s.is_empty());
        if style.is_some() || heading.is_some() {
            self.style = style.map(|id| PStyle {
                id: id.into(),
                name: attr(body, STYLE_NAME).map(|name| name.into()),
            });
            self.heading = heading.map(Into::into);
        }
        if let Some(list) = declared_mso_list(css) {
            self.mso_list = Some(list);
        }
        /* The page's own background is the page's. */
        if !matches!(name, "html" | "body")
            && let Some(shade) = declared_background(css)
        {
            self.shade = (shade != [255; 4]).then_some(shade);
        }
    }

    /// Into a table: the cells begin their paragraphs over, in the direction
    /// of what is around the table (as the text, [`crate::html_run`]).
    pub(crate) fn enter_table(&self) -> Self {
        ParaLook {
            dir: self.dir,
            ..ParaLook::default()
        }
    }
}

/// The name of the style beside its id (`data-nge-style`), where the id does
/// not say it.
pub(crate) const STYLE_NAME: &str = "data-nge-style-name";

/// The colour an element's background is painted in; `None`: it says nothing
/// or paints nothing.
pub(crate) fn declared_background(css: &str) -> Option<[u8; 4]> {
    declarations(css)
        .filter(|(name, _)| matches!(name.as_ref(), "background" | "background-color"))
        .map(|(_, v)| css_background_color(v))
        .last()
        .flatten()
}

/// The base direction a start tag declares: `dir="rtl|ltr|auto"` (any case),
/// else a CSS `direction: rtl|ltr` declaration; `None` declares nothing.
pub(crate) fn declared_direction(body: &str, css: &str) -> Option<Dir> {
    let parse = |v: &str| match v.trim().to_ascii_lowercase().as_str() {
        "rtl" => Some(Dir::To(TextDirection::Rtl)),
        "ltr" => Some(Dir::To(TextDirection::Ltr)),
        "auto" => Some(Dir::Auto),
        _ => None,
    };
    attr(body, "dir")
        .and_then(|v| parse(&v))
        .or_else(|| value_of(css, "direction").and_then(parse))
}

/// A CSS `text-align` value: logical (`start` / `end`), physical (`left`
/// / `right`, resolved against the paragraph's direction) or neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CssAlign {
    Start,
    End,
    Left,
    Right,
    Center,
    Justify,
    /// Issue #1271 — justified in another way ([`push_alignment`]).
    Filled(Alignment),
}

/// `a` as CSS. Issue #1271 — CSS has one `justify`; in which way the lines are
/// filled stands beside it in the words Word writes into its HTML
/// (`text-kashida` is the part of a line it keeps for the strokes).
pub(crate) fn push_alignment(css: &mut Css, a: Alignment) {
    let (align, by) = match a {
        Alignment::Start => ("start", None),
        Alignment::End => ("end", None),
        Alignment::Center => ("center", None),
        Alignment::Justify => ("justify", None),
        Alignment::Distribute => ("justify", Some(("distribute-all-lines", None))),
        Alignment::LowKashida => ("justify", Some(("kashida", Some("0%")))),
        Alignment::MediumKashida => ("justify", Some(("kashida", Some("10%")))),
        Alignment::HighKashida => ("justify", Some(("kashida", Some("20%")))),
    };
    css.push("text-align", align);
    let Some((by, kashida)) = by else { return };
    css.push("text-justify", by);
    match kashida {
        Some(part) => css.push("text-kashida", part),
        /* What a browser goes by. */
        None => css.push("text-align-last", "justify"),
    }
}

/// How the lines of justified text are filled that declares `css`
/// ([`push_alignment`]).
fn filled(css: &str) -> CssAlign {
    let says =
        |name, value: &str| value_of(css, name).is_some_and(|v| v.eq_ignore_ascii_case(value));
    if says("text-justify", "distribute-all-lines") || says("text-align-last", "justify") {
        return CssAlign::Filled(Alignment::Distribute);
    }
    if !says("text-justify", "kashida") {
        return CssAlign::Justify;
    }
    let part =
        value_of(css, "text-kashida").and_then(|v| v.trim_end_matches('%').trim().parse().ok());
    CssAlign::Filled(match part.unwrap_or(0.0_f32) {
        part if part >= 20.0 => Alignment::HighKashida,
        part if part > 0.0 => Alignment::MediumKashida,
        _ => Alignment::LowKashida,
    })
}

impl CssAlign {
    pub(crate) fn parse(v: &str) -> Option<Self> {
        match v.trim().to_ascii_lowercase().as_str() {
            "start" => Some(CssAlign::Start),
            "end" => Some(CssAlign::End),
            "left" | "-webkit-left" => Some(CssAlign::Left),
            "right" | "-webkit-right" => Some(CssAlign::Right),
            "center" | "middle" | "-webkit-center" => Some(CssAlign::Center),
            "justify" => Some(CssAlign::Justify),
            _ => None,
        }
    }
}

/// The alignment a start tag declares: CSS `text-align`, else the legacy
/// `align` attribute (`<p align=center>`, Word's clipboard HTML).
fn declared_alignment(body: &str, css: &str) -> Option<CssAlign> {
    let align = value_of(css, "text-align")
        .and_then(CssAlign::parse)
        .or_else(|| attr(body, "align").and_then(|v| CssAlign::parse(&v)))?;
    Some(match align {
        CssAlign::Justify => filled(css),
        align => align,
    })
}

/// Issue #749 — Word's list membership of a paragraph in its clipboard /
/// "Save as Web Page" HTML: `mso-list: l<list> level<level> lfo<lfo>`.
/// Word writes no `<ul>` / `<ol>`: every item is a `<p class=MsoListParagraph…>`,
/// its kind is declared per level in the `<style>` sheet (`@list l0:level1
/// { mso-level-number-format: bullet; … }`, [`crate::html_list_level`])
/// and `lfo` names the list instance (a restarted list is another `lfo`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MsoList {
    pub list: u32,
    /// 1-based, as Word writes it.
    pub level: u8,
    pub lfo: u32,
}

/// The [`MsoList`] a CSS declaration list declares, or `None` (no
/// `mso-list`, or `mso-list: none` / `Ignore` / `skip`).
fn declared_mso_list(css: &str) -> Option<MsoList> {
    let mut list = None;
    let mut level = 1u8;
    let mut lfo = 0u32;
    for tok in value_of(css, "mso-list")?.split_ascii_whitespace() {
        let tok = tok.to_ascii_lowercase();
        let number = |prefix: &str| tok.strip_prefix(prefix).and_then(|n| n.parse::<u32>().ok());
        if let Some(n) = number("level") {
            level = n.clamp(1, 9) as u8;
        } else if let Some(n) = number("lfo") {
            lfo = n;
        } else if let Some(n) = number("l") {
            list = Some(n);
        }
    }
    Some(MsoList {
        list: list?,
        level,
        lfo,
    })
}

/// Issue #749 — `true` for a CSS declaration list holding
/// `mso-list: Ignore`: Word's list marker text (`·`, `1.`, `o` + padding)
/// for applications that do not draw list markers. The engine draws the
/// marker from the numbering, so that text is dropped.
pub(crate) fn declares_mso_list_ignore(css: &str) -> bool {
    value_of(css, "mso-list").is_some_and(|v| v.eq_ignore_ascii_case("ignore"))
}

/// Make `p` what the elements around it declare: its direction (issue #339 —
/// an explicit, DIRECT direction, so `ApplyStyle` keeps it, issue #218, and
/// the `.docx` writer emits `<w:bidi>`), and, issue #714, its alignment
/// (direct), its paragraph style, and — inside the list `item` — its list
/// membership ([`HtmlTarget::place_in_item`]); issue #1085, everything else it
/// looks like ([`Declared::direct`]). The target's style cascade then
/// re-derives the resolved properties ([`HtmlTarget::cascade`]).
///
/// `styled`: the table around it, if there is one, gives it here what it gave
/// it where it was copied.
pub(crate) fn finish_paragraph(
    p: &mut Paragraph,
    look: &ParaLook,
    styled: bool,
    item: Option<(&mut ListTag, &mut ItemTag)>,
    target: &mut HtmlTarget<'_>,
) {
    let declared = match look.dir {
        Some(Dir::Auto) => first_strong(&p.text),
        said => said.and_then(Dir::fixed),
    };
    let known = look.style.as_ref().and_then(|s| target.paragraph_style(s));
    /* Its own style and its table's say the rest here as they did there. */
    let styled = styled && known.is_some() == look.style.is_some();
    let by_style = known.is_some() && look.declared.is_listed_by_style();
    let ours = look.declared.is_own();
    p.style_id = known.or_else(|| {
        let heading = look.heading.as_ref().filter(|_| !ours || !styled)?;
        target.paragraph_style(&PStyle {
            id: Rc::clone(heading),
            name: None,
        })
    });
    if let Some(d) = declared {
        p.direct_overrides.direction = Some(d);
    }
    /* Google Docs writes `right` on an Arabic paragraph without a direction. */
    let rtl = declared.or_else(|| first_strong(&p.text)) == Some(TextDirection::Rtl);
    let in_list = item.is_some() || look.mso_list.is_some();
    let given = target.given_to(p);
    let own = look.declared.direct(rtl, (styled, in_list), &given);
    p.direct_overrides = std::mem::take(&mut p.direct_overrides).merged_with(own);
    /* What the style gave is in our CSS as well. */
    let all = !(ours && styled);
    if let Some(align) = look.align.filter(|_| all) {
        let a = match align {
            CssAlign::Start => Alignment::Start,
            CssAlign::End => Alignment::End,
            CssAlign::Center => Alignment::Center,
            CssAlign::Justify => Alignment::Justify,
            CssAlign::Filled(a) => a,
            CssAlign::Left if rtl => Alignment::End,
            CssAlign::Left => Alignment::Start,
            CssAlign::Right if rtl => Alignment::Start,
            CssAlign::Right => Alignment::End,
        };
        p.direct_overrides.alignment = Some(a);
    }
    if let Some(shade) = look.shade.filter(|_| all) {
        p.direct_overrides.shading = Some(shade);
    }
    p.props = p.direct_overrides.clone();
    if let Some(item) = item {
        target.place_in_item(p, item, by_style);
        return;
    }
    if by_style {
        let list = target.list_of_style(p);
        target.cascade(p, list);
        return;
    }
    let word = look.mso_list.map(|mso| target.word_item(mso));
    let list = word.and_then(|want| target.list_item(&want, None, p));
    target.cascade(p, list);
}

/// How many ends of bookmarks a paragraph is given.
const MAX_BOOKMARK_ENDS: usize = 4096;

/// A paragraph while its text is read.
#[derive(Default)]
pub(crate) struct Para {
    pub line: LineText,
    pub text: String,
    /// The looks of the text, each from its start to the next.
    runs: Vec<(usize, Rc<Look>)>,
    objects: Vec<InlineObject>,
    links: Vec<Hyperlink>,
    fields: Vec<Field>,
    /// Issue #1035 — the ends of bookmarks.
    marks: Vec<(usize, BookmarkEnd)>,
    /// Issue #1088 — the content controls in it, and the guides over its words
    /// (issue #1189), with those that are not ours.
    pub controls: LineControls,
    guides: NewGuides,
    /// The look of its `<o:p>`: Word writes the paragraph's mark as one.
    pub mark: Option<Rc<Look>>,
    /// The look of its last line break, the only thing a blank line has.
    blank: Option<Rc<Look>>,
    /// Issue #1352 — the line breaks that clear a side of the page.
    clears: Vec<(usize, BreakClear)>,
    /// Issue #1277 — the ends of comments' texts.
    comments: Vec<(usize, CommentAnchor)>,
    /// Issue #1207 — the section that ends with it.
    pub section_end: Option<Box<SectionProps>>,
    /// White space in its `<o:p>`: the line of an empty paragraph, unless
    /// something follows in the paragraph.
    held: Option<(String, Rc<Look>)>,
}

impl Para {
    /// One end of a bookmark stands here.
    pub(crate) fn push_bookmark_end(&mut self, end: BookmarkEnd) {
        if self.marks.len() < MAX_BOOKMARK_ENDS {
            self.marks.push((self.text.len(), end));
        }
    }

    /// `raw`, text of the markup, in `look`.
    pub(crate) fn push_text(&mut self, raw: &str, look: &Rc<Look>) {
        if raw.contains(|c: char| !c.is_ascii_whitespace()) {
            self.release();
        }
        let start = self.line.read(raw, look.white, &mut self.text);
        self.dress(start, look);
    }

    /// `blank`, white space in an `<o:p>`.
    pub(crate) fn hold(&mut self, blank: &str, look: &Rc<Look>) {
        self.line.blank();
        self.held
            .get_or_insert_with(|| (String::new(), Rc::clone(look)))
            .0
            .push_str(blank);
    }

    /// Something follows: it was text.
    fn release(&mut self) {
        if let Some((blank, look)) = self.held.take() {
            let start = self.line.read(&blank, look.white, &mut self.text);
            self.dress(start, &look);
        }
    }

    /// A character the markup has no text for: a tab.
    pub(crate) fn push_char(&mut self, c: char, look: &Rc<Look>) {
        self.release();
        let start = self.text.len();
        self.line.ink(&mut self.text);
        self.text.push(c);
        self.dress(start, look);
    }

    /// A `<br>` of `kind`, which clears what `clear` says.
    pub(crate) fn push_break(&mut self, kind: char, clear: Option<BreakClear>, look: &Rc<Look>) {
        self.release();
        let start = self.line.line_break(kind, &mut self.text);
        self.clears.extend(clear.map(|clear| (start, clear)));
        self.dress(start, look);
        self.blank = Some(Rc::clone(look));
    }

    /// The text of `comment` begins or ends here.
    pub(crate) fn push_comment(&mut self, comment: CommentAnchor) {
        self.comments.push((self.text.len(), comment));
    }

    /// Issue #1189 — `small` stands over what `ruby` holds since its last one.
    /// `false`: there is nothing it can stand over.
    pub(crate) fn put_guide(&mut self, ruby: &mut OpenRuby, small: &str) -> bool {
        self.guides.put(ruby, small, &self.text, &mut self.controls)
    }

    /// An object in the text, its anchor in `look`.
    pub(crate) fn push_object(&mut self, mut object: InlineObject, look: &Rc<Look>) {
        self.release();
        let start = self.text.len();
        self.line.ink(&mut self.text);
        object.at = self.text.len() as u32;
        self.text.push(OBJECT_SENTINEL);
        self.objects.push(object);
        self.dress(start, look);
    }

    /// A field whose result is `start..end` of the text so far.
    pub(crate) fn push_field(
        &mut self,
        (start, end): (usize, usize),
        instruction: String,
        span: Option<FieldSpan>,
        source: Option<Box<FieldSource>>,
    ) {
        self.fields.push(Field {
            start: start as u32,
            end: end as u32,
            instruction,
            span,
            source,
        });
    }

    /// `text[start..]` is new, in `look`; what was there is gone.
    fn dress(&mut self, start: usize, look: &Rc<Look>) {
        while self.runs.last().is_some_and(|(at, _)| *at >= start) {
            self.runs.pop();
        }
        for link in self.links.iter_mut().rev() {
            if link.end as usize <= start {
                break;
            }
            link.end = start as u32;
        }
        if start == self.text.len() {
            return;
        }
        if !matches!(self.runs.last(), Some((_, last)) if Rc::ptr_eq(last, look)) {
            self.runs.push((start, Rc::clone(look)));
        }
        /* Issue #714 — a link covers its text and its pictures; adjacent
        pieces of one link (a style change inside it, a picture in it) are
        one. */
        let Some(to) = &look.link else {
            return;
        };
        let (start, end) = (start as u32, self.text.len() as u32);
        match self.links.last_mut() {
            Some(l) if l.end == start && l.target == to.target => l.end = end,
            _ => self.links.push(Hyperlink {
                start,
                end,
                ..Hyperlink::with_tip(&to.target, to.tip.as_deref())
            }),
        }
    }

    /// The paragraph, its text finished; `None`: there was only white space
    /// between two elements. `block` is what the block element around it
    /// makes of its text, `styled` as for [`finish_paragraph`], `cells` as for
    /// [`settle`], `item` the list item it is in, `space` learns whether a
    /// space the page does not show stood at its end.
    pub(crate) fn finish(
        mut self,
        block: &Look,
        (para, styled, cells): (&ParaLook, bool, &[SpanStyle]),
        item: Option<(&mut ListTag, &mut ItemTag)>,
        target: &mut HtmlTarget<'_>,
        space: &mut bool,
    ) -> Option<Paragraph> {
        *space = self.line.finish(&mut self.text)? == Ending::Space;
        let len = self.text.len();
        let mut spans: Vec<StyleRun> = Vec::new();
        for (i, (start, look)) in self.runs.iter().enumerate() {
            let end = self.runs.get(i + 1).map_or(len, |next| next.0).min(len);
            let style = look.style(target);
            if *start >= end || style == SpanStyle::default() {
                continue;
            }
            match spans.last_mut() {
                Some(last) if last.end as usize == *start && last.style == style => {
                    last.end = end as u32;
                }
                _ => spans.push(StyleRun {
                    start: *start as u32,
                    end: end as u32,
                    style,
                }),
            }
        }
        let mut links = self.links;
        for link in &mut links {
            link.end = link.end.min(len as u32);
        }
        links.retain(|l| l.start < l.end);
        /* A line break can have taken the space a field began behind. */
        let mut fields = self.fields;
        for field in &mut fields {
            field.start = crate::snap_offset(&self.text, field.start);
            field.end = crate::snap_offset(&self.text, field.end).max(field.start);
        }
        let source_markup = self.controls.finish(&self.text);
        let mut p = Paragraph {
            text: self.text,
            spans,
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            /* HTML paste creates fresh paragraphs; never inherits source. */
            dirty: false,
            source_xml: None,
            inline_objects: self.objects,
            hyperlinks: links,
            revisions: Vec::new(),
            fields,
            style_id: None,
            direct_overrides: ParaProperties::default(),
            section_end: self.section_end,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        };
        let marks = self.marks.into_iter();
        p.put_bookmark_ends(marks.map(|(at, end)| (at as u32, end)).collect());
        let mut mark = match self.mark.or(self.blank.filter(|_| p.text.is_empty())) {
            Some(look) => look.style(target),
            None => implied_mark(&p),
        };
        if block.hides {
            mark.vanish = Some(true);
        }
        finish_paragraph(&mut p, para, styled, item, target);
        if !self.clears.is_empty() {
            let direction = p.props.direction.or_else(|| first_strong(&p.text));
            let rtl = direction == Some(TextDirection::Rtl);
            for (at, clear) in self.clears {
                /* The last one can have been the end of its line only. */
                if (p.text.get(at..)).is_some_and(|rest| rest.starts_with(LINE_BREAK)) {
                    p.add_marker(clear.on_page(rtl).marker(at as u32));
                }
            }
        }
        for (at, comment) in self.comments {
            p.name_comment(at.min(p.text.len()) as u32, comment);
        }
        /* What is off where the paragraph's style has it off says nothing. */
        for run in &mut p.spans {
            let named = run.style.char_style.clone();
            settle(&mut run.style, cells, || {
                target.text_base(p.style_id.as_deref(), named.as_deref())
            });
        }
        p.spans.retain(|run| run.style != SpanStyle::default());
        let style = p.style_id.clone();
        let base = |character: Option<&str>| target.text_base(style.as_deref(), character);
        self.guides.finish(&mut p, base);
        settle(&mut mark, cells, || base(None));
        if mark != SpanStyle::default() {
            p.mark_style = Some(Box::new(mark));
        }
        Some(p)
    }
}

/// The look of a paragraph's mark when the markup does not say it: as tall
/// as the text it ends, so its line is no taller for it. The writer spells
/// every other mark.
pub(crate) fn implied_mark(p: &Paragraph) -> SpanStyle {
    let last = p
        .spans
        .last()
        .filter(|run| run.end as usize == p.text.len() && !p.text.ends_with(OBJECT_SENTINEL));
    last.map_or_else(SpanStyle::default, |run| SpanStyle {
        font_size: run.style.font_size,
        font_size_cs: run.style.font_size_cs,
        font_family: run.style.font_family.clone(),
        font_family_cs: run.style.font_family_cs.clone(),
        ..SpanStyle::default()
    })
}
