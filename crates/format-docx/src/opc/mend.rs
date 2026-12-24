//! Issue #496 — a part with broken markup, read as far as it goes.
//!
//! `well_formed` repairs what has exactly one faithful repair and refuses the
//! rest. This is the other half: it runs only when the user asked to open what
//! can be read (`opc::salvage`), and it guesses. A tag that closes nothing is
//! left out, one that never closes is closed where the next one needs it, a
//! paragraph inside a paragraph ends the outer one, a row or a cell outside its
//! table gives its text to the page. What comes out is markup the ordinary
//! reader takes ([`mended`]), or, when it still does not, the words alone
//! ([`words_only`]).
//!
//! A picture, a shape, a chart or a formula has children it cannot be without
//! (ECMA-376 Part 1 §20.2.2.5, §20.4.2.8), and a save writes its bytes as they
//! are. So one that lost a part of itself goes as a whole (issue #1422), and
//! [`Mended::lost_object`] says so.
//!
//! Bounds: the reading starts again behind a tag that cannot be read at most
//! [`MAX_STARTS`] times, and stops where elements stand deeper than the
//! package limits allow.

use crate::opc::well_formed::{first_invalid_name, is_xml_name, readable_text};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use std::borrow::Cow;

/// How often the reading starts again behind a `<` that opens nothing: each
/// start may cost a look at all that is left.
const MAX_STARTS: usize = 64;

const EMPTY_PARAGRAPH: &[u8] = b"<w:p/>";

/// What an element is to the structure of a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Holds blocks: the body, a header, a note, the text of a box.
    Story,
    Table,
    Row,
    Cell,
    Paragraph,
    Run,
    /// Text and what else only a run holds.
    InRun,
    /// Stands around blocks, rows, cells or runs alike.
    Wrapper,
    Other,
}

fn kind(name: &[u8]) -> Kind {
    match name {
        b"w:body" | b"w:hdr" | b"w:ftr" | b"w:footnote" | b"w:endnote" | b"w:comment"
        | b"w:txbxContent" | b"w:docPartBody" => Kind::Story,
        b"w:tbl" => Kind::Table,
        b"w:tr" => Kind::Row,
        b"w:tc" => Kind::Cell,
        b"w:p" => Kind::Paragraph,
        b"w:r" => Kind::Run,
        b"w:t" | b"w:delText" | b"w:instrText" | b"w:delInstrText" => Kind::InRun,
        b"w:sdt"
        | b"w:sdtContent"
        | b"w:customXml"
        | b"w:smartTag"
        | b"w:ins"
        | b"w:del"
        | b"w:moveFrom"
        | b"w:moveTo"
        | b"mc:AlternateContent"
        | b"mc:Choice"
        | b"mc:Fallback" => Kind::Wrapper,
        _ => Kind::Other,
    }
}

/// What decides where a block, a row, a cell or a run may stand.
const STRUCTURE: &[Kind] = &[
    Kind::Story,
    Kind::Table,
    Kind::Row,
    Kind::Cell,
    Kind::Paragraph,
    Kind::Run,
];

struct Open {
    name: Vec<u8>,
    kind: Kind,
    /// Where its start tag stands in what is written.
    at: usize,
    /// The last block, row or cell in it.
    last: Option<Kind>,
    /// Where its content begins.
    content: usize,
    /// A picture, a shape, a chart, a formula: whole or not there.
    object: bool,
    /// An object that lost a part of itself.
    broken: bool,
}

struct Mender {
    out: Vec<u8>,
    open: Vec<Open>,
    max_depth: usize,
    /// The first element was written: there is something to close.
    rooted: bool,
    /// See [`Mended::lost_object`].
    lost_object: bool,
}

impl Mender {
    /// The innermost open element of one of the kinds `wanted`; one of the
    /// kinds `walls` in front of it ends the search.
    fn nearest(&self, wanted: &[Kind], walls: &[Kind]) -> Option<usize> {
        let mut inwards = self.open.iter().enumerate().rev();
        let (at, found) =
            inwards.find(|(_, o)| wanted.contains(&o.kind) || walls.contains(&o.kind))?;
        wanted.contains(&found.kind).then_some(at)
    }

    /// How many elements stay open when only wrappers may stand in `at`.
    fn with_wrappers(&self, at: usize) -> usize {
        let behind = &self.open[at + 1..];
        at + 1
            + behind
                .iter()
                .take_while(|o| o.kind == Kind::Wrapper)
                .count()
    }

    fn close_down_to(&mut self, keep: usize) {
        while self.open.len() > keep {
            self.close(None);
        }
    }

    /// A part of what is open here is missing. The text of a box is mended by
    /// itself: what is missing in it is not missing in the box.
    fn breaks_objects(&mut self) {
        let around = self.open.iter_mut().rev();
        for open in around.take_while(|o| o.kind != Kind::Story) {
            open.broken |= open.object;
        }
    }

    /// Closes the innermost element, with its own end tag or a new one. A cell
    /// and a story end with a paragraph; a row without a cell and a table
    /// without a row say nothing and go, and so does half an object.
    fn close(&mut self, tag: Option<&[u8]>) {
        let Some(top) = self.open.pop() else { return };
        if tag.is_none() {
            self.breaks_objects();
        }
        let nothing_in_it = tag.is_none() && self.out.len() == top.content;
        if top.object && (top.broken || nothing_in_it) {
            self.out.truncate(top.at);
            self.lost_object = true;
            return;
        }
        match top.kind {
            Kind::Row if top.last != Some(Kind::Cell) => {
                self.out.truncate(top.at);
                return;
            }
            Kind::Table if top.last != Some(Kind::Row) => {
                self.out.truncate(top.at);
                return;
            }
            Kind::Cell | Kind::Story if matches!(top.last, None | Some(Kind::Table)) => {
                self.out.extend_from_slice(EMPTY_PARAGRAPH);
            }
            _ => {}
        }
        match tag {
            Some(tag) => self.out.extend_from_slice(tag),
            None => {
                self.out.extend_from_slice(b"</");
                self.out.extend_from_slice(&top.name);
                self.out.push(b'>');
            }
        }
        self.closed(top.kind, top.last, &top.name);
    }

    /// The element around one that closed: what stands last in it now.
    fn closed(&mut self, kind: Kind, last: Option<Kind>, name: &[u8]) {
        let Some(parent) = self.open.last_mut() else {
            return;
        };
        match kind {
            Kind::Paragraph | Kind::Table | Kind::Row | Kind::Cell => parent.last = Some(kind),
            Kind::Wrapper if last.is_some() => parent.last = last,
            /* Nothing stands behind the section of the body. */
            _ if name == b"w:sectPr" => parent.last = Some(Kind::Other),
            _ => {}
        }
    }

    /// An element of the document's own making.
    fn begin(&mut self, name: &[u8]) {
        let at = self.out.len();
        self.out.push(b'<');
        self.out.extend_from_slice(name);
        self.out.push(b'>');
        self.push(name, at);
    }

    /// The element `name` is open; its start tag, at `at`, is written.
    fn push(&mut self, name: &[u8], at: usize) {
        let object = match name {
            b"w:drawing" | b"w:pict" | b"w:object" | b"m:oMath" | b"m:oMathPara" => true,
            /* Around paragraphs, rows or runs it holds text. */
            b"mc:AlternateContent" => {
                let around = self.nearest(STRUCTURE, &[]);
                around.is_some_and(|at| self.open[at].kind == Kind::Run)
            }
            _ => false,
        };
        self.open.push(Open {
            name: name.to_vec(),
            kind: kind(name),
            at,
            last: None,
            content: self.out.len(),
            object,
            broken: false,
        });
    }

    /// A paragraph or a table may stand next.
    fn room_for_block(&mut self) {
        while let Some(at) = self.nearest(STRUCTURE, &[]) {
            match self.open[at].kind {
                Kind::Paragraph | Kind::Run => self.close_down_to(at),
                Kind::Story | Kind::Cell => return self.close_down_to(self.with_wrappers(at)),
                Kind::Table => {
                    self.close_down_to(self.with_wrappers(at));
                    self.begin(b"w:tr");
                    return self.begin(b"w:tc");
                }
                _ => {
                    self.close_down_to(self.with_wrappers(at));
                    return self.begin(b"w:tc");
                }
            }
        }
        if self.open.first().is_some_and(|o| o.name == b"w:document") {
            self.close_down_to(1);
            self.begin(b"w:body");
        }
    }

    /// A row or a cell may stand next; `false`: there is no table for it.
    fn room_for_row(&mut self) -> bool {
        let Some(table) = self.nearest(&[Kind::Table], &[Kind::Story]) else {
            return false;
        };
        self.close_down_to(self.with_wrappers(table));
        true
    }

    fn room_for_cell(&mut self) -> bool {
        let Some(at) = self.nearest(&[Kind::Row, Kind::Table], &[Kind::Story]) else {
            return false;
        };
        self.close_down_to(self.with_wrappers(at));
        if self.open[at].kind == Kind::Table {
            self.begin(b"w:tr");
        }
        true
    }

    fn room_for_run(&mut self) {
        let Some(at) = self.nearest(STRUCTURE, &[]) else {
            return;
        };
        let inside = &self.open[at + 1..];
        match self.open[at].kind {
            /* Ruby text and the like hold runs inside a run. */
            Kind::Run
                if inside
                    .iter()
                    .any(|o| o.kind != Kind::InRun && o.name != b"w:rPr") => {}
            Kind::Run => self.close_down_to(at),
            Kind::Paragraph => {
                if let Some(properties) = inside.iter().position(|o| o.name == b"w:pPr") {
                    self.close_down_to(at + 1 + properties);
                }
            }
            _ => {
                self.room_for_block();
                self.begin(b"w:p");
            }
        }
    }

    fn room_for_text(&mut self) {
        if self.open.last().is_some_and(|o| o.kind == Kind::InRun) {
            self.close(None);
        }
        let around = self.nearest(STRUCTURE, &[]).map(|at| self.open[at].kind);
        if !matches!(around, None | Some(Kind::Run)) {
            self.room_for_run();
            self.begin(b"w:r");
        }
    }

    fn room_for_section(&mut self) {
        let there = [&b"w:pPr"[..], b"w:body", b"w:sectPrChange"];
        if self
            .open
            .last()
            .is_none_or(|o| !there.contains(&o.name.as_slice()))
        {
            self.room_for_block();
        }
    }

    /// `false`: the elements stand too deep to go on.
    fn start(&mut self, e: &BytesStart<'_>, raw: &[u8], empty: bool) -> bool {
        let name = e.name();
        let name = name.as_ref();
        let Some(tag) = usable_tag(e, raw, empty) else {
            self.breaks_objects();
            return true;
        };
        let is_open = |name: &[u8]| self.open.iter().any(|o| o.name == name);
        let fits = match kind(name) {
            /* A second document or body goes on in the first one. */
            _ if matches!(name, b"w:body" | b"w:document") => !is_open(name),
            Kind::Paragraph | Kind::Table => {
                self.room_for_block();
                true
            }
            Kind::Row => self.room_for_row(),
            Kind::Cell => self.room_for_cell(),
            Kind::Run => {
                self.room_for_run();
                true
            }
            Kind::InRun => {
                self.room_for_text();
                true
            }
            _ if name == b"w:sectPr" => {
                self.room_for_section();
                true
            }
            /* Nothing stands beside the root. */
            _ => !self.rooted || !self.open.is_empty(),
        };
        if !fits {
            return true;
        }
        if self.open.len() >= self.max_depth {
            return false;
        }
        self.rooted = true;
        let at = self.out.len();
        self.out.extend_from_slice(&tag);
        if empty {
            self.closed(kind(name), None, name);
        } else {
            self.push(name, at);
        }
        true
    }

    /// An end tag closes the innermost element of its name, and all in it. The
    /// ends of the body and of the root are written last: what stands behind
    /// them is not lost.
    fn end(&mut self, name: &[u8], raw: &[u8]) {
        let first = self.open.first().is_some_and(|o| o.name == name);
        if first || name == b"w:body" {
            return;
        }
        /* A paragraph of the text around a box does not end inside the box. */
        let walls: &[Kind] = match kind(name) {
            Kind::Paragraph | Kind::Run | Kind::InRun => &[Kind::Story, Kind::Cell],
            Kind::Other if name.starts_with(b"w:") => &[Kind::Story, Kind::Cell],
            _ => &[],
        };
        let found = self.open.iter().rposition(|o| o.name == name);
        let Some(at) = found else { return };
        if self.open[at + 1..].iter().any(|o| walls.contains(&o.kind)) {
            return;
        }
        self.close_down_to(at + 1);
        self.close(Some(raw));
    }

    fn other(&mut self, event: &Event<'_>, raw: &[u8], last: bool) {
        let written = match event {
            /* The text the part breaks off in: half a character is none. */
            Event::Text(_) if last => whole_characters(raw),
            Event::Text(_) | Event::CData(_) | Event::Comment(_) | Event::PI(_) => raw,
            Event::Decl(_) if self.out.is_empty() => raw,
            _ => return,
        };
        let blank = written.iter().all(u8::is_ascii_whitespace);
        if !self.open.is_empty() || blank || matches!(event, Event::Decl(_)) {
            self.out.extend_from_slice(written);
        }
    }
}

/// `raw`, without the attributes whose names are none; `None` for a tag whose
/// own name is none.
fn usable_tag<'r>(e: &BytesStart<'_>, raw: &'r [u8], empty: bool) -> Option<Cow<'r, [u8]>> {
    if !is_xml_name(e.name().as_ref()) {
        return None;
    }
    if first_invalid_name(e).is_none() {
        return Some(Cow::Borrowed(raw));
    }
    let tag = tag_with(e, empty, |key, value| {
        is_xml_name(key).then_some(Cow::Borrowed(value))
    });
    Some(Cow::Owned(tag))
}

/// The tag `e` with the value `each` gives for an attribute `(key, value)`,
/// markup in it escaped; without the attributes it gives none for.
pub(crate) fn tag_with(
    e: &BytesStart<'_>,
    empty: bool,
    mut each: impl for<'v> FnMut(&'v [u8], &'v [u8]) -> Option<Cow<'v, [u8]>>,
) -> Vec<u8> {
    let mut tag = [b"<", e.name().as_ref()].concat();
    for a in e.attributes().flatten() {
        if let Some(value) = each(a.key.as_ref(), &a.value) {
            tag.push(b' ');
            tag.extend_from_slice(a.key.as_ref());
            tag.extend_from_slice(b"=\"");
            for &b in value.iter() {
                match b {
                    b'"' => tag.extend_from_slice(b"&quot;"),
                    b => tag.push(b),
                }
            }
            tag.push(b'"');
        }
    }
    tag.extend_from_slice(if empty { b"/>" } else { b">" });
    tag
}

/// `text` without the beginning of a character or of a reference (`&am`) at
/// its end.
fn whole_characters(text: &[u8]) -> &[u8] {
    let text = match std::str::from_utf8(text) {
        Err(e) if e.error_len().is_none() => &text[..e.valid_up_to()],
        _ => text,
    };
    let tail = text.len().saturating_sub(12);
    match text[tail..].iter().rposition(|b| matches!(b, b'&' | b';')) {
        Some(at) if text[tail + at] == b'&' => &text[..tail + at],
        _ => text,
    }
}

/// Every piece of markup of `body` in order, `(event, its bytes, nothing
/// follows)`, until `each` answers `false`. Behind a `<` that opens nothing
/// readable it goes on with the next one.
pub(crate) fn walk(body: &[u8], mut each: impl FnMut(&Event<'_>, &[u8], bool) -> bool) {
    let mut from = 0;
    for _ in 0..MAX_STARTS {
        let part = &body[from..];
        let mut reader = Reader::from_reader(part);
        let config = reader.config_mut();
        config.trim_text(false);
        config.check_end_names = false;
        config.check_comments = false;
        config.allow_unmatched_ends = true;
        let mut prev = 0;
        while let Ok(event) = reader.read_event() {
            if matches!(event, Event::Eof) {
                return;
            }
            let pos = reader.buffer_position() as usize;
            if !each(&event, &part[prev..pos], pos == part.len()) {
                return;
            }
            prev = pos;
        }
        from += prev + 1;
        match body
            .get(from..)
            .and_then(|b| b.iter().position(|&b| b == b'<'))
        {
            Some(next) => from += next,
            None => return,
        }
    }
}

/// A part whose markup is closed.
pub(crate) struct Mended {
    pub(crate) xml: Vec<u8>,
    /// A picture, a shape, a chart or a formula was not whole and went.
    pub(crate) lost_object: bool,
}

/// The part `xml` as markup the readers take; `None` when no element of it can
/// be read.
pub(crate) fn mended(xml: &[u8], max_depth: usize) -> Option<Mended> {
    let body = readable_text(xml);
    let mut mender = Mender {
        out: Vec::with_capacity(body.len() + 64),
        open: Vec::new(),
        max_depth,
        rooted: false,
        lost_object: false,
    };
    walk(&body, |event, raw, last| {
        match event {
            Event::Start(e) => return mender.start(e, raw, false),
            Event::Empty(e) => return mender.start(e, raw, true),
            Event::End(e) => mender.end(e.name().as_ref(), raw),
            other => mender.other(other, raw, last),
        }
        true
    });
    mender.close_down_to(0);
    mender.rooted.then_some(Mended {
        xml: mender.out,
        lost_object: mender.lost_object,
    })
}

/// A main part that holds the words of `xml` and nothing else, a paragraph for
/// each of its paragraphs: the last resort for one no reader takes. `None`
/// when there are no words.
pub(crate) fn words_only(xml: &[u8]) -> Option<Vec<u8>> {
    let mut out = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>"#
        .to_vec();
    let mut run: Vec<u8> = Vec::new();
    let mut in_text = false;
    let mut found = false;
    let mut paragraph = |run: &mut Vec<u8>| {
        if !run.is_empty() {
            out.extend_from_slice(b"<w:p><w:r>");
            out.append(run);
            out.extend_from_slice(b"</w:r></w:p>");
        }
    };
    walk(&readable_text(xml), |event, raw, last| {
        match event {
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                b"p" => paragraph(&mut run),
                b"t" => in_text = matches!(event, Event::Start(_)),
                b"tab" if !run.is_empty() => run.extend_from_slice(b"<w:tab/>"),
                b"br" | b"cr" if !run.is_empty() => run.extend_from_slice(b"<w:br/>"),
                _ => {}
            },
            Event::End(e) => match e.local_name().as_ref() {
                b"p" => paragraph(&mut run),
                b"t" => in_text = false,
                _ => {}
            },
            Event::Text(_) if in_text => {
                let text = if last { whole_characters(raw) } else { raw };
                found |= !text.is_empty();
                run.extend_from_slice(b"<w:t xml:space=\"preserve\">");
                run.extend_from_slice(text);
                run.extend_from_slice(b"</w:t>");
            }
            _ => {}
        }
        true
    });
    paragraph(&mut run);
    out.extend_from_slice(b"<w:sectPr/></w:body></w:document>");
    found.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "<w:document xmlns:w=\"urn:w\" xmlns:mc=\"urn:mc\" xmlns:wp=\"urn:wp\" xmlns:a=\"urn:a\" \
                        xmlns:pic=\"urn:pic\" xmlns:wps=\"urn:wps\" xmlns:v=\"urn:v\" xmlns:o=\"urn:o\" \
                        xmlns:r=\"urn:r\" xmlns:m=\"urn:m\"><w:body>";
    const TAIL: &str = "</w:body></w:document>";

    fn mend(inner: &str) -> String {
        mend_and_say(inner).0
    }

    /// The body, and whether an object went.
    fn mend_and_say(inner: &str) -> (String, bool) {
        let out = mended(format!("{HEAD}{inner}").as_bytes(), 256).expect("a root");
        let lost = out.lost_object;
        let out = String::from_utf8(out.xml).expect("utf-8");
        assert_eq!(crate::opc::well_formed::defects(out.as_bytes()), None);
        let body = out.strip_prefix(HEAD).and_then(|s| s.strip_suffix(TAIL));
        (body.unwrap_or_else(|| panic!("{out}")).to_string(), lost)
    }

    /// Issue #1422: a drawing lacks a child it cannot be without wherever it
    /// breaks off, and a save writes its bytes as they are.
    #[test]
    fn half_an_object_goes_as_a_whole() {
        const IN_FRONT: &str = "<w:p><w:r><w:t>a</w:t></w:r>";
        let picture = "<wp:inline><wp:extent cx=\"1\" cy=\"1\"/><wp:docPr id=\"1\"/><a:graphic>\
                       <pic:pic><pic:spPr/></pic:pic></a:graphic></wp:inline>";
        let shape = "<mc:Choice Requires=\"wps\"><w:drawing><wps:txbx><w:txbxContent><w:p><w:r>\
                     <w:t>b</w:t></w:r></w:p></w:txbxContent></wps:txbx><wps:bodyPr/></w:drawing>\
                     </mc:Choice><mc:Fallback><w:pict><v:rect/></w:pict></mc:Fallback>";
        let part = "<m:f><m:num><m:r><m:t>1</m:t></m:r></m:num><m:den/></m:f>";
        for (name, inside, run) in [
            ("w:drawing", picture, true),
            ("w:pict", "<v:shape><v:textbox/></v:shape>", true),
            ("w:object", "<v:shape/><o:OLEObject r:id=\"r\"/>", true),
            ("mc:AlternateContent", shape, true),
            ("m:oMath", part, false),
        ] {
            let (open, close) = if run { ("<w:r>", "</w:r>") } else { ("", "") };
            let whole = format!("{IN_FRONT}{open}<{name}>{inside}</{name}>{close}</w:p>");
            let (kept, lost) = mend_and_say(&format!("{whole}{TAIL}"));
            assert_eq!((kept.as_str(), lost), (&*whole, false), "{name}");

            /* Wherever it breaks off: all of it, or nothing of it. */
            let from = IN_FRONT.len() + open.len();
            let to = from + format!("<{name}>{inside}").len();
            let gone = format!("{IN_FRONT}{open}{close}</w:p>");
            for cut in from + 1..to {
                let (left, lost) = mend_and_say(&whole[..cut]);
                if left == whole || !left.contains(&format!("<{name}>")) {
                    assert_eq!(left == whole, !lost && left != gone, "{cut}: {left}");
                    continue;
                }
                /* What broke off between two of its children is whole. */
                let end = left.find(&format!("</{name}>")).expect("an end");
                assert_eq!(left[..end], whole[..end], "{name} at {cut}");
                assert!(inside.contains(&whole[from..end][name.len() + 2..]) && !lost);
            }
        }
        /* One tag of it is damaged: the text behind it stays. */
        let line = format!(
            "{IN_FRONT}<w:r><w:drawing>{picture}</w:drawing></w:r><w:r><w:t>c</w:t></w:r></w:p>"
        );
        let hit = line.replacen("<wp:docPr", "<wp;docPr", 1);
        assert_eq!(
            mend_and_say(&format!("{hit}{TAIL}")),
            (
                format!("{IN_FRONT}<w:r></w:r><w:r><w:t>c</w:t></w:r></w:p>"),
                true
            )
        );
    }

    /// The text of a box is mended as any other; around paragraphs a choice
    /// between two readings holds text and stays.
    #[test]
    fn a_box_whose_text_is_mended_stays() {
        let boxed = |text: &str| {
            format!("<w:p><w:r><w:pict><w:txbxContent>{text}</w:txbxContent></w:pict></w:r></w:p>")
        };
        let broken = boxed("<w:p><w:r><w:t>a</w:p>");
        let whole = boxed("<w:p><w:r><w:t>a</w:t></w:r></w:p>");
        assert_eq!(mend_and_say(&format!("{broken}{TAIL}")), (whole, false));
        assert_eq!(
            mend_and_say("<mc:AlternateContent><mc:Choice><w:p><w:r><w:t>a"),
            (
                "<mc:AlternateContent><mc:Choice><w:p><w:r><w:t>a</w:t></w:r></w:p></mc:Choice>\
                 </mc:AlternateContent>"
                    .to_string(),
                false
            )
        );
    }

    #[test]
    fn sound_markup_stays_as_it_is() {
        let sound = "<w:p w:rsidR=\"1\"><w:pPr><w:sectPr/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>a</w:t>\
                     <w:br/><w:t xml:space=\"preserve\"> b</w:t></w:r></w:p><w:sdt><w:sdtPr/><w:sdtContent>\
                     <w:tbl><w:tblPr/><w:tr><w:tc><w:tcPr/><w:p/></w:tc></w:tr></w:tbl></w:sdtContent>\
                     </w:sdt><w:p/><w:sectPr><w:pgSz w:w=\"1\"/></w:sectPr>";
        assert_eq!(mend(&format!("{sound}{TAIL}")), sound);
    }

    #[test]
    fn a_part_that_breaks_off_ends_where_it_breaks() {
        for (cut, mended) in [
            (
                "<w:p><w:r><w:t>Hello wor",
                "<w:p><w:r><w:t>Hello wor</w:t></w:r></w:p>",
            ),
            (
                "<w:p><w:r><w:t>a &am",
                "<w:p><w:r><w:t>a </w:t></w:r></w:p>",
            ),
            ("<w:p/><w:p w:rsidR=\"00", "<w:p/>"),
            (
                "<w:tbl><w:tblPr/><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc><w:tc><w:tcPr>",
                "<w:tbl><w:tblPr/><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc><w:tc><w:tcPr>\
                 </w:tcPr><w:p/></w:tc></w:tr></w:tbl><w:p/>",
            ),
            ("<w:p/><w:tbl><w:tblPr/><w:tr><w:trPr>", "<w:p/>"),
        ] {
            assert_eq!(mend(cut), mended, "{cut}");
        }
        /* Half a letter: ب is two bytes. */
        let cut = [HEAD.as_bytes(), b"<w:p><w:r><w:t>\xD8\xA8\xD8"].concat();
        let out = String::from_utf8(mended(&cut, 256).unwrap().xml).expect("utf-8");
        assert!(out.contains("<w:t>\u{628}</w:t>"), "{out}");
    }

    #[test]
    fn tags_that_do_not_belong_together_keep_every_word() {
        for (broken, mended) in [
            /* An end tag is missing, one is too many. */
            (
                "<w:p><w:r><w:t>a</w:p><w:p><w:r><w:t>b</w:t></w:r></w:r></w:p>",
                "<w:p><w:r><w:t>a</w:t></w:r></w:p><w:p><w:r><w:t>b</w:t></w:r></w:p>",
            ),
            /* A paragraph in a paragraph. */
            (
                "<w:p><w:r><w:t>a</w:t></w:r><w:p><w:r><w:t>b</w:t></w:r></w:p></w:p>",
                "<w:p><w:r><w:t>a</w:t></w:r></w:p><w:p><w:r><w:t>b</w:t></w:r></w:p>",
            ),
            /* Text without its run and its paragraph. */
            (
                "<w:t>a</w:t><w:p/>",
                "<w:p><w:r><w:t>a</w:t></w:r></w:p><w:p/>",
            ),
            /* The end of a cell and its row is missing. */
            (
                "<w:tbl><w:tr><w:tc><w:p/><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p/>",
                "<w:tbl><w:tr><w:tc><w:p/></w:tc></w:tr><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p/>",
            ),
            /* A row whose table is gone gives its text to the page. */
            (
                "<w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc></w:tr></w:tbl>",
                "<w:p><w:r><w:t>a</w:t></w:r></w:p>",
            ),
            /* A name that is none. */
            (
                "<w:p><w;r></w;r><w:r a;=\"1\" b=\"2\"/></w:p>",
                "<w:p><w:r b=\"2\"/></w:p>",
            ),
        ] {
            assert_eq!(mend(&format!("{broken}{TAIL}")), mended, "{broken}");
        }
    }

    #[test]
    fn what_stands_behind_the_end_is_not_lost() {
        let twice = format!("<w:p/>{TAIL}{HEAD}<w:p><w:r><w:t>b</w:t></w:r></w:p>{TAIL}");
        assert_eq!(mend(&twice), "<w:p/><w:p><w:r><w:t>b</w:t></w:r></w:p>");
    }

    #[test]
    fn the_end_of_a_box_is_not_the_end_of_the_text_around_it() {
        let boxed = "<w:p><w:r><w:pict><w:box><w:txbxContent></w:p><w:p/></w:txbxContent>\
                     </w:box></w:pict></w:r></w:p>";
        assert_eq!(
            mend(&format!("{boxed}{TAIL}")),
            boxed.replacen("</w:p>", "", 1)
        );
    }

    #[test]
    fn no_element_is_no_part() {
        assert!(mended(b"", 256).is_none());
        assert!(mended(b"\x00\x01 nothing", 256).is_none());
        assert_eq!(words_only(b"<w:document><w:body><w:p/>"), None);
    }

    #[test]
    fn hostile_markup_ends() {
        let started = std::time::Instant::now();
        let deep = format!("{HEAD}{}", "<w:sdt>".repeat(200_000));
        assert!(mended(deep.as_bytes(), 256).is_some());
        let unreadable = format!("{HEAD}{}", "<!--".repeat(500_000));
        assert!(mended(unreadable.as_bytes(), 256).is_some());
        assert!(started.elapsed().as_secs() < 60);
    }

    #[test]
    fn the_words_alone_are_paragraphs() {
        let xml = "<x:document><x:body><x:p><x:r><x:t>a &amp; b</x:t><x:tab/></x:r><x:tbl><x:p><x:t>c</x:t>";
        let out = String::from_utf8(words_only(xml.as_bytes()).expect("words")).expect("utf-8");
        assert_eq!(crate::opc::well_formed::defects(out.as_bytes()), None);
        for text in [
            "preserve\">a &amp; b</w:t><w:tab/></w:r></w:p><w:p>",
            ">c</w:t></w:r></w:p>",
        ] {
            assert!(out.contains(text), "{out}");
        }
    }
}
