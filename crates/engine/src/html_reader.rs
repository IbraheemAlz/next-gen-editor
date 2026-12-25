//! The reader of pasted HTML and of a `.html` file: markup to blocks, in one
//! pass over it.
//!
//! It keeps the elements that are open ([`Open`]) the way a browser's parser
//! does, as far as a document cares: an end tag nobody wrote is implied, `<b>`
//! and its kind go on behind a block that ended too early, what is deeper than
//! any page is ([`MAX_OPEN`]) belongs to its parent. Every element carries
//! what the text in it looks like ([`Look`]) and what a paragraph in it is
//! ([`ParaLook`]), so a piece of text costs no walk over the elements around
//! it (issue #654). A table's cells are documents of their own, built by
//! [`TableBuild`].
//!
//! The markup is untrusted: what is open, how far an end tag looks for its
//! start tag and how deep tables nest is bounded, and nothing is read twice.

use crate::clearing_break::BreakClear;
use crate::control_copy::stand_around;
use crate::html::{
    COPIED_MARK, HtmlTarget, LINK_TARGET, extract_attr, find_ci, parse_img, safe_link_target,
};
use crate::html_bookmark;
use crate::html_cell_text::{self, GivenBy};
use crate::html_char_style::CharStyleSpan;
use crate::html_control::HeldControl;
use crate::html_css::Sheet;
use crate::html_field::{FieldPart, OpenField, declared_code, declared_lock, field_parts};
use crate::html_grid::TableBuild;
use crate::html_hidden::{Hiding, hides};
use crate::html_list_read::{ListElement, innermost_item, innermost_list, is_list_element};
use crate::html_note::{self, NoteTexts};
use crate::html_para::{Dir, Para, ParaLook, declared_direction, declares_mso_list_ignore};
use crate::html_para_look::Origin;
use crate::html_ruby::{self, OpenRuby};
use crate::html_run::RunLook;
use crate::html_tags::{Markup, Tag, attr, decode_entities, markup_at, raw_attr, skip_past_close};
use crate::html_text::{
    LINE_BREAK, NBSP, WhiteSpace, break_char, declared_tabs, declared_white_space,
};
use crate::text_input::sanitize_input_text_lossy;
use crate::{
    Block, Field, FieldSource, FieldSpan, InlineKind, InlineObject, NoteKind, SpanStyle,
    TextDirection,
};
use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;

/// Elements open at a time, as browsers have it.
const MAX_OPEN: usize = 512;
/// How many elements an end tag looks back over for its start tag, when it
/// may end one that others were opened in.
const MAX_REACH: usize = 64;
/// How many of these go on behind the block they were opened in.
const MAX_CARRIED: usize = 32;
/// How many bytes of tags and styles one paste may have read again, because
/// its elements overlap: each end tag asks for all that is open in its element
/// ([`Reader::read_again`]). Past it what is open keeps the look it has.
pub(crate) const MAX_READ_AGAIN: usize = 16 << 20;

/// Issue #339 — elements whose content is never document text: metadata
/// and raw-text elements. A whole `.html` file carries a `<head>` (title,
/// `<style>` sheets — Word's clipboard HTML too), so its text must not leak
/// into paragraphs.
const SKIPPED: [&str; 7] = [
    "head", "script", "style", "title", "template", "noscript", "xml",
];

/// Elements a paragraph ends at.
pub(crate) fn is_block(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "body"
            | "caption"
            | "center"
            | "dd"
            | "details"
            | "dialog"
            | "dir"
            | "div"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hgroup"
            | "hr"
            | "html"
            | "legend"
            | "li"
            | "main"
            | "menu"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "summary"
            | "table"
            | "tbody"
            | "td"
            | "tfoot"
            | "th"
            | "thead"
            | "tr"
            | "ul"
    )
}

/// HTML's formatting elements: one a block closed too early, or that was
/// closed inside one, goes on.
fn is_formatting(name: &str) -> bool {
    matches!(
        name,
        "a" | "b"
            | "big"
            | "code"
            | "em"
            | "font"
            | "i"
            | "nobr"
            | "s"
            | "small"
            | "strike"
            | "strong"
            | "tt"
            | "u"
    )
}

/// What of an element's content is the document's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Shows {
    #[default]
    All,
    /// Its line breaks (Word for the web dresses one up for the screen).
    Breaks,
    /// Nothing: it stands for an object, a list marker, a tab.
    Nothing,
}

/// Where an `<a>` goes, and what it says when a pointer rests on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LinkTo {
    pub target: String,
    pub tip: Option<String>,
}

impl LinkTo {
    /// The link of the `<a>` tag `body`; `None`: a place, or an address no
    /// link may have.
    fn read(body: &str) -> Option<Self> {
        let own = attr(body, LINK_TARGET);
        let target = own.or_else(|| attr(body, "href"))?;
        let target = safe_link_target(&target)?.trim_end().to_owned();
        let tip = attr(body, "title")
            .map(|tip| sanitize_input_text_lossy(tip.trim()).into_owned())
            .filter(|tip| !tip.is_empty());
        Some(LinkTo { target, tip })
    }
}

/// What text at one place of the markup is.
#[derive(Clone, Debug, Default)]
pub(crate) struct Look {
    pub run: RunLook,
    pub white: WhiteSpace,
    /// Issue #714 — the link around it.
    pub link: Option<Rc<LinkTo>>,
    /// Issue #801 — text copied in a character style the target knows.
    character: Option<Rc<CharStyleSpan>>,
    /// Issue #981 — Word's hidden text.
    pub hides: bool,
    shows: Shows,
    /// In an `<o:p>`: white space there is the mark of the paragraph.
    mark: bool,
}

impl Look {
    /// The formatting of a run that looks like this in `target`.
    pub(crate) fn style(&self, target: &mut HtmlTarget<'_>) -> SpanStyle {
        let mut s = self.run.style.clone();
        if self.hides {
            s.vanish = Some(true);
        }
        if let Some(style) = &self.character {
            return style.formatting(&s);
        }
        /* The markup leaves the look of its links to the reader. */
        if self.run.plain_link
            && self.link.is_some()
            && let Some(id) = target.character_style("Hyperlink")
        {
            s.char_style = Some(id);
            (s.color, s.underline) = (None, None);
        }
        s
    }

    /// The number of a note of `kind` that stands here: in Word's character
    /// style for one, over the look of the text around it.
    fn of_note_number(&self, kind: NoteKind, target: &mut HtmlTarget<'_>) -> Self {
        let style = target.character_style(kind.mark_style());
        Look {
            character: style.map(|id| Rc::new(CharStyleSpan::over(id))),
            ..self.clone()
        }
    }

    /// An object that takes nothing from the text around it but whether it
    /// can be seen.
    fn bare(&self) -> Self {
        Look {
            link: self.link.clone(),
            hides: self.hides,
            ..Look::default()
        }
    }

    /// The text in the element `name` (its tag `body`, its declarations
    /// `css`).
    fn enter(&mut self, name: &str, body: &str, css: &str, target: &mut HtmlTarget<'_>) {
        let around = self.run.plain_link;
        self.run.enter(name, body, css, is_block(name));
        if name == "a" {
            self.link = LinkTo::read(body).map(Rc::new);
            /* `<a name>` is a place, no link. */
            self.run.plain_link &= self.link.is_some() || around;
        }
        if name == "pre" {
            self.white = WhiteSpace::Keep;
        }
        if let Some(white) = declared_white_space(css) {
            self.white = white;
        }
        self.mark |= name == "o:p";
        self.hides |= hides(body, css) == Hiding::Text;
        if name == "span" {
            if declares_mso_list_ignore(css) {
                self.shows = Shows::Nothing;
            }
            if let Some(style) = CharStyleSpan::open(body, target) {
                self.character = Some(Rc::new(style));
            }
            if let Some(classes) = raw_attr(body, "class") {
                self.enter_classes(classes);
            }
        }
    }

    /// What two editors say with a class name: WebKit's clipboard, and Word
    /// for the web's (whose every element carries an `SCXW…`).
    fn enter_classes(&mut self, classes: &str) {
        let word = classes.contains("SCXW");
        for class in classes.split_ascii_whitespace() {
            match class {
                "Apple-converted-space" => self.white = WhiteSpace::Spaces,
                "EOP" if word => self.mark = true,
                "LineBreakBlob" if word => self.shows = Shows::Breaks,
                "TabLeaderChars" if word => self.shows = Shows::Nothing,
                _ => {}
            }
        }
    }
}

/// An open element.
struct Open<'h> {
    name: Cow<'h, str>,
    body: &'h str,
    look: Rc<Look>,
    para: Rc<ParaLook>,
    /// Issue #888 — what it is of a list.
    list: Option<ListElement>,
    /// An object, or tabs, stands for what is in it.
    replaced: bool,
    /// Issue #1002 — it is the result of this field.
    field: Option<HeldField>,
    /// Issue #1088 — it is what is in this content control.
    control: Option<HeldControl>,
    /// Issue #1189 — a `<ruby>`, and in it an `<rt>` with its text so far.
    ruby: Option<OpenRuby>,
    small: Option<String>,
}

/// A field whose result an element holds.
struct HeldField {
    /// Where the result begins: the paragraph ([`Reader::number`]) and the
    /// place in its text.
    number: u32,
    start: usize,
    code: String,
    source: Option<Box<FieldSource>>,
}

/// The document, or a table cell while it is read: its blocks, and which
/// elements are open in it.
struct Scope<'h> {
    blocks: Vec<Block>,
    /// Where they begin in [`Reader::open`].
    base: usize,
    /// How many there are of a name: an end tag that ends none costs nothing.
    count: HashMap<Cow<'h, str>, usize>,
    look: Rc<Look>,
    para: Rc<ParaLook>,
    /// The fields Word's comments have begun in it.
    fields: Vec<OpenField>,
}

impl Scope<'_> {
    fn new(base: usize, look: Rc<Look>, para: Rc<ParaLook>) -> Self {
        Scope {
            blocks: Vec::new(),
            base,
            count: HashMap::new(),
            look,
            para,
            fields: Vec::new(),
        }
    }

    fn has(&self, name: &str) -> bool {
        self.count.get(name).is_some_and(|n| *n > 0)
    }
}

/// Where the markup comes from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    /// A clipboard: it can begin and end inside a paragraph, and a space at
    /// its edges was copied.
    Fragment,
    /// A whole page, in this direction.
    Page(Option<TextDirection>),
}

/// The blocks of `html`, whose class rules are `sheet`'s, adopted into
/// `target`.
pub(crate) fn read_html(
    html: &str,
    sheet: &Sheet,
    source: Source,
    notes: &NoteTexts<'_>,
    target: &mut HtmlTarget<'_>,
) -> Vec<Block> {
    let para = ParaLook {
        dir: match source {
            Source::Page(Some(dir)) => Some(Dir::To(dir)),
            _ => None,
        },
        ..ParaLook::default()
    };
    let mut reader = Reader {
        html,
        sheet,
        notes,
        target,
        open: Vec::new(),
        scopes: vec![Scope::new(0, Rc::default(), Rc::new(para))],
        tables: Vec::new(),
        cur: Para::default(),
        number: 0,
        behind_block: false,
        ended: false,
        space: false,
        unclosed: Vec::new(),
        styled: 0,
        origin: Origin::of(html),
    };
    reader.cur.line.starts_copy = source == Source::Fragment;
    reader.read();
    let mut blocks = reader.finish();
    if source == Source::Fragment
        && reader.space
        && let Some(Block::Paragraph(p)) = blocks.last_mut()
    {
        let end = p.text.len() as u32;
        p.text.push(' ');
        if let Some(run) = p.spans.last_mut().filter(|run| run.end == end) {
            run.end += 1;
        }
        if let Some(markup) = p.source_markup.as_deref_mut() {
            markup.text_len += 1;
        }
    }
    blocks
}

struct Reader<'h, 'r, 't> {
    html: &'h str,
    sheet: &'r Sheet,
    /// Issue #1086 — the notes at its end.
    notes: &'r NoteTexts<'r>,
    target: &'r mut HtmlTarget<'t>,
    open: Vec<Open<'h>>,
    /// The document, and a cell of each open table that has one open.
    scopes: Vec<Scope<'h>>,
    tables: Vec<TableBuild>,
    /// The paragraph being read, and how many there were before it.
    cur: Para,
    number: u32,
    /// The last thing that happened in this block was the end of another one
    /// in it.
    behind_block: bool,
    /// Behind `<!--EndFragment-->`.
    ended: bool,
    /// The last paragraph ended with a space the page does not show.
    space: bool,
    /// Elements that nothing behind this place closes.
    unclosed: Vec<String>,
    /// Bytes of tags and styles read so far.
    styled: usize,
    origin: Origin,
}

impl<'h> Reader<'h, '_, '_> {
    fn scope(&mut self) -> &mut Scope<'h> {
        let last = self.scopes.len() - 1;
        &mut self.scopes[last]
    }

    fn base(&self) -> usize {
        self.scopes.last().map_or(0, |s| s.base)
    }

    fn look(&self) -> Rc<Look> {
        let open = self.open[self.base()..].last().map(|o| &o.look);
        Rc::clone(open.unwrap_or(&self.scopes[self.scopes.len() - 1].look))
    }

    fn para(&self) -> Rc<ParaLook> {
        let open = self.open[self.base()..].last().map(|o| &o.para);
        Rc::clone(open.unwrap_or(&self.scopes[self.scopes.len() - 1].para))
    }

    /// The innermost block element's look, whatever is open in it.
    fn block_look(&self) -> Rc<Look> {
        let mut inside = self.open[self.base()..].iter().rev();
        let open = inside.find(|o| is_block(&o.name)).map(|o| &o.look);
        Rc::clone(open.unwrap_or(&self.scopes[self.scopes.len() - 1].look))
    }

    fn read(&mut self) {
        let (mut from, mut seek) = (0, 0);
        while let Some(lt) = self.html[seek..].find('<').map(|rel| seek + rel) {
            let Some(markup) = markup_at(self.html, lt) else {
                seek = lt + 1;
                continue;
            };
            self.text(from, lt);
            from = match markup {
                Markup::Cut => return,
                Markup::Comment(body, after) => self.comment(body, after),
                Markup::Declaration(after) => self
                    .stand_in(&self.html[lt + 2..after], after, "<![endif]")
                    .unwrap_or(after),
                Markup::Tag(tag) => {
                    let after = tag.after;
                    self.tag(tag).unwrap_or(after)
                }
            };
            seek = from;
        }
        self.text(from, self.html.len());
    }

    fn finish(&mut self) -> Vec<Block> {
        self.end_paragraph();
        while !self.tables.is_empty() {
            self.close_table();
        }
        std::mem::take(&mut self.scope().blocks)
    }

    /// The text `html[from..to]`.
    fn text(&mut self, from: usize, to: usize) {
        let look = self.look();
        if from == to || self.ended {
            return;
        }
        if look.shows != Shows::All {
            self.small_text(from, to);
            return;
        }
        let decoded = decode_entities(&self.html[from..to]);
        /* Issue #467 — an entity (`&#1;`) or a raw control character in
        pasted / opened markup must not reach the model: repaired, never
        refused (the user cannot retype a decoded entity). */
        let text = sanitize_input_text_lossy(&decoded);
        let blank = |c: char| c == NBSP || c.is_ascii_whitespace();
        if look.mark && text.chars().all(blank) {
            self.cur.hold(&text, &look);
            return;
        }
        self.cur.push_text(&text, &look);
    }

    fn comment(&mut self, body: &str, after: usize) -> usize {
        match body.trim() {
            "StartFragment" if self.cur.line.is_blank() => {
                self.cur = Para::default();
                self.cur.line.starts_copy = true;
            }
            "EndFragment" => self.ended = true,
            _ => {
                if let Some(parts) = field_parts(body).filter(|_| !self.ended) {
                    self.word_field(parts);
                    return after;
                }
                return self.stand_in(body, after, "<!--[endif]").unwrap_or(after);
            }
        }
        after
    }

    /* ---- fields ------------------------------------------------------- */

    /// Issue #1002 — a piece of a field in Word's comments.
    fn word_field(&mut self, parts: Vec<FieldPart>) {
        let place = (self.number, self.cur.text.len());
        for part in parts {
            let open = &mut self.scope().fields;
            match (part, open.last_mut()) {
                (FieldPart::Begin { locked }, _) => open.push(OpenField::begun(locked)),
                (FieldPart::Code(text), Some(field)) if field.result.is_none() => {
                    field.push_code(&text);
                }
                (FieldPart::Separator, Some(field)) => {
                    field.result.get_or_insert(place);
                }
                (FieldPart::End, _) => self.end_word_field(),
                _ => {}
            }
        }
    }

    fn end_word_field(&mut self) {
        let open = &mut self.scope().fields;
        let Some(field) = open.pop() else {
            return;
        };
        if let Some(outer) = open.last_mut().filter(|outer| outer.result.is_none()) {
            /* A part of that one's code, which is more than text then. */
            outer.nested = true;
            return;
        }
        let Some(code) = field.code() else {
            return;
        };
        let end = self.cur.text.len();
        let (number, start) = field.result.unwrap_or((self.number, end));
        let source = FieldSource::of_lock(field.locked);
        if number == self.number {
            self.cur.push_field((start, end), code, None, source);
            return;
        }
        /* Its result has several paragraphs. */
        let head = field.head.and_then(|at| self.scope().blocks.get_mut(at));
        if let Some(Block::Paragraph(p)) = head {
            let start = p.snap_offset(start as u32);
            p.add_outer_head(Field {
                start,
                end: p.text.len() as u32,
                instruction: code,
                span: Some(FieldSpan::Head),
                source,
            });
            self.cur.line.blank();
            self.cur
                .push_field((0, end), String::new(), Some(FieldSpan::Tail), None);
        }
    }

    /// The element that held the result of a field is over.
    fn end_field(&mut self, field: Option<HeldField>) {
        if let Some(field) = field.filter(|f| f.number == self.number) {
            let result = (field.start, self.cur.text.len());
            self.cur.push_field(result, field.code, None, field.source);
        }
    }

    /// Behind a block Word writes for programs that lack something, when
    /// `condition` starts one that stands in for what is read here anyway: a
    /// list's marker (issue #749), the line of an empty paragraph, the cell
    /// that evens out a row, the mark of a comment. Any other conditional
    /// (`<![if !vml]>`) keeps its content.
    fn stand_in(&mut self, condition: &str, after: usize, end: &str) -> Option<usize> {
        const STAND_INS: [&str; 4] = [
            "!supportlists",
            "!supportemptyparas",
            "!supportmisalignedrows",
            "!supportannotations",
        ];
        if !condition.starts_with("[if") {
            return None;
        }
        let lacks = condition.split(']').next()?.to_ascii_lowercase();
        STAND_INS.iter().find(|word| lacks.contains(**word))?;
        /* The whole block can be in the comment itself. */
        if condition.contains("<![endif]") || self.unclosed.iter().any(|name| name == end) {
            return None;
        }
        let close = find_ci(&self.html[after..], end).map(|rel| after + rel);
        let Some(close) = close else {
            self.unclosed.push(end.to_owned());
            return None;
        };
        Some(close + self.html[close..].find('>')? + 1)
    }

    /// Read `tag`; where to go on when that is not behind it.
    fn tag(&mut self, tag: Tag<'h>) -> Option<usize> {
        if tag.end {
            self.end_tag(&tag.name);
            return None;
        }
        if SKIPPED.contains(&tag.name.as_ref()) {
            return self.skip(&tag);
        }
        if self.ended {
            return None;
        }
        let behind = self.target.behind_notes(&tag, self.notes);
        if let Some(behind) = behind.or_else(|| self.note_number(&tag)) {
            return Some(behind);
        }
        match tag.name.as_ref() {
            "br" => self.line_break(&tag),
            "img" => self.picture(tag.body),
            "hr" => self.line(tag.body),
            "table" => self.open_table(tag),
            "caption" | "colgroup" | "col" | "thead" | "tbody" | "tfoot" | "tr" | "td" | "th"
                if self.in_grid() =>
            {
                self.table_part(&tag);
            }
            name if is_block(name) => {
                /* A newline right behind `<pre>` is not in it. */
                let rest = &self.html[tag.after..];
                let line = rest.strip_prefix('\r').unwrap_or(rest);
                let text = line.strip_prefix('\n').filter(|_| name == "pre");
                self.open_block(tag);
                return text.map(|text| self.html.len() - text.len());
            }
            _ if tag.closed => {}
            _ => self.open_inline(tag.name, tag.body),
        }
        None
    }

    /// Issue #1086 — put in the number of the note `tag` begins. Where to go
    /// on: behind the element, or in it when its text is all that is pasted.
    fn note_number(&mut self, tag: &Tag<'h>) -> Option<usize> {
        let note = html_note::number_of(tag)?;
        let (of, look) = (note.0, self.look());
        if look.shows != Shows::All {
            return None;
        }
        let (html, mut behind) = (self.html, None);
        let custom = || {
            behind = html_note::behind_counted(html, tag);
            behind.is_none()
        };
        if let Some(kind) = self.target.note_number(note, custom, self.notes) {
            let number = InlineObject {
                at: 0,
                kind,
                anchor: None,
                source_xml: None,
                drawing: None,
                look: None,
            };
            let look = Rc::new(look.of_note_number(of, self.target));
            self.cur.push_object(number, &look);
        }
        Some(behind.unwrap_or(tag.after))
    }

    fn skip(&mut self, tag: &Tag<'h>) -> Option<usize> {
        let name = tag.name.as_ref();
        if tag.closed || self.unclosed.iter().any(|n| n == name) {
            return None;
        }
        let close = skip_past_close(self.html, tag.after, name);
        if close.is_none() {
            if matches!(name, "script" | "style") {
                return Some(self.html.len());
            }
            self.unclosed.push(name.to_owned());
        }
        close
    }

    /* ---- what stands in the text ------------------------------------- */

    fn line_break(&mut self, tag: &Tag<'h>) {
        let look = self.look();
        if look.shows == Shows::Nothing {
            return;
        }
        /* The end of the last paragraph, for a browser: our own copy says
        whether it was copied. */
        if raw_attr(tag.body, "class").is_some_and(|c| c.contains("Apple-interchange-newline")) {
            if raw_attr(tag.body, COPIED_MARK).is_some() {
                self.end_paragraph();
                self.blank_line();
            }
            return;
        }
        let css = self.sheet.declared("br", tag.body);
        let Some(kind) = break_char(&css) else {
            return;
        };
        if kind == LINE_BREAK && self.behind_block && self.cur.line.is_blank() {
            self.blank_line();
            return;
        }
        let clear = raw_attr(tag.body, "clear").and_then(BreakClear::of_html);
        self.cur
            .push_break(kind, clear.filter(|_| kind == LINE_BREAK), &look);
    }

    /// An empty paragraph.
    fn blank_line(&mut self) {
        self.cur.line.blank();
        self.cur.mark = Some(self.look());
        self.end_paragraph();
        self.behind_block = true;
    }

    fn picture(&mut self, body: &str) {
        let look = self.look();
        /* Issue #749 — a picture bullet is marker, not content (and not a
        picture the paste left behind). */
        if look.shows != Shows::All {
            return;
        }
        let css = self.sheet.declared("img", body);
        if let Some(picture) = parse_img(body, &css, self.target) {
            self.cur.push_object(picture, &Rc::new(look.bare()));
        }
    }

    /// Issue #860 — a line of ours stands where it was in its paragraph; any
    /// other `<hr>` is a paragraph of its own.
    fn line(&mut self, body: &str) {
        let look = self.look();
        if look.shows != Shows::All {
            return;
        }
        let (line, own) =
            crate::horizontal_line::HorizontalLine::from_html(|a| extract_attr(body, a));
        if !own {
            self.end_paragraph();
        }
        self.cur.push_object(
            InlineObject {
                at: 0,
                kind: InlineKind::HorizontalLine(line),
                anchor: None,
                source_xml: None,
                drawing: None,
                look: None,
            },
            &Rc::new(look.bare()),
        );
        if !own {
            self.end_paragraph();
            self.behind_block = true;
        }
    }

    /* ---- inline elements --------------------------------------------- */

    /// The look and the paragraphs in an element inside `look` and `para`.
    fn entered(
        &mut self,
        name: &str,
        body: &str,
        (look, para): (Rc<Look>, Rc<ParaLook>),
    ) -> (Rc<Look>, Rc<ParaLook>) {
        /* Issues #836 / #1085 — the style of the table, or the paragraph's
        own, says it again here. */
        if name == "span"
            && match html_cell_text::given_by(body) {
                Some(GivenBy::Table) => self.in_cell() && self.styled_cell(),
                Some(GivenBy::Style) => match &para.style {
                    Some(style) => self.target.paragraph_style(style).is_some(),
                    None => true,
                },
                None => false,
            }
        {
            return (look, para);
        }
        let css = self.sheet.declared(name, body);
        self.styled += body.len() + css.len();
        let says = !css.is_empty() || !matches!(name, "span" | "div" | "p" | "o:p");
        /* Most elements say nothing: they share what is around them. */
        let marked = name == "o:p" || body.contains("data-nge-") || body.contains("class");
        let mut inside = (look, para);
        if says || marked {
            Rc::make_mut(&mut inside.0).enter(name, body, &css, self.target);
        }
        if is_block(name) {
            let mut own = (*inside.1).clone();
            own.enter(name, body, &css, self.origin);
            if own != *inside.1 {
                inside.1 = Rc::new(own);
            }
        }
        inside
    }

    /// Issue #1145 — do `read` with an element that was read before; `None`
    /// where the paste has had enough of that.
    fn read_again<T>(&mut self, read: impl FnOnce(&mut Self) -> T) -> Option<T> {
        if self.target.again == 0 {
            return None;
        }
        let before = self.styled;
        let out = read(self);
        self.target.again = self.target.again.saturating_sub(self.styled - before);
        Some(out)
    }

    fn push(&mut self, name: Cow<'h, str>, body: &'h str) {
        if self.open.len() >= MAX_OPEN {
            return;
        }
        let around = (self.look(), self.para());
        let (look, para) = self.entered(&name, body, around);
        *self.scope().count.entry(name.clone()).or_default() += 1;
        self.open.push(Open {
            name,
            body,
            look,
            para,
            list: None,
            replaced: false,
            field: None,
            control: None,
            ruby: None,
            small: None,
        });
        /* Issue #1085 — what Word for the web says of the paragraph it is in. */
        if let Some(props) = attr(body, "data-ccp-props") {
            let base = self.base();
            let around = self.open[base..].iter_mut().rev().take(MAX_REACH);
            if let Some(block) = around.into_iter().find(|o| is_block(&o.name)) {
                Rc::make_mut(&mut block.para).declared.read_word_web(&props);
            }
        }
    }

    fn open_inline(&mut self, name: Cow<'h, str>, body: &'h str) {
        if name == "a" && self.scope().has("a") {
            self.close_inline("a");
        }
        let in_ruby = html_ruby::is_part(&name) && self.scope().has("ruby");
        if in_ruby {
            self.end_ruby_part(&name);
        }
        let is_mark = name == "o:p";
        let open = self.open.len();
        let ruby = name == "ruby";
        self.push(name, body);
        if self.open.len() == open {
            return;
        }
        if in_ruby && self.look().shows == Shows::All {
            let own = &mut self.open[open];
            if matches!(own.name.as_ref(), "rt" | "rp") {
                Rc::make_mut(&mut own.look).shows = Shows::Nothing;
                own.small = (own.name == "rt").then(String::new);
            }
        }
        if is_mark {
            self.cur.line.blank();
            self.cur.mark = Some(self.look());
            return;
        }
        if self.look().shows != Shows::All {
            return;
        }
        if ruby {
            let css = self.sheet.declared("ruby", body);
            let before = (&*self.cur.text, &self.cur.controls);
            let begun = self.target.ruby((body, &css), self.number, before);
            self.open[open].ruby = Some(begun);
            return;
        }
        if let Some(end) = html_bookmark::declared(body) {
            self.cur.push_bookmark_end(end);
        }
        if self.tables.is_empty()
            && let Some(section) = self.target.section_ending_at(self.html, body)
        {
            self.cur.section_end = Some(section);
            return;
        }
        if let Some(comment) = self.target.named_comment(body) {
            self.cur.push_comment(comment);
            return;
        }
        if let Some(control) = self.target.carried_control(body) {
            self.cur.controls.begin(self.cur.text.len(), &control);
            let (number, block) = (self.number, None);
            self.open[open].control = Some(HeldControl {
                control,
                number,
                block,
            });
            return;
        }
        let css = self.sheet.declared("span", body);
        if let Some(code) = declared_code(body, &css) {
            let form = self.target.carried_form(body, &code);
            self.open[open].field = Some(HeldField {
                number: self.number,
                start: self.cur.text.len(),
                source: form.or_else(|| FieldSource::of_lock(declared_lock(&css))),
                code,
            });
        } else if self.replaced(body, &css) {
            let shown = &mut self.open[open];
            shown.replaced = true;
            Rc::make_mut(&mut shown.look).shows = Shows::Nothing;
        }
    }

    /// Put in what the element of the tag `body` stands for; `false`: only
    /// for its content.
    fn replaced(&mut self, body: &str, css: &str) -> bool {
        let look = self.look();
        /* Issue #858 — a formula of our own copy. */
        if let Some(object) = self.target.own_object(body) {
            self.cur.push_object(object, &look);
            return true;
        }
        let Some(tabs) = declared_tabs(css) else {
            return false;
        };
        for _ in 0..tabs {
            self.cur.push_char('\t', &look);
        }
        true
    }

    fn end_tag(&mut self, name: &str) {
        if self.in_grid() && self.end_table_part(name) {
            return;
        }
        if is_block(name) {
            self.close_block(name);
        } else {
            self.close_inline(name);
        }
    }

    /// `</b>` ends the innermost `<b>`, and only that; `</span>` also what
    /// is open in it, unless that is a block.
    fn close_inline(&mut self, name: &str) {
        if !self.scope().has(name) {
            return;
        }
        let base = self.base();
        let mut back = self.open[base..].iter().rev().take(MAX_REACH);
        let Some(above) = back.position(|o| o.name == name) else {
            return;
        };
        let at = self.open.len() - 1 - above;
        if !is_formatting(name) {
            if !self.open[at..].iter().any(|o| is_block(&o.name)) {
                self.pop_to(at);
            }
            return;
        }
        self.forget(at);
        self.open.remove(at);
        for i in at..self.open.len() {
            let around = match i.checked_sub(1).filter(|below| *below >= base) {
                Some(below) => (
                    Rc::clone(&self.open[below].look),
                    Rc::clone(&self.open[below].para),
                ),
                None => {
                    let scope = self.scope();
                    (Rc::clone(&scope.look), Rc::clone(&scope.para))
                }
            };
            let (name, body) = (self.open[i].name.clone(), self.open[i].body);
            let read = self.read_again(|reader| reader.entered(&name, body, around));
            let Some((mut look, para)) = read else {
                return;
            };
            if self.open[i].replaced {
                Rc::make_mut(&mut look).shows = Shows::Nothing;
            }
            (self.open[i].look, self.open[i].para) = (look, para);
        }
    }

    fn forget(&mut self, at: usize) {
        let name = self.open[at].name.clone();
        if let Some(n) = self.scope().count.get_mut(&name) {
            *n = n.saturating_sub(1);
        }
    }

    /// Close the element at `at` and what is open in it; the formatting
    /// elements among these go on behind it.
    fn pop_to(&mut self, at: usize) {
        let carried: Vec<_> = self.open[at + 1..]
            .iter()
            .filter(|o| is_formatting(&o.name) && !o.replaced)
            .take(MAX_CARRIED)
            .map(|o| (o.name.clone(), o.body))
            .collect();
        while self.open.len() > at {
            self.forget(self.open.len() - 1);
            let Some(over) = self.open.pop() else { break };
            self.end_field(over.field);
            self.end_control(over.control);
            self.end_small_text(over.small);
        }
        for (name, body) in carried {
            self.read_again(|reader| reader.push(name, body));
        }
    }

    /* ---- small text over words (issue #1189) -------------------------- */

    /// `<name>` begins in a `<ruby>`: the part of it that is open is over, but
    /// for an `<rtc>`, which has parts of its own.
    fn end_ruby_part(&mut self, name: &str) {
        let base = self.base();
        let mut back = self.open[base..].iter().rev().take(MAX_REACH);
        let part = back.position(|o| o.name == "ruby" || html_ruby::is_part(&o.name));
        let Some(above) = part else { return };
        let at = self.open.len() - 1 - above;
        let holds = match self.open[at].name.as_ref() {
            "ruby" => true,
            "rtc" => matches!(name, "rt" | "rp"),
            _ => false,
        };
        if !holds {
            self.pop_to(at);
        }
    }

    /// The text `html[from..to]`, which is not the paragraph's: an `<rt>` takes
    /// it.
    fn small_text(&mut self, from: usize, to: usize) {
        let base = self.base();
        let mut around = self.open[base..].iter_mut().rev().take(MAX_REACH);
        if let Some(small) = around.find_map(|o| o.small.as_mut()) {
            let decoded = decode_entities(&self.html[from..to]);
            html_ruby::push_small(small, &sanitize_input_text_lossy(&decoded));
        }
    }

    /// The `<rt>` that held `small` is over.
    fn end_small_text(&mut self, small: Option<String>) {
        let small = small.as_deref().map_or("", str::trim);
        if small.is_empty() {
            return;
        }
        let (base, number) = (self.base(), self.number);
        let mut around = self.open[base..].iter_mut().rev().take(MAX_REACH);
        let ruby = around.find_map(|o| o.ruby.as_mut());
        let ruby = ruby.filter(|ruby| ruby.number == number);
        if ruby.is_some_and(|ruby| self.cur.put_guide(ruby, small)) {
            return;
        }
        let look = self.look();
        if look.shows == Shows::All {
            self.cur.push_text(&format!("({small})"), &look);
        }
    }

    /// What stood in the content control `held` is over (issue #1088).
    fn end_control(&mut self, held: Option<HeldControl>) {
        let Some(held) = held else { return };
        if let Some(from) = held.block {
            let (open, prompt) = held.control.around_blocks();
            if let Some(blocks) = self.scope().blocks.get_mut(from..) {
                stand_around(blocks, open, prompt);
            }
        } else if held.number == self.number
            && self.cur.controls.end(self.cur.text.len(), &held.control)
        {
            /* With nothing in it the control is there all the same. */
            self.cur.line.blank();
        }
    }

    /* ---- blocks ------------------------------------------------------- */

    /// The paragraph is over.
    fn end_paragraph(&mut self) {
        let cur = std::mem::take(&mut self.cur);
        if cur.line.is_blank() {
            self.cur.line.starts_copy = cur.line.starts_copy;
            return;
        }
        let (block, para, base) = (self.block_look(), self.para(), self.base());
        let cells = self.cell_text();
        let para = (&*para, self.styled_cell(), &*cells);
        let item = self.scope().has("li").then(|| {
            let open = self.open[base..].iter_mut();
            innermost_item(open.filter_map(|o| o.list.as_mut()))
        });
        if let Some(p) = cur.finish(&block, para, item.flatten(), self.target, &mut self.space) {
            let number = self.number;
            self.number += 1;
            let scope = self.scope();
            let at = scope.blocks.len();
            scope.blocks.push(Block::Paragraph(p));
            for field in scope.fields.iter_mut().rev().take(MAX_REACH) {
                if field.result.is_some_and(|(n, _)| n == number) {
                    field.head.get_or_insert(at);
                }
            }
        }
        self.behind_block = false;
    }

    /// The end tags `<name>` implies: a `<p>` ends at any block, an `<li>` at
    /// the next one of its list.
    fn imply_ends(&mut self, name: &str) {
        let base = self.base();
        let innermost = |open: &[Open<'_>], names: &[&str]| {
            open[base..]
                .iter()
                .rposition(|o| names.contains(&o.name.as_ref()))
                .map(|rel| base + rel)
        };
        if !matches!(name, "html" | "body")
            && self.scope().has("p")
            && let Some(at) = innermost(&self.open, &["p"])
        {
            self.pop_to(at);
        }
        let (ends, stops): (&[&str], &[&str]) = match name {
            "li" => (&["li"], &["li", "ul", "ol", "menu", "dir"]),
            "dd" | "dt" => (&["dd", "dt"], &["dd", "dt", "dl"]),
            _ => return,
        };
        if ends.iter().any(|end| self.scope().has(end))
            && let Some(at) = innermost(&self.open, stops)
            && ends.contains(&self.open[at].name.as_ref())
        {
            self.pop_to(at);
        }
    }

    fn open_block(&mut self, tag: Tag<'h>) {
        self.end_paragraph();
        self.imply_ends(&tag.name);
        self.behind_block = false;
        if tag.closed {
            return;
        }
        let (at, base) = (self.open.len(), self.base());
        let control = (tag.name == "div")
            .then(|| self.target.carried_control(tag.body))
            .flatten();
        self.push(tag.name, tag.body);
        if let Some(control) = control
            && self.open.len() > at
        {
            let (number, block) = (self.number, Some(self.scope().blocks.len()));
            self.open[at].control = Some(HeldControl {
                control,
                number,
                block,
            });
        }
        let (around, own) = self.open.split_at_mut(at);
        if let [own] = own
            && is_list_element(&own.name)
        {
            let around = around[base..].iter_mut().rev();
            let outer = innermost_list(around.filter_map(|o| o.list.as_mut()));
            let css = self.sheet.declared(&own.name, own.body);
            own.list = Some(self.target.list_element(&own.name, own.body, &css, outer));
        }
    }

    fn close_block(&mut self, name: &str) {
        self.end_paragraph();
        self.behind_block = true;
        if !self.scope().has(name) {
            return;
        }
        let base = self.base();
        if let Some(rel) = self.open[base..].iter().rposition(|o| o.name == name) {
            self.pop_to(base + rel);
        }
    }

    /* ---- tables ------------------------------------------------------- */

    /// Whether a `<tr>` here is a row of the innermost table: not when that
    /// one is only its text, being nested too deep ([`Self::open_table`]).
    fn in_grid(&self) -> bool {
        !self.tables.is_empty() && !self.scopes[self.scopes.len() - 1].has("table")
    }

    fn open_table(&mut self, tag: Tag<'h>) {
        self.end_paragraph();
        self.behind_block = false;
        if tag.closed {
            return;
        }
        /* Issue #378 — the HTML door of the model's nesting bound: past it
        the text stays, one paragraph per cell, and the grid does not. */
        if self.tables.len() >= crate::MAX_TABLE_NESTING as usize || self.open.len() >= MAX_OPEN {
            self.push(tag.name, tag.body);
            return;
        }
        let css = self.sheet.declared("table", tag.body);
        let mut look = (*self.look()).clone();
        look.run.enter_table();
        look.white = WhiteSpace::Collapse;
        look.enter("table", tag.body, &css, self.target);
        let mut para = self.para().enter_table();
        if let Some(dir) = declared_direction(tag.body, &css) {
            para.dir = Some(dir);
        }
        let side = self.para().tables;
        let table = TableBuild::new(tag.body, &css, (look, para), side, self.target);
        self.tables.push(table);
    }

    fn table(&mut self) -> &mut TableBuild {
        let last = self.tables.len() - 1;
        &mut self.tables[last]
    }

    /// Whether what stands in the innermost table gets there what its style
    /// gave it where it was copied; so does what is in none.
    fn styled_cell(&self) -> bool {
        self.tables.last().is_none_or(TableBuild::inherits)
    }

    /// What the style of the innermost table gives text here, in one cell or
    /// another: which cell it is in shows only when the table is over.
    fn cell_text(&self) -> Rc<[SpanStyle]> {
        self.tables
            .last()
            .map_or_else(Rc::default, TableBuild::text)
    }

    /// Whether the innermost table has a cell open: then that is the
    /// innermost scope.
    fn in_cell(&self) -> bool {
        self.scopes.len() > self.tables.len()
    }

    fn table_part(&mut self, tag: &Tag<'h>) {
        let css = self.sheet.declared(&tag.name, tag.body);
        if matches!(tag.name.as_ref(), "col" | "colgroup") {
            if !self.in_cell() {
                self.table()
                    .add_column(tag.body, &css, tag.name == "colgroup");
            }
            return;
        }
        self.end_cell();
        /* What stands between the rows is no row: it goes in front of the
        table, as in a browser. */
        self.end_paragraph();
        self.behind_block = false;
        match tag.name.as_ref() {
            "thead" | "tbody" | "tfoot" => {
                self.table().end_row();
                self.table().in_head = tag.name == "thead";
            }
            "tr" => {
                self.table().end_row();
                let around = self.table().looks();
                let looks = self.entered("tr", tag.body, around);
                self.table().start_row(tag.body, &css, looks);
            }
            "td" | "th" => {
                let around = self.table().row_looks();
                let (look, para) = self.entered(&tag.name, tag.body, around);
                self.table().start_cell(tag.body, &css);
                let base = self.open.len();
                self.scopes.push(Scope::new(base, look, para));
                if tag.closed {
                    self.end_cell();
                }
            }
            _ => {}
        }
    }

    /// `</name>` inside a table; `false`: it is not a part of it.
    fn end_table_part(&mut self, name: &str) -> bool {
        match name {
            "td" | "th" => self.end_cell(),
            "tr" | "thead" | "tbody" | "tfoot" => {
                self.end_cell();
                self.table().end_row();
                self.table().in_head = false;
            }
            "table" => self.close_table(),
            "caption" => self.end_paragraph(),
            "colgroup" => self.table().end_columns(),
            "col" => {}
            _ => return false,
        }
        true
    }

    /// The open cell of the innermost table is over, if it has one.
    fn end_cell(&mut self) {
        if !self.in_cell() {
            return;
        }
        self.end_paragraph();
        let Some(mut cell) = self.scopes.pop() else {
            return;
        };
        self.open.truncate(cell.base);
        /* A cell ends with a paragraph (ECMA-376 §17.4.65), also behind a
        table inside it: Word does not open the file otherwise. */
        if !matches!(cell.blocks.last(), Some(Block::Paragraph(_))) {
            let mut blank = Para::default();
            blank.line.blank();
            blank.mark = Some(Rc::clone(&cell.look));
            let cells = self.cell_text();
            let para = (&*cell.para, self.styled_cell(), &*cells);
            let p = blank.finish(&cell.look, para, None, self.target, &mut false);
            cell.blocks.extend(p.map(Block::Paragraph));
        }
        self.table().end_cell(cell.blocks);
    }

    fn close_table(&mut self) {
        self.end_cell();
        self.end_paragraph();
        if let Some(table) = self.tables.pop().and_then(TableBuild::finish) {
            self.scope().blocks.push(Block::Table(table));
            self.space = false;
        }
        self.behind_block = true;
    }
}
