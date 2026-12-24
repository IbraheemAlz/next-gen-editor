//! Issues #199 / #106 — attribute-level grab bag + in-paragraph source
//! markup, read and write sides.
//!
//! The element-level grab bags of #84 ([`crate::schema::grab_bag`]) keep
//! every unmodeled `<w:pPr>` / `<w:rPr>` *child*. What a regenerated
//! paragraph still lost is everything that is not a property child:
//!
//! - the attributes of `<w:p>` (`w:rsidR`, `w:rsidRDefault`, `w14:paraId`,
//!   `w14:textId`, …), `<w:r>` (`w:rsidR`, `w:rsidRPr`, `w:rsidDel`) and
//!   `<w:t>` (a bare `<w:t>` vs `xml:space="preserve"`);
//! - the unread attributes of *modeled* property children (`<w:u
//!   w:color>`, `<w:rFonts w:eastAsia w:hint>`, `<w:color w:themeColor>`,
//!   `<w:shd w:themeFill>`, …) and the source spelling of the property
//!   elements (`w:left` vs `w:start`, `<w:b w:val="1"/>`, attribute order);
//! - the source run boundaries (adjacent runs with equal formatting were
//!   coalesced into one span);
//! - in-paragraph markers the model does not represent (`<w:proofErr/>`,
//!   non-TOC bookmarks, permission ranges, text-less runs such as a lone
//!   `<w:lastRenderedPageBreak/>`, pretty-print whitespace).
//!
//! The reader records them on [`engine::SourceMarkup`] ([`MarkupCapture`]);
//! the writer ([`attrs_xml`], [`adopt_source_children`], and
//! `crate::writer`'s run walk) re-emits them:
//!
//! - `<w:p>` / `<w:r>` attributes: always (after any modeled attribute —
//!   neither element has one);
//! - the source `<w:pPr>` / `<w:rPr>` bytes: verbatim only while the model
//!   state they produced is unchanged (a *verified* passthrough); otherwise
//!   the element regenerates and each regenerated *empty* child adopts its
//!   source twin when that twin carries every regenerated attribute with
//!   the same value and differs only by extra attributes other than `w:val`
//!   ([`adopt_source_children`] — the #106 attribute bag for modeled
//!   elements: `<w:u w:val="single" w:color="FF0000"/>` keeps its colour
//!   when the run is bolded, but a changed font never inherits the source's
//!   `w:asciiTheme`, which would override it);
//! - markers and run boundaries: at their (remapped) text offsets.

use crate::schema::change_tag;
use crate::schema::grab_bag::{NamespaceScope, bound_by_root};
use engine::{
    CommentAnchor, CommentAnchorKind, MarkerRole, NumPr, ParaProperties, RunPad, SourceAttr,
    SourceChange, SourceMarker, SourceMarkup, SourcePPr, SourceRun, SpanStyle,
};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

/// Raw attributes of `e`, source order, values in their escaped form (a
/// `"` inside a single-quoted source value is re-escaped so the writer can
/// always paste into double quotes). An attribute whose prefix the writer
/// cannot bind (neither `w`, `xml`, declared on `e` itself, nor bound on
/// the part root) is dropped; the element's own `xmlns:*` declarations are
/// kept with it.
pub fn raw_attrs(e: &BytesStart, ns: &NamespaceScope) -> Vec<SourceAttr> {
    let own: Vec<Vec<u8>> = e
        .attributes()
        .flatten()
        .filter_map(|a| a.key.as_ref().strip_prefix(b"xmlns:").map(<[u8]>::to_vec))
        .collect();
    let (spellings, tail) = attr_spellings(e.attributes_raw());
    let mut out: Vec<SourceAttr> = Vec::new();
    for a in e.attributes().with_checks(false).flatten() {
        let key = a.key.as_ref();
        /* Issue #248 — the whitespace the source wrote before this
        attribute (a start tag broken over several lines). */
        let source = spellings.iter().find(|s| s.name == key);
        let ws = source
            .map(|s| s.ws)
            .filter(|ws| *ws != b" ")
            .map(|ws| String::from_utf8_lossy(ws).into_owned());
        /* Issue #290 — quotes and white space behind the name. */
        let spelled = source
            .filter(|s| !s.is_plain())
            .map(|s| String::from_utf8_lossy(s.rest).into_owned());
        let bound = match key.iter().position(|&b| b == b':') {
            None => true,
            Some(i) => {
                let p = &key[..i];
                p == b"w"
                    || p == b"xml"
                    || p == b"xmlns"
                    || own.iter().any(|o| o == p)
                    || ns.uri(&String::from_utf8_lossy(p)).is_some()
            }
        };
        if !bound {
            continue;
        }
        let value = String::from_utf8_lossy(&a.value).replace('"', "&quot;");
        out.push(SourceAttr {
            name: String::from_utf8_lossy(key).into_owned(),
            value,
            ws,
            spelled,
        });
    }
    if !tail.is_empty() {
        let tail = String::from_utf8_lossy(tail);
        match out.last_mut() {
            Some(last) => {
                let mut rest = String::new();
                push_attr_value(last, &mut rest);
                last.spelled = Some(rest + &tail);
            }
            None => out.push(SourceAttr {
                ws: Some(tail.into_owned()),
                spelled: Some(String::new()),
                ..SourceAttr::default()
            }),
        }
    }
    out
}

/// One attribute as a start tag spells it.
struct AttrSpelling<'a> {
    name: &'a [u8],
    /// The white space in front of it.
    ws: &'a [u8],
    /// What stands behind the name, up to the closing quote.
    rest: &'a [u8],
}

impl AttrSpelling<'_> {
    fn is_plain(&self) -> bool {
        self.rest.starts_with(b"=\"")
    }
}

/// Issues #248 / #290 — every attribute in a raw start-tag attribute region
/// (quick-xml's `attributes_raw`: everything after the element name), and the
/// white space behind the last. A tolerant scanner: quoted values may hold any
/// byte, a malformed tail stops the scan (the attributes before it keep their
/// spelling, the rest fall back to the plain one).
fn attr_spellings(raw: &[u8]) -> (Vec<AttrSpelling<'_>>, &[u8]) {
    let mut out = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let ws_start = i;
        while i < raw.len() && raw[i].is_ascii_whitespace() {
            i += 1;
        }
        let ws = &raw[ws_start..i];
        let name_start = i;
        while i < raw.len() && raw[i] != b'=' && !raw[i].is_ascii_whitespace() {
            i += 1;
        }
        if i == raw.len() && name_start == i {
            return (out, ws);
        }
        if name_start == i || ws.is_empty() {
            break;
        }
        let name = &raw[name_start..i];
        let rest = i;
        while i < raw.len() && raw[i].is_ascii_whitespace() {
            i += 1;
        }
        if raw.get(i) != Some(&b'=') {
            break;
        }
        i += 1;
        while i < raw.len() && raw[i].is_ascii_whitespace() {
            i += 1;
        }
        let Some(&quote) = raw.get(i).filter(|q| **q == b'"' || **q == b'\'') else {
            break;
        };
        i += 1;
        while i < raw.len() && raw[i] != quote {
            i += 1;
        }
        if i >= raw.len() {
            break;
        }
        i += 1;
        out.push(AttrSpelling {
            name,
            ws,
            rest: &raw[rest..i],
        });
    }
    (out, b"")
}

/// ` name="value"` for every attribute, in order, or as the source spelled it
/// (issues #248 / #290).
pub fn attrs_xml(attrs: &[SourceAttr], out: &mut String) {
    for a in attrs {
        out.push_str(a.ws.as_deref().unwrap_or(" "));
        out.push_str(&a.name);
        push_attr_value(a, out);
    }
}

/// What stands behind the name of `a`.
fn push_attr_value(a: &SourceAttr, out: &mut String) {
    match &a.spelled {
        Some(spelled) => out.push_str(spelled),
        None => {
            out.push_str("=\"");
            out.push_str(&a.value);
            out.push('"');
        }
    }
}

/// Elements between two runs the model does not represent, which ride a
/// regenerated paragraph where they stand: the ones of WordprocessingML that
/// say something, and every element of another vocabulary (issue #290).
/// Comment ranges and references are deliberately NOT here: they are modeled at the tree
/// level (`DocumentTree::comment_ranges`), and a blind verbatim copy would
/// resurrect a comment the user deleted — they ride as *comment-anchor*
/// markers the writer verifies against the tree instead (issue #243,
/// [`MarkupCapture::comment_marker`]).
pub fn is_inline_marker(qname: &[u8]) -> bool {
    !qname.starts_with(b"w:")
        || matches!(
            qname,
            b"w:proofErr"
                | b"w:bookmarkStart"
                | b"w:bookmarkEnd"
                | b"w:permStart"
                | b"w:permEnd"
                | b"w:moveFromRangeStart"
                | b"w:moveFromRangeEnd"
                | b"w:moveToRangeStart"
                | b"w:moveToRangeEnd"
                | b"w:customXmlInsRangeStart"
                | b"w:customXmlInsRangeEnd"
                | b"w:customXmlDelRangeStart"
                | b"w:customXmlDelRangeEnd"
                | b"w:customXmlMoveFromRangeStart"
                | b"w:customXmlMoveFromRangeEnd"
                | b"w:customXmlMoveToRangeStart"
                | b"w:customXmlMoveToRangeEnd"
                | b"w:subDoc"
                | b"w:contentPart"
        )
}

/// The same of an element that closes itself. With content the walk reads
/// these: a result-less `<w:fldSimple …/>` produces no field in the model, a
/// smart tag or custom XML element around nothing no wrapper (issue #450), a
/// `<w:r/>` no text.
pub fn is_empty_inline_marker(qname: &[u8]) -> bool {
    is_inline_marker(qname)
        || matches!(
            qname,
            b"w:fldSimple" | b"w:smartTag" | b"w:customXml" | b"w:r"
        )
}

/// Issue #419 — the modeled attributes of a border edge beyond its style,
/// size and colour: `w:space` (points), `w:shadow`, `w:frame` (on/off,
/// `true` / `1` / `on`). Every other field default — the caller fills
/// those.
pub fn border_extras(e: &BytesStart) -> engine::BorderStroke {
    let attr = |name: &[u8]| crate::schema::ct_rpr::attr_val(e, name);
    let on = |name: &[u8]| attr(name).is_some_and(|v| matches!(v.trim(), "1" | "true" | "on"));
    engine::BorderStroke {
        space_pt: attr(b"w:space").and_then(|v| v.trim().parse().ok()),
        shadow: on(b"w:shadow"),
        frame: on(b"w:frame"),
        ..engine::BorderStroke::default()
    }
}

/// Issue #384 — [`is_modeled_textless_run_child`] for an EMPTY element
/// (`<w:pict/>`): an object container with no content models nothing,
/// so a run holding only such elements is kept verbatim like any other
/// text-less run instead of vanishing.
pub fn is_modeled_empty_run_child(qname: &[u8]) -> bool {
    is_modeled_textless_run_child(qname)
        && !matches!(
            qname,
            b"w:drawing" | b"w:pict" | b"w:object" | b"mc:AlternateContent"
        )
}

/// Issues #272 / #384 — an in-paragraph `<w:smartTag>` / `<w:customXml>`
/// wrapper whose start tag the reader just read (`reader` is right after
/// it, at byte `end` of `xml`): consume the whitespace and the property
/// child (`<w:smartTagPr>` / `<w:customXmlPr>`) that follow it, when there
/// is one, and return the byte where the wrapped content begins — the
/// opener ([`MarkupCapture::wrapper_content_start`]) is everything from
/// the start tag to there; the closer is the end tag. `None`: not a
/// wrapper of this kind. Without a property child nothing is consumed.
pub fn inline_wrapper_opener_end(
    qname: &[u8],
    xml: &[u8],
    reader: &mut Reader<&[u8]>,
    end: usize,
) -> Result<Option<(usize, &'static [u8])>, crate::error::DocxError> {
    let (pr, close): (&[u8], &'static [u8]) = match qname {
        b"w:smartTag" => (b"<w:smartTagPr", b"</w:smartTag>"),
        b"w:customXml" => (b"<w:customXmlPr", b"</w:customXml>"),
        _ => return Ok(None),
    };
    let rest = xml.get(end..).unwrap_or(&[]);
    let ws = rest.iter().take_while(|b| b.is_ascii_whitespace()).count();
    let follows = rest[ws..].starts_with(pr)
        && matches!(
            rest.get(ws + pr.len()),
            Some(b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n')
        );
    if !follows {
        return Ok(Some((end, close)));
    }
    let mut buf = Vec::new();
    loop {
        let at = reader.buffer_position() as usize;
        match reader.read_event_into(&mut buf)? {
            Event::Text(_) => {}
            Event::Start(e) => {
                let e = e.into_owned();
                crate::schema::grab_bag::capture_subtree(xml, at, reader, &e)?;
                break;
            }
            _ => break,
        }
        buf.clear();
    }
    Ok(Some((reader.buffer_position() as usize, close)))
}

/// Run children that carry modeled content even though they add no text
/// to the run (field machinery, note references). A text-less run holding
/// one of these regenerates from the model; any OTHER text-less run is
/// kept verbatim as a marker — a `<w:commentReference/>` run as a
/// *comment-anchor* marker (issue #243, [`MarkupCapture::run_comment_reference`]).
pub fn is_modeled_textless_run_child(qname: &[u8]) -> bool {
    matches!(
        qname,
        b"w:fldChar"
            | b"w:instrText"
            | b"w:delInstrText"
            | b"w:footnoteReference"
            | b"w:endnoteReference"
            | b"w:footnoteRef"
            | b"w:endnoteRef"
            | b"w:drawing"
            | b"w:pict"
            | b"w:object"
            | b"mc:AlternateContent"
    )
}

/// Issue #450 — the children of a run (`CT_R`) the reader takes nothing
/// from. Beside text they are kept as bytes, where they stand.
pub fn is_unread_run_child(qname: &[u8]) -> bool {
    matches!(
        qname,
        b"w:lastRenderedPageBreak"
            | b"w:pgNum"
            | b"w:dayShort"
            | b"w:dayLong"
            | b"w:monthShort"
            | b"w:monthLong"
            | b"w:yearShort"
            | b"w:yearLong"
            | b"w:annotationRef"
            | b"w:separator"
            | b"w:continuationSeparator"
            | b"w:contentPart"
    )
}

#[derive(Default)]
struct RunCapture {
    xml_start: usize,
    attrs: Vec<SourceAttr>,
    rpr_start: Option<usize>,
    rpr: Option<Vec<u8>>,
    lead: Vec<u8>,
    t_attrs: Option<Vec<SourceAttr>>,
    /// Issue #245 — a `<w:t>` without `xml:space` whose text has white space
    /// at an end ([`SourceRun::bare_edge_ws`]).
    bare_edge_ws: bool,
    has_modeled: bool,
    /// Issue #245 — pretty-print whitespace between the run's children.
    pad: RunPad,
    pad_state: PadState,
    /// Whitespace since the last child ended (becomes `pad.close` at the
    /// run end).
    trail: Vec<u8>,
    /// Issue #243 — the `w:id` of a `<w:commentReference>` in the run.
    comment_ref: Option<u32>,
    /// Issue #350 — the run holds field markup the reader does not model
    /// (a field character past the nesting cap, a stray `separate` /
    /// `end`): a text-less run is kept verbatim despite `has_modeled`.
    keep_verbatim: bool,
    /// Issue #384 — the run holds a `begin` / `separate` / `end` field
    /// character: it is a wrapper boundary, not content, so it does not
    /// end the boundary stretch ([`Boundaries`]).
    field_char: bool,
    /// Issue #466 — the run holds a part of a field that nothing of the
    /// model says so far ([`MarkupCapture::drop_field_code`]).
    field_code: bool,
    /// Issue #384 — the last child read was leading content (`lead`):
    /// whitespace after it belongs to the lead bytes.
    lead_last: bool,
    /// Issue #335 — how many `<w:softHyphen/>` / `<w:noBreakHyphen/>`
    /// elements the run holds (see [`SourceRun::literal_hyphens`]).
    hyphen_elements: usize,
    /// Issues #871 / #450 — what the run says beside its characters, each
    /// piece at its offset in the run's text ([`MarkerRole::Break`],
    /// [`MarkerRole::Inside`]).
    pieces: Vec<(u32, MarkerRole, Vec<u8>)>,
    /// Issue #450 — the text element being read, the attributes of the last
    /// one that had text, and whether that is the child in front of this one.
    text: Option<TextElement>,
    last_text: Option<Vec<SourceAttr>>,
    after_text: AfterText,
}

/// One `<w:t>` / `<w:delText>` of the open run.
struct TextElement {
    /// Byte offset of its start tag, and the tag.
    start: usize,
    tag: Vec<u8>,
    attrs: Vec<SourceAttr>,
    /// Its offset in the run's text.
    at: u32,
}

/// Whether a run's text element stands right behind another one.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum AfterText {
    #[default]
    No,
    /// The last child that ended was one.
    Ended,
    /// The child being read follows it.
    Follows,
}

/// Issue #384 — the wrapper boundaries (starts and ends of hyperlinks,
/// tracked changes, `<w:fldSimple>`, complex fields) the paragraph read
/// since the last content (a text or object run): each marker captured in
/// between records its slot among them ([`SourceMarker::closes_after`] /
/// [`SourceMarker::opens_before`]), so a regenerated paragraph re-emits
/// a `<w:proofErr/>` that sat inside a link before its `</w:hyperlink>`
/// rather than after it.
#[derive(Default, Clone)]
struct Boundaries {
    /// `markers.len()` at every wrapper start read since the last
    /// content, in order (a marker after `k` of them has
    /// `opens_before = k`).
    opens: Vec<usize>,
    /// First marker that still counts the wrapper ends that follow it
    /// (captured since the last content, before any start).
    close_from: usize,
    /// Complex fields whose `separate` counted as a start.
    fields: Vec<CountedField>,
}

/// Where an element began, and what was read in front of it
/// ([`MarkupCapture::whole_from`]).
pub struct WholeElement {
    start: usize,
    markers: usize,
    bounds: Boundaries,
}

/// Issue #384 — a complex field whose `separate` counted as a start.
#[derive(Clone)]
struct CountedField {
    depth: usize,
    /// Its start is one of [`Boundaries::opens`] still.
    in_stretch: bool,
    /// `markers.len()` and the text offset at the `separate`.
    from: usize,
    at: u32,
}

/// Issue #466 — what was counted as a start at `at`, in front of
/// `markers[from]`, is none: the markers behind it there count one less.
pub fn forget_start(markers: &mut [SourceMarker], from: usize, at: u32) {
    for m in markers.iter_mut().skip(from).take_while(|m| m.at == at) {
        m.opens_before = m.opens_before.saturating_sub(1);
    }
}

/// Issue #245 — where run-level whitespace lands in [`RunPad`].
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum PadState {
    /// No child yet: `open`.
    #[default]
    Start,
    /// Right after the `<w:rPr>`: `after_rpr`.
    AfterRpr,
    /// After a content child: the trailing whitespace, if no child
    /// follows.
    Content,
}

/// Reader-side accumulator for one paragraph's [`SourceMarkup`]. The part
/// parser drives it from its event loop; every method is a no-op while no
/// paragraph is open, so nested-story guards stay the parser's business.
#[derive(Default)]
pub struct MarkupCapture {
    open: bool,
    attrs: Vec<SourceAttr>,
    /// Byte just past the `<w:p …>` start tag.
    p_open_end: usize,
    ppr_xml: Option<Vec<u8>>,
    ppr_unusable: bool,
    content_seen: bool,
    pending_ws: Vec<Vec<u8>>,
    runs: Vec<SourceRun>,
    markers: Vec<SourceMarker>,
    run: Option<RunCapture>,
    /// Issue #244 — complex fields begun in this paragraph, innermost last.
    field_spans: Vec<FieldSpanCapture>,
    /// Issue #244 — a zero-result field whose `end` fldChar sits in the
    /// open run: kept whole when that run closes without text.
    field_due: Option<DueFieldSpan>,
    /// Issue #245 — run-level `<w:sdt>` elements open in this paragraph,
    /// innermost last.
    sdts: Vec<SdtCapture>,
    /// Issue #384 — wrapper boundaries since the last content.
    bounds: Boundaries,
    /// Issue #306 — the tracked changes whose start tags say more than the
    /// model holds.
    changes: Vec<SourceChange>,
}

/// Issue #245 — one run-level `<w:sdt>` being read.
struct SdtCapture {
    /// Byte offset of `<w:sdt`.
    start: usize,
    /// Index of its opener in `markers` once `<w:sdtContent>` began
    /// (`None`: still in the `sdtPr` head, or an unbindable opener).
    opener: Option<usize>,
    /// The opener's bytes were unusable: the content is kept, the
    /// wrapper is not (the pre-#245 flattening).
    unusable: bool,
    /// Byte offset of `</w:sdtContent>` once it began.
    content_end: Option<usize>,
    /// Issue #351 — the closer written when the source closer's bytes are
    /// unusable: `</w:sdtContent></w:sdt>` for a content control,
    /// `</mc:Choice></mc:AlternateContent>` (or `</mc:Fallback>…`) for a
    /// paragraph-level `mc:AlternateContent` wrapper.
    default_close: Vec<u8>,
}

/// Issue #245 — the stock closer of a run-level content control.
const SDT_CLOSE: &[u8] = b"</w:sdtContent></w:sdt>";

impl SdtCapture {
    /// Between `<w:sdt>` and `<w:sdtContent>`, or after `</w:sdtContent>`:
    /// whitespace there is inside the opener / closer bytes.
    fn outside_content(&self) -> bool {
        (self.opener.is_none() && !self.unusable) || self.content_end.is_some()
    }
}

/// Issue #244 — one complex field begun inside the current paragraph.
struct FieldSpanCapture {
    depth: usize,
    at: u32,
    /// Byte offset of the `<w:r` holding the `begin`; `None` when the
    /// field is not eligible to be kept whole.
    xml_start: Option<usize>,
    /// `markers.len()` when the field began: markers captured inside the
    /// field are replaced by the whole span.
    marker_mark: usize,
}

struct DueFieldSpan {
    xml_start: usize,
    at: u32,
    marker_mark: usize,
}

/// `true` when `frag` is a sequence of complete, balanced elements (every
/// end tag closes the element its start opened, nothing is left open), so
/// it can be re-emitted between two runs without breaking the part.
pub fn is_balanced_fragment(frag: &[u8]) -> bool {
    let mut reader = Reader::from_reader(frag);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut stack: Vec<Vec<u8>> = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => stack.push(e.name().as_ref().to_vec()),
            Ok(Event::End(e)) => {
                if stack.pop().as_deref() != Some(e.name().as_ref()) {
                    return false;
                }
            }
            Ok(Event::Eof) => return stack.is_empty(),
            Ok(_) => {}
            Err(_) => return false,
        }
        buf.clear();
    }
}

impl MarkupCapture {
    pub fn new() -> Self {
        Self::default()
    }

    /// A `<w:p>` start tag `e` was read; `open_end` is the byte after it.
    pub fn open_paragraph(&mut self, e: &BytesStart, ns: &NamespaceScope, open_end: usize) {
        *self = Self {
            open: true,
            attrs: raw_attrs(e, ns),
            p_open_end: open_end,
            ..Self::default()
        };
    }

    /// `</w:pPr>` (or `<w:pPr/>`) ended at byte `end`: the paragraph's
    /// property region is `p_open_end..end` (leading whitespace included).
    pub fn close_ppr(&mut self, xml: &[u8], end: usize, ns: &NamespaceScope) {
        if !self.open || self.ppr_xml.is_some() || self.content_seen {
            return;
        }
        let Some(bytes) = xml.get(self.p_open_end..end) else {
            return;
        };
        /* Leading whitespace went into the region; it is no marker. */
        self.pending_ws.clear();
        if bound_by_root(bytes, ns) {
            self.ppr_xml = Some(bytes.to_vec());
        } else {
            /* Unbindable prefix inside the pPr: regenerate instead. */
            self.ppr_unusable = true;
        }
    }

    /// Issue #306 — `tag` begins a tracked change of the paragraph's text or
    /// mark.
    pub fn change(&mut self, tag: &[u8], ns: &NamespaceScope) {
        if self.open {
            self.changes.extend(change_tag::kept(tag, ns));
        }
    }

    /// A `<w:sectPr>` inside the paragraph's `<w:pPr>`: the section
    /// marker moves on edits, so the pPr bytes are never reused whole
    /// (`section_end` blocks the writer's verified passthrough). Issue
    /// #419 — they are still recorded: a regenerated pPr splices its
    /// changed children into them, the `<w:sectPr>` always the live one.
    pub fn note_sect_in_ppr(&mut self) {}

    fn content(&mut self, at: u32) {
        if !self.content_seen {
            self.content_seen = true;
            for ws in std::mem::take(&mut self.pending_ws) {
                self.push_marker(SourceMarker::verbatim(at, ws));
            }
        }
    }

    /// Issue #384 — record `m` with its slot among the wrapper boundaries
    /// read since the last content.
    fn push_marker(&mut self, mut m: SourceMarker) {
        if m.role.stands_between_runs() {
            m.opens_before = u8::try_from(self.bounds.opens.len()).unwrap_or(u8::MAX);
        }
        self.markers.push(m);
    }

    /// Issue #384 — content (a text or object run) ends the boundary
    /// stretch.
    fn boundary_barrier(&mut self) {
        self.bounds.opens.clear();
        self.bounds.close_from = self.markers.len();
        for f in &mut self.bounds.fields {
            f.in_stretch = false;
        }
    }

    /// Issue #384 — a wrapper the writer regenerates around runs starts
    /// here (`<w:hyperlink>`, `<w:ins>` / `<w:del>` / `<w:moveFrom>` /
    /// `<w:moveTo>`, `<w:fldSimple>`), at text offset `at`.
    pub fn wrapper_open(&mut self, at: u32) {
        if !self.open || self.run.is_some() {
            return;
        }
        self.content(at);
        self.bounds.opens.push(self.markers.len());
    }

    /// Issue #384 — the innermost open wrapper ends here. `produced`: it
    /// became a model overlay the writer regenerates (a non-empty range),
    /// else it is forgotten (its start no longer counts).
    pub fn wrapper_close(&mut self, produced: bool) {
        if !self.open || self.run.is_some() {
            return;
        }
        self.close_boundary(produced);
    }

    fn close_boundary(&mut self, produced: bool) {
        if !produced || !self.bounds.opens.is_empty() {
            /* A start read in this stretch: the wrapper is empty (or not
            modeled) — forget its start. */
            if let Some(at) = self.bounds.opens.pop() {
                let from = at.min(self.markers.len());
                for m in &mut self.markers[from..] {
                    m.opens_before = m.opens_before.saturating_sub(1);
                }
            }
            return;
        }
        let from = self.bounds.close_from.min(self.markers.len());
        for m in &mut self.markers[from..] {
            if m.role.stands_between_runs() && m.opens_before == 0 {
                m.closes_after = m.closes_after.saturating_add(1);
            }
        }
    }

    /// Issue #384 — the `separate` field character of the field at
    /// nesting `depth` (in the open run), at text offset `at`. `counted`:
    /// every enclosing field is in its result part, so the writer emits this
    /// one as a wrapper — its prologue is a start.
    pub fn field_separate(&mut self, depth: usize, at: u32, counted: bool) {
        if !self.open {
            return;
        }
        if let Some(r) = self.run.as_mut() {
            r.field_char = true;
            r.field_code = true;
        }
        self.bounds.fields.retain(|f| f.depth < depth);
        if counted {
            self.bounds.opens.push(self.markers.len());
            self.bounds.fields.push(CountedField {
                depth,
                in_stretch: true,
                from: self.markers.len(),
                at,
            });
        }
    }

    /// Whitespace character data between paragraph children.
    pub fn whitespace(&mut self, at: u32, frag: Vec<u8>) {
        if !self.open || self.run.is_some() {
            return;
        }
        if self.sdts.last().is_some_and(SdtCapture::outside_content) {
            return;
        }
        if self.content_seen {
            self.push_marker(SourceMarker::verbatim(at, frag));
        } else {
            self.pending_ws.push(frag);
        }
    }

    /// An unmodeled in-paragraph element ([`is_inline_marker`]). In the head
    /// or the tail of a wrapper it is a part of the wrapper's bytes.
    pub fn marker(&mut self, at: u32, frag: Vec<u8>, ns: &NamespaceScope) {
        if !self.open
            || self.run.is_some()
            || self.sdts.last().is_some_and(SdtCapture::outside_content)
        {
            return;
        }
        self.content(at);
        if bound_by_root(&frag, ns) {
            self.push_marker(SourceMarker::verbatim(at, frag));
        }
    }

    /// Issue #384 — the `<w:bookmarkStart/>` / `<w:bookmarkEnd/>` of the
    /// model-owned `_Toc*` bookmark `name`: a verified marker
    /// ([`SourceMarker::toc_bookmark`]).
    pub fn toc_bookmark_marker(
        &mut self,
        at: u32,
        frag: Vec<u8>,
        name: String,
        ns: &NamespaceScope,
    ) {
        if !self.open || self.run.is_some() {
            return;
        }
        self.content(at);
        if bound_by_root(&frag, ns) {
            self.push_marker(SourceMarker {
                toc_bookmark: Some(name),
                ..SourceMarker::verbatim(at, frag)
            });
        }
    }

    /// Issue #858 — an object standing between the runs (a formula) is the
    /// text at `at`: like a run with content, it ends the boundary stretch.
    pub fn object(&mut self, at: u32) {
        if self.open && self.run.is_none() {
            self.content(at);
            self.boundary_barrier();
        }
    }

    /// Issue #246 — how many markers the paragraph captured so far.
    pub fn markers_len(&self) -> usize {
        self.markers.len()
    }

    /// Issue #246 — drop the markers `[from, to)` (captured inside a
    /// field prologue that is now kept verbatim).
    pub fn drain_markers(&mut self, from: usize, to: usize) {
        if from < to && to <= self.markers.len() {
            self.markers.drain(from..to);
            /* Keep the indexes into `markers` sound. */
            for sdt in &mut self.sdts {
                if let Some(o) = sdt.opener {
                    if o >= to {
                        sdt.opener = Some(o - (to - from));
                    } else if o >= from {
                        sdt.opener = None;
                        sdt.unusable = true;
                    }
                }
            }
            for f in &mut self.field_spans {
                if f.marker_mark > from {
                    f.marker_mark = f.marker_mark.saturating_sub(to - from).max(from);
                }
            }
            /* Issue #384 — and the boundary bookkeeping. */
            let shift = |i: &mut usize| {
                if *i >= to {
                    *i -= to - from;
                } else if *i > from {
                    *i = from;
                }
            };
            shift(&mut self.bounds.close_from);
            for f in &mut self.bounds.fields {
                shift(&mut f.from);
            }
            for o in &mut self.bounds.opens {
                shift(o);
            }
        }
    }

    /// Issue #245 — a run-level `<w:sdt>` start tag at byte `start`.
    pub fn sdt_start(&mut self, start: usize) {
        self.wrapper_start(start);
    }

    /// Issues #245 / #351 — an in-paragraph wrapper element (a run-level
    /// `<w:sdt>`, a paragraph-level `<mc:AlternateContent>`) starts at byte
    /// `start`. Its head (the `sdtPr`, the branches not taken) lies inside
    /// the opener, its tail inside the closer; the content between rides
    /// the paragraph as usual.
    pub fn wrapper_start(&mut self, start: usize) {
        if !self.open || self.run.is_some() {
            return;
        }
        self.sdts.push(SdtCapture {
            start,
            opener: None,
            unusable: false,
            content_end: None,
            default_close: SDT_CLOSE.to_vec(),
        });
    }

    /// Issue #245 — the `<w:sdtContent>` start tag of the innermost open
    /// `<w:sdt>` ended at byte `end` (text offset `at`): everything since
    /// `<w:sdt` is the opener. `empty` for a self-closing
    /// `<w:sdtContent/>` (the content also ends here).
    pub fn sdt_content_start(
        &mut self,
        xml: &[u8],
        end: usize,
        at: u32,
        ns: &NamespaceScope,
        empty: bool,
    ) {
        self.wrapper_content_start(xml, end, at, ns, empty, SDT_CLOSE);
    }

    /// Issue #450 — the open run holds a `<w:ruby>` and nothing beside it but
    /// its properties ([`crate::schema::ruby::is_alone`] says so of what
    /// follows): it is no run of text, the two together are a wrapper around
    /// the runs of the base. `false`: it holds something the model reads.
    pub fn ruby_start(&mut self) -> bool {
        match self.run.take() {
            Some(r)
                if !r.has_modeled
                    && r.comment_ref.is_none()
                    && r.t_attrs.is_none()
                    && r.pieces.is_empty() =>
            {
                self.wrapper_start(r.xml_start);
                true
            }
            run => {
                self.run = run;
                false
            }
        }
    }

    /// Issues #245 / #351 — the content of the innermost open wrapper
    /// begins at byte `end` (text offset `at`): everything since the
    /// wrapper's start is the opener. `default_close` stands in for the
    /// closer if its source bytes turn out unusable.
    pub fn wrapper_content_start(
        &mut self,
        xml: &[u8],
        end: usize,
        at: u32,
        ns: &NamespaceScope,
        empty: bool,
        default_close: &[u8],
    ) {
        if let Some(top) = self.sdts.last_mut() {
            top.default_close = default_close.to_vec();
        }
        let Some(top) = self.sdts.last() else {
            return;
        };
        if top.opener.is_some() || top.unusable || top.content_end.is_some() {
            return;
        }
        let id = top.start as u32;
        let bytes = xml.get(top.start..end).map(<[u8]>::to_vec);
        self.content(at);
        let top = self.sdts.last_mut().expect("checked above");
        match bytes {
            Some(bytes) if bound_by_root(&bytes, ns) && !empty => {
                top.opener = Some(self.markers.len());
                self.push_marker(SourceMarker {
                    at,
                    xml: bytes,
                    role: MarkerRole::Open {
                        id,
                        close_xml: default_close.to_vec(),
                    },
                    comment: None,
                    ..SourceMarker::default()
                });
            }
            /* `<w:sdtContent/>`: nothing to wrap, the element is whole at
            its end tag. */
            Some(_) if empty => top.content_end = Some(end),
            _ => top.unusable = true,
        }
    }

    /// Issue #245 — `</w:sdtContent>` of the innermost open `<w:sdt>`
    /// starts at byte `start`.
    pub fn sdt_content_end(&mut self, start: usize) {
        if let Some(top) = self.sdts.last_mut()
            && top.content_end.is_none()
        {
            top.content_end = Some(start);
        }
    }

    /// Issue #245 — `</w:sdt>` (or a self-closing `<w:sdt/>`) of the
    /// innermost open `<w:sdt>` ended at byte `end`, text offset `at`.
    /// With an opener: the closer marker (`</w:sdtContent>…</w:sdt>`),
    /// whose bytes also become the opener's fallback `close_xml`. Without
    /// content (`<w:sdtContent/>`, no `<w:sdtContent>` at all): the whole
    /// element is one content marker.
    pub fn sdt_end(&mut self, xml: &[u8], end: usize, at: u32, ns: &NamespaceScope) {
        let Some(top) = self.sdts.pop() else {
            return;
        };
        if top.unusable {
            return;
        }
        if let Some(opener) = top.opener {
            let close = top
                .content_end
                .and_then(|s| xml.get(s..end))
                .filter(|b| bound_by_root(b, ns))
                .map_or_else(|| top.default_close.to_vec(), <[u8]>::to_vec);
            if let Some(MarkerRole::Open { close_xml, .. }) =
                self.markers.get_mut(opener).map(|m| &mut m.role)
            {
                close_xml.clone_from(&close);
            }
            self.push_marker(SourceMarker {
                at,
                xml: close,
                role: MarkerRole::Close {
                    id: top.start as u32,
                },
                comment: None,
                ..SourceMarker::default()
            });
        } else if let Some(frag) = xml.get(top.start..end)
            && bound_by_root(frag, ns)
            && is_balanced_fragment(frag)
        {
            self.content(at);
            self.push_marker(SourceMarker {
                at,
                xml: frag.to_vec(),
                role: MarkerRole::Content,
                comment: None,
                ..SourceMarker::default()
            });
        }
    }

    /// Issue #245 — whitespace character data directly inside the open
    /// run (between its children).
    pub fn run_whitespace(&mut self, frag: &[u8]) {
        if let Some(r) = self.run.as_mut() {
            match r.pad_state {
                PadState::Start => r.pad.open.extend_from_slice(frag),
                PadState::AfterRpr => r.pad.after_rpr.extend_from_slice(frag),
                PadState::Content => r.trail.extend_from_slice(frag),
            }
        }
    }

    /// Issue #245 — a content child (not the `<w:rPr>`) of the open run
    /// starts: whitespace before it is not trailing.
    pub fn run_child_start(&mut self) {
        if let Some(r) = self.run.as_mut() {
            r.after_text = match r.after_text {
                AfterText::Ended => AfterText::Follows,
                _ => AfterText::No,
            };
            /* Issue #384 — whitespace between two content children: after
            leading content it is part of the lead bytes, else the run's
            inner padding (the first one stands for all). */
            if !r.trail.is_empty() && r.pad_state == PadState::Content {
                if r.lead_last {
                    r.lead.extend_from_slice(&r.trail);
                } else if r.pad.inner.is_empty() {
                    r.pad.inner = r.trail.clone();
                }
            }
            r.lead_last = false;
            r.pad_state = PadState::Content;
            r.trail.clear();
        }
    }

    /// Issue #245 — an element inside the open run ended: whitespace
    /// before it was nested, not trailing.
    pub fn run_child_end(&mut self) {
        if let Some(r) = self.run.as_mut()
            && r.pad_state == PadState::Content
        {
            r.trail.clear();
        }
    }

    /// `<w:r …>` start tag `e` read at byte `start` (text offset `at`).
    pub fn open_run(&mut self, e: &BytesStart, ns: &NamespaceScope, start: usize, at: u32) {
        if !self.open {
            return;
        }
        self.content(at);
        self.run = Some(RunCapture {
            xml_start: start,
            attrs: raw_attrs(e, ns),
            ..RunCapture::default()
        });
    }

    /// `<w:rPr>` start tag inside the open run, at byte `start`.
    pub fn run_rpr_start(&mut self, start: usize) {
        if let Some(r) = self.run.as_mut()
            && r.rpr.is_none()
        {
            r.rpr_start = Some(start);
        }
    }

    /// `</w:rPr>` of the open run ended at byte `end`.
    pub fn run_rpr_end(&mut self, xml: &[u8], end: usize, ns: &NamespaceScope) {
        if let Some(r) = self.run.as_mut()
            && let Some(start) = r.rpr_start.take()
            && let Some(bytes) = xml.get(start..end)
            && bound_by_root(bytes, ns)
        {
            r.rpr = Some(bytes.to_vec());
        }
        if let Some(r) = self.run.as_mut()
            && r.pad_state == PadState::Start
        {
            r.pad_state = PadState::AfterRpr;
        }
    }

    /// `<w:rPr/>` inside the open run.
    pub fn run_rpr_empty(&mut self, frag: Vec<u8>) {
        if let Some(r) = self.run.as_mut()
            && r.rpr.is_none()
        {
            r.rpr = Some(frag);
            if r.pad_state == PadState::Start {
                r.pad_state = PadState::AfterRpr;
            }
        }
    }

    /// The start tag `<w:t …>` / `<w:delText …>` of the open run, the bytes
    /// `start..end`; `at` is its offset in the run's text.
    pub fn run_text_start(
        &mut self,
        e: &BytesStart,
        ns: &NamespaceScope,
        xml: &[u8],
        (start, end): (usize, usize),
        at: u32,
    ) {
        if let Some(r) = self.run.as_mut() {
            r.text = Some(TextElement {
                start,
                tag: xml.get(start..end).unwrap_or(&[]).to_vec(),
                attrs: raw_attrs(e, ns),
                at,
            });
        }
    }

    /// That element ended at byte `end`; `run_text` is the run's text so
    /// far. The first one's attributes are the run's; a later one is noted
    /// where it does not follow from them: right behind another one, or with
    /// other attributes (issue #450).
    pub fn run_text_end(&mut self, xml: &[u8], end: usize, run_text: &str, ns: &NamespaceScope) {
        let Some(r) = self.run.as_mut() else {
            return;
        };
        let Some(t) = r.text.take() else {
            return;
        };
        let text = run_text.get(t.at as usize..).unwrap_or("");
        if text.is_empty() {
            if let Some(frag) = xml.get(t.start..end) {
                self.run_content(frag, t.at, ns);
            }
            return;
        }
        r.bare_edge_ws |=
            text_needs_preserve(text) && !t.attrs.iter().any(|a| a.name == "xml:space");
        if r.t_attrs.is_none() {
            r.t_attrs = Some(t.attrs.clone());
        } else if (r.after_text == AfterText::Follows || r.last_text.as_ref() != Some(&t.attrs))
            && bound_by_root(&t.tag, ns)
        {
            r.pieces.push((t.at, MarkerRole::Inside, t.tag));
        }
        r.last_text = Some(t.attrs);
        r.after_text = AfterText::Ended;
    }

    /// A child of the open run the model reads nothing from
    /// ([`is_unread_run_child`], an empty `<w:t/>`), `at` its offset in the
    /// run's text: in front of the text it is the run's lead, behind text it
    /// keeps its place in the run.
    pub fn run_content(&mut self, frag: &[u8], at: u32, ns: &NamespaceScope) {
        if let Some(r) = self.run.as_mut()
            && bound_by_root(frag, ns)
        {
            if at == 0 {
                r.lead.extend_from_slice(frag);
                r.lead_last = true;
            } else {
                r.pieces.push((at, MarkerRole::Inside, frag.to_vec()));
            }
        }
    }

    /// Issue #350 — the open run holds unmodeled field markup (see
    /// `RunCapture::keep_verbatim`).
    pub fn run_keep_verbatim(&mut self) {
        if let Some(r) = self.run.as_mut() {
            r.keep_verbatim = true;
        }
    }

    /// Issue #335 — the open run holds a `<w:softHyphen/>` /
    /// `<w:noBreakHyphen/>` element, `xml`: the character at `at` of its text
    /// is that element's, not a literal one.
    pub fn run_hyphen_element(&mut self, at: u32, xml: Vec<u8>, ns: &NamespaceScope) {
        if let Some(r) = self.run.as_mut() {
            r.hyphen_elements += 1;
            if bound_by_root(&xml, ns) {
                r.pieces.push((at, MarkerRole::Break, xml));
            }
        }
    }

    /// Issue #871 — a `<w:br …/>` or a `<w:tab/>` of the open run, `at` its
    /// offset in the run's text. One written as the writer does (`plain`)
    /// needs no keeping.
    pub fn run_element(&mut self, at: u32, plain: &str, xml: Vec<u8>, ns: &NamespaceScope) {
        if let Some(r) = self.run.as_mut()
            && xml != plain.as_bytes()
            && bound_by_root(&xml, ns)
        {
            r.pieces.push((at, MarkerRole::Break, xml));
        }
    }

    /// The open run holds modeled text-less content
    /// ([`is_modeled_textless_run_child`]).
    pub fn run_modeled(&mut self) {
        if let Some(r) = self.run.as_mut() {
            r.has_modeled = true;
        }
    }

    /// `</w:r>` of a run that produced text bytes `[start, end)` with the
    /// resolved span `style`.
    pub fn close_text_run(&mut self, start: u32, end: u32, style: &SpanStyle, text: &str) {
        /* Text after the `end` fldChar in the same run: not a clean span. */
        self.field_due = None;
        if let Some(mut r) = self.run.take() {
            /* Issue #335 — hyphen characters the source wrote literally;
            beside them an element is the one to name (issue #458). */
            let hyphens = text
                .chars()
                .filter(|&c| engine::run_content::is_hyphen_character(c))
                .count();
            let literal_hyphens = hyphens > r.hyphen_elements;
            for (at, role, xml) in std::mem::take(&mut r.pieces) {
                let as_written =
                    matches!(xml.as_slice(), b"<w:softHyphen/>" | b"<w:noBreakHyphen/>");
                if literal_hyphens || !as_written {
                    self.push_marker(SourceMarker {
                        role,
                        ..SourceMarker::verbatim(start + at, xml)
                    });
                }
            }
            r.pad.close = r.trail;
            let pad = (r.pad != RunPad::default()).then(|| Box::new(r.pad));
            self.runs.push(SourceRun {
                start,
                end,
                attrs: r.attrs,
                rpr: r.rpr,
                style: style.clone(),
                lead: r.lead,
                t_attrs: r.t_attrs,
                pad,
                bare_edge_ws: r.bare_edge_ws,
                literal_hyphens,
            });
        }
        self.boundary_barrier();
    }

    /// `</w:r>` of a run that produced no text, ending at byte `end`
    /// (text offset `at`): unless it held modeled content, the whole run
    /// is kept verbatim as a marker. `true` when the run ended a field that is
    /// one marker now, the last one.
    pub fn close_textless_run(
        &mut self,
        xml: &[u8],
        end: usize,
        at: u32,
        ns: &NamespaceScope,
    ) -> bool {
        let Some(r) = self.run.take() else {
            return false;
        };
        /* Issue #244 — the run holding the `end` fldChar of a zero-result
        field: the whole `begin … end` range becomes ONE content marker,
        replacing the markers captured inside it (the textless runs, the
        form field's name bookmark). */
        if let Some(span) = self.field_due.take()
            && span.at == at
            && let Some(frag) = xml.get(span.xml_start..end)
            && frag.starts_with(b"<w:r")
            && is_balanced_fragment(frag)
            && bound_by_root(frag, ns)
        {
            self.markers.truncate(span.marker_mark);
            self.push_marker(SourceMarker {
                at,
                xml: frag.to_vec(),
                role: MarkerRole::Content,
                comment: None,
                ..SourceMarker::default()
            });
            return true;
        }
        if (!r.has_modeled || r.keep_verbatim)
            && let Some(frag) = xml.get(r.xml_start..end)
            && frag.starts_with(b"<w:r")
            && bound_by_root(frag, ns)
        {
            /* Issue #243 — a `<w:commentReference>` run is a comment-anchor
            marker the writer verifies against the tree. */
            self.push_marker(SourceMarker {
                comment: r.comment_ref.map(|id| CommentAnchor {
                    kind: CommentAnchorKind::Reference,
                    id,
                }),
                ..SourceMarker::verbatim(at, frag.to_vec())
            });
        } else if r.field_code
            && let Some(frag) = xml.get(r.xml_start..end)
            && frag.starts_with(b"<w:r")
            && bound_by_root(frag, ns)
        {
            /* Issue #466 — kept until the field turns out to be one the
            model writes. */
            self.push_marker(SourceMarker {
                role: MarkerRole::Content,
                ..SourceMarker::verbatim(at, frag.to_vec())
            });
        } else if !r.field_char {
            /* Issue #384 — modeled content (a note reference, a drawing):
            the boundary stretch ends. A field-character run is a
            boundary itself. */
            self.boundary_barrier();
        }
        false
    }

    /// Issue #466 — the open run holds `<w:instrText>`.
    pub fn run_field_code(&mut self) {
        if let Some(r) = self.run.as_mut() {
            r.field_code = true;
        }
    }

    /// Issue #466 — the runs among the markers in `code` are the code of a
    /// field the writer writes from the model: they go. What else stood
    /// among them (a bookmark) stays.
    pub fn drop_field_code(&mut self, code: std::ops::Range<usize>) {
        for i in (code.start..code.end.min(self.markers.len())).rev() {
            if self.markers[i].is_run() {
                self.drain_markers(i, i + 1);
            }
        }
    }

    /// Issue #275 — the field [`MarkupCapture::close_textless_run`] just kept
    /// is a legacy check box or drop-down list: the marker is taken back, it becomes an
    /// object of the text at `at`. The bytes stay the field's.
    pub fn take_form_field(&mut self, at: u32) -> Option<(engine::form_field::FormField, Vec<u8>)> {
        let last = self.markers.last()?;
        if last.at != at || last.role != MarkerRole::Content {
            return None;
        }
        let field = engine::form_field::FormField::parse(&last.xml)?;
        let xml = self.markers.pop()?.xml;
        self.boundary_barrier();
        Some((field, xml))
    }

    /// Issue #244 — a `<w:fldChar w:fldCharType="begin">` inside the open
    /// run, at text offset `at`; `depth` is the field nesting depth it
    /// opened (1 = outermost). `eligible` is false when the run already
    /// produced text before the `begin` or an enclosing field is still in
    /// its instruction part (a field nested in an instruction must stay
    /// inside it; only the enclosing field's own span may keep it).
    pub fn field_begin(&mut self, at: u32, depth: usize, eligible: bool) {
        if !self.open {
            return;
        }
        let xml_start = match self.run.as_ref() {
            Some(r) if eligible => Some(r.xml_start),
            _ => None,
        };
        if let Some(r) = self.run.as_mut() {
            r.field_char = true;
            r.field_code = true;
        }
        self.field_spans.push(FieldSpanCapture {
            depth,
            at,
            xml_start,
            marker_mark: self.markers.len(),
        });
    }

    /// Issue #244 — the `end` fldChar of the field at nesting `depth`, at
    /// text offset `at`. `modeled` is true when the reader turned the
    /// field into a model overlay (it has a result, or it is a TOC): only
    /// an UNMODELED zero-result field is kept whole, at the close of the
    /// run holding its `end`.
    pub fn field_end(&mut self, depth: usize, at: u32, modeled: bool) {
        self.field_due = None;
        /* Issue #384 — a modeled field's end is a wrapper end (the writer
        writes its end run there); an unmodeled one forgets the start its
        `separate` counted. */
        if self.open {
            if let Some(r) = self.run.as_mut() {
                r.field_char = true;
                r.field_code = !modeled;
            }
            /* They lie in each other: the depths only rise. */
            let from = self.bounds.fields.partition_point(|f| f.depth < depth);
            let own = self.bounds.fields.drain(from..).next();
            match own.filter(|f| f.depth == depth) {
                _ if modeled => self.close_boundary(true),
                Some(f) if f.in_stretch => self.close_boundary(false),
                Some(f) => forget_start(&mut self.markers, f.from, f.at),
                None => {}
            }
        }
        while self.field_spans.last().is_some_and(|f| f.depth > depth) {
            self.field_spans.pop();
        }
        if self.field_spans.last().is_some_and(|f| f.depth == depth)
            && let Some(span) = self.field_spans.pop()
            && let Some(xml_start) = span.xml_start
            && !modeled
            && span.at == at
            && self.run.is_some()
        {
            self.field_due = Some(DueFieldSpan {
                xml_start,
                at,
                marker_mark: span.marker_mark,
            });
        }
    }

    /// Issue #350 — the fields at nesting `depth` and deeper were closed
    /// at the paragraph end (`end`: the byte offset of `</w:p>`) while
    /// still in their instruction part. When the outermost one began in a
    /// clean run, everything from that run to the paragraph end — the
    /// unbalanced field code, every hidden run — is kept whole as ONE
    /// content marker (replacing the markers captured inside it), so a
    /// regenerated paragraph re-emits the broken field verbatim.
    pub fn close_field_spans(&mut self, depth: usize, xml: &[u8], end: usize, ns: &NamespaceScope) {
        let mut outermost = None;
        while self.field_spans.last().is_some_and(|f| f.depth >= depth) {
            outermost = self.field_spans.pop();
        }
        self.field_due = None;
        let Some(span) = outermost.filter(|s| s.depth == depth) else {
            return;
        };
        if let Some(start) = span.xml_start
            && let Some(frag) = xml.get(start..end)
            && frag.starts_with(b"<w:r")
            && is_balanced_fragment(frag)
            && bound_by_root(frag, ns)
        {
            self.markers.truncate(span.marker_mark);
            self.push_marker(SourceMarker {
                at: span.at,
                xml: frag.to_vec(),
                role: MarkerRole::Content,
                comment: None,
                ..SourceMarker::default()
            });
        }
    }

    /// An element that may turn out to show nothing starts at byte `start`,
    /// text offset `at` ([`Self::keep_whole`]).
    pub fn whole_from(&mut self, start: usize, at: u32) -> WholeElement {
        if self.open && self.run.is_none() {
            self.content(at);
        }
        WholeElement {
            start,
            markers: self.markers.len(),
            bounds: self.bounds.clone(),
        }
    }

    /// The element that began at `whole` ends at byte `end` and put no text
    /// in the paragraph: ONE content marker at the text offset `at` holds
    /// it, in place of what was read inside it.
    pub fn keep_whole(
        &mut self,
        whole: WholeElement,
        xml: &[u8],
        end: usize,
        at: u32,
        ns: &NamespaceScope,
    ) {
        if !self.open
            || self.run.is_some()
            || self.sdts.last().is_some_and(SdtCapture::outside_content)
        {
            return;
        }
        if let Some(frag) = xml.get(whole.start..end)
            && is_balanced_fragment(frag)
            && bound_by_root(frag, ns)
        {
            self.markers.truncate(whole.markers);
            self.bounds = whole.bounds;
            self.push_marker(SourceMarker {
                at,
                xml: frag.to_vec(),
                role: MarkerRole::Content,
                comment: None,
                ..SourceMarker::default()
            });
        }
    }

    /// Issue #243 — a `<w:commentRangeStart/>` / `<w:commentRangeEnd/>`
    /// between runs: a comment-anchor marker the writer verifies against
    /// the tree-level `comment_ranges` before replaying it.
    pub fn comment_marker(
        &mut self,
        at: u32,
        frag: Vec<u8>,
        anchor: CommentAnchor,
        ns: &NamespaceScope,
    ) {
        if !self.open || self.run.is_some() {
            return;
        }
        self.content(at);
        if bound_by_root(&frag, ns) {
            self.push_marker(SourceMarker {
                comment: Some(anchor),
                ..SourceMarker::verbatim(at, frag)
            });
        }
    }

    /// Issue #243 — the open run holds `<w:commentReference w:id>`: a
    /// text-less one is kept whole as a comment-anchor marker.
    pub fn run_comment_reference(&mut self, id: u32) {
        if let Some(r) = self.run.as_mut() {
            r.comment_ref = Some(id);
        }
    }

    /// `</w:p>`: the finished record, `None` when there is nothing worth
    /// keeping. `props` / `style_id` / `list_item` are the model state the
    /// paragraph was built with — the writer's verification baseline;
    /// `direct` is what its `<w:pPr>` says itself, the part of the baseline
    /// that survives a style edit (issue #841).
    pub fn finish(
        &mut self,
        text_len: u32,
        props: &ParaProperties,
        direct: &ParaProperties,
        style_id: &Option<String>,
        list_item: Option<NumPr>,
    ) -> Option<Box<SourceMarkup>> {
        if !self.open {
            return None;
        }
        let mut done = std::mem::take(self);
        let at = text_len;
        done.content(at);
        let ppr = (!done.ppr_unusable).then(|| SourcePPr {
            xml: done.ppr_xml.unwrap_or_default(),
            props: props.clone(),
            direct: Some(Box::new(direct.clone())),
            style_id: style_id.clone(),
            list_item,
            /* Issue #262 — stamped by the part parser. */
            mark_revisions: Vec::new(),
        });
        Some(Box::new(SourceMarkup {
            text_len,
            attrs: done.attrs,
            ppr,
            runs: done.runs,
            markers: done.markers,
            changes: done.changes,
        }))
    }
}

/// Raw `(qualified name, value)` attribute pairs of one element.
type RawAttrs = Vec<(Vec<u8>, Vec<u8>)>;

/// One top-level child of a property element: `(qname, attributes, raw
/// bytes, empty)`.
type Child = (Vec<u8>, RawAttrs, Vec<u8>, bool);

/// The complete top-level children of a `<w:pPr>` / `<w:rPr>` fragment
/// (`xml` includes the wrapper).
fn top_level_children(xml: &[u8]) -> Vec<Child> {
    let mut out = Vec::new();
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut depth = 0usize;
    let mut open: Option<(usize, Vec<u8>, RawAttrs)> = None;
    let mut prev = 0usize;
    loop {
        let ev = match reader.read_event_into(&mut buf) {
            Ok(ev) => ev,
            Err(_) => return Vec::new(),
        };
        let pos = reader.buffer_position() as usize;
        match ev {
            Event::Start(e) => {
                if depth == 1 {
                    open = Some((prev, e.name().as_ref().to_vec(), attrs_of(&e)));
                }
                depth += 1;
            }
            Event::Empty(e) if depth == 1 => {
                out.push((
                    e.name().as_ref().to_vec(),
                    attrs_of(&e),
                    xml[prev..pos].to_vec(),
                    true,
                ));
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 1
                    && let Some((s, name, attrs)) = open.take()
                {
                    out.push((name, attrs, xml[s..pos].to_vec(), false));
                }
            }
            Event::Eof => break,
            _ => {}
        }
        prev = pos;
        buf.clear();
    }
    out
}

fn attrs_of(e: &BytesStart) -> RawAttrs {
    e.attributes()
        .with_checks(false)
        .flatten()
        .map(|a| (a.key.as_ref().to_vec(), a.value.to_vec()))
        .collect()
}

/// One regenerated child element: `Some((qname, attrs))` when `xml` is a
/// single empty element (`<w:u w:val="single"/>`).
fn parse_empty_element(xml: &str) -> Option<(Vec<u8>, RawAttrs)> {
    let mut reader = Reader::from_reader(xml.as_bytes());
    let mut buf = Vec::new();
    let first = match reader.read_event_into(&mut buf).ok()? {
        Event::Empty(e) => (e.name().as_ref().to_vec(), attrs_of(&e)),
        _ => return None,
    };
    buf.clear();
    matches!(reader.read_event_into(&mut buf).ok()?, Event::Eof).then_some(first)
}

/// Issue #106 — the attribute bag for modeled property elements. For each
/// regenerated `(rank, xml)` child that is a single empty element, find the
/// first empty top-level child of the same name in `source` (the raw
/// `<w:pPr>` / `<w:tblPr>` / `<w:trPr>` / `<w:tcPr>` the element was read
/// from). When the source twin carries every regenerated attribute with
/// the identical value, its only extras are attributes other than `w:val`
/// (whose absence means "on" for toggles — `<w:b/>` must never adopt
/// `<w:b w:val="0"/>`), and it READS as the regenerated child — `fold`,
/// the container's own reader applied to one child, says the same of
/// both — the source bytes replace the regenerated ones: the unread
/// attributes (`w:themeFill` on `<w:shd>`, `w:afterLines` on
/// `<w:spacing>`, …) survive a formatting edit elsewhere in the element
/// set. A changed modeled value fails the equality test, so a stale theme
/// binding can never override a new explicit value.
///
/// Issue #668 — the reading test is what keeps a CLEARED value cleared:
/// the emitters leave a default out (`<w:spacing>` writes `w:before` /
/// `w:after` only when the level names them — a value, or since issue
/// #623 an explicit zero — `w:line` / `w:lineRule` only with a line
/// height; `<w:ind>` only its non-zero values), so once the user clears
/// one the regenerated child is a strict subset of its twin and the
/// twin's extra attribute is the very value the user removed. An extra
/// the model owns refuses the adoption unless it only restates what the
/// model holds (`w:start="0"`); one the model does not read never does.
///
/// Issue #441 — a twin the reader takes something from, and takes exactly
/// what it takes from the regenerated child, IS the unchanged child however
/// either is spelled: `<w:trHeight w:val="400"/>` for the emitter's
/// `w:hRule="atLeast"` (the default the source left out), `w:val="1"` for a
/// bare toggle, a `pct25` cell pattern the model does not hold. Only a child
/// `fold` reads nothing from (`T::default()`: a `<w:pStyle>`, an unmodeled
/// element) needs the attribute comparison.
///
/// Issue #988 — a child with children of its own (`<w:tcBorders>`) is taken
/// as a whole the same way, and one the user changed line by line
/// ([`adopt_container`]).
pub fn adopt_source_children<T: PartialEq + Default>(
    children: &mut [(u16, String)],
    source: &[u8],
    fold: impl Fn(&[u8]) -> Option<T>,
) {
    let twins = top_level_children(source);
    if twins.is_empty() {
        return;
    }
    let mut used = vec![false; twins.len()];
    for (_, xml) in children.iter_mut() {
        let Some((name, attrs)) = parse_empty_element(xml) else {
            let mut same_name = twins.iter().enumerate().filter(|(i, t)| {
                !used[*i] && !t.3 && element_name(xml).is_some_and(|n| n.as_bytes() == t.0)
            });
            if let Some((i, t)) = same_name.next()
                && let Some(adopted) = adopt_container(xml, &t.2, &fold)
            {
                *xml = adopted;
                used[i] = true;
            }
            continue;
        };
        let Some(i) = twins
            .iter()
            .enumerate()
            .position(|(i, t)| !used[i] && t.3 && t.0 == name)
        else {
            continue;
        };
        let (_, src_attrs, raw, _) = &twins[i];
        let superset = attrs
            .iter()
            .all(|(k, v)| src_attrs.iter().any(|(sk, sv)| sk == k && sv == v));
        let extras_ok = src_attrs
            .iter()
            .filter(|(sk, _)| !attrs.iter().any(|(k, _)| k == sk))
            .all(|(sk, _)| sk.as_slice() != b"w:val");
        let read = fold(raw);
        let same_reading = read == fold(xml.as_bytes());
        let read_something = read.is_some_and(|r| r != T::default());
        if same_reading
            && (read_something || (superset && extras_ok))
            && let Ok(s) = std::str::from_utf8(raw)
        {
            *xml = s.to_owned();
            used[i] = true;
        }
    }
}

/// The name of the element `xml` begins with.
fn element_name(xml: &str) -> Option<&str> {
    let rest = xml.strip_prefix('<')?;
    rest.split(|c: char| c == '>' || c == '/' || c.is_ascii_whitespace())
        .next()
}

/// Issue #988 — `xml`, a regenerated child with children of its own
/// (`<w:tcBorders>`, `<w:tcMar>`), beside its source twin: the twin's bytes
/// when both say the same, else each child the edit left alone in its
/// source bytes. A child it did change keeps the theme colour it names as
/// long as the colour is the same. `None` where `fold` reads nothing from the
/// twin: the child is none of the model's.
fn adopt_container<T: PartialEq + Default>(
    xml: &str,
    twin: &[u8],
    fold: impl Fn(&[u8]) -> Option<T>,
) -> Option<String> {
    let name = element_name(xml)?;
    let source = fold(twin).filter(|read| *read != T::default())?;
    if fold(xml.as_bytes())? == source {
        return String::from_utf8(twin.to_vec()).ok();
    }
    let alone = |child: &[u8]| {
        let whole = [
            format!("<{name}>").as_bytes(),
            child,
            format!("</{name}>").as_bytes(),
        ]
        .concat();
        fold(&whole)
    };
    let nothing = alone(b"")?;
    let twins: Vec<(Child, T)> = top_level_children(twin)
        .into_iter()
        .filter_map(|c| alone(&c.2).filter(|read| *read != nothing).map(|r| (c, r)))
        .collect();
    let mut out = format!("<{name}>");
    for (child, attrs, raw, _) in top_level_children(xml.as_bytes()) {
        let read = alone(&raw)?;
        let kept = twins.iter().find(|(_, r)| *r == read).map(|(t, _)| &t.2);
        let bytes = kept.unwrap_or(&raw);
        let twin = twins
            .iter()
            .map(|(t, _)| t)
            .find(|t| same_edge(&t.0, &child));
        match twin
            .filter(|_| kept.is_none())
            .map(|t| theme_colour(&attrs, &t.1))
        {
            Some(theme) if !theme.is_empty() => {
                let mut open = String::from_utf8(bytes.strip_suffix(b"/>")?.to_vec()).ok()?;
                for (k, v) in theme {
                    open.push_str(&format!(
                        " {}=\"{}\"",
                        std::str::from_utf8(k).ok()?,
                        std::str::from_utf8(v).ok()?
                    ));
                }
                out.push_str(&open);
                out.push_str("/>");
            }
            _ => out.push_str(std::str::from_utf8(bytes).ok()?),
        }
    }
    out.push_str(&format!("</{name}>"));
    Some(out)
}

/// Whether two children of a set of borders or margins are the same side:
/// `w:start` / `w:end` are the newer names of `w:left` / `w:right`.
fn same_edge(a: &[u8], b: &[u8]) -> bool {
    let side = |n: &[u8]| -> Vec<u8> {
        match n {
            b"w:start" => b"w:left".to_vec(),
            b"w:end" => b"w:right".to_vec(),
            _ => n.to_vec(),
        }
    };
    side(a) == side(b)
}

/// The attributes of `source` that name the theme colour behind its
/// `w:color`, when `attrs` has that very colour.
fn theme_colour<'s>(attrs: &RawAttrs, source: &'s RawAttrs) -> Vec<(&'s [u8], &'s [u8])> {
    let color = |attrs: &RawAttrs| {
        let (_, v) = attrs.iter().find(|(k, _)| k == b"w:color")?;
        Some(v.to_ascii_uppercase())
    };
    if color(attrs).is_none() || color(attrs) != color(source) {
        return Vec::new();
    }
    source
        .iter()
        .filter(|(k, _)| k.starts_with(b"w:theme"))
        .map(|(k, v)| (k.as_slice(), v.as_slice()))
        .collect()
}

/// Issue #183 — the bytes of the `name` child of `source` (a raw
/// `<w:tblPr>`, wrapper included) when `fold` reads nothing from it: a value
/// the model has no place for (`<w:tblInd w:w="50%" w:type="pct"/>`), which a
/// regenerated element would lose.
pub fn unread_twin<T: PartialEq + Default>(
    source: &[u8],
    name: &[u8],
    fold: impl Fn(&[u8]) -> Option<T>,
) -> Option<String> {
    let (_, _, raw, _) = top_level_children(source)
        .into_iter()
        .find(|(n, ..)| n.as_slice() == name)?;
    let unread = fold(&raw)? == T::default();
    unread.then(|| String::from_utf8(raw).ok()).flatten()
}

/// Issue #249 — what one `<w:rPr>` child element says to the model: the
/// [`SpanStyle`] folding it alone into the default produces
/// ([`crate::schema::ct_rpr::apply_rpr`], plus `<w:rStyle>` as
/// [`SpanStyle::char_style`]). `None` for anything but one empty element.
fn fold_rpr_child(xml: &[u8]) -> Option<SpanStyle> {
    let mut reader = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut style = SpanStyle::default();
    match reader.read_event_into(&mut buf).ok()? {
        Event::Empty(e) => {
            let name = e.name().as_ref().to_vec();
            if name == b"w:rStyle" {
                style.char_style = crate::schema::ct_rpr::attr_val(&e, b"w:val");
            } else {
                crate::schema::ct_rpr::apply_rpr(&name, &e, &mut style);
            }
        }
        _ => return None,
    }
    buf.clear();
    if !matches!(reader.read_event_into(&mut buf).ok()?, Event::Eof) {
        return None;
    }
    /* Issue #355 — a `Name` slot binding only records which slots the
    element spells a name on; the names themselves are compared through
    `font_family` / `raw_font_family` / `font_family_cs`. So a source
    `<w:rFonts w:ascii="Cambria"/>` still reads like the regenerated
    `w:ascii` + `w:hAnsi` spelling of the same model and keeps its own
    bytes. Theme bindings are compared as read. */
    if let Some(b) = style.font_bindings.take() {
        let theme_only = |slot: Option<engine::FontBinding>| {
            slot.filter(|v| matches!(v, engine::FontBinding::Theme(_)))
        };
        let b = engine::RunFontBindings {
            ascii: theme_only(b.ascii),
            h_ansi: theme_only(b.h_ansi),
            east_asia: theme_only(b.east_asia),
            cs: theme_only(b.cs),
        };
        style.font_bindings = (!b.is_empty()).then(|| Box::new(b));
    }
    Some(style)
}

/// Issue #249 — attributes of a modeled `<w:rPr>` child the model does not
/// own: a CHANGED value keeps them (`w:eastAsia` / `w:hint` survive a font
/// change, `w:color` an underline-style change). Everything else is owned
/// — a stale `w:themeColor` must never override a new explicit colour.
fn rpr_attr_is_unowned(elem: &[u8], attr: &[u8]) -> bool {
    match elem {
        b"w:rFonts" => matches!(attr, b"w:eastAsia" | b"w:eastAsiaTheme" | b"w:hint"),
        b"w:u" => matches!(
            attr,
            b"w:color" | b"w:themeColor" | b"w:themeShade" | b"w:themeTint"
        ),
        _ => false,
    }
}

/// `regenerated` (one empty element) with `extra` attributes appended
/// before its `/>`; values are the source's escaped bytes. An attribute the
/// regenerated element already carries, or whose value would need a
/// different quote, is skipped.
fn with_extra_attrs(regenerated: &str, extra: &[(Vec<u8>, Vec<u8>)]) -> String {
    let Some(head) = regenerated.strip_suffix("/>") else {
        return regenerated.to_owned();
    };
    let mut out = head.trim_end().to_owned();
    for (k, v) in extra {
        let (Ok(k), Ok(v)) = (std::str::from_utf8(k), std::str::from_utf8(v)) else {
            continue;
        };
        if v.contains('"') || out.contains(&format!(" {k}=")) {
            continue;
        }
        out.push(' ');
        out.push_str(k);
        out.push_str("=\"");
        out.push_str(v);
        out.push('"');
    }
    out.push_str("/>");
    out
}

/// Issue #249 — the `<w:rPr>` form of [`adopt_source_children`]: a
/// regenerated run keeps every byte of its source `<w:rPr>` the edit did
/// not change, judged by what the model READS rather than by spelling.
///
/// 1. A regenerated modeled child adopts its unused source twin of the
///    same name when the twin folds to the same model value
///    ([`fold_rpr_child`]): `<w:b w:val="false" />` survives as written
///    (it equals the regenerated `<w:b w:val="0"/>`), `<w:rFonts
///    w:ascii="Cambria" />` survives without the `w:hAnsi` regeneration
///    adds, `<w:u w:val="words"/>` and a patterned `<w:shd>` keep their
///    spelling.
/// 2. A same-name twin with a CHANGED value is not adopted; the
///    regenerated element gains the twin's attributes the model does not
///    own ([`rpr_attr_is_unowned`]).
/// 3. A source child of a modeled name the model reads as nothing
///    (`<w:rFonts w:hint="cs"/>`, `<w:color w:val="auto"/>`, a `<w:shd
///    w:val="nil"/>`) and that no regenerated child replaces is re-emitted
///    verbatim at its rank — regeneration never drops what the source said.
///    `<w:rStyle>` is never resurrected: its absence is the model's
///    (`char_style`) to decide.
///
/// Grab-bag children (unmodeled names) are verbatim already and left alone.
pub fn adopt_source_rpr_children(children: &mut Vec<(u16, String)>, source: &[u8]) {
    use crate::schema::ct_rpr::{rpr_child_is_modeled, rpr_child_rank};
    let twins = top_level_children(source);
    if twins.is_empty() {
        return;
    }
    let folds: Vec<Option<SpanStyle>> = twins
        .iter()
        .map(|t| if t.3 { fold_rpr_child(&t.2) } else { None })
        .collect();
    let mut used = vec![false; twins.len()];
    for (_, xml) in children.iter_mut() {
        let Some((name, _)) = parse_empty_element(xml) else {
            continue;
        };
        if !rpr_child_is_modeled(&name) {
            continue;
        }
        let Some(regen) = fold_rpr_child(xml.as_bytes()) else {
            continue;
        };
        if let Some(i) = (0..twins.len()).find(|&i| !used[i] && twins[i].3 && twins[i].0 == name) {
            used[i] = true;
            if folds[i].as_ref() == Some(&regen) {
                if let Ok(s) = std::str::from_utf8(&twins[i].2) {
                    *xml = s.to_owned();
                }
            } else {
                let extra: Vec<(Vec<u8>, Vec<u8>)> = twins[i]
                    .1
                    .iter()
                    .filter(|(k, _)| rpr_attr_is_unowned(&name, k))
                    .cloned()
                    .collect();
                if !extra.is_empty() {
                    *xml = with_extra_attrs(xml, &extra);
                }
            }
        }
    }
    let present: Vec<Vec<u8>> = children
        .iter()
        .map(|(_, x)| crate::schema::grab_bag::fragment_qname(x.as_bytes()).to_vec())
        .collect();
    for (i, t) in twins.iter().enumerate() {
        if used[i]
            || !t.3
            || t.0 == b"w:rStyle"
            || !rpr_child_is_modeled(&t.0)
            || present.contains(&t.0)
            || folds[i].as_ref() != Some(&SpanStyle::default())
        {
            continue;
        }
        if let Ok(s) = std::str::from_utf8(&t.2) {
            children.push((rpr_child_rank(&t.0), s.to_owned()));
        }
    }
}

/// `true` when a `<w:t>` holding `text` needs `xml:space="preserve"`:
/// leading / trailing whitespace would otherwise be dropped by a
/// consumer applying default whitespace handling.
pub fn text_needs_preserve(text: &str) -> bool {
    text.starts_with(char::is_whitespace) || text.ends_with(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(xs: &[&str]) -> Vec<(u16, String)> {
        xs.iter().map(|x| (0u16, (*x).to_string())).collect()
    }

    /// The attribute rule alone: a fold that reads nothing.
    fn reads_nothing(_: &[u8]) -> Option<()> {
        Some(())
    }

    #[test]
    fn adopt_keeps_unread_attributes_of_an_unchanged_child() {
        let src = br#"<w:rPr><w:b/><w:u w:val="single" w:color="FF0000"/></w:rPr>"#;
        let mut ch = children(&[r#"<w:i/>"#, r#"<w:u w:val="single"/>"#]);
        adopt_source_children(&mut ch, src, reads_nothing);
        assert_eq!(ch[1].1, r#"<w:u w:val="single" w:color="FF0000"/>"#);
        assert_eq!(ch[0].1, "<w:i/>");
    }

    #[test]
    fn adopt_refuses_a_changed_value_and_a_val_extra() {
        let src =
            br#"<w:rPr><w:b w:val="0"/><w:rFonts w:ascii="A" w:asciiTheme="minorHAnsi"/></w:rPr>"#;
        let mut ch = children(&[r#"<w:b/>"#, r#"<w:rFonts w:ascii="B"/>"#]);
        adopt_source_children(&mut ch, src, reads_nothing);
        assert_eq!(ch[0].1, "<w:b/>", "a w:val extra is semantic");
        assert_eq!(ch[1].1, r#"<w:rFonts w:ascii="B"/>"#, "changed font");
    }

    #[test]
    fn adopt_ignores_container_children() {
        let src = br#"<w:pPr><w:tabs><w:tab w:val="left" w:pos="720"/></w:tabs></w:pPr>"#;
        let mut ch = children(&[r#"<w:tabs><w:tab w:val="left" w:pos="1440"/></w:tabs>"#]);
        adopt_source_children(&mut ch, src, reads_nothing);
        assert!(ch[0].1.contains("1440"));
    }

    /// Issue #668 — a twin whose extra attribute is a value the model owns
    /// (the one the user cleared) does not read as the regenerated child:
    /// refused. An extra the model does not read still adopts.
    #[test]
    fn adopt_refuses_a_twin_that_reads_otherwise() {
        let ppr = crate::schema::ct_ppr::fold_ppr_child;
        let regen = r#"<w:spacing w:after="120"/>"#;
        let mut ch = children(&[regen]);
        adopt_source_children(
            &mut ch,
            br#"<w:pPr><w:spacing w:before="240" w:after="120"/></w:pPr>"#,
            ppr,
        );
        assert_eq!(ch[0].1, regen, "a cleared space before stays cleared");
        /* Issue #623 — a zero is a value the model holds or does not. */
        let kept = r#"<w:spacing w:before="0" w:after="120" w:afterLines="5"/>"#;
        let kept_ppr = format!("<w:pPr>{kept}</w:pPr>");
        adopt_source_children(&mut ch, kept_ppr.as_bytes(), ppr);
        assert_eq!(ch[0].1, regen, "the zero is not the regenerated child's");
        let mut ch = children(&[r#"<w:spacing w:before="0" w:after="120"/>"#]);
        adopt_source_children(&mut ch, kept_ppr.as_bytes(), ppr);
        assert_eq!(ch[0].1, kept, "reads the same");
        let kept = r#"<w:ind w:start="0" w:end="120" w:endChars="5"/>"#;
        let regen = r#"<w:ind w:end="120"/>"#;
        let mut ch = children(&[regen]);
        adopt_source_children(&mut ch, format!("<w:pPr>{kept}</w:pPr>").as_bytes(), ppr);
        assert_eq!(
            ch[0].1, regen,
            "issue #819: an indent's zero is a value too"
        );
        let mut ch = children(&[r#"<w:ind w:start="0" w:end="120"/>"#]);
        adopt_source_children(&mut ch, format!("<w:pPr>{kept}</w:pPr>").as_bytes(), ppr);
        assert_eq!(ch[0].1, kept, "reads the same");

        /* The table containers go through the walk's own reader. */
        let tr = |xml: &[u8]| crate::parts::table::fold_property_child(b"w:trPr", xml);
        let regen = r#"<w:trHeight w:val="400"/>"#;
        let mut ch = children(&[regen]);
        adopt_source_children(
            &mut ch,
            br#"<w:trPr><w:trHeight w:val="400" w:hRule="exact"/></w:trPr>"#,
            tr,
        );
        assert_eq!(ch[0].1, regen, "an at-least row never turns exact");
        let tc = |xml: &[u8]| crate::parts::table::fold_property_child(b"w:tcPr", xml);
        let mut ch = children(&[r#"<w:shd w:val="clear" w:color="auto" w:fill="FF0000"/>"#]);
        let themed =
            r#"<w:shd w:val="clear" w:color="auto" w:fill="FF0000" w:themeFill="accent1"/>"#;
        adopt_source_children(&mut ch, format!("<w:tcPr>{themed}</w:tcPr>").as_bytes(), tc);
        assert_eq!(ch[0].1, themed, "an unread theme binding survives");
    }

    /// Issue #249 — rPr adoption is semantic: equal values keep the source
    /// spelling, a changed character style is never reverted, a dropped
    /// `<w:rStyle>` is never resurrected, nor a colour taken off (the
    /// automatic one is a value, #1070), and children the model reads as
    /// nothing survive.
    #[test]
    fn rpr_adoption_compares_what_the_model_reads() {
        let src = br#"<w:rPr><w:rStyle w:val="A"/><w:b w:val="1"/><w:highlight w:val="Yellow"/><w:color w:val="auto"/><w:rFonts w:hint="cs"/></w:rPr>"#;
        let mut ch = children(&[
            r#"<w:rStyle w:val="B"/>"#,
            "<w:b/>",
            r#"<w:highlight w:val="yellow"/>"#,
        ]);
        adopt_source_rpr_children(&mut ch, src);
        let xml: Vec<&str> = ch.iter().map(|(_, x)| x.as_str()).collect();
        assert_eq!(
            xml,
            [
                r#"<w:rStyle w:val="B"/>"#,
                r#"<w:b w:val="1"/>"#,
                r#"<w:highlight w:val="Yellow"/>"#,
                r#"<w:rFonts w:hint="cs"/>"#,
            ]
        );
        /* No regenerated rStyle: the source's is not brought back. */
        let mut ch = children(&["<w:b/>"]);
        adopt_source_rpr_children(&mut ch, src);
        assert!(ch.iter().all(|(_, x)| !x.contains("rStyle")), "{ch:?}");
    }

    #[test]
    fn preserve_is_needed_only_for_edge_whitespace() {
        assert!(!text_needs_preserve("a b"));
        assert!(text_needs_preserve(" a"));
        assert!(text_needs_preserve("a\t"));
        assert!(!text_needs_preserve(""));
    }
}
