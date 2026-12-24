//! Issue #858 — the reader of Office Math (OMML, ECMA-376 Part 1 §22.1):
//! one `<m:oMath>` / `<m:oMathPara>` element into the
//! [`engine::math::MathFormula`] a paragraph's inline object holds.
//!
//! What a save writes is the element's own bytes
//! ([`engine::InlineObject::source_xml`]), so whatever this reader does not
//! model is still in the file: an element it does not know shows the text
//! inside it, a property it does not know is passed over. An edit (issue
//! #898) makes new bytes of the tree and of the old ones ([`write`]).
//!
//! The walk keeps its own stack (a formula nests as deep as its author, or an
//! attacker, wants) and builds through [`engine::math::MathBuilder`], which
//! bounds the tree.
//!
//! Defaults follow the schema's prose (§22.1.2): an absent property is its
//! element's default, a toggle without a value is on, a character property
//! with an empty value is "no character".

use crate::error::DocxError;
use crate::opc::well_formed;
use crate::parts::document::CommentEvent;
use crate::schema::ct_rpr::{attr_val, fold_rpr_fragment};
use crate::schema::grab_bag::{
    NamespaceScope, bound_by_root, capture_subtree, fragment_qname, unbound_prefixes,
};
use crate::schema::ns_normalize::canonicalize_prefixes;
use crate::schema::{comment_anchors, family, mce};
use engine::html_field::may_be_pasted;
use engine::math::{
    BoxLines, FractionKind, LimitPlace, MAX_MATH_COLUMNS, MathAlphabet, MathArg, MathBlockAlign,
    MathBuilder, MathColumnAlign, MathFormat, MathFormula, MathGap, MathJustify, MathKind,
    MathOrigin, MathRun,
};
use engine::{CommentAnchorKind, InlineKind, InlineObject, SpanStyle};
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::PrefixDeclaration;
use quick_xml::reader::Reader;
use quick_xml::writer::Writer;
use std::borrow::Cow;
use std::sync::Arc;

#[path = "omml_change.rs"]
mod change;
#[path = "omml_index.rs"]
mod index;
#[path = "omml_look.rs"]
mod look;
#[path = "omml_write.rs"]
mod write;
pub(crate) use change::whole_change;
pub(crate) use look::look_span;
pub use write::{OpenFormula, formula_from, new_formula, open_formula};

/// The character style of "Type equation here." in a formula nobody wrote in.
const PLACEHOLDER_STYLE: &str = "PlaceholderText";

/// The namespace of Office Math (Transitional).
pub(crate) const NS_MATH: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";

/// The element of a formula: `<m:oMath>` in a line of text, `<m:oMathPara>`
/// for one that stands on its own.
pub(crate) fn is_formula(name: &[u8]) -> bool {
    matches!(name, b"m:oMath" | b"m:oMathPara")
}

/// `<x:oMath xmlns:x="…/math">`: a formula that binds another prefix than `m`
/// itself. (A part whose ROOT does is respelled before it is read,
/// `schema::ns_normalize`.)
pub(crate) fn is_self_bound_formula(e: &BytesStart) -> bool {
    let name = e.name();
    matches!(name.local_name().as_ref(), b"oMath" | b"oMathPara")
        && !is_formula(name.as_ref())
        && e.attributes().flatten().any(|a| {
            let binds = match a.key.as_namespace_binding() {
                Some(PrefixDeclaration::Default) => name.prefix().is_none(),
                Some(PrefixDeclaration::Named(p)) => {
                    name.prefix().is_some_and(|own| own.as_ref() == p)
                }
                None => false,
            };
            binds
                && std::str::from_utf8(&a.value)
                    .is_ok_and(|uri| family::canonical_prefix_for(uri) == Some("m"))
        })
}

/// The object the formula element `xml` is in a paragraph's text, at byte
/// `at`: what it says, and its bytes. `None` when there is nothing to see in
/// it (`<m:oMath></m:oMath>`), or its names cannot be brought to the prefix
/// `m`: the caller keeps such an element as markup.
pub(crate) fn formula_object(at: u32, xml: &[u8], ns: &NamespaceScope) -> Option<InlineObject> {
    let respelled;
    let xml: &[u8] = if is_formula(fragment_qname(xml)) {
        xml
    } else {
        respelled = canonicalize_prefixes(xml).ok()?;
        &respelled
    };
    let formula = read_formula(xml);
    (!formula.is_blank()).then(|| InlineObject {
        at,
        kind: InlineKind::Math {
            formula: Arc::new(formula),
        },
        anchor: None,
        source_xml: Some(self_bound(xml, ns)),
        drawing: None,
        look: None,
    })
}

/// Issue #858 — the bytes a formula is written with: its source element.
/// One without (no reader makes one, but a restored snapshot may hold it)
/// becomes a formula of its linear text rather than nothing. `over`: the
/// span over it ([`look`]).
pub fn formula_xml<'a>(
    source: Option<&'a [u8]>,
    formula: &MathFormula,
    over: &SpanStyle,
) -> Cow<'a, [u8]> {
    let xml = source.map_or_else(
        || {
            let mut xml =
                format!("<m:oMath xmlns:m=\"{NS_MATH}\"><m:r><m:t xml:space=\"preserve\">");
            crate::writer::push_escaped(&formula.linear_text(), &mut xml);
            xml.push_str("</m:t></m:r></m:oMath>");
            Cow::Owned(xml.into_bytes())
        },
        Cow::Borrowed,
    );
    look::with_look(xml, formula, over)
}

/// The comment anchors inside a formula's bytes. A formula is one object in
/// the text: a range that starts in it starts in front of it, one that ends
/// in it ends behind it.
pub(crate) fn comment_events_in(
    xml: &[u8],
    block: u32,
    at: u32,
) -> impl Iterator<Item = CommentEvent> {
    comment_anchors::anchors_in(xml)
        .into_iter()
        .map(move |anchor| CommentEvent {
            kind: anchor.kind,
            id: anchor.id,
            pos: engine::LogicalPos {
                path: engine::BlockPath::top(block),
                offset: match anchor.kind {
                    CommentAnchorKind::RangeStart => at,
                    CommentAnchorKind::RangeEnd | CommentAnchorKind::Reference => {
                        at + '\u{FFFC}'.len_utf8() as u32
                    }
                },
            },
        })
}

/// `xml` with every namespace prefix it uses bound: by the root of its part,
/// as almost every file has it, or — where an element in between declared it
/// — on the formula's own start tag. A formula has nothing but its bytes to
/// be written from, so it may not be left out for a missing declaration.
fn self_bound(xml: &[u8], ns: &NamespaceScope) -> Vec<u8> {
    if bound_by_root(xml, ns) {
        return xml.to_vec();
    }
    let family = ns
        .uri("w")
        .and_then(family::family_of_w_uri)
        .unwrap_or_default();
    let name_end = xml
        .iter()
        .position(|b| b.is_ascii_whitespace() || matches!(b, b'>' | b'/'))
        .unwrap_or(xml.len());
    let mut out = xml[..name_end].to_vec();
    for prefix in unbound_prefixes(xml) {
        if ns.uri(&prefix).is_none() {
            let uri = well_formed::binding_for(&prefix, family);
            out.extend_from_slice(format!(" xmlns:{prefix}=\"{uri}\"").as_bytes());
        }
    }
    out.extend_from_slice(&xml[name_end..]);
    out
}

/// A formula from the clipboard ([`engine::html_math`]): `xml` holds one
/// formula element and nothing else. `None` when it does not, or cannot be
/// read.
///
/// The bytes come from outside the document, so only what makes the formula
/// is taken: its own elements, its runs' text and formatting, and whole
/// fields (the number of an equation, issue #1002). What means something only
/// where it was written — a relationship, an annotation, a bookmark, a tracked
/// change's record — is left out, and the namespaces are declared on the
/// element itself: it may land in any part.
pub fn pasted_formula(xml: &str) -> Option<InlineObject> {
    let xml = transplanted(xml.as_bytes())?;
    if well_formed::defects(&xml).is_some() {
        return None;
    }
    formula_object(0, &xml, &NamespaceScope::default())
}

/// The most elements a pasted formula may have open at once: room for every
/// formula the tree takes ([`engine::math::MAX_MATH_DEPTH`]), and half of what
/// a part of the file it is saved in may nest (`opc::limits`).
const MAX_PASTED_DEPTH: usize = 128;

/// What becomes of an element in a formula that moves to another document.
enum Transplant {
    Keep,
    /// Its content, without the element.
    Content,
    Leave,
}

fn transplant(name: &[u8], parent: Option<&[u8]>, fields: bool) -> Transplant {
    match name {
        b"w:fldChar" | b"w:instrText" if fields => Transplant::Keep,
        b"w:fldSimple" => Transplant::Content,
        b"w:ins" | b"w:moveTo" if parent != Some(b"w:rPr") => Transplant::Content,
        b"w:ins" | b"w:moveTo" | b"w:del" | b"w:moveFrom" | b"w:rPrChange" => Transplant::Leave,
        b"w:r" | b"w:rPr" | b"w:t" | b"w:br" | b"w:cr" | b"w:tab" | b"w:sym"
        | b"w:noBreakHyphen" | b"w:softHyphen" => Transplant::Keep,
        b"w:smartTag" | b"w:sdt" | b"w:sdtContent" | b"w:customXml" | b"w:hyperlink" => {
            Transplant::Content
        }
        _ if name.starts_with(b"m:") => Transplant::Keep,
        /* A run property. */
        _ if name.starts_with(b"w:") && parent == Some(b"w:rPr") => Transplant::Keep,
        _ => Transplant::Leave,
    }
}

/// Issue #1002 — whether every complex field in `xml` begins and ends there
/// and is one that `may` be brought, by its code.
pub(crate) fn has_whole_fields(xml: &[u8], may: impl Fn(&str) -> bool) -> Option<bool> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    /* The codes of the open fields, `None` past the separator. */
    let mut open: Vec<Option<String>> = Vec::new();
    let mut in_code = false;
    loop {
        match reader.read_event_into(&mut buf).ok()? {
            Event::Start(e) | Event::Empty(e) if e.name().as_ref() == b"w:fldChar" => {
                let kind = e.try_get_attribute("w:fldCharType").ok()??.value;
                let ends_code = matches!(&*kind, b"separate" | b"end");
                if ends_code && let Some(code) = open.last_mut()?.take() {
                    if !may(code.trim()) {
                        return Some(false);
                    }
                } else if &*kind == b"separate" {
                    return Some(false);
                }
                match &*kind {
                    b"begin" if open.len() < MAX_PASTED_DEPTH => open.push(Some(String::new())),
                    b"separate" => {}
                    b"end" => drop(open.pop()),
                    _ => return Some(false),
                }
            }
            Event::Start(e) if e.name().as_ref() == b"w:instrText" => in_code = true,
            Event::End(e) if e.name().as_ref() == b"w:instrText" => in_code = false,
            Event::Text(t) if in_code => {
                if let Some(Some(code)) = open.last_mut() {
                    code.push_str(&t.unescape().ok()?);
                }
            }
            Event::Eof => return Some(open.is_empty()),
            _ => {}
        }
        buf.clear();
    }
}

fn transplanted(xml: &[u8]) -> Option<Vec<u8>> {
    let fields = has_whole_fields(xml, may_be_pasted).unwrap_or(false);
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut writer = Writer::new(Vec::with_capacity(xml.len() + 80));
    let mut buf = Vec::new();
    /* The open elements, `None` for one that is not written. */
    let mut open: Vec<Option<Vec<u8>>> = Vec::new();
    let mut root_seen = false;
    loop {
        let event = reader.read_event_into(&mut buf).ok()?;
        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let name = e.name().as_ref().to_vec();
                if open.is_empty() {
                    if root_seen || !is_formula(&name) {
                        return None;
                    }
                    root_seen = true;
                }
                if open.len() == MAX_PASTED_DEPTH {
                    return None;
                }
                let parent = open.iter().rev().flatten().next().map(Vec::as_slice);
                let empty = matches!(event, Event::Empty(_));
                match transplant(&name, parent, fields) {
                    Transplant::Keep => {
                        let mut tag = BytesStart::new(std::str::from_utf8(&name).ok()?);
                        if open.is_empty() {
                            tag.push_attribute(("xmlns:m", NS_MATH));
                        }
                        for a in e.attributes() {
                            let a = a.ok()?;
                            let key = a.key.as_ref();
                            if key.starts_with(b"m:")
                                || key.starts_with(b"w:")
                                || key == b"xml:space"
                            {
                                tag.push_attribute(a);
                            }
                        }
                        writer
                            .write_event(if empty {
                                Event::Empty(tag)
                            } else {
                                Event::Start(tag)
                            })
                            .ok()?;
                        if !empty {
                            open.push(Some(name));
                        }
                    }
                    Transplant::Content if !empty => open.push(None),
                    Transplant::Leave if !empty => {
                        let end = e.to_end().into_owned();
                        reader.read_to_end_into(end.name(), &mut Vec::new()).ok()?;
                    }
                    Transplant::Content | Transplant::Leave => {}
                }
            }
            Event::End(e) => {
                if open.pop()?.is_some() {
                    writer.write_event(Event::End(e)).ok()?;
                }
            }
            Event::Text(t) if !open.is_empty() => writer.write_event(Event::Text(t)).ok()?,
            Event::CData(t) if !open.is_empty() => writer.write_event(Event::CData(t)).ok()?,
            Event::Text(t) if t.iter().all(u8::is_ascii_whitespace) => {}
            Event::Text(_) | Event::CData(_) => return None,
            Event::Eof => return (root_seen && open.is_empty()).then(|| writer.into_inner()),
            Event::Comment(_) | Event::PI(_) | Event::Decl(_) | Event::DocType(_) => {}
        }
        buf.clear();
    }
}

/// Read one formula element. Issue #857 — runs that are hidden text are left
/// out while others show; a formula hidden as a whole keeps them, for it is
/// the span over it that hides it ([`vanish_span`]) and can be taken away.
pub fn read_formula(xml: &[u8]) -> MathFormula {
    let walk = Walk::over_shown(xml, false);
    walk.tree.finish(walk.display, walk.justify)
}

/// What an open element is to the walk.
enum Frame {
    /// It opened a node of the tree, which its end closes.
    Node { hidden: Hidden },
    /// `<m:fPr>`, `<m:naryPr>`, …: the properties of the object around it.
    Properties,
    /// An element inside them (`<m:mcs>`).
    Property,
    /// `<m:mc>`: columns of a matrix.
    Columns,
    /// `<m:r>`, or a `<w:r>` between a formula's runs.
    Run,
    /// `<m:rPr>`.
    RunProperties,
    /// `<m:t>` / `<w:t>`: character data is the run's text.
    Text,
    /// `<mc:AlternateContent>`: one branch is read.
    Alternate { taken: bool, in_run: bool },
    /// Anything else: what it holds reads as if it were not there — inside a
    /// run, as the run's content.
    Through { in_run: bool },
}

impl Frame {
    fn in_run(&self) -> bool {
        match self {
            Frame::Run => true,
            Frame::Through { in_run } | Frame::Alternate { in_run, .. } => *in_run,
            _ => false,
        }
    }
}

/// What to do with a start tag.
enum Enter {
    Open(Frame),
    /// The run's `<w:rPr>`.
    RunFormat,
    /// An object's `<m:ctrlPr>`.
    ControlFormat,
    /// Leave the element out.
    Skip,
}

/// Arguments the object's properties hide (`<m:degHide>` …).
#[derive(Clone, Copy, Default)]
struct Hidden {
    degree: bool,
    sub: bool,
    sup: bool,
}

/// The open `<m:r>`.
#[derive(Default)]
struct Run {
    text: String,
    format: SpanStyle,
    /// `<m:nor>`, and a WordprocessingML run in a formula.
    normal: bool,
    /// `<m:sty>`: (bold, italic).
    style: Option<(bool, bool)>,
    alphabet: MathAlphabet,
    literal: bool,
    align: bool,
    /// `<m:brk>`: the run starts a line.
    starts_line: bool,
    /// Its number in the [`index::Index`].
    element: u32,
}

/// Properties that make sense only together, read before they are applied.
#[derive(Default)]
struct Pending {
    hidden: Hidden,
    row_rule: u32,
    row_value: u32,
    column_rule: u32,
    column_value: u32,
    /// `<m:groupChr>`: `pos` / `vertJc`, `true` = top.
    position_top: bool,
    baseline_top: Option<bool>,
    /// The open `<m:mc>`.
    column_count: usize,
    column_align: MathColumnAlign,
}

#[derive(Default)]
struct Walk {
    tree: MathBuilder,
    open: Vec<Frame>,
    /// How many of them are nodes: 1 = on a line of the formula itself.
    nodes: usize,
    display: bool,
    justify: MathJustify,
    run: Run,
    pending: Pending,
    /// The open line holds something.
    line_used: bool,
    /// A `<w:br/>` was read and nothing after it yet: the line it ends is
    /// closed by what follows, so a break in front of the next `<m:oMath>` —
    /// a line of its own already — is not a second one.
    broken: bool,
    /// What the runs say about hidden text.
    said: look::Said,
    /// Leave the hidden ones out.
    only_shown: bool,
    /// Where the elements lie, when an edit asks.
    index: Option<index::Index>,
    /// The bytes did not read to their end.
    broken_off: bool,
}

impl Walk {
    fn over(xml: &[u8], only_shown: bool, indexed: bool) -> Self {
        let mut walk = Walk {
            only_shown,
            index: indexed.then(index::Index::default),
            ..Walk::default()
        };
        /* A part's bytes were parsed before the formula was cut out of them;
        if they do not read after all, what was read stands. */
        walk.broken_off = walk.read(xml).is_err();
        walk
    }

    /// The walk that leaves hidden runs out while others show.
    fn over_shown(xml: &[u8], indexed: bool) -> Self {
        let walk = Walk::over(xml, false, indexed);
        match walk.said.in_part() {
            true => Walk::over(xml, true, indexed),
            false => walk,
        }
    }

    fn read(&mut self, xml: &[u8]) -> Result<(), DocxError> {
        let mut reader = Reader::from_reader(xml);
        reader.config_mut().trim_text(false);
        let mut buf = Vec::new();
        loop {
            let start = reader.buffer_position() as usize;
            let event = reader.read_event_into(&mut buf)?;
            let end = reader.buffer_position() as usize;
            match event {
                Event::Start(e) => match self.enter(&e) {
                    Enter::Open(frame) => {
                        self.index_open(&frame, e.name().as_ref(), start..end);
                        self.open.push(frame);
                    }
                    whole => {
                        let bytes = capture_subtree(xml, start, &mut reader, &e)?;
                        if matches!(whole, Enter::RunFormat) {
                            self.index_properties(reader.buffer_position() as usize);
                        }
                        self.whole(whole, &bytes.unwrap_or_default());
                    }
                },
                Event::Empty(e) => match self.enter(&e) {
                    Enter::Open(frame) => {
                        self.index_open(&frame, e.name().as_ref(), start..end);
                        self.leave(frame);
                        self.index_close(e.name().as_ref(), end..end);
                    }
                    Enter::RunFormat => self.index_properties(end),
                    Enter::ControlFormat | Enter::Skip => {}
                },
                Event::End(e) => {
                    if let Some(frame) = self.open.pop() {
                        self.leave(frame);
                        self.index_close(e.name().as_ref(), start..end);
                    }
                }
                Event::Text(t) if matches!(self.open.last(), Some(Frame::Text)) => {
                    self.push_text(&t.unescape()?);
                }
                Event::CData(t) if matches!(self.open.last(), Some(Frame::Text)) => {
                    self.push_text(&String::from_utf8_lossy(&t));
                }
                Event::Eof => return Ok(()),
                _ => {}
            }
            buf.clear();
        }
    }

    /// Text of the open run. A line end inside it is white space of the
    /// file; an object's sentinel stands for nothing here.
    fn push_text(&mut self, text: &str) {
        self.run
            .text
            .extend(text.chars().filter(|&c| c != '\u{FFFC}').map(|c| match c {
                '\n' | '\r' | '\t' => ' ',
                c => c,
            }));
    }

    fn enter(&mut self, e: &BytesStart) -> Enter {
        let name = e.name();
        let name = name.as_ref();
        let in_run = self.open.last().is_some_and(Frame::in_run);
        let through = Frame::Through { in_run };
        match self.open.last_mut() {
            Some(Frame::Properties | Frame::Property | Frame::Columns) => {
                return self.property(name, e);
            }
            Some(Frame::RunProperties) => {
                self.run_property(name, e);
                return Enter::Open(through);
            }
            Some(Frame::Alternate { taken, .. }) => {
                let take = !*taken
                    && match name {
                        b"mc:Choice" => mce::choice_selectable(None, e),
                        b"mc:Fallback" => true,
                        _ => false,
                    };
                *taken |= take;
                return if take {
                    Enter::Open(through)
                } else {
                    Enter::Skip
                };
            }
            _ => {}
        }
        if in_run {
            match name {
                b"m:rPr" => return Enter::Open(Frame::RunProperties),
                b"w:rPr" => return Enter::RunFormat,
                _ => {}
            }
        }
        if let Some(kind) = object(name) {
            self.flush_run();
            self.settle_break();
            return Enter::Open(self.node(kind));
        }
        if let Some(arg) = argument(name) {
            let hidden = match self.open.last() {
                Some(Frame::Node { hidden }) => match arg {
                    MathArg::Degree => hidden.degree,
                    MathArg::Sub => hidden.sub,
                    MathArg::Sup => hidden.sup,
                    _ => false,
                },
                _ => false,
            };
            return if hidden {
                Enter::Skip
            } else {
                Enter::Open(self.node(MathKind::Arg(arg)))
            };
        }
        match name {
            b"m:oMathPara" => {
                self.display |= self.open.is_empty();
                Enter::Open(through)
            }
            b"m:jc" => {
                self.justify = match value(e).as_str() {
                    "left" => MathJustify::Left,
                    "right" => MathJustify::Right,
                    "center" => MathJustify::Center,
                    _ => MathJustify::CenterGroup,
                };
                Enter::Open(through)
            }
            b"m:oMath" if self.nodes == 0 => {
                self.line_used = false;
                self.broken = false;
                Enter::Open(self.node(MathKind::Line))
            }
            b"m:r" | b"w:r" => {
                self.start_run(name == b"w:r");
                Enter::Open(Frame::Run)
            }
            b"m:t" | b"w:t" => {
                if !in_run {
                    self.start_run(name == b"w:t");
                }
                Enter::Open(Frame::Text)
            }
            b"w:br" | b"w:cr" => {
                self.index_mixed();
                self.flush_run();
                self.line_break();
                Enter::Open(through)
            }
            b"w:tab" | b"w:noBreakHyphen" | b"w:sym" if in_run => {
                self.index_mixed();
                self.run.text.push(match name {
                    b"w:tab" => ' ',
                    b"w:noBreakHyphen" => engine::run_content::NON_BREAKING_HYPHEN,
                    _ => engine::run_content::symbol_char(
                        &attr_val(e, b"w:font").unwrap_or_default(),
                        &attr_val(e, b"w:char").unwrap_or_default(),
                    ),
                });
                Enter::Open(through)
            }
            b"m:argSz" => {
                if let (Ok(step), Some(node)) = (value(e).parse(), self.tree.current()) {
                    node.format.size_step = step;
                }
                Enter::Open(through)
            }
            b"m:argPr" | b"m:oMathParaPr" => Enter::Open(through),
            _ if name.starts_with(b"m:") && name.ends_with(b"Pr") && name != b"m:ctrlPr" => {
                self.pending = Pending::default();
                Enter::Open(Frame::Properties)
            }
            b"mc:AlternateContent" => Enter::Open(Frame::Alternate {
                taken: false,
                in_run,
            }),
            /* Text a reviewer deleted, and what is no text at all. */
            b"m:ctrlPr" | b"w:del" | b"w:moveFrom" | b"w:drawing" | b"w:pict" | b"w:object"
            | b"w:sdtPr" | b"w:sdtEndPr" => Enter::Skip,
            _ => Enter::Open(through),
        }
    }

    fn start_run(&mut self, normal: bool) {
        self.flush_run();
        self.run = Run {
            normal,
            ..Run::default()
        };
    }

    fn whole(&mut self, what: Enter, xml: &[u8]) {
        match what {
            Enter::RunFormat => fold_rpr_fragment(xml, &mut self.run.format),
            Enter::ControlFormat => {
                if let Some(node) = self.tree.current() {
                    let mut style = SpanStyle::default();
                    if let Some(rpr) = first_run_properties(xml) {
                        fold_rpr_fragment(rpr, &mut style);
                    }
                    node.format = format_of(&style);
                }
            }
            Enter::Open(_) | Enter::Skip => {}
        }
    }

    fn leave(&mut self, frame: Frame) {
        match frame {
            Frame::Node { .. } => {
                self.flush_run();
                self.index_node();
                self.tree.close();
                self.nodes -= 1;
            }
            Frame::Run => self.flush_run(),
            Frame::Properties => self.settle_properties(),
            Frame::Columns => {
                let Pending {
                    column_count,
                    column_align,
                    ..
                } = self.pending;
                if let Some(MathKind::Matrix { columns, .. }) =
                    self.tree.current().map(|n| &mut n.kind)
                {
                    let room = MAX_MATH_COLUMNS.saturating_sub(columns.len());
                    columns.extend(std::iter::repeat_n(column_align, column_count.min(room)));
                }
            }
            Frame::RunProperties
            | Frame::Property
            | Frame::Text
            | Frame::Alternate { .. }
            | Frame::Through { .. } => {}
        }
    }

    fn node(&mut self, kind: MathKind) -> Frame {
        self.tree.open(kind, MathFormat::default());
        self.nodes += 1;
        Frame::Node {
            hidden: Hidden::default(),
        }
    }

    /// Hand the text the run holds so far to the tree.
    fn flush_run(&mut self) {
        if !self.run.text.is_empty() {
            let vanish = self.run.format.vanish;
            self.said.note(vanish);
            if self.only_shown && vanish == Some(true) {
                self.run.text.clear();
            }
        }
        if self.run.text.is_empty() && !self.run.align {
            return;
        }
        if std::mem::take(&mut self.run.starts_line) {
            if let Some(element) = self
                .index
                .as_mut()
                .and_then(|index| index.element(self.run.element))
            {
                element.starts_line = true;
            }
            self.broken |= self.nodes == 1 && self.line_used;
        }
        self.settle_break();
        let run = &mut self.run;
        let on = |toggle: Option<bool>| toggle.unwrap_or(false);
        let family = |f: &Option<engine::FontFamily>| f.as_ref().map(|f| f.id().to_owned());
        let (bold, italic) = match run.style {
            _ if run.normal => (on(run.format.bold), on(run.format.italic)),
            Some(style) => style,
            None => (false, true),
        };
        let (font_family, font_family_cs) = if run.normal {
            (
                family(&run.format.font_family),
                family(&run.format.font_family_cs),
            )
        } else {
            (None, None)
        };
        let read = MathRun {
            text: std::mem::take(&mut run.text),
            alphabet: run.alphabet,
            bold,
            italic,
            normal_text: run.normal,
            literal: run.literal,
            align_here: std::mem::take(&mut run.align),
            font_family,
            font_family_cs,
            placeholder: run.format.char_style.as_deref() == Some(PLACEHOLDER_STYLE),
        };
        let format = format_of(&run.format);
        if let Some(index) = &mut self.index {
            index.run_read(run.element, MathKind::Run(read.clone()), format);
            self.tree.next_run_from(MathOrigin(run.element));
        }
        self.tree.run(read, format);
    }

    /// Something follows: the line break in front of it is one.
    fn settle_break(&mut self) {
        if self.nodes == 1 {
            if std::mem::take(&mut self.broken) {
                self.next_line();
            }
            self.line_used = true;
        }
    }

    /// `<w:br/>`. Inside an object it breaks nothing.
    fn line_break(&mut self) {
        if self.nodes == 1 && std::mem::replace(&mut self.broken, true) {
            self.next_line();
        }
    }

    fn next_line(&mut self) {
        self.tree.close();
        self.tree.open(MathKind::Line, MathFormat::default());
        self.line_used = false;
    }

    /// `<m:rPr>`'s children.
    fn run_property(&mut self, name: &[u8], e: &BytesStart) {
        let run = &mut self.run;
        match name {
            b"m:nor" => run.normal |= is_on(e),
            b"m:lit" => run.literal = is_on(e),
            b"m:aln" => run.align = is_on(e),
            b"m:brk" => run.starts_line = true,
            b"m:sty" => {
                run.style = Some(match value(e).as_str() {
                    "p" => (false, false),
                    "b" => (true, false),
                    "bi" => (true, true),
                    _ => (false, true),
                });
            }
            b"m:scr" => {
                run.alphabet = match value(e).as_str() {
                    "script" => MathAlphabet::Script,
                    "fraktur" => MathAlphabet::Fraktur,
                    "double-struck" => MathAlphabet::DoubleStruck,
                    "sans-serif" => MathAlphabet::SansSerif,
                    "monospace" => MathAlphabet::Monospace,
                    _ => MathAlphabet::Roman,
                };
            }
            _ => {}
        }
    }

    /// One property of the open object. Every object's properties are read
    /// here: a name means the same wherever it stands, and one the object
    /// does not have is passed over.
    fn property(&mut self, name: &[u8], e: &BytesStart) -> Enter {
        match name {
            b"m:ctrlPr" => return Enter::ControlFormat,
            b"m:mc" => {
                self.pending.column_count = 1;
                self.pending.column_align = MathColumnAlign::Center;
                return Enter::Open(Frame::Columns);
            }
            _ => {}
        }
        let text = value(e);
        let on = is_on(e);
        let number = text.trim().parse::<u32>().unwrap_or(0);
        let top = text == "top" || text == "t";
        let character = text.chars().next();
        let p = &mut self.pending;
        match name {
            b"m:degHide" => p.hidden.degree = on,
            b"m:subHide" => p.hidden.sub = on,
            b"m:supHide" => p.hidden.sup = on,
            b"m:rSpRule" => p.row_rule = number,
            b"m:rSp" => p.row_value = number,
            b"m:cGpRule" => p.column_rule = number,
            b"m:cGp" => p.column_value = number,
            b"m:count" => p.column_count = number.max(1) as usize,
            b"m:mcJc" => {
                p.column_align = match text.as_str() {
                    "left" => MathColumnAlign::Left,
                    "right" => MathColumnAlign::Right,
                    _ => MathColumnAlign::Center,
                };
            }
            b"m:pos" => p.position_top = top,
            b"m:vertJc" => p.baseline_top = Some(top),
            _ => {}
        }
        let Some(node) = self.tree.current() else {
            return Enter::Open(Frame::Property);
        };
        match (&mut node.kind, name) {
            (MathKind::Accent { mark }, b"m:chr")
            | (MathKind::GroupCharacter { mark, .. }, b"m:chr") => *mark = character,
            (MathKind::Nary { operator, .. }, b"m:chr") => *operator = character,
            (MathKind::Nary { limits, .. }, b"m:limLoc") => {
                *limits = match text.as_str() {
                    "undOvr" => Some(LimitPlace::UnderOver),
                    "subSup" => Some(LimitPlace::Beside),
                    _ => None,
                };
            }
            (MathKind::Nary { grow, .. } | MathKind::Delimiters { grow, .. }, b"m:grow") => {
                *grow = on;
            }
            (MathKind::Bar { above }, b"m:pos") => *above = top,
            (MathKind::Box { operator, .. }, b"m:opEmu") => *operator = on,
            (MathKind::Box { differential, .. }, b"m:diff") => *differential = on,
            (MathKind::BorderBox(lines), _) => border_box_line(lines, name, on),
            (MathKind::Delimiters { open, .. }, b"m:begChr") => *open = character,
            (MathKind::Delimiters { separator, .. }, b"m:sepChr") => *separator = character,
            (MathKind::Delimiters { close, .. }, b"m:endChr") => *close = character,
            (MathKind::EquationArray { full_width, .. }, b"m:maxDist") => *full_width = on,
            (
                MathKind::EquationArray { align, .. } | MathKind::Matrix { align, .. },
                b"m:baseJc",
            ) => {
                *align = match text.as_str() {
                    "top" | "t" => MathBlockAlign::Top,
                    "bottom" | "bot" | "b" => MathBlockAlign::Bottom,
                    _ => MathBlockAlign::Center,
                };
            }
            (MathKind::Fraction(kind), b"m:type") => {
                *kind = match text.as_str() {
                    "skw" => FractionKind::Skewed,
                    "lin" => FractionKind::Linear,
                    "noBar" => FractionKind::NoBar,
                    _ => FractionKind::Bar,
                };
            }
            (MathKind::Phantom { show, .. }, b"m:show") => *show = on,
            (MathKind::Phantom { zero_width, .. }, b"m:zeroWid") => *zero_width = on,
            (MathKind::Phantom { zero_ascent, .. }, b"m:zeroAsc") => *zero_ascent = on,
            (MathKind::Phantom { zero_descent, .. }, b"m:zeroDesc") => *zero_descent = on,
            _ => {}
        }
        Enter::Open(Frame::Property)
    }

    /// The object's properties ended: apply the ones that belong together.
    fn settle_properties(&mut self) {
        let Pending {
            hidden: hides,
            row_rule,
            row_value,
            column_rule,
            column_value,
            position_top,
            baseline_top,
            ..
        } = self.pending;
        if let Some(Frame::Node { hidden }) = self.open.last_mut() {
            *hidden = hides;
        }
        match self.tree.current().map(|n| &mut n.kind) {
            Some(MathKind::Matrix {
                row_gap,
                column_gap,
                ..
            }) => {
                *row_gap = gap(row_rule, row_value);
                *column_gap = gap(column_rule, column_value);
            }
            Some(MathKind::EquationArray { row_gap, .. }) => *row_gap = gap(row_rule, row_value),
            Some(MathKind::GroupCharacter {
                mark,
                above,
                mark_on_line,
            }) => {
                *above = position_top;
                /* `vertJc` names the edge of the whole that stands on the
                line. Without it a brace hangs from its base, and an arrow
                is written on: `A →(text) B`. */
                *mark_on_line = match baseline_top {
                    Some(top) => top == position_top,
                    None => position_top && mark.is_some_and(is_arrow),
                };
            }
            _ => {}
        }
    }
}

/// `<m:rSpRule>` / `<m:cGpRule>` with its value: 1, 1½, 2 natural units, an
/// exact distance in twentieths of a point, or a number of half units.
fn gap(rule: u32, value: u32) -> MathGap {
    let clamped = |v: u32| u16::try_from(v).unwrap_or(u16::MAX);
    match rule {
        1 => MathGap::Percent(150),
        2 => MathGap::Percent(200),
        3 => MathGap::Twips(clamped(value)),
        4 => MathGap::Percent(clamped(value.saturating_mul(50))),
        _ => MathGap::Percent(100),
    }
}

fn is_arrow(c: char) -> bool {
    matches!(c, '\u{2190}'..='\u{21FF}' | '\u{27F0}'..='\u{27FF}' | '\u{2900}'..='\u{297F}')
}

fn border_box_line(lines: &mut BoxLines, name: &[u8], on: bool) {
    match name {
        b"m:hideTop" => lines.top = !on,
        b"m:hideBot" => lines.bottom = !on,
        b"m:hideLeft" => lines.left = !on,
        b"m:hideRight" => lines.right = !on,
        b"m:strikeH" => lines.strike_horizontal = on,
        b"m:strikeV" => lines.strike_vertical = on,
        b"m:strikeBLTR" => lines.strike_rising = on,
        b"m:strikeTLBR" => lines.strike_falling = on,
        _ => {}
    }
}

/// The object an element is, with the values its absent properties have.
fn object(name: &[u8]) -> Option<MathKind> {
    Some(match name {
        b"m:acc" => MathKind::Accent {
            mark: Some('\u{0302}'),
        },
        b"m:bar" => MathKind::Bar { above: false },
        b"m:borderBox" => MathKind::BorderBox(BoxLines::default()),
        b"m:box" => MathKind::Box {
            operator: false,
            differential: false,
        },
        b"m:d" => MathKind::Delimiters {
            open: Some('('),
            separator: Some('|'),
            close: Some(')'),
            grow: true,
        },
        b"m:eqArr" => MathKind::EquationArray {
            align: MathBlockAlign::Center,
            row_gap: MathGap::default(),
            full_width: false,
        },
        b"m:f" => MathKind::Fraction(FractionKind::Bar),
        b"m:func" => MathKind::Function,
        b"m:groupChr" => MathKind::GroupCharacter {
            mark: Some('\u{23DF}'),
            above: false,
            mark_on_line: false,
        },
        b"m:limLow" => MathKind::Limit { above: false },
        b"m:limUpp" => MathKind::Limit { above: true },
        b"m:m" => MathKind::Matrix {
            columns: Vec::new(),
            align: MathBlockAlign::Center,
            row_gap: MathGap::default(),
            column_gap: MathGap::default(),
        },
        b"m:mr" => MathKind::MatrixRow,
        b"m:nary" => MathKind::Nary {
            operator: Some('∫'),
            limits: None,
            grow: false,
        },
        b"m:phant" => MathKind::Phantom {
            show: true,
            zero_width: false,
            zero_ascent: false,
            zero_descent: false,
        },
        b"m:rad" => MathKind::Radical,
        b"m:sPre" => MathKind::PreScripts,
        b"m:sSub" | b"m:sSubSup" | b"m:sSup" => MathKind::Scripts,
        _ => return None,
    })
}

fn argument(name: &[u8]) -> Option<MathArg> {
    Some(match name {
        b"m:e" => MathArg::Base,
        b"m:num" => MathArg::Numerator,
        b"m:den" => MathArg::Denominator,
        b"m:sub" => MathArg::Sub,
        b"m:sup" => MathArg::Sup,
        b"m:deg" => MathArg::Degree,
        b"m:fName" => MathArg::FunctionName,
        b"m:lim" => MathArg::Limit,
        _ => return None,
    })
}

/// `m:val`, empty when absent.
fn value(e: &BytesStart) -> String {
    attr_val(e, b"m:val").unwrap_or_default()
}

/// A toggle: on without a value (ECMA-376 `ST_OnOff`).
fn is_on(e: &BytesStart) -> bool {
    !matches!(value(e).as_str(), "0" | "false" | "off")
}

fn format_of(style: &SpanStyle) -> MathFormat {
    MathFormat {
        color: style.color,
        half_points: style.font_size.map(|pt| (pt * 2.0).round() as u16),
        size_step: 0,
    }
}

/// The first `<w:rPr>` element in an `<m:ctrlPr>` (a tracked change of the
/// object may stand around it).
fn first_run_properties(xml: &[u8]) -> Option<&[u8]> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    loop {
        let start = reader.buffer_position() as usize;
        match reader.read_event_into(&mut buf).ok()? {
            Event::Start(e) if e.name().as_ref() == b"w:rPr" => {
                let end = e.to_end().into_owned();
                reader.read_to_end_into(end.name(), &mut Vec::new()).ok()?;
                return xml.get(start..reader.buffer_position() as usize);
            }
            Event::Eof => return None,
            _ => {}
        }
        buf.clear();
    }
}

#[cfg(test)]
#[path = "omml_tests.rs"]
mod tests;
