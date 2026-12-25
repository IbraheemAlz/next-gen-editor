//! `word/document.xml` — parse paragraphs + runs into a `DocumentTree`.
//!
//! Phase 3 additions:
//!
//! - **Style cascade.** A [`StyleResolver`] (Phase 3) folds doc defaults +
//!   `<w:basedOn>` chain + direct `<w:pPr>` / `<w:rPr>` into the engine's
//!   flat `ParaProperties` / `SpanStyle`. The engine never sees a
//!   `pStyle` / `rStyle` reference.
//! - **Source-byte capture.** Each `<w:p>` records its exact byte range
//!   in the source `document.xml`; the writer emits these bytes verbatim
//!   when the engine has not mutated the paragraph (the passthrough
//!   optimisation; zero document.xml drift on untouched paragraphs).

use crate::error::{DocxError, DocxWarning, warn};
use crate::parts::format_change::section_change;
use crate::parts::omml;
use crate::parts::table::parse_table_bytes_with_events;
use crate::parts::textbox;
use crate::schema::block_envelope::{BlockEnvelopes, is_envelope_part};
use crate::schema::breaks::BreakKind;
use crate::schema::change_tag;
use crate::schema::ct_pbdr::{PbdrLogical, apply_pbdr_edge};
use crate::schema::ct_ppr::{apply_ppr, ppr_child_is_modeled, ppr_child_is_read_only};
use crate::schema::ct_rpr::{
    apply_rpr, attr_val, mark_rpr_style, rpr_child_is_modeled, rpr_child_is_read, stylistic_sets,
};
use crate::schema::ct_tabs::TabsReader;
use crate::schema::drawing::scan_drawing;
use crate::schema::grab_bag::{
    NamespaceScope, bound_by_root, capture_subtree, slice_element, slice_fragment, stash,
};
use crate::schema::mce;
use crate::schema::measure::{
    PAGE_SIZE, SIGNED_TWIPS, TWIPS, attr_column_count, attr_measure_pt, attr_measure_twips,
};
use crate::schema::ruby;
use crate::schema::source_markup::{
    MarkupCapture, WholeElement, forget_start, is_balanced_fragment, is_empty_inline_marker,
    is_inline_marker, is_modeled_empty_run_child, is_modeled_textless_run_child,
    is_unread_run_child,
};
use crate::style_resolver::StyleResolver;
use engine::{
    Block, DocumentEnvelope, DocumentTree, HeaderFooterRefs, HeaderFooterRole, NumPr, PageGeometry,
    ParaProperties, Paragraph, Section, SpanStyle, StyleRun,
};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

/// Accumulator for one `<w:sectPr>` while the parser is inside it. Folded into
/// a [`PageGeometry`] + header/footer refs when `</w:sectPr>` closes.
#[derive(Debug, Clone, Default)]
struct SectPrAccum {
    width: Option<f32>,
    height: Option<f32>,
    margin_top: Option<f32>,
    margin_right: Option<f32>,
    margin_bottom: Option<f32>,
    margin_left: Option<f32>,
    header_offset: Option<f32>,
    footer_offset: Option<f32>,
    /// Issue #610 — `<w:pgMar w:gutter>`: the binding gutter.
    gutter: Option<f32>,
    /// Issue #610 — `<w:rtlGutter/>`: bound on the right.
    rtl_gutter: bool,
    /// Phase 2 audit — `<w:headerReference>` table keyed by `w:type`.
    /// Replaces the pre-audit single-slot `header_ref: Option<String>`
    /// which silently overwrote on `first` / `even` references.
    header_refs: HeaderFooterRefs,
    footer_refs: HeaderFooterRefs,
    /// `<w:titlePg/>` toggle.
    title_pg: bool,
    /// Audit gap A.H2 — `<w:cols w:num w:space/>` snake-flow descriptor.
    /// `None` ⇒ implicit single column (the writer omits the element so
    /// existing fixtures round-trip byte-identical). Issue #705 — a single
    /// column that keeps `w:sep` ("Line between", waiting for a second
    /// column) is a descriptor too.
    columns: Option<engine::ColumnSpec>,
    /// Issue #460 — the `<w:cols>` element read so far (its attributes and
    /// the `<w:col>` children seen), settled into [`Self::columns`] after
    /// each child; `None` outside a `<w:cols>`.
    cols_read: Option<engine::ColumnSpec>,
    /// Issue #729 — the `<w:cols>` list ran past `engine::MAX_COLUMNS`
    /// (reported once).
    cols_over_bound: bool,
    /// Issue #460 — `<w:bidi/>`: a right-to-left section.
    bidi: bool,
    /// Audit gap A.M11 — `<w:pgNumType w:start w:fmt>`. `None` ⇒
    /// inherit doc-wide page numbering.
    page_num: Option<engine::PageNumType>,
    /// Audit gap A.M12 — `<w:type w:val>` section-break discriminator.
    section_type: engine::SectionType,
    /// Issue #80 — `<w:footnotePr>` overrides for this section.
    footnote_props: engine::NoteProps,
    /// Issue #80 — `<w:endnotePr>` overrides.
    endnote_props: engine::NoteProps,
    /// Issue #80 — which `<w:footnotePr>` / `<w:endnotePr>` container is
    /// open, so its leaf children (`<w:pos>`, `<w:numFmt>`, …) route to
    /// the right props. Cleared on the container's end tag.
    note_pr_scope: Option<engine::NoteKind>,
    /// Issue #328 — `<w:pgBorders>` (its edge children fold in while
    /// [`Self::in_pg_borders`] is set).
    page_borders: Option<engine::PageBorders>,
    in_pg_borders: bool,
    /// Issue #328 — `<w:lnNumType>`.
    line_numbering: Option<engine::LineNumbering>,
    /// Issue #1080 — `<w:vAlign>`.
    v_align: engine::PageVAlign,
    /// Issue #929 — `<w15:footnoteColumns>`.
    note_columns: u8,
    /// Issue #967 — `<w:sectPrChange>`.
    change: Option<Box<engine::SectionChange>>,
    /// Issue #112 — the raw `<w:sectPr>…</w:sectPr>` bytes, for the
    /// writer's verified passthrough (`SectionProps::source_xml`).
    source_xml: Option<Vec<u8>>,
}

/// Per-field accumulator on the [`field_stack`] in
/// [`parse_document_xml`]. One entry per active `<w:fldChar
/// fldCharType="begin">`. Nested fields stack; `</w:fldChar
/// fldCharType="end">` pops the innermost.
#[derive(Debug, Clone, Default)]
struct FieldBuilder {
    /// `<w:instrText>` content — concatenated across as many runs as
    /// the file spreads it over.
    instruction: String,
    /// Byte offset of the first cached display character (the moment
    /// `separate` fires). `None` while still in the begin → separate
    /// phase. Used as the field overlay's `start` on close.
    cached_start: Option<u32>,
    /// Issue #81 — `(top-level block index, inside a table)` of the
    /// paragraph `separate` fired in. An `end` in a LATER top-level
    /// paragraph makes this a multi-paragraph field (a TOC): the Head
    /// overlay is stamped back onto that paragraph, the Tail onto the
    /// current one.
    cached_block: Option<(usize, bool)>,
    /// Issue #246 — byte offset of the `<w:r` holding the `begin`, when
    /// that run had no text before it (the prologue can be kept).
    begin_run: Option<usize>,
    /// Issue #246 — text offset of the `begin`.
    begin_at: u32,
    /// Issue #246 — `MarkupCapture::markers_len()` at the `begin`.
    marker_mark: usize,
    /// Issue #246 — `(start, end, markers_len)` of the verbatim prologue
    /// (begin run … separate run), once the separate run closed cleanly.
    prologue: Option<(usize, usize, usize)>,
    /// Issue #466 — how many markers the paragraph had at the `separate`,
    /// when that counts as a start (`MarkupCapture::field_separate`), and
    /// when its run closed: the markers up to there are the field's code.
    counted_from: Option<usize>,
    code_end: Option<usize>,
    /// Issue #1205 — [`is_locked`].
    locked: bool,
}

impl FieldBuilder {
    /// Issue #466 — nothing of the model says that this field starts in the
    /// paragraph of its `separate`, one of `blocks`: its code stays among the
    /// markers there, and is no start the others count.
    fn stays_code(&self, blocks: &mut [Block]) {
        if let (Some(from), Some(at)) = (self.counted_from, self.cached_start)
            && let Some((block, _)) = self.cached_block
            && let Some(Block::Paragraph(p)) = blocks.get_mut(block)
            && let Some(m) = p.source_markup.as_deref_mut()
        {
            forget_start(&mut m.markers, from, at);
        }
    }
}

/// Issue #1205 — whether the `<w:fldChar>` (its `begin`) or `<w:fldSimple>`
/// `e` locks its field.
fn is_locked(e: &BytesStart<'_>) -> bool {
    attr_val(e, b"w:fldLock").is_some_and(|v| on_off_value(&v))
}

/// Issue #43 — a `<w:fldSimple>` whose end is not read yet.
struct SimpleField {
    instruction: String,
    /// Where its result begins in the paragraph's text.
    start: u32,
    /// Issue #246 — its start tag, when the paragraph may keep it.
    tag: Option<Vec<u8>>,
    locked: bool,
    whole: WholeElement,
}

/// Issue #246 — the source form of the fields of the paragraph being
/// read ([`engine::FieldSource`]): the complex field's prologue (begin …
/// separate runs) and end run, captured at the run closes that complete
/// them.
#[derive(Default)]
struct FieldSourceTracker {
    /// `(stack depth, run text length at the separate)`: the run holding
    /// the `separate` of a field whose prologue may be kept.
    sep_pending: Option<(usize, usize)>,
    /// `(index in the paragraph's fields, run start byte)`: the run
    /// holding the `end` of a field that got a source prologue.
    end_pending: Option<(usize, usize)>,
    /// Issue #466 — the stack depth of a field whose `separate` the open run
    /// holds.
    code_pending: Option<usize>,
}

impl FieldSourceTracker {
    fn begin(
        &mut self,
        stack: &mut [FieldBuilder],
        run_start: Option<usize>,
        at: u32,
        markers_len: usize,
    ) {
        self.code_pending = None;
        if let Some(top) = stack.last_mut() {
            top.begin_run = run_start;
            top.begin_at = at;
            top.marker_mark = markers_len;
        }
    }

    fn separate(
        &mut self,
        stack: &mut [FieldBuilder],
        at: u32,
        run_text_len: usize,
        markers_len: usize,
    ) {
        self.code_pending = (!stack.is_empty()).then_some(stack.len());
        if let Some((top, enclosing)) = stack.split_last_mut() {
            let counted = enclosing.iter().all(|f| f.cached_start.is_some());
            top.counted_from = counted.then_some(markers_len);
        }
        self.sep_pending = stack
            .last()
            .filter(|top| top.begin_run.is_some() && top.begin_at == at)
            .map(|_| (stack.len(), run_text_len));
    }

    /// The `end` of `ending` (the builder as it was before the pop)
    /// produced the local field `fields[idx]`.
    #[allow(clippy::too_many_arguments)]
    fn end(
        &mut self,
        ending: Option<FieldBuilder>,
        fields: &mut [engine::Field],
        idx: Option<usize>,
        xml: &[u8],
        ns: &NamespaceScope,
        markup: &mut MarkupCapture,
        run_start: Option<usize>,
    ) {
        self.sep_pending = None;
        self.code_pending = None;
        let (Some(b), Some(idx)) = (ending, idx) else {
            return;
        };
        let code = b.marker_mark..b.code_end.unwrap_or(markup.markers_len());
        let Some((ps, pe, mend)) = b.prologue else {
            markup.drop_field_code(code);
            return;
        };
        let Some(open) = xml
            .get(ps..pe)
            .filter(|o| is_balanced_fragment(o) && bound_by_root(o, ns))
        else {
            markup.drop_field_code(code);
            return;
        };
        let Some(f) = fields.get_mut(idx) else {
            return;
        };
        f.source = Some(Box::new(engine::FieldSource {
            instruction: f.instruction.clone(),
            open: open.to_vec(),
            close: Vec::new(),
            locked: b.locked,
            by_hand: false,
        }));
        /* The markers captured inside the prologue (a form field's name
        bookmark, text-less runs) ride its bytes now. */
        markup.drain_markers(b.marker_mark, mend);
        self.end_pending = run_start.map(|r| (idx, r));
    }

    /// Issue #384 — the `end` of `ending` produced a multi-paragraph
    /// field's Tail (`fields` gained it past `fields_before`): the Tail
    /// keeps its end run as source form ([`engine::FieldSource::close`],
    /// filled when the run closes) and the Head — in this paragraph (a
    /// one-paragraph TOC) or the earlier one in `out_blocks` the
    /// `separate` fired in — its verbatim prologue, so a regenerated TOC
    /// paragraph keeps `begin … separate` (the untrimmed instruction, the
    /// run properties, the whitespace) instead of the stock prologue.
    #[allow(clippy::too_many_arguments)]
    fn span_end(
        &mut self,
        ending: Option<&FieldBuilder>,
        fields: &mut [engine::Field],
        fields_before: usize,
        out_blocks: &mut [Block],
        xml: &[u8],
        ns: &NamespaceScope,
        markup: &mut MarkupCapture,
        run_start: Option<usize>,
    ) {
        let n = fields.len();
        let is_span = |f: &engine::Field, s: engine::FieldSpan| f.span == Some(s);
        let Some(b) = ending else {
            return;
        };
        if n <= fields_before {
            b.stays_code(out_blocks);
            return;
        }
        if !is_span(&fields[n - 1], engine::FieldSpan::Tail) {
            return;
        }
        let tail = n - 1;
        fields[tail].source = Some(Box::new(engine::FieldSource::default()));
        self.end_pending = run_start.map(|r| (tail, r));
        let one_paragraph =
            n >= fields_before + 2 && is_span(&fields[n - 2], engine::FieldSpan::Head);
        let code = b.marker_mark..b.code_end.unwrap_or(usize::MAX);
        let prologue = b.prologue.and_then(|(ps, pe, mend)| {
            let open = xml
                .get(ps..pe)
                .filter(|o| is_balanced_fragment(o) && bound_by_root(o, ns))?;
            Some((open, mend))
        });
        let Some((open, mend)) = prologue else {
            /* Issue #466 — the writer spells the start of this field. */
            if one_paragraph {
                markup.drop_field_code(code);
            } else if let Some((block, false)) = b.cached_block
                && let Some(Block::Paragraph(p)) = out_blocks.get_mut(block)
                && let Some(m) = p.source_markup.as_deref_mut()
            {
                drop_field_code(&mut m.markers, code);
            }
            return;
        };
        let source = |f: &engine::Field| {
            Some(Box::new(engine::FieldSource {
                instruction: f.instruction.clone(),
                open: open.to_vec(),
                close: Vec::new(),
                locked: b.locked,
                by_hand: false,
            }))
        };
        if one_paragraph {
            /* A one-paragraph TOC: the prologue's markers ride its bytes. */
            let head = &mut fields[n - 2];
            head.source = source(head);
            markup.drain_markers(b.marker_mark, mend);
            return;
        }
        /* The Head sits on the paragraph the `separate` fired in, already
        read: its prologue markers leave that paragraph's markup — only
        when they are exactly the ones captured at the `begin` offset. */
        let Some((block, false)) = b.cached_block else {
            return;
        };
        let Some(Block::Paragraph(p)) = out_blocks.get_mut(block) else {
            return;
        };
        let at = b.begin_at;
        let Some(head) = p.outer_head(at) else {
            return;
        };
        let head = &mut p.fields[head];
        let Some(m) = p.source_markup.as_deref_mut() else {
            head.source = source(head);
            return;
        };
        let range = b.marker_mark..mend;
        if mend > m.markers.len() || m.markers[range.clone()].iter().any(|mk| mk.at != at) {
            drop_field_code(&mut m.markers, code);
            return;
        }
        m.markers.drain(range);
        head.source = source(head);
    }

    /// A `</w:r>` ended at byte `end`; `run_text_len` is the run's text
    /// length.
    #[allow(clippy::too_many_arguments)]
    fn run_closed(
        &mut self,
        stack: &mut [FieldBuilder],
        fields: &mut [engine::Field],
        xml: &[u8],
        end: usize,
        run_text_len: usize,
        markers_len: usize,
        ns: &NamespaceScope,
    ) {
        if let Some(depth) = self.code_pending.take()
            && let Some(b) = stack.get_mut(depth.wrapping_sub(1))
        {
            b.code_end = Some(markers_len);
        }
        if let Some((depth, rtl)) = self.sep_pending.take()
            && run_text_len == rtl
            && let Some(b) = stack.get_mut(depth.wrapping_sub(1))
            && let Some(start) = b.begin_run
        {
            b.prologue = Some((start, end, markers_len));
        }
        if let Some((idx, start)) = self.end_pending.take()
            && run_text_len == 0
            && let Some(frag) = xml.get(start..end)
            && frag.starts_with(b"<w:r")
            && is_balanced_fragment(frag)
            && bound_by_root(frag, ns)
            && let Some(src) = fields.get_mut(idx).and_then(|f| f.source.as_deref_mut())
        {
            src.close = frag.to_vec();
        }
    }
}

/// Issue #466 — the runs in `code` spell the start of a field the writer
/// spells itself.
fn drop_field_code(markers: &mut Vec<engine::SourceMarker>, code: std::ops::Range<usize>) {
    let mut i = 0;
    markers.retain(|m| {
        i += 1;
        !(code.contains(&(i - 1)) && m.is_run())
    });
}

/// Issue #1051 — what a page number without a result reads as: the overlay
/// needs a character to stand on, and the layout puts the number there.
const PAGE_NUMBER: &str = "1";

/// Issue #1051 — Word works out a page number and a page count whenever it lays
/// a page out, so a file may leave their result out. Word for the web does
/// (Insert > Page Numbers), and so do the libraries that write such fields,
/// some without a `separate`.
fn needs_no_result(instruction: &str) -> bool {
    let code = engine::FieldInstruction::parse(instruction);
    matches!(code.keyword.as_str(), "PAGE" | "NUMPAGES")
}

/// The words of a `<w:t>` join the open run. Issue #619 — without a U+FFFC
/// among them: it says that something stood there which is not in the file,
/// and in the model it would be the mark of an object nobody has
/// (`engine::text_input`, the rule of every door for text).
fn push_run_text(text: &str, run_text: &mut String) {
    for piece in text.split(engine::text_input::OBJECT_SENTINEL) {
        run_text.push_str(piece);
    }
}

/// Whether `instruction` is that of a table of contents.
fn is_toc(instruction: &str) -> bool {
    engine::FieldInstruction::parse(instruction).keyword == "TOC"
}

/// Issues #81 / #148 — a table of contents whose result is `start..end` of
/// this paragraph. It ALWAYS has the shape of a field over several
/// paragraphs, so every one is updated, however short its result is: the
/// libraries that write one leave the entries to Word, many as a
/// `<w:fldSimple>` or without a `separate`.
fn push_toc(
    fields: &mut Vec<engine::Field>,
    start: u32,
    end: u32,
    instruction: String,
    locked: bool,
) {
    fields.push(engine::Field {
        start,
        end,
        instruction,
        span: Some(engine::FieldSpan::Head),
        source: engine::FieldSource::of_lock(locked),
    });
    fields.push(engine::Field {
        start: 0,
        end,
        instruction: String::new(),
        span: Some(engine::FieldSpan::Tail),
        source: None,
    });
}

/// Issue #81 — where the fldChar machine is in the block stream.
struct FieldCursor<'a> {
    para_text: &'a str,
    run_text: &'a mut String,
    /// Index the paragraph being parsed will take in `out_blocks`.
    block_idx: usize,
    in_table: bool,
}

/// Issue #350 — deepest complex-field nesting the reader models. Deeper
/// fields are kept as hidden field code (their bytes ride the paragraph);
/// a stray `begin` can no longer grow the stack without bound.
pub const MAX_FIELD_NESTING: usize = 32;

/// Issue #350 — the field characters [`handle_fld_char`] never sees: those
/// of fields nested past [`MAX_FIELD_NESTING`] (counted in `overflow`, so
/// their `separate` / `end` pair with them and not with a modeled field)
/// and `separate` / `end` with no open field at all. Interior mutability
/// so it can sit in a match guard.
#[derive(Default)]
struct FieldCap {
    overflow: std::cell::Cell<u32>,
}

impl FieldCap {
    /// `true` when this `<w:fldChar>` is absorbed (not modeled); `depth`
    /// is the open field stack's length.
    fn absorb(&self, e: &BytesStart<'_>, depth: usize) -> bool {
        let kind = attr_val(e, b"w:fldCharType").unwrap_or_default();
        let overflow = self.overflow.get();
        match kind.trim() {
            "begin" if overflow > 0 || depth >= MAX_FIELD_NESTING => {
                if overflow == 0 {
                    crate::error::warn(DocxWarning::FieldNestingTooDeep {
                        limit: MAX_FIELD_NESTING as u32,
                    });
                }
                self.overflow.set(overflow + 1);
                true
            }
            "separate" if overflow > 0 => true,
            "end" if overflow > 0 => {
                self.overflow.set(overflow - 1);
                true
            }
            k @ ("separate" | "end") if depth == 0 => {
                crate::error::warn(DocxWarning::StrayFieldChar {
                    kind: k.to_string(),
                });
                true
            }
            _ => false,
        }
    }
}

/// Issue #350 — `true` while the cursor is inside field CODE: some open
/// field is still in its instruction part (between `begin` and
/// `separate`) — a nested field's result there is part of the enclosing
/// instruction — or a field past the nesting cap is open. Text there never
/// enters the visible paragraph text.
fn field_code_hidden(stack: &[FieldBuilder], cap: &FieldCap) -> bool {
    cap.overflow.get() > 0 || stack.iter().any(|f| f.cached_start.is_none())
}

/// Issue #350 — `</w:p>` (whose `<` sits at byte `end`): a field still in
/// its instruction part cannot continue into the next paragraph — close
/// it (and everything nested in it), with a reader warning, so a stray
/// `begin` can never hide the rest of the document. Fields already in
/// their result part stay open (a TOC's result spans paragraphs). The
/// closed range — the outermost unclosed field's `begin` run to the
/// paragraph end — is kept whole as a content marker when its bytes allow
/// (see `MarkupCapture::close_field_spans`), so a regenerated paragraph
/// keeps the broken field code instead of dropping it.
fn close_open_field_code(
    stack: &mut Vec<FieldBuilder>,
    cap: &FieldCap,
    markup: &mut MarkupCapture,
    xml: &[u8],
    end: usize,
    ns: &NamespaceScope,
) {
    let first = stack.iter().position(|f| f.cached_start.is_none());
    let overflow = cap.overflow.replace(0);
    let Some(first) = first.or((overflow > 0).then_some(stack.len())) else {
        return;
    };
    let count = (stack.len() - first) as u32 + overflow;
    stack.truncate(first);
    crate::error::warn(DocxWarning::UnclosedField { count });
    markup.close_field_spans(first + 1, xml, end, ns);
}

/// Issue #351 — where an `<mc:AlternateContent>` the body walker tracks
/// lives: between blocks (its envelope rides the selected branch's first /
/// last block, like a block-level `<w:sdt>`) or inside a paragraph (its
/// wrapper rides the paragraph's source markup as an opener / closer
/// pair, like a run-level `<w:sdt>`). A run-level one is captured whole as
/// an inline object instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AltLevel {
    Block,
    Paragraph,
}

/// Issue #351 — one tracked `<mc:AlternateContent>`.
struct AltFrame {
    level: AltLevel,
    /// Its start tag (namespace declarations for `Requires`).
    tag: BytesStart<'static>,
    /// A branch was taken (every later sibling branch is skipped).
    selected: bool,
    /// The walker is inside the taken branch.
    in_branch: bool,
}

/// Apply one `<w:fldChar>` event to the field state machine.
///
/// `fldCharType="begin"` pushes a fresh [`FieldBuilder`] onto the stack.
/// `separate` records the cached display text's leading byte offset on
/// the top entry — that's `para_text.len() + run_text.len()` *at the
/// time `separate` fires*, mirroring how every other anchor in this
/// parser maps source-XML position to engine-text position. `end` pops
/// the top entry and (when the field had both a non-empty instruction
/// and a non-empty cached range) emits a [`engine::Field`] overlay.
///
/// Fields with no `separate` (legal — Word omits it for fields that
/// evaluate to nothing, e.g. `<w:fldSimple w:instr="BIBLIOGRAPHY"/>`
/// that hasn't been refreshed) still get parsed: the `cached_start`
/// stays `None`, and `end` discards the entry without emitting an
/// overlay because there is no byte range to anchor. A page number
/// ([`needs_no_result`]) and a table of contents ([`push_toc`]) are the
/// exceptions.
fn handle_fld_char(
    e: &BytesStart<'_>,
    stack: &mut Vec<FieldBuilder>,
    cur: FieldCursor<'_>,
    out_fields: &mut Vec<engine::Field>,
    out_blocks: &mut [Block],
) {
    let kind = attr_val(e, b"w:fldCharType").unwrap_or_default();
    let here = (cur.para_text.len() + cur.run_text.len()) as u32;
    match kind.trim() {
        "begin" => stack.push(FieldBuilder {
            locked: is_locked(e),
            ..FieldBuilder::default()
        }),
        "separate" => {
            if let Some(top) = stack.last_mut() {
                top.cached_start = Some(here);
                top.cached_block = Some((cur.block_idx, cur.in_table));
            }
        }
        "end" => {
            let Some(top) = stack.pop() else {
                return;
            };
            /* Issue #350 — a field nested in an enclosing field's CODE
            (`IF { MERGEFIELD x } = …`) is part of that code: it joins the
            enclosing instruction the way Word's field-code view spells it,
            and its result — hidden text — is no overlay. */
            if let Some(parent) = stack.last_mut()
                && parent.cached_start.is_none()
            {
                parent.instruction.push_str("{ ");
                parent.instruction.push_str(top.instruction.trim());
                parent.instruction.push_str(" }");
                return;
            }
            if stack.iter().any(|f| f.cached_start.is_none()) {
                return;
            }
            let instruction = top.instruction.trim().to_string();
            /* A locked one shows what it has (#1205), also when that is
            nothing. */
            if top.cached_start.is_none_or(|start| start == here)
                && top.cached_block.is_none_or(|(b, _)| b == cur.block_idx)
                && !top.locked
                && needs_no_result(&instruction)
            {
                cur.run_text.push_str(PAGE_NUMBER);
                out_fields.push(engine::Field {
                    start: here,
                    end: here + PAGE_NUMBER.len() as u32,
                    instruction,
                    span: None,
                    source: None,
                });
                return;
            }
            let is_toc = !cur.in_table && is_toc(&instruction);
            if let Some(start) = top.cached_start.or(is_toc.then_some(here)) {
                let end = here;
                /* Issue #81 — a result that crossed into a later top-level
                paragraph: Head on the separate's paragraph (already
                emitted), Tail here. Tables on either end keep the pre-#81
                behaviour (no overlay — the bytes ride the passthrough). */
                if let Some((b, in_table)) = top.cached_block
                    && b < cur.block_idx
                {
                    if !in_table
                        && !cur.in_table
                        && !instruction.is_empty()
                        && let Some(Block::Paragraph(p)) = out_blocks.get_mut(b)
                    {
                        let len = p.text.len() as u32;
                        p.add_outer_head(engine::Field {
                            start: start.min(len),
                            end: len,
                            instruction,
                            span: Some(engine::FieldSpan::Head),
                            source: engine::FieldSource::of_lock(top.locked),
                        });
                        out_fields.push(engine::Field {
                            start: 0,
                            end,
                            instruction: String::new(),
                            span: Some(engine::FieldSpan::Tail),
                            source: None,
                        });
                    }
                    return;
                }
                if is_toc {
                    push_toc(out_fields, start, end.max(start), instruction, top.locked);
                    return;
                }
                if end > start && !instruction.is_empty() {
                    out_fields.push(engine::Field {
                        start,
                        end,
                        instruction,
                        span: None,
                        source: engine::FieldSource::of_lock(top.locked),
                    });
                }
            }
        }
        _ => { /* Unknown fldCharType — ignore. */ }
    }
}

/// Issue #244 — what [`track_field_span`] needs to know about one
/// `<w:fldChar>` event, sampled around [`handle_fld_char`].
struct FieldSpanCtx<'a> {
    /// `field_stack.len()` before the event.
    depth_before: usize,
    /// The field stack after the event.
    stack: &'a [FieldBuilder],
    /// Text offset of the event.
    here: u32,
    /// The open run produced no text before the event.
    run_text_empty: bool,
    /// The event turned a field into a model overlay.
    modeled: bool,
}

/// Issue #244 — feed one `<w:fldChar>` to the paragraph's markup capture
/// so a field with no result (a legacy form field: `FORMCHECKBOX`,
/// `FORMDROPDOWN`, an empty `FORMTEXT`, carrying `<w:ffData>`) survives a
/// regeneration as ONE verbatim content span instead of vanishing. A
/// `begin` is eligible when its run has no text before it and every
/// enclosing field is already in its result part (a field nested in an
/// instruction stays inside that instruction).
fn track_field_span(e: &BytesStart<'_>, markup: &mut MarkupCapture, cx: FieldSpanCtx<'_>) {
    let kind = attr_val(e, b"w:fldCharType").unwrap_or_default();
    match kind.trim() {
        "begin" if cx.stack.len() > cx.depth_before => {
            let enclosing = &cx.stack[..cx.stack.len() - 1];
            let eligible = cx.run_text_empty && enclosing.iter().all(|f| f.cached_start.is_some());
            markup.field_begin(cx.here, cx.stack.len(), eligible);
        }
        "end" if cx.depth_before > 0 => markup.field_end(cx.depth_before, cx.here, cx.modeled),
        /* Issue #384 — the prologue of a field the writer regenerates as a
        wrapper (every enclosing field in its result) ends here. */
        "separate" if !cx.stack.is_empty() => {
            let enclosing = &cx.stack[..cx.stack.len() - 1];
            markup.field_separate(
                cx.stack.len(),
                cx.here,
                enclosing.iter().all(|f| f.cached_start.is_some()),
            );
        }
        _ => {}
    }
}

/// Phase 8b / issue #247 — a run-wrapping revision (`<w:ins>`, `<w:del>`,
/// `<w:moveFrom>`, `<w:moveTo>`) open at the cursor.
struct RevisionOpen {
    kind: engine::RevisionKind,
    author: String,
    date: String,
    id: Option<u32>,
    start: u32,
    move_name: Option<String>,
}

/// Issues #262 / #303 — lift the paragraph-mark revisions (`<w:ins>` /
/// `<w:del>` / `<w:moveFrom>` / `<w:moveTo>`, the leading
/// `EG_ParaRPrTrackChanges` children of CT_ParaRPr) out of a captured
/// `<w:pPr>/<w:rPr>` fragment. Returns every one found, in source order,
/// and the fragment without their bytes (a second change used to stay in
/// the fragment verbatim and resurface after the first was accepted).
///
/// Issue #372 — the mark's formatting change (`<w:rPrChange>`, CT_ParaRPr's
/// last child) is lifted the same way, as a `FormatChange` whose
/// `prev_attrs` is the recorded mark formatting
/// ([`crate::parts::format_change::mark_format_change`]); the writer
/// re-injects it last. `tag` is handed the start tag of each.
fn split_mark_revisions(
    mut frag: Vec<u8>,
    mut tag: impl FnMut(&[u8]),
) -> (Vec<engine::Revision>, Vec<u8>) {
    let mut revs = Vec::new();
    loop {
        match split_mark_revision(frag, &mut tag) {
            (Some(rev), rest) => {
                revs.push(rev);
                frag = rest;
            }
            (None, rest) => return (revs, rest),
        }
    }
}

/// Whether what [`split_mark_revisions`] left is a start tag and its end tag.
/// Such an element was there for the changes and goes with them: kept, it
/// stayed behind as an empty `<w:rPr>` once they were decided.
fn holds_nothing(frag: &[u8]) -> bool {
    frag.strip_suffix(b"</w:rPr>")
        .is_some_and(|open| open.iter().position(|b| *b == b'>') == open.len().checked_sub(1))
}

/// [`split_mark_revisions`]'s step: the FIRST paragraph-mark revision of
/// `frag` and the fragment without its bytes.
fn split_mark_revision(
    frag: Vec<u8>,
    tag: &mut impl FnMut(&[u8]),
) -> (Option<engine::Revision>, Vec<u8>) {
    let mut reader = Reader::from_reader(frag.as_slice());
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut depth = 0usize;
    let mut prev = 0usize;
    loop {
        let ev = match reader.read_event_into(&mut buf) {
            Ok(Event::Eof) | Err(_) => break,
            Ok(ev) => ev,
        };
        let here = reader.buffer_position() as usize;
        match ev {
            Event::Start(e) => {
                if depth == 1
                    && let Some(kind) = change_tag::kind_of(e.name().as_ref())
                {
                    tag(&frag[prev..here]);
                    /* `<w:ins …></w:ins>`: skip to the matching end. */
                    let end_tag = e.to_end().into_owned();
                    let mut skip = Vec::new();
                    if reader.read_to_end_into(end_tag.name(), &mut skip).is_err() {
                        break;
                    }
                    let end = reader.buffer_position() as usize;
                    let rev = if kind == engine::RevisionKind::FormatChange {
                        crate::parts::format_change::mark_format_change(&e, &frag[prev..end])
                    } else {
                        mark_revision(kind, &e)
                    };
                    return (Some(rev), cut(&frag, prev, end));
                }
                depth += 1;
            }
            Event::Empty(e) => {
                if depth == 1
                    && let Some(kind) = change_tag::kind_of(e.name().as_ref())
                {
                    tag(&frag[prev..here]);
                    let rev = if kind == engine::RevisionKind::FormatChange {
                        crate::parts::format_change::mark_format_change(&e, &frag[prev..here])
                    } else {
                        mark_revision(kind, &e)
                    };
                    return (Some(rev), cut(&frag, prev, here));
                }
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
        prev = here;
        buf.clear();
    }
    (None, frag)
}

/// A `CT_TrackChange` element (`w:id` / `w:author` / `w:date`) as a
/// range-less revision of `kind`: a paragraph mark's (issue #262) or a
/// table row's (`<w:trPr><w:ins/>`, issue #365).
pub(crate) fn mark_revision(kind: engine::RevisionKind, e: &BytesStart<'_>) -> engine::Revision {
    engine::Revision {
        start: 0,
        end: 0,
        kind,
        author: attr_val(e, b"w:author").unwrap_or_default(),
        date: attr_val(e, b"w:date").unwrap_or_default(),
        id: attr_val(e, b"w:id").and_then(|v| v.trim().parse().ok()),
        prev_attrs: None,
        move_name: None,
    }
}

/// The formula `frag` as one object at byte `at`. Issue #899 — with
/// `take_change` a change Word recorded in all of it is one around it.
fn formula_in(
    at: u32,
    frag: &[u8],
    ns: &NamespaceScope,
    take_change: bool,
) -> Option<(engine::InlineObject, Option<engine::Revision>)> {
    if take_change
        && let Some((change, decided)) = omml::whole_change(frag)
        && let Some(formula) = omml::formula_object(at, &decided, ns)
    {
        let change = engine::Revision {
            start: at,
            end: at + '\u{FFFC}'.len_utf8() as u32,
            ..change
        };
        return Some((formula, Some(change)));
    }
    omml::formula_object(at, frag, ns).map(|formula| (formula, None))
}

fn cut(frag: &[u8], s: usize, e: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(frag.len() - (e - s));
    out.extend_from_slice(&frag[..s]);
    out.extend_from_slice(&frag[e..]);
    out
}

/// Issue #247 — one open `<w:moveFromRangeStart>` / `<w:moveToRangeStart>`.
#[derive(Debug, Clone)]
struct MoveRangeOpen {
    from: bool,
    id: Option<String>,
    name: Option<String>,
}

/// Issue #247 — the move ranges open at the cursor of a walk
/// (`<w:moveFromRangeStart w:id w:name>` … `<w:moveFromRangeEnd w:id>`,
/// likewise `moveTo`), innermost last. A table and each paragraph in its
/// cells are walked on their own: they are handed what is open in front of
/// them and hand back what is open behind them (issue #1312).
#[derive(Debug, Clone, Default)]
pub(crate) struct MoveRanges(Vec<MoveRangeOpen>);

impl MoveRanges {
    /// The empty element `e` was met: a start or an end marker opens or closes
    /// a range.
    pub(crate) fn note(&mut self, e: &BytesStart<'_>) {
        let name = e.name();
        match name.as_ref() {
            b"w:moveFromRangeStart" | b"w:moveToRangeStart" => self.0.push(MoveRangeOpen {
                from: name.as_ref() == b"w:moveFromRangeStart",
                id: attr_val(e, b"w:id"),
                name: attr_val(e, b"w:name"),
            }),
            b"w:moveFromRangeEnd" | b"w:moveToRangeEnd" => {
                let from = name.as_ref() == b"w:moveFromRangeEnd";
                let id = attr_val(e, b"w:id");
                let ended = |r: &MoveRangeOpen| r.from == from && r.id == id;
                if let Some(i) = self.0.iter().rposition(ended) {
                    self.0.remove(i);
                }
            }
            _ => {}
        }
    }

    /// The name of the move a change of `kind` here is part of: that of the
    /// innermost open range of its side.
    fn name(&self, kind: engine::RevisionKind) -> Option<String> {
        let from = match kind {
            engine::RevisionKind::MoveFrom => true,
            engine::RevisionKind::MoveTo => false,
            _ => return None,
        };
        let innermost = self.0.iter().rev().find(|r| r.from == from);
        innermost.and_then(|r| r.name.clone())
    }
}

/// Where a block the walk met stands (issues #536 / #530 / #564): the
/// class half of [`misplaced_block`]'s message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockPlace {
    /// Inside an open paragraph (body or cell).
    InParagraph,
    /// Inside the body's `<w:sectPr>`.
    InSectPr,
    /// Before / after / around `<w:body>`.
    OutsideBody,
    /// A table walk's block that is in no `<w:tc>`: in the `<w:tbl>` or a
    /// `<w:tr>` itself (issue #564).
    OutsideCell,
    /// Inside a cell's `<w:tcPr>` (issue #564).
    InCellProperties,
    /// A `<w:tc>` / `<w:tr>` inside an open cell (issue #620).
    InCell,
    /// A `<w:tr>` inside an open row (issue #620).
    InRow,
    /// A `<w:tc>` in no row (issue #620).
    OutsideRow,
    /// Inside a row's `<w:trPr>` (issue #620).
    InRowProperties,
    /// Inside a table's `<w:tblPr>` / `<w:tblGrid>` (issue #620).
    InTableProperties,
}

impl BlockPlace {
    /// The body walk's place for a block that is not at block level.
    pub(crate) fn in_body_walk(in_paragraph: bool, in_sect_pr: bool) -> Self {
        if in_paragraph {
            Self::InParagraph
        } else if in_sect_pr {
            Self::InSectPr
        } else {
            Self::OutsideBody
        }
    }

    fn phrase(self) -> &'static str {
        match self {
            Self::InParagraph => "inside a paragraph",
            Self::InSectPr => "inside section properties",
            Self::OutsideBody => "outside the document body",
            Self::OutsideCell => "outside a table cell",
            Self::InCellProperties => "inside cell properties",
            Self::InCell => "inside a table cell",
            Self::InRow => "inside a table row",
            Self::OutsideRow => "outside a table row",
            Self::InRowProperties => "inside row properties",
            Self::InTableProperties => "inside table properties",
        }
    }
}

/// Issues #536 / #530 / #564 — the ONE placement rule for a block. A
/// `<w:p>` (start tag or self-closing) or a `<w:tbl>` a walk meets is a
/// block only where a block may stand: directly in a block container
/// (`<w:body>`, a header / footer root, a note, a comment, a table cell —
/// the table walker, `parts::table`, asks this same rule for its cell
/// blocks) or in a block-level wrapper inside one (a `<w:sdtContent>`, a
/// `<w:customXml>`, the selected `mc:AlternateContent` branch). Story
/// containers (`<w:txbxContent>`, `<w:pict>`, a run's drawing) are skipped
/// whole before this rule is asked.
///
/// Anywhere else — before `<w:body>` or around it (the EOF repair of an
/// unclosed `<w:p>` makes it ENCLOSE the body), inside another paragraph
/// (the same repair nests the paragraphs that follow an unclosed one),
/// inside section properties, in a table outside every cell or inside a
/// cell's properties — the walk used to take the element for a block anyway
/// while its bytes also rode the envelope or the enclosing paragraph's
/// verbatim capture, so a zero-edit save wrote its content twice, or wrote
/// the inner paragraph's bytes for the outer paragraph's text. There is no
/// faithful repair (where did the producer mean the unclosed paragraph to
/// end?), so — like every other structural defect (`opc::well_formed`) —
/// the part is refused with `DocxError::MalformedXml` (the typed
/// `DocumentUnreadable` for the main part; a header / footer / note part
/// reads as absent, a text-box story stays an opaque object). The message
/// names an offset (part-relative, in the byte space the walk reads — the
/// BOM-stripped part) and the defect class only, never document bytes.
///
/// Issue #620 — a table's own structure obeys the same rule (`block` is then
/// `"table row"` / `"table cell"`): a `<w:tr>` stands in the table, not in a
/// row or a cell; a `<w:tc>` in a row, not in a cell. A nested one used to
/// replace the row / cell being read, whose text left the model silently.
pub(crate) fn misplaced_block(block: &str, at: usize, place: BlockPlace) -> DocxError {
    let place = place.phrase();
    let class = match block {
        "paragraph" | "table" => "block",
        part => part,
    };
    DocxError::MalformedXml(format!(
        "a {block} at byte {at} stands {place}, where no {class} may stand (no faithful repair)"
    ))
}

/// Issue #275 — a legacy check box or drop-down list joins the paragraph's
/// text as one object, in the formatting of its last run; that run's tracked
/// formatting change is the object's (issue #1014). Out of line: the walk's
/// frame recurses once per nested table.
#[inline(never)]
fn push_form_field(
    (field, source): (engine::form_field::FormField, Vec<u8>),
    (style, change): (SpanStyle, Option<engine::Revision>),
    para_text: &mut String,
    objects: &mut Vec<engine::InlineObject>,
    spans: &mut Vec<StyleRun>,
    revisions: &mut Vec<engine::Revision>,
) {
    let start = para_text.len() as u32;
    para_text.push('\u{FFFC}');
    let end = para_text.len() as u32;
    objects.push(engine::InlineObject {
        at: start,
        kind: engine::InlineKind::FormField { field },
        anchor: None,
        source_xml: Some(source),
        drawing: None,
        look: None,
    });
    revisions.extend(change.map(|change| engine::Revision {
        start,
        end,
        ..change
    }));
    if style != SpanStyle::default() {
        spans.push(StyleRun { start, end, style });
    }
}

/// Issue #719 — the placement rule for a run, the paragraph-content half of
/// [`misplaced_block`]. A `<w:r>` is paragraph content: the text it carries
/// (a `<w:t>`, a `<w:br/>`, a tab, a picture or note-reference anchor) joins
/// the open paragraph. A run that CARRIES such content with no paragraph open
/// — between blocks, before / after `<w:body>`, directly in a header / footer
/// root or a block-level `<w:sdtContent>`, inside the body's `<w:sectPr>` —
/// used to put it into the paragraph accumulator all the same, where it
/// landed on the NEXT paragraph that closed, and a zero-edit save read back
/// as a different document (#719). Word reports
/// such a part as unreadable and there is no faithful repair (which paragraph
/// did the producer mean the run to belong to?), so — like the misplaced
/// blocks — the part is refused with `DocxError::MalformedXml` (the typed
/// `DocumentUnreadable` for the main part; a header / footer / note part
/// reads as absent, a text-box story stays an opaque object). The message
/// names the offset (the run's start tag) and the class only, never document
/// bytes.
///
/// Not refused: a run with NO content (self-closing, properties only, field
/// characters only — #358 reports the latter as `StrayFieldChar` and hides
/// nothing: it adds no text to any paragraph), and a run inside `<w:pPr>`
/// (its text is read into the paragraph and a regenerating save hoists the
/// run into the paragraph's content, so nothing is lost or doubled there).
pub(crate) fn misplaced_run(at: usize, in_sect_pr: bool) -> DocxError {
    let place = if in_sect_pr {
        "inside section properties"
    } else {
        "outside a paragraph"
    };
    DocxError::MalformedXml(format!(
        "a run at byte {at} stands {place}, where no run may stand (no faithful repair)"
    ))
}

/// Issue #112 — `true` when `tail` is exactly what may follow the last
/// body child of a `word/document.xml`: `</w:body>`, `</w:document>` and
/// whitespace, comments and processing instructions around them, to EOF.
/// Anything else means the reader's picture of the part's end is off and the
/// writer synthesizes the tail instead of splicing bytes it does not
/// understand.
pub(crate) fn valid_document_tail(tail: &[u8]) -> bool {
    fn skip_ws(s: &[u8]) -> &[u8] {
        let n = s.iter().take_while(|b| b.is_ascii_whitespace()).count();
        &s[n..]
    }
    fn skip_misc(mut s: &[u8]) -> &[u8] {
        loop {
            s = skip_ws(s);
            let (inner, end) = if let Some(inner) = s.strip_prefix(b"<!--") {
                (inner, b"-->".as_slice())
            } else if let Some(inner) = s.strip_prefix(b"<?") {
                (inner, b"?>".as_slice())
            } else {
                return s;
            };
            let Some(at) = inner.windows(end.len()).position(|w| w == end) else {
                return s;
            };
            s = &inner[at + end.len()..];
        }
    }
    fn expect<'a>(s: &'a [u8], lit: &[u8]) -> Option<&'a [u8]> {
        s.strip_prefix(lit)
    }
    let s = skip_misc(tail);
    let s = expect(s, b"</w:body").map(skip_ws);
    let s = s.and_then(|s| expect(s, b">")).map(skip_misc);
    let s = s.and_then(|s| expect(s, b"</w:document")).map(skip_ws);
    let s = s.and_then(|s| expect(s, b">")).map(skip_misc);
    matches!(s, Some(rest) if rest.is_empty())
}

/// Issue #83 / #119 — lower a captured DrawingML object element
/// (`<w:drawing>` or `<mc:AlternateContent>`) into a text-box story when
/// its FIRST `<wps:wsp>` carries a `<wps:txbx><w:txbxContent>`: the story
/// blocks parse through the body pipeline (`textbox::parse_story`), the
/// `<wps:bodyPr>` / `<wps:spPr>` / `<a:spAutoFit>` children fill the typed
/// fields. The VML fallback of an AlternateContent is skipped (the choice
/// defines the box; its `<w:txbxContent>` ranges are collected by the
/// caller for the writer's splice). `None` for a picture, a shape without
/// a story, or a box past the nesting cap — the caller keeps the element
/// as an opaque object instead.
fn lower_text_box(
    fragment: &[u8],
    resolver: &StyleResolver<'_>,
    ns: &NamespaceScope,
) -> Option<engine::TextBoxStory> {
    let mut reader = Reader::from_reader(fragment);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut prev_pos: usize = 0;
    let mut tb: Option<engine::TextBoxStory> = None;
    let mut has_story = false;
    /* Issue #163 — text that runs up or down makes its shape wider, not
    higher; it is laid out upright (#166), so its shape keeps its size. */
    let mut turned = false;
    let skip_subtree = |reader: &mut Reader<&[u8]>, e: &BytesStart| -> Option<usize> {
        let end_tag = e.to_end().into_owned();
        let mut skip = Vec::new();
        reader.read_to_end_into(end_tag.name(), &mut skip).ok()?;
        Some(reader.buffer_position() as usize)
    };
    while let Ok(ev) = reader.read_event_into(&mut buf) {
        match ev {
            Event::Start(e) => match e.name().as_ref() {
                b"mc:Fallback" => {
                    skip_subtree(&mut reader, &e)?;
                }
                b"wps:wsp" if tb.is_none() => tb = Some(engine::TextBoxStory::default()),
                b"wps:bodyPr" if tb.is_some() => {
                    if let Some(t) = tb.as_mut() {
                        textbox::apply_body_pr(&e, t);
                        turned = textbox::is_turned(&e);
                    }
                }
                b"wps:spPr" if tb.is_some() => {
                    let end = skip_subtree(&mut reader, &e)?;
                    if let (Some(sub), Some(t)) = (fragment.get(prev_pos..end), tb.as_mut()) {
                        textbox::apply_sp_pr(sub, t);
                    }
                }
                b"a:spAutoFit" if tb.is_some() => {
                    if let Some(t) = tb.as_mut() {
                        t.auto_fit = !turned;
                    }
                }
                b"w:txbxContent" => {
                    let end = skip_subtree(&mut reader, &e)?;
                    if !has_story
                        && let Some(sub) = fragment.get(prev_pos..end)
                        && let Some(t) = tb.as_mut()
                        && let Some(blocks) = textbox::parse_story(sub, resolver, ns)
                    {
                        t.body = blocks;
                        has_story = true;
                    }
                }
                _ => {}
            },
            Event::Empty(e) => match e.name().as_ref() {
                b"wps:bodyPr" if tb.is_some() => {
                    if let Some(t) = tb.as_mut() {
                        textbox::apply_body_pr(&e, t);
                        turned = textbox::is_turned(&e);
                    }
                }
                b"a:spAutoFit" if tb.is_some() => {
                    if let Some(t) = tb.as_mut() {
                        t.auto_fit = !turned;
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
        prev_pos = reader.buffer_position() as usize;
        buf.clear();
    }
    has_story.then_some(tb).flatten()
}

/// Map an OOXML `<w:headerReference w:type="…"/>` token to the engine's
/// role enum. Unknown / absent values default to `Default` — matches the
/// spec's behaviour: a `<w:headerReference>` with no `w:type` covers
/// every page where no more-specific variant is selected.
pub(crate) fn parse_header_footer_role(v: Option<&str>) -> HeaderFooterRole {
    match v.map(str::trim) {
        Some("first") => HeaderFooterRole::First,
        Some("even") => HeaderFooterRole::Even,
        _ => HeaderFooterRole::Default,
    }
}

/// Issue #460 — an `ST_OnOff` attribute value (`true` / `on` / `1` are on;
/// anything else is off).
fn on_off_value(v: &str) -> bool {
    matches!(v.trim(), "1" | "true" | "on")
}

impl SectPrAccum {
    /// Issue #460 — fold the `<w:cols>` read so far into [`Self::columns`]:
    /// explicit `<w:col>` widths (with `w:equalWidth` off) decide the
    /// column count; otherwise `w:num`. One column is the plain body, with
    /// what the element says about the columns the user may ask for next
    /// (issue #705): their space (`<w:cols w:space="708"/>`, which Word
    /// writes into every section) and the line between them.
    fn settle_columns(&mut self) {
        let Some(spec) = self.cols_read.as_ref() else {
            return;
        };
        let mut spec = spec.clone();
        if spec.has_explicit_widths() {
            spec.count = spec.cols.len() as u8;
        } else {
            spec.cols.clear();
        }
        if !spec.is_multi() {
            spec = engine::ColumnSpec {
                separator: spec.separator,
                ..engine::ColumnSpec::equal(1, spec.gutter_pt)
            };
        }
        self.columns = Some(spec);
    }

    /// Apply one `<w:sectPr>` child element. Both `Empty(...)` and the
    /// `Start(...)` of `<w:headerReference>...</w:headerReference>`-style tags
    /// route here — every child the parser cares about is leaf-shaped.
    fn apply(&mut self, name: &[u8], e: &BytesStart) {
        /* Issue #80 — `<w:footnotePr>` / `<w:endnotePr>` open a scope;
        their leaf children fold into the scoped props. */
        match name {
            b"w:footnotePr" => {
                self.note_pr_scope = Some(engine::NoteKind::Footnote);
                return;
            }
            b"w:endnotePr" => {
                self.note_pr_scope = Some(engine::NoteKind::Endnote);
                return;
            }
            _ => {}
        }
        /* Issue #328 — `<w:pgBorders>` opens a scope for its edges. */
        if name == b"w:pgBorders" {
            let borders = self.page_borders.get_or_insert_with(Default::default);
            borders.offset_from = match attr_val(e, b"w:offsetFrom").as_deref().map(str::trim) {
                Some("page") => engine::PageBorderOffset::Page,
                _ => engine::PageBorderOffset::Text,
            };
            borders.display = match attr_val(e, b"w:display").as_deref().map(str::trim) {
                Some("firstPage") => engine::PageBorderDisplay::FirstPage,
                Some("notFirstPage") => engine::PageBorderDisplay::NotFirstPage,
                _ => engine::PageBorderDisplay::AllPages,
            };
            borders.z_back = attr_val(e, b"w:zOrder").as_deref().map(str::trim) == Some("back");
            self.in_pg_borders = true;
            return;
        }
        if self.in_pg_borders
            && let Some(borders) = self.page_borders.as_mut()
        {
            let slot = match name {
                b"w:top" => Some(&mut borders.top),
                b"w:left" | b"w:start" => Some(&mut borders.left),
                b"w:bottom" => Some(&mut borders.bottom),
                b"w:right" | b"w:end" => Some(&mut borders.right),
                _ => None,
            };
            if let Some(slot) = slot {
                let stroke = crate::schema::ct_pbdr::parse_pbdr_stroke(e);
                /* Issue #487 — an edge whose `w:val` is no line style
                (`engine::BorderLine::Art`) is an artwork preset
                (`apples`, `celticKnotwork`, …), painted as a plain line. */
                if stroke
                    .as_ref()
                    .is_some_and(|st| st.style.line() == engine::BorderLine::Art)
                {
                    borders.has_art = true;
                }
                *slot = stroke;
                return;
            }
        }
        if let Some(kind) = self.note_pr_scope {
            let props = match kind {
                engine::NoteKind::Footnote => &mut self.footnote_props,
                engine::NoteKind::Endnote => &mut self.endnote_props,
            };
            if crate::parts::footnotes::apply_note_pr_child(name, e, props) {
                return;
            }
        }
        match name {
            /* Issue #349 — one lenient measure reader: finite, in
            range, unit suffixes honoured; an unusable value keeps the
            default and is reported (the bytes ride `source_xml`). */
            b"w:pgSz" => {
                if let Some(v) = attr_measure_pt(e, b"w:w", PAGE_SIZE) {
                    self.width = Some(v);
                }
                if let Some(v) = attr_measure_pt(e, b"w:h", PAGE_SIZE) {
                    self.height = Some(v);
                }
            }
            b"w:pgMar" => {
                if let Some(v) = attr_measure_pt(e, b"w:top", SIGNED_TWIPS) {
                    self.margin_top = Some(v);
                }
                if let Some(v) = attr_measure_pt(e, b"w:right", TWIPS) {
                    self.margin_right = Some(v);
                }
                if let Some(v) = attr_measure_pt(e, b"w:bottom", SIGNED_TWIPS) {
                    self.margin_bottom = Some(v);
                }
                if let Some(v) = attr_measure_pt(e, b"w:left", TWIPS) {
                    self.margin_left = Some(v);
                }
                if let Some(v) = attr_measure_pt(e, b"w:header", TWIPS) {
                    self.header_offset = Some(v);
                }
                if let Some(v) = attr_measure_pt(e, b"w:footer", TWIPS) {
                    self.footer_offset = Some(v);
                }
                /* Issue #610 — the binding gutter, on top of one margin
                (`engine::Section::page_geometry` spends it). */
                if let Some(v) = attr_measure_pt(e, b"w:gutter", TWIPS) {
                    self.gutter = Some(v);
                }
            }
            b"w:rtlGutter" => {
                self.rtl_gutter = attr_val(e, b"w:val").is_none_or(|v| on_off_value(&v));
            }
            b"w:headerReference" => {
                if let Some(rid) = attr_val(e, b"r:id") {
                    let role = parse_header_footer_role(attr_val(e, b"w:type").as_deref());
                    self.header_refs.set(role, rid);
                }
            }
            b"w:footerReference" => {
                if let Some(rid) = attr_val(e, b"r:id") {
                    let role = parse_header_footer_role(attr_val(e, b"w:type").as_deref());
                    self.footer_refs.set(role, rid);
                }
            }
            b"w:cols" => {
                /* Audit gap A.H2 — `<w:cols w:num="N" w:space="T"/>`.
                `w:num` defaults to 1 (single column); `w:space` defaults
                to 720 twips (½ inch) per OOXML §17.6.4 when absent.
                Issue #729 — held to Word's 45 columns. */
                let num = attr_column_count(e, b"w:num").unwrap_or(1);
                /* Issue #407 — `ST_TwipsMeasure` through the measure
                reader (an unusable gutter keeps the 720 default and is
                reported). */
                let space = attr_measure_twips(e, b"w:space", TWIPS).unwrap_or(720);
                /* Issue #460 — `w:equalWidth` (on unless switched off) and
                `w:sep`; the `<w:col>` children follow and settle the
                spec one by one. */
                self.cols_read = Some(engine::ColumnSpec {
                    equal_width: attr_val(e, b"w:equalWidth").is_none_or(|v| on_off_value(&v)),
                    separator: attr_val(e, b"w:sep").is_some_and(|v| on_off_value(&v)),
                    ..engine::ColumnSpec::from_twips(num, space)
                });
                self.settle_columns();
            }
            /* Issue #460 — one `<w:col w:w w:space>` per column of an
            uneven layout (`ST_TwipsMeasure`, through the measure reader).
            Word keeps at most `MAX_COLUMNS`; more cannot come from Word. */
            b"w:col" => {
                let Some(spec) = self.cols_read.as_mut() else {
                    return;
                };
                if spec.cols.len() < engine::MAX_COLUMNS {
                    spec.cols.push(engine::ColumnDef {
                        width_pt: attr_measure_pt(e, b"w:w", TWIPS).unwrap_or(0.0),
                        space_pt: attr_measure_pt(e, b"w:space", TWIPS).unwrap_or(0.0),
                    });
                    self.settle_columns();
                } else if !std::mem::replace(&mut self.cols_over_bound, true) && !spec.equal_width {
                    /* Issue #729 — a list the section lays out with lost
                    its tail; equal columns never read the list. */
                    warn(DocxWarning::MeasureClamped {
                        attr: "w:cols".to_string(),
                        value: format!("more than {} columns", engine::MAX_COLUMNS),
                        twips: engine::MAX_COLUMNS as i64,
                    });
                }
            }
            /* Issue #460 — `<w:bidi/>`: the section lays out right to
            left (its columns run right to left, §17.6.1). */
            b"w:bidi" => {
                self.bidi = attr_val(e, b"w:val").is_none_or(|v| on_off_value(&v));
            }
            b"w:titlePg" => {
                /* Toggle — bare `<w:titlePg/>` is on, explicit `w:val="0"`
                or `"false"` off. Mirrors the OOXML toggle convention the
                rest of the schema uses. */
                self.title_pg = match attr_val(e, b"w:val").as_deref() {
                    Some(v) => !matches!(v.to_ascii_lowercase().as_str(), "false" | "0" | "off"),
                    None => true,
                };
            }
            /* Audit gap A.M11 — `<w:pgNumType w:start w:fmt/>`; issue #1194 —
            `w:chapStyle` / `w:chapSep`, the chapter in front of the number. */
            b"w:pgNumType" => {
                let start = attr_val(e, b"w:start").and_then(|v| v.trim().parse::<u32>().ok());
                let token = attr_val(e, b"w:fmt").unwrap_or_default();
                let format = engine::PageNumFormat::from_token(&token);
                let level = attr_val(e, b"w:chapStyle").and_then(|v| v.trim().parse::<u8>().ok());
                let level = level.filter(|n| (1..=9).contains(n));
                let sign = attr_val(e, b"w:chapSep").unwrap_or_default();
                self.page_num = Some(engine::PageNumType {
                    start,
                    format,
                    chapter: level.map(|level| engine::InChapter {
                        level,
                        separator: engine::ChapterSeparator::from_token(&sign),
                    }),
                });
            }
            /* Issue #328 — `<w:lnNumType w:countBy w:start w:distance
            w:restart/>`. Word numbers nothing while `w:countBy` is
            absent or zero. */
            b"w:lnNumType" => {
                let count_by = attr_val(e, b"w:countBy")
                    .and_then(|v| v.trim().parse::<u32>().ok())
                    .unwrap_or(0);
                self.line_numbering = (count_by > 0).then(|| engine::LineNumbering {
                    count_by: count_by.min(100),
                    start: attr_val(e, b"w:start")
                        .and_then(|v| v.trim().parse::<u32>().ok())
                        .unwrap_or(0)
                        .min(32_767),
                    distance_pt: attr_measure_pt(e, b"w:distance", TWIPS),
                    restart: match attr_val(e, b"w:restart").as_deref().map(str::trim) {
                        Some("newSection") => engine::LineNumberRestart::NewSection,
                        Some("continuous") => engine::LineNumberRestart::Continuous,
                        _ => engine::LineNumberRestart::NewPage,
                    },
                });
            }
            /* Issue #1080. */
            b"w:vAlign" => {
                let token = attr_val(e, b"w:val").unwrap_or_default();
                self.v_align = engine::PageVAlign::from_token(&token);
            }
            /* Issue #929 — 0, or a value that is none: the text's. */
            b"w15:footnoteColumns" => {
                let count = attr_val(e, b"w:val").or_else(|| attr_val(e, b"w15:val"));
                let count = count.and_then(|v| v.trim().parse::<u64>().ok());
                self.note_columns = match count.unwrap_or(0) {
                    0 => 0,
                    n => engine::clamp_column_count(n),
                };
            }
            /* Audit gap A.M12 — `<w:sectPr><w:type w:val>`. */
            b"w:type" => {
                self.section_type = match attr_val(e, b"w:val").as_deref().map(str::trim) {
                    Some("continuous") => engine::SectionType::Continuous,
                    Some("evenPage") => engine::SectionType::EvenPage,
                    Some("oddPage") => engine::SectionType::OddPage,
                    _ => engine::SectionType::NextPage,
                };
            }
            _ => {}
        }
    }

    /// Bake into the engine-facing `PageGeometry`. Missing fields fall back
    /// to `default_geometry` (issue #109 — a `<w:sectPr/>` with only a
    /// header reference, or one that omits `<w:pgSz>` altogether, still
    /// produces a usable section). `default_geometry` is
    /// `engine::PageGeometry::a4()` for the stock `read_docx` entry point;
    /// `read_docx_with_settings` threads a host-chosen
    /// `engine::DefaultPageSize::geometry()` down instead.
    fn into_geometry(self, default_geometry: PageGeometry) -> PageGeometry {
        let d = default_geometry;
        let mut g = PageGeometry {
            width: self.width.unwrap_or(d.width),
            height: self.height.unwrap_or(d.height),
            margin_top: self.margin_top.unwrap_or(d.margin_top),
            margin_right: self.margin_right.unwrap_or(d.margin_right),
            margin_bottom: self.margin_bottom.unwrap_or(d.margin_bottom),
            margin_left: self.margin_left.unwrap_or(d.margin_left),
            header_offset: self.header_offset.unwrap_or(d.header_offset),
            footer_offset: self.footer_offset.unwrap_or(d.footer_offset),
            gutter: self.gutter.unwrap_or(d.gutter),
            rtl_gutter: self.rtl_gutter,
        };
        /* Issue #503 - each margin is already inside +-22 in (the measure
        reader), but four of them can together swallow the page. Repair
        the pair that does, report each margin that moved, and keep the
        source bytes (`source_xml`) - a verified passthrough re-derives the
        same repaired model from the same bytes. */
        let before = [g.margin_top, g.margin_right, g.margin_bottom, g.margin_left];
        if engine::fit_margins_to_text_area(&mut g) {
            let after = [g.margin_top, g.margin_right, g.margin_bottom, g.margin_left];
            for ((attr, was), now) in ["w:top", "w:right", "w:bottom", "w:left"]
                .into_iter()
                .zip(before)
                .zip(after)
            {
                if was != now {
                    warn(DocxWarning::MeasureClamped {
                        attr: format!("w:pgMar/@{attr}"),
                        value: format!(
                            "{} twips (margins leave < 0.1 in of text)",
                            (was * 20.0).round()
                        ),
                        twips: (now * 20.0).round() as i64,
                    });
                }
            }
        }
        g
    }

    /// Materialize the range-stamped [`Section`] `[start_block, end_block)`
    /// the parser hands to `DocumentTree::from_blocks_with_sections`.
    fn into_section(
        mut self,
        start_block: u32,
        end_block: u32,
        default_geometry: PageGeometry,
    ) -> Section {
        Section {
            header_refs: self.header_refs.clone(),
            footer_refs: self.footer_refs.clone(),
            title_pg: self.title_pg,
            columns: self.columns.clone().unwrap_or_default(),
            bidi: self.bidi,
            page_num: self.page_num.unwrap_or_default(),
            section_type: self.section_type,
            footnote_props: self.footnote_props.clone(),
            endnote_props: self.endnote_props.clone(),
            page_borders: self.page_borders.clone(),
            line_numbering: self.line_numbering,
            v_align: self.v_align,
            note_columns: self.note_columns,
            change: self.change.take(),
            source_xml: self.source_xml.clone(),
            start_block,
            end_block,
            gutter_at_top: false,
            geometry: self.into_geometry(default_geometry),
        }
    }
}

/// Issue #112 — the typed [`engine::SectionProps`] a standalone
/// `<w:sectPr>…</w:sectPr>` fragment lowers to, exactly as the body parser
/// would lower it in place. The writer runs this over a section's
/// `source_xml` and compares the result to the live properties: equal ⇒
/// the bytes still describe the section and are written verbatim (a
/// *verified* passthrough); different ⇒ page setup, the section type or its
/// headers changed, and the children that say so are written into the bytes
/// (issue #102). `source_xml` is left `None` on the result so
/// the comparison is purely on properties.
pub(crate) fn parse_sect_pr_fragment(
    xml: &[u8],
    default_geometry: PageGeometry,
) -> engine::SectionProps {
    read_sect_pr(xml, default_geometry, true)
}

/// Issue #967 — the section a `<w:sectPrChange>`'s `<w:sectPr>` (`xml`)
/// describes. It holds no record of its own: one inside it is not read.
pub(crate) fn parse_recorded_sect_pr(
    xml: &[u8],
    default_geometry: PageGeometry,
) -> engine::SectionProps {
    read_sect_pr(xml, default_geometry, false)
}

fn read_sect_pr(
    xml: &[u8],
    default_geometry: PageGeometry,
    with_change: bool,
) -> engine::SectionProps {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut accum = SectPrAccum::default();
    let mut seen_root = false;
    loop {
        let start = reader.buffer_position() as usize;
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) if e.name().as_ref() == b"w:sectPrChange" => {
                let end = e.to_end().into_owned();
                if reader
                    .read_to_end_into(end.name(), &mut Vec::new())
                    .is_err()
                {
                    break;
                }
                if with_change {
                    let end = reader.buffer_position() as usize;
                    let frag = xml.get(start..end).unwrap_or_default();
                    accum.change = Some(section_change(&e, frag, default_geometry));
                }
            }
            Ok(Event::Empty(e)) if seen_root && e.name().as_ref() == b"w:sectPrChange" => {
                accum.change = with_change.then(|| section_change(&e, &[], default_geometry));
            }
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                if !seen_root {
                    seen_root = true;
                } else {
                    accum.apply(e.name().as_ref(), &e);
                }
            }
            Ok(Event::End(e)) => {
                if matches!(e.name().as_ref(), b"w:footnotePr" | b"w:endnotePr") {
                    accum.note_pr_scope = None;
                }
                if e.name().as_ref() == b"w:pgBorders" {
                    accum.in_pg_borders = false;
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    engine::SectionProps::from(&accum.into_section(0, 1, default_geometry))
}

/// Parse `word/document.xml` into paragraphs.
///
/// `resolver` folds the OOXML cascade so each paragraph / run hits the
/// engine as fully-resolved flat properties. Non-fatal degradations (the
/// issue #111 table-nesting cap) are discarded here;
/// [`parse_document_xml_with_warnings`] surfaces them.
pub fn parse_document_xml(
    xml: &[u8],
    resolver: &StyleResolver<'_>,
) -> Result<DocumentTree, DocxError> {
    let mut warnings = Vec::new();
    parse_document_xml_inner(xml, resolver, &mut warnings, PageGeometry::default())
}

/// Strip a leading UTF-8 byte-order mark (`EF BB BF`).
///
/// Issue #110 — quick-xml silently drops the BOM from its input but does
/// **not** count it in `buffer_position()`, so every offset the reader
/// reports is relative to the BOM-less stream. Every passthrough /
/// grab-bag capture in this crate indexes the raw part with those offsets;
/// the part has to be BOM-stripped first so both live in the same byte
/// space. docx4j and Apache POI write BOM-prefixed parts; before this,
/// each `<w:p>` was captured three bytes early (`dy><w:p>…</w` instead of
/// `<w:p>…</w:p>`) and a zero-edit resave was unparseable.
pub(crate) fn strip_utf8_bom(xml: &[u8]) -> &[u8] {
    xml.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(xml)
}

/// [`parse_document_xml`], appending every non-fatal reader diagnostic to
/// `warnings` (see [`DocxWarning`]).
///
/// `default_page_geometry` — issue #109 — is the fallback baked into any
/// `Section` whose `<w:sectPr>` omits `<w:pgSz>` (or has no `<w:sectPr>` at
/// all). `parse_document_xml` passes `PageGeometry::a4()`, matching the
/// pre-#109 hard-coded behavior byte-for-byte; `read_docx_with_settings`
/// (`opc::archive`) is the host-facing entry point that threads a
/// `DefaultPageSize::Letter` geometry down to this parameter instead.
pub fn parse_document_xml_with_warnings(
    xml: &[u8],
    resolver: &StyleResolver<'_>,
    warnings: &mut Vec<DocxWarning>,
    default_page_geometry: PageGeometry,
) -> Result<DocumentTree, DocxError> {
    /* Issues #349 / #350 — the deep helpers' diagnostics (measures, the
    field machinery) reach `warnings` through the read's sink. */
    crate::error::collect_read_warnings(warnings, |warnings| {
        let mut moves = MoveRanges::default();
        let walked = walk_document_xml(xml, resolver, warnings, default_page_geometry, &mut moves)?;
        report_endless_fields(xml, walked.open_fields);
        let mut tree = walked.tree;
        if let Some(last) = walked.empty_last_section {
            end_section_at_last_paragraph(&mut tree, *last);
        }
        Ok(tree)
    })
}

/// Issue #1278 — the last paragraph ends a section with a `<w:sectPr>` of its
/// own, and nothing stands behind it: `last` is the body's section, without
/// content. (A story has no sections; its last paragraph takes no mark.)
fn end_section_at_last_paragraph(tree: &mut DocumentTree, last: engine::SectionProps) {
    let at = tree.blocks.len().saturating_sub(1);
    if let Some(Block::Paragraph(p)) = tree.blocks.get(at) {
        let mut p = p.clone();
        p.section_end = Some(Box::new(std::mem::replace(&mut tree.body_section, last)));
        tree.blocks.set(at, Block::Paragraph(p));
    }
}

/// What [`walk_document_xml`] finds.
struct Walked {
    tree: DocumentTree,
    comments: Vec<CommentEvent>,
    /// See [`end_section_at_last_paragraph`].
    empty_last_section: Option<Box<engine::SectionProps>>,
    /// How many fields the last paragraph left open.
    open_fields: usize,
}

/// Issue #408 — the report of the fields of `xml`, a part or a text box, that
/// have no `end`: `open` of them were still open behind its last paragraph. A
/// field that ends in a table is open there too, and has one.
fn report_endless_fields(xml: &[u8], open: usize) {
    if open == 0 {
        return;
    }
    let mut reader = Reader::from_reader(xml);
    let (mut begun, mut ended) = (0usize, 0usize);
    loop {
        match reader.read_event() {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e) | Event::Empty(e)) if e.name().as_ref() == b"w:fldChar" => {
                match attr_val(&e, b"w:fldCharType").as_deref() {
                    Some("begin") => begun += 1,
                    Some("end") => ended += 1,
                    _ => {}
                }
            }
            _ => {}
        }
    }
    let count = open.min(begun.saturating_sub(ended)) as u32;
    if count > 0 {
        crate::error::warn(DocxWarning::UnclosedField { count });
    }
}

/// [`parse_document_xml_with_warnings`] without opening a warnings scope:
/// diagnostics raised through `crate::error::warn` go to the enclosing
/// read (a cell paragraph, a text-box story or a header part reports into
/// the package read that is parsing it).
fn parse_document_xml_inner(
    xml: &[u8],
    resolver: &StyleResolver<'_>,
    warnings: &mut Vec<DocxWarning>,
    default_page_geometry: PageGeometry,
) -> Result<DocumentTree, DocxError> {
    let mut moves = MoveRanges::default();
    let walked = walk_document_xml(xml, resolver, warnings, default_page_geometry, &mut moves)?;
    report_endless_fields(xml, walked.open_fields);
    Ok(walked.tree)
}

/// Issues #282 / #284 — one comment anchor piece the reader met: a
/// `<w:commentRangeStart/>` / `<w:commentRangeEnd/>` or a run holding
/// `<w:commentReference/>`, at the logical position it marks (a range
/// marker BETWEEN two blocks marks offset 0 of the following block, as
/// it always did).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommentEvent {
    pub kind: engine::CommentAnchorKind,
    pub id: u32,
    pub pos: engine::LogicalPos,
}

impl CommentEvent {
    /// Issue #284 — an event of a lone re-parsed paragraph (path
    /// `top(0)`) moved to `at`, the paragraph's real path.
    pub(crate) fn under_block(mut self, at: &[engine::PathStep]) -> Self {
        self.pos.path.steps = at.to_vec();
        self
    }
}

/// Pair range starts and ends (document order) into
/// [`engine::CommentRange`]s: an end closes the latest start of its id;
/// an unpaired piece is no range (its bytes still ride the passthrough). A
/// comment with a reference and no range mark at all (LibreOffice writes one
/// on a place so) stands where its reference does.
pub(crate) fn pair_comment_events(events: &[CommentEvent]) -> Vec<engine::CommentRange> {
    let mut open: std::collections::HashMap<u32, &engine::LogicalPos> =
        std::collections::HashMap::new();
    let mut placed: std::collections::HashSet<u32> = (events.iter())
        .filter(|e| e.kind != engine::CommentAnchorKind::Reference)
        .map(|e| e.id)
        .collect();
    let mut out = Vec::new();
    for e in events {
        match e.kind {
            engine::CommentAnchorKind::RangeStart => {
                open.insert(e.id, &e.pos);
            }
            engine::CommentAnchorKind::RangeEnd => {
                if let Some(start) = open.remove(&e.id) {
                    out.push(engine::CommentRange {
                        id: e.id,
                        start: start.clone(),
                        end: e.pos.clone(),
                    });
                }
            }
            engine::CommentAnchorKind::Reference => {
                if placed.insert(e.id) {
                    out.push(engine::CommentRange {
                        id: e.id,
                        start: e.pos.clone(),
                        end: e.pos.clone(),
                    });
                }
            }
        }
    }
    out
}

/// Issue #282 — re-read ONE paragraph's bytes (`<w:p>…</w:p>`, as the
/// writer would emit them) the way the body parser reads it: re-rooted
/// under a `<w:document>` declaring `root_attrs` (the source root's
/// attributes, so root-bound prefixes resolve), with no style table. The
/// paragraph and its comment anchor pieces (paths `top(0)`); `None` when
/// the bytes do not parse as exactly one paragraph.
pub(crate) fn reparse_paragraph(
    xml: &[u8],
    root_attrs: &[(String, String)],
) -> Option<(engine::Paragraph, Vec<CommentEvent>)> {
    match reparse_block(xml, root_attrs)? {
        (Block::Paragraph(p), events) => Some((p, events)),
        _ => None,
    }
}

/// [`reparse_paragraph`] for one block of either kind — a `<w:tbl>`'s
/// pieces carry their full paths under `top(0)` (issue #284). `None` when
/// the bytes do not parse as exactly one block.
pub(crate) fn reparse_block(
    xml: &[u8],
    root_attrs: &[(String, String)],
) -> Option<(Block, Vec<CommentEvent>)> {
    let mut wrapped: Vec<u8> = Vec::with_capacity(xml.len() + 512);
    wrapped.extend_from_slice(b"<w:document");
    if !root_attrs.iter().any(|(k, _)| k == "xmlns:w") {
        wrapped.extend_from_slice(b" xmlns:w=\"");
        wrapped.extend_from_slice(crate::schema::NS_W.as_bytes());
        wrapped.push(b'"');
    }
    /* The namespace declarations and (issue #351) `mc:Ignorable`, so the
    re-read selects the same `mc:AlternateContent` branches. */
    for (k, v) in root_attrs
        .iter()
        .filter(|(k, _)| k.starts_with("xmlns") || k.ends_with(":Ignorable"))
    {
        wrapped.push(b' ');
        wrapped.extend_from_slice(k.as_bytes());
        wrapped.extend_from_slice(b"=\"");
        wrapped.extend_from_slice(v.as_bytes());
        wrapped.push(b'"');
    }
    wrapped.extend_from_slice(b"><w:body>");
    wrapped.extend_from_slice(xml);
    wrapped.extend_from_slice(b"</w:body></w:document>");
    let table = crate::parts::styles::StyleTable::default();
    let resolver = StyleResolver::new(&table);
    let mut warnings = Vec::new();
    let (tree, events) =
        parse_document_xml_with_events(&wrapped, &resolver, &mut warnings, PageGeometry::default())
            .ok()?;
    match (tree.blocks.len(), tree.blocks.front()) {
        (1, Some(b)) => Some((b.clone(), events)),
        _ => None,
    }
}

/// [`parse_document_xml_with_warnings`], also returning every comment
/// anchor piece in document order (issues #282 / #284): a table cell's
/// pieces carry their full cell path, and an unpaired piece (one end of a
/// range that crosses the parsed fragment) is still reported — the writer
/// verifies a patched paragraph against them, and the cell parser lifts a
/// cell paragraph's pieces into its table's. Like
/// `parse_document_xml_inner`, it opens no warnings scope (issue #349):
/// diagnostics go to the enclosing read.
pub(crate) fn parse_document_xml_with_events(
    xml: &[u8],
    resolver: &StyleResolver<'_>,
    warnings: &mut Vec<DocxWarning>,
    default_page_geometry: PageGeometry,
) -> Result<(DocumentTree, Vec<CommentEvent>), DocxError> {
    let mut moves = MoveRanges::default();
    walk_document_xml(xml, resolver, warnings, default_page_geometry, &mut moves)
        .map(|walked| (walked.tree, walked.comments))
}

/// [`parse_document_xml_with_events`] of a paragraph in the cell of a table:
/// `moves` are the move ranges open in front of it, and then behind it.
pub(crate) fn parse_cell_xml_with_events(
    xml: &[u8],
    resolver: &StyleResolver<'_>,
    warnings: &mut Vec<DocxWarning>,
    moves: &mut MoveRanges,
) -> Result<(DocumentTree, Vec<CommentEvent>), DocxError> {
    walk_document_xml(xml, resolver, warnings, PageGeometry::default(), moves)
        .map(|walked| (walked.tree, walked.comments))
}

fn walk_document_xml(
    xml: &[u8],
    resolver: &StyleResolver<'_>,
    warnings: &mut Vec<DocxWarning>,
    default_page_geometry: PageGeometry,
    moves: &mut MoveRanges,
) -> Result<Walked, DocxError> {
    /* Issue #110 — see `strip_utf8_bom`: `reader.buffer_position()` and
    every `xml[..]` slice below must share one byte space. */
    let xml_raw = xml;
    let xml = strip_utf8_bom(xml_raw);
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);

    /* Top-level blocks accumulator. Phase 5 PR 1 emits `Block::Paragraph`
    on `</w:p>` and `Block::Table` on `</w:tbl>` (with `rows: vec![]`
    and `source_xml` carrying the raw bytes for the passthrough writer
    — PR 2 parses rows + cells). */
    let mut out_blocks: Vec<Block> = Vec::new();
    let mut para_text = String::new();
    let mut spans: Vec<StyleRun> = Vec::new();
    /* Phase 7 — inline images and hyperlinks accumulators (per-paragraph,
    drained on `</w:p>`). `para_inline_objects` collects each
    `<w:drawing>` we resolve to a picture; the parser injects a
    U+FFFC OBJECT REPLACEMENT CHARACTER into `para_text` at the same
    byte offset so layout sees the placeholder. `para_hyperlinks`
    collects every `<w:hyperlink>`'s byte range plus the relationship
    id; the archive reader maps those rIds to URLs in a second pass. */
    let mut para_inline_objects: Vec<engine::InlineObject> = Vec::new();
    let mut para_hyperlinks: Vec<engine::Hyperlink> = Vec::new();
    let mut para_revisions: Vec<engine::Revision> = Vec::new();
    let mut para_fields: Vec<engine::Field> = Vec::new();
    /* Issue #81 — `_Toc*` bookmarks opened inside the current paragraph. */
    let mut para_bookmarks: Vec<engine::Bookmark> = Vec::new();

    /* Phase 2 audit (gap D.1) — complex-field state machine. A field
    is the triplet `<w:fldChar fldCharType="begin">` ...
    `<w:instrText>…</w:instrText>` ... `<w:fldChar fldCharType="separate">`
    ... cached `<w:r><w:t>…</w:t></w:r>` runs ... `<w:fldChar
    fldCharType="end">`. The four moving parts (begin, instrText
    accumulator, separate marker, end) can each sit in different `<w:r>`
    elements so the state lives outside the per-run loop. Stack-shaped
    because OOXML permits nested fields (e.g. an `IF` that evaluates
    another field as one of its arguments).

    Per stack entry: the leading byte offset where the cached display
    text begins (set when `separate` arrives) and the accumulating
    instruction string. `cached_start: None` before `separate`. */
    let mut field_stack: Vec<FieldBuilder> = Vec::new();
    /* Issue #350 — fields past the nesting cap, stray field characters. */
    let field_cap = FieldCap::default();
    /* Issue #43 — `<w:fldSimple w:instr="…">cached runs</w:fldSimple>`,
    the compact single-element field form Word emits for simple PAGE /
    DATE fields. The close tag seals the byte range exactly like
    fldChar's begin/separate/end. */
    let mut fld_simple_stack: Vec<SimpleField> = Vec::new();
    /* Issue #246 — complex-field source forms, and the byte offset of
    the open `<w:r>`. */
    let mut field_sources = FieldSourceTracker::default();
    let mut run_start_byte: usize = 0;
    let mut in_instr_text = false;

    /* Phase 8b — tracked-change wrapper state. A `<w:ins>` or `<w:del>`
    can wrap several `<w:r>` elements; we capture the wrapper's
    author / date attrs on open and emit a `Revision` on close
    covering the byte range produced inside. Stack-shaped so a
    nested ins/del (rare but legal — an insertion inside a deletion)
    still resolves correctly. */
    let mut revision_stack: Vec<RevisionOpen> = Vec::new();
    /* Phase 8b — `<w:delText>` is the OOXML synonym for `<w:t>` inside a
    `<w:del>` wrapper. The parser collapses both into `run_text` so
    deleted text rides alongside live content; the `Revision` overlay
    flags the byte range for the strikethrough renderer. */
    let mut in_del_text_elt = false;

    /* Phase 8a — comment ranges. `<w:commentRangeStart w:id="N"/>` opens
    a range; `<w:commentRangeEnd w:id="N"/>` closes it. Each may live in
    a different paragraph — or (issue #284) table cell — so every piece is
    recorded in document order with its logical position, and
    `pair_comment_events` pairs them into the tree-level table at the
    end. A table's pieces (cell paths) are spliced in at the table. */
    let mut comment_events: Vec<CommentEvent> = Vec::new();

    /* Table state. `in_tbl` is a depth counter so nested tables (inside
    cells) don't trigger early `Block::Table` emission — only the
    outermost `</w:tbl>` flushes. `tbl_start_byte` captures the
    leading `<` byte offset of the outermost `<w:tbl>` for source
    capture. While `in_tbl > 0`, every `<w:p>` / `<w:r>` / etc. is
    *ignored* at the block level — the parser reads them but doesn't
    accumulate them into the top-level block list. The bytes are
    preserved verbatim in the captured `source_xml`. */
    let mut in_tbl: u32 = 0;
    let mut tbl_start_byte: Option<usize> = None;

    /* Per-paragraph parser state. */
    let mut p_style_id: Option<String> = None;
    let mut direct_ppr = ParaProperties::default();
    /* Issues #262 / #303 — the tracked changes on the paragraph mark
    (`<w:pPr><w:rPr><w:ins/><w:del/>`), lifted out of the mark's rPr grab
    bag. */
    let mut para_mark_revisions: Vec<engine::Revision> = Vec::new();
    /* Issue #293 — the paragraph mark's modeled run properties (the
    `<w:pPr><w:rPr>` fragment the bag carries, folded). Issue #369 — they
    format the pilcrow only: they never seed the paragraph's runs. */
    let mut para_mark_style: Option<Box<SpanStyle>> = None;
    /* Phase 4 — `<w:numPr>/<w:numId>` + `<w:ilvl>` accumulators. We don't
    inherit either field from a paragraph style here; that's a separate
    cascade source Phase 4 ships without modelling. */
    let mut list_num_id: Option<u32> = None;
    let mut list_ilvl: Option<u8> = None;
    let mut in_num_pr = false;
    /* Audit gap A.M3 / A.M4 — `<w:pBdr>` / `<w:tabs>` depth tracking.
    The container elements wrap per-edge / per-stop empty children that
    fold into `direct_ppr`. */
    let mut in_pbdr = false;
    let mut in_tabs = false;
    /* Issue #503 (residue) - stops past Word's 64 per paragraph, dropped
    (the first 64 are kept) and reported when `<w:tabs>` closes. */
    let mut tab_list = TabsReader::default();
    /* Issue #352 — `<w:pBdr>` `<w:start>` / `<w:end>` edges, held until
    the paragraph's direction is final (after the style cascade). */
    let mut pbdr_logical = PbdrLogical::default();

    /* Issue #119 — run-level drawing objects (`<w:drawing>`,
    `<mc:AlternateContent>`, `<w:pict>`, `<w:object>`) are captured whole
    at their start tag and lowered by `schema::drawing::scan_drawing`
    (picture blip + extent + typed `<wp:anchor>`, exactly what the old
    in-loop state machine collected); the verbatim bytes ride the
    `InlineObject` so a regenerated paragraph re-emits the object — text
    box, shape and OLE object included — instead of dropping it. */

    /* Issue #120 / #112 — block-level passthrough + the part envelope.
    `envelopes` tracks the markup between and around blocks (content-
    control envelopes, bookmarks, inter-block whitespace) for the current
    block container; `in_block_container` is true between the start and
    end tags of `<w:body>` / `<w:hdr>` / `<w:ftr>` / `<w:footnote>` /
    `<w:endnote>` / `<w:comment>`. "Block level" = inside that container
    and outside any `<w:p>`, `<w:tbl>` or `<w:sectPr>`. `envelope`
    collects the `word/document.xml` prolog, root start tag, `<w:body>`
    tag and tail when the root is `<w:document>`, so a resave reproduces
    the bytes the writer used to synthesize. */
    let had_bom = xml_raw.len() != xml.len();
    let mut envelopes = BlockEnvelopes::new();
    /* Issue #351 — block- / paragraph-level `mc:AlternateContent` open at
    the cursor, innermost last. */
    let mut alt_stack: Vec<AltFrame> = Vec::new();
    /* Issue #450 — the phonetic guides open at the cursor, innermost last. */
    let mut rubies: Vec<ruby::Open> = Vec::new();
    let mut in_block_container = false;
    let mut root_is_document = false;
    let mut root_end: usize = 0;
    let mut envelope = DocumentEnvelope::default();
    /* Issue #200 — how many blocks the bodies held that another `<w:body>`
    follows. */
    let mut joined_bodies: Vec<usize> = Vec::new();
    let mut tail_start: Option<usize> = None;
    /* The block-level containers open, by name. */
    let mut wrappers: Vec<Vec<u8>> = Vec::new();
    /* Issue #290 — the ones between the runs of the open paragraph. */
    let mut inline_wrappers: Vec<Vec<u8>> = Vec::new();
    let mut sect_pr_start: Option<usize> = None;
    /* A body whose only child is the `<w:sectPr>` (no block at all) has
    no section range to stamp; keep the accumulator so the trailing
    section — and its bytes — still land on `body_section`. */
    let mut trailing_sect_without_blocks: Option<SectPrAccum> = None;

    /* Phase 7 — `<w:hyperlink>` overlays. Word lays paragraph text out
    paragraph-flat with `<w:hyperlink>` spanning a contiguous slice of
    `<w:r>` elements that all share the link target. Capture the rId
    when the element opens; mark the byte range covered when it
    closes. `target` is the rId at this stage — the archive resolver
    swaps it to a URL via the rels map in a second pass. */
    let mut hyperlink_stack: Vec<(String, u32, Vec<engine::SourceAttr>)> = Vec::new();
    /* Issue #357 — `<w:dir>` / `<w:bdo>` wrappers open in the current
    paragraph (each pushed its control into the text). */
    let mut bidi_wrappers_open: u32 = 0;

    /* Phase 6 — `<w:sectPr>` accumulators. A sectPr can live in two places:
    inside a paragraph's `<w:pPr>` (ends a section *at* that paragraph,
    inclusive — every paragraph since the previous sectPr belongs to it) or
    directly in `<w:body>` after the final paragraph (the body-level sectPr
    covers everything left). Both flow through the same accumulator.

    - `in_sect_pr` — depth flag (a sectPr is leaf-shaped at this level).
    - `cur_sect` — the accumulator being filled.
    - `pending_paragraph_sect` — set when `</w:sectPr>` closes inside a
      `<w:pPr>`; consumed on the matching `</w:p>` to emit a `Section`
      `[sect_start..=this_paragraph_idx]`.
    - `out_sections` — the section table the parser hands to the engine.
    - `sect_start_block` — first top-level block of the next section. */
    let mut in_sect_pr = false;
    let mut cur_sect = SectPrAccum::default();
    let mut pending_paragraph_sect: Option<SectPrAccum> = None;
    let mut out_sections: Vec<Section> = Vec::new();
    let mut sect_start_block: u32 = 0;
    /* Issue #1278 — the last `<w:sectPr>` that ended a section was a
    paragraph's. */
    let mut paragraph_ended_section = false;

    /* Per-run parser state. */
    let mut in_run = false;
    let mut in_rpr = false;
    let mut in_ppr = false;
    let mut in_text_elt = false;
    let mut r_style_id: Option<String> = None;
    let mut direct_rpr = SpanStyle::default();
    let mut run_text = String::new();
    /* Issue #295 — the open run's `<w:rPrChange>` as a FormatChange
    revision template; the run's text range is stamped at its close. */
    let mut run_format_change: Option<engine::Revision> = None;

    /* Source-byte capture for the passthrough optimisation. `prev_pos` is
    the byte offset of the just-yielded event's end — equivalently the
    start of the next event we are about to read. */
    let mut prev_pos: usize = 0;
    let mut p_start_byte: Option<usize> = None;

    /* Issues #199 / #106 — the open paragraph's attribute-level grab bag
    and in-paragraph source markup (`schema::source_markup`). `toc_ids`
    holds the `w:id` of every `_Toc*` bookmark the model owns, so its
    `<w:bookmarkEnd>` is not ALSO kept as a verbatim marker. */
    let mut markup = MarkupCapture::new();
    let mut toc_ids: std::collections::HashMap<String, String> = std::collections::HashMap::new();

    /* Issue #84 — namespace prefixes the part's root element binds. Grab-bag
    fragments in a foreign namespace (`w14:`, `mc:`, …) re-bind their
    prefixes from here so they stay well-formed under the writer's
    synthesized root. */
    let mut ns = NamespaceScope::default();
    let mut root_seen = false;

    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf)? {
            Event::Start(e) => {
                let name = e.name();
                if !root_seen {
                    root_seen = true;
                    ns = NamespaceScope::from_root(&e);
                    root_end = reader.buffer_position() as usize;
                    match name.as_ref() {
                        b"w:document" => {
                            /* Issue #112 — everything before the root
                            (BOM, declaration, the newline after it) and
                            the root start tag itself, verbatim. */
                            root_is_document = true;
                            if had_bom {
                                envelope.prolog.extend_from_slice(b"\xEF\xBB\xBF");
                            }
                            envelope.prolog.extend_from_slice(&xml[..prev_pos]);
                            envelope.root_tag = xml[prev_pos..root_end].to_vec();
                        }
                        /* A header / footer part holds its blocks directly
                        under the root. */
                        b"w:hdr" | b"w:ftr" => in_block_container = true,
                        _ => {}
                    }
                    prev_pos = root_end;
                    buf.clear();
                    continue;
                }
                let at_block_level =
                    in_block_container && p_start_byte.is_none() && in_tbl == 0 && !in_sect_pr;
                /* Phase 5 PR 1 — outermost `<w:tbl>` opens. Capture leading
                byte offset for the source-byte passthrough; ignore every
                child event (`<w:p>` / `<w:r>` etc. inside cells) until the
                matching `</w:tbl>` brings the depth back to 0. Nested
                tables inside cells just bump the counter further. */
                if name.as_ref() == b"w:tbl" {
                    if in_tbl == 0 {
                        /* Issue #536 — the one placement rule. */
                        if !at_block_level {
                            return Err(misplaced_block(
                                "table",
                                prev_pos,
                                BlockPlace::in_body_walk(p_start_byte.is_some(), in_sect_pr),
                            ));
                        }
                        tbl_start_byte = Some(prev_pos);
                        envelopes.note_block_start(prev_pos);
                    }
                    in_tbl += 1;
                    prev_pos = reader.buffer_position() as usize;
                    buf.clear();
                    continue;
                }
                if in_tbl > 0 {
                    /* Inside a table — skip the entire body. We still need
                    to advance `prev_pos` below. */
                    prev_pos = reader.buffer_position() as usize;
                    buf.clear();
                    continue;
                }
                /* Issue #119 rider (shipped with #69) — drawing sub-stories
                are NOT body content. A `<w:p>` inside `<w:txbxContent>`
                (a DrawingML text box), `<w:pict>` (VML: legacy pictures,
                `<v:textbox>`) or `<mc:Fallback>` (the VML duplicate of an
                `mc:AlternateContent` choice) used to be hoisted into the
                body as a paragraph of its own, and its `</w:p>` ended the
                ENCLOSING paragraph early — losing that paragraph's
                `p_start_byte`, so the passthrough could not fire and the
                regenerated paragraph dropped the whole drawing. Consume the
                subtree instead: the enclosing paragraph keeps its byte
                capture (a zero-edit resave stays byte-identical), and a
                `<wp:anchor>` / `<wp:inline>` picture around it still parses
                — only its inner story is skipped. Modeling text boxes is
                issue #83. */
                if in_run && is_modeled_textless_run_child(name.as_ref()) {
                    markup.run_modeled();
                }
                if in_run && !in_rpr && name.as_ref() != b"w:rPr" {
                    markup.run_child_start();
                }
                let in_para = p_start_byte.is_some() && !in_run;
                match name.as_ref() {
                    /* Issue #245 — a run-level content control: its runs
                    stay paragraph content; the wrapper (`<w:sdt>` …
                    `<w:sdtContent>` / `</w:sdtContent></w:sdt>`) rides the
                    paragraph's source markup as a positioned opener /
                    closer pair. The property subtrees are skipped whole
                    (their bytes are inside the opener) so nothing in them
                    can leak into the live run state. */
                    b"w:sdt" if in_para => {
                        markup.sdt_start(prev_pos);
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    /* Issues #272 / #384 — an in-paragraph `<w:smartTag>` /
                    `<w:customXml>`: the runs stay paragraph content, the
                    wrapper (start tag + property child / end tag) rides the
                    source markup as an opener / closer pair, exactly like a
                    run-level `<w:sdt>`. */
                    n @ (b"w:smartTag" | b"w:customXml") if in_para && !in_ppr => {
                        let qname = n.to_vec();
                        markup.wrapper_start(prev_pos);
                        let end = reader.buffer_position() as usize;
                        if let Some((content, close)) =
                            crate::schema::source_markup::inline_wrapper_opener_end(
                                &qname,
                                xml,
                                &mut reader,
                                end,
                            )?
                        {
                            markup.wrapper_content_start(
                                xml,
                                content,
                                para_text.len() as u32,
                                &ns,
                                false,
                                close,
                            );
                            prev_pos = content;
                        }
                        buf.clear();
                        continue;
                    }
                    /* Issue #351 — `mc:AlternateContent` between runs or
                    between blocks: only the branch a consumer selects is
                    walked (the first `mc:Choice` whose `Requires` the
                    reader understands, else the `mc:Fallback`); the
                    branches not taken ride the opener / closer bytes. */
                    b"mc:AlternateContent" if in_para && !in_ppr => {
                        markup.wrapper_start(prev_pos);
                        alt_stack.push(AltFrame {
                            level: AltLevel::Paragraph,
                            tag: e.clone().into_owned(),
                            selected: false,
                            in_branch: false,
                        });
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    b"mc:AlternateContent" if at_block_level => {
                        envelopes.open_container(prev_pos);
                        envelopes.set_blocks_at_open(out_blocks.len());
                        alt_stack.push(AltFrame {
                            level: AltLevel::Block,
                            tag: e.clone().into_owned(),
                            selected: false,
                            in_branch: false,
                        });
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    b"mc:Choice" | b"mc:Fallback"
                        if !in_run && alt_stack.last().is_some_and(|f| !f.in_branch) =>
                    {
                        let frame = alt_stack.last_mut().expect("guarded");
                        let take = !frame.selected
                            && (name.as_ref() == b"mc:Fallback"
                                || mce::choice_selectable(Some(&frame.tag), &e));
                        if take {
                            frame.selected = true;
                            frame.in_branch = true;
                            let end = reader.buffer_position() as usize;
                            if frame.level == AltLevel::Paragraph {
                                let close: &'static [u8] = if name.as_ref() == b"mc:Choice" {
                                    b"</mc:Choice></mc:AlternateContent>"
                                } else {
                                    b"</mc:Fallback></mc:AlternateContent>"
                                };
                                markup.wrapper_content_start(
                                    xml,
                                    end,
                                    para_text.len() as u32,
                                    &ns,
                                    false,
                                    close,
                                );
                            }
                            prev_pos = end;
                        } else {
                            let _ = capture_subtree(xml, prev_pos, &mut reader, &e)?;
                            prev_pos = reader.buffer_position() as usize;
                        }
                        buf.clear();
                        continue;
                    }
                    /* Issue #351 — an element the root's `mc:Ignorable`
                    says to ignore (an ignorable prefix the reader does not
                    understand) is never walked for content: kept verbatim
                    between blocks or between runs. */
                    n if (at_block_level || (in_para && !in_ppr)) && ns.ignores_element(n) => {
                        if let Some(frag) = capture_subtree(xml, prev_pos, &mut reader, &e)? {
                            if at_block_level {
                                envelopes.push_verbatim(frag);
                            } else {
                                markup.marker(para_text.len() as u32, frag, &ns);
                            }
                        }
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    /* Issue #858 — a formula is ONE inline object
                    (`parts::omml`), not runs to walk. Between two blocks,
                    where the schema allows one too, it stays markup; so
                    does one with nothing in it. */
                    n if (omml::is_formula(n) || omml::is_self_bound_formula(&e))
                        && (at_block_level || p_start_byte.is_some())
                        && !in_ppr
                        && !in_rpr =>
                    {
                        if let Some(frag) = capture_subtree(xml, prev_pos, &mut reader, &e)? {
                            let at = (para_text.len() + run_text.len()) as u32;
                            if at_block_level {
                                envelopes.push_verbatim(frag);
                            } else if field_code_hidden(&field_stack, &field_cap) {
                                /* Field code: the field's own bytes. */
                            } else if let Some((formula, change)) =
                                formula_in(at, &frag, &ns, revision_stack.is_empty())
                            {
                                para_revisions.extend(change);
                                comment_events.extend(omml::comment_events_in(
                                    &frag,
                                    out_blocks.len() as u32,
                                    at,
                                ));
                                markup.object(at);
                                if in_run {
                                    run_text.push('\u{FFFC}');
                                } else {
                                    para_text.push('\u{FFFC}');
                                    /* Issues #857 / #1027 — formatted by its
                                    own runs. */
                                    spans.extend(omml::look_span(&formula));
                                }
                                para_inline_objects.push(formula);
                            } else {
                                markup.marker(at, frag, &ns);
                            }
                        }
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    b"w:sdtPr" | b"w:sdtEndPr" if in_para => {
                        let _ = capture_subtree(xml, prev_pos, &mut reader, &e)?;
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    b"w:sdtContent" if in_para => {
                        let end = reader.buffer_position() as usize;
                        markup.sdt_content_start(xml, end, para_text.len() as u32, &ns, false);
                        prev_pos = end;
                        buf.clear();
                        continue;
                    }
                    /* Issue #450 — a phonetic guide: the word it stands over
                    is text of the paragraph, the small text is not. */
                    b"w:ruby" if in_run && !in_rpr && p_start_byte.is_some() => {
                        let beside = |r: &ruby::Open| matches!(r, ruby::Open::Beside { .. });
                        if run_text.is_empty()
                            && !rubies.iter().any(beside)
                            && ruby::is_alone(xml, prev_pos)
                            && markup.ruby_start()
                        {
                            in_run = false;
                            rubies.push(ruby::Open::Alone);
                        } else {
                            rubies.push(ruby::Open::Beside { runs: 0 });
                        }
                    }
                    b"w:rubyPr" | b"w:rt" if !rubies.is_empty() => {
                        let _ = capture_subtree(xml, prev_pos, &mut reader, &e)?;
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    b"w:rubyBase" if rubies.last() == Some(&ruby::Open::Alone) && !in_run => {
                        let end = reader.buffer_position() as usize;
                        let at = para_text.len() as u32;
                        markup.wrapper_content_start(xml, end, at, &ns, false, ruby::CLOSE);
                    }
                    /* A run of a base that is text of the run around it. */
                    b"w:r"
                        if in_run && matches!(rubies.last(), Some(ruby::Open::Beside { .. })) =>
                    {
                        if let Some(ruby::Open::Beside { runs }) = rubies.last_mut() {
                            *runs += 1;
                        }
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    b"w:rPr"
                        if in_run && matches!(rubies.last(), Some(ruby::Open::Beside { .. })) =>
                    {
                        let _ = capture_subtree(xml, prev_pos, &mut reader, &e)?;
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    /* Issue #450 — run content the model does not read (or
                    the root says to ignore, issue #351): its bytes stay in
                    the run, nothing in it is walked. */
                    n if in_run && !in_rpr && (is_unread_run_child(n) || ns.ignores_element(n)) => {
                        if let Some(frag) = capture_subtree(xml, prev_pos, &mut reader, &e)?
                            && !field_code_hidden(&field_stack, &field_cap)
                        {
                            markup.run_content(&frag, run_text.len() as u32, &ns);
                        }
                        markup.run_child_end();
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    /* Issue #119 — a run-level object element: capture the
                    whole subtree, lower the modeled facts out of it, and
                    anchor ONE inline object carrying the bytes. A picture
                    gets its blip + extent (+ typed anchor) exactly as
                    before; a text box, shape, chart or OLE object gets its
                    extent, an empty `rel_id` and the bytes — layout
                    reserves the box, the writer re-emits the element. */
                    b"w:drawing" | b"mc:AlternateContent" | b"w:pict" | b"w:object"
                        if in_run && !in_rpr =>
                    {
                        let start = prev_pos;
                        /* Issue #408 — in field code it is the code's: the
                        field's own bytes. */
                        if let Some(frag) = capture_subtree(xml, start, &mut reader, &e)?
                            && !field_code_hidden(&field_stack, &field_cap)
                        {
                            let end = reader.buffer_position() as usize;
                            let scan = scan_drawing(&frag);
                            /* Issue #351 — an `mc:AlternateContent` is lowered
                            from the branch a consumer selects (the bytes keep
                            every branch). */
                            let selected: &[u8] = if frag.starts_with(b"<mc:AlternateContent") {
                                mce::selected_content(&frag).unwrap_or_default()
                            } else {
                                &frag
                            };
                            /* Issue #83 — a text box (a `<wps:wsp>` shape with
                            a `<wps:txbx>` story, or a VML `<v:textbox>`) is
                            modeled as a story: its blocks parse through the
                            body pipeline, the whole element is its verbatim
                            container and the `<w:txbxContent>` ranges are
                            the writer's splice points. */
                            let text_box = if scan.drawing_ml {
                                lower_text_box(selected, resolver, &ns).map(|tb| {
                                    (
                                        scan.cx.unwrap_or(0),
                                        scan.cy.unwrap_or(0),
                                        scan.anchor.clone(),
                                        tb,
                                    )
                                })
                            } else {
                                textbox::parse_vml(selected, resolver, &ns)
                                    .map(|v| (v.width_emu, v.height_emu, v.anchor, v.story))
                            };
                            let at = (para_text.len() + run_text.len()) as u32;
                            /* Issue #860 — Word's watermark and horizontal
                            line: VML shapes with a meaning of their own. */
                            let page_vml = crate::parts::page_vml::read(selected);
                            if let Some(v) = page_vml {
                                use crate::parts::page_vml::PageVml;
                                let (kind, anchor) = match v {
                                    PageVml::Watermark(w, a) => {
                                        (engine::InlineKind::Watermark(Box::new(w)), Some(a))
                                    }
                                    PageVml::Line(l) => {
                                        (engine::InlineKind::HorizontalLine(l), None)
                                    }
                                };
                                run_text.push('\u{FFFC}');
                                let keep_source = bound_by_root(&frag, &ns);
                                para_inline_objects.push(engine::InlineObject {
                                    at,
                                    kind,
                                    anchor,
                                    source_xml: keep_source.then_some(frag),
                                    drawing: None,
                                    look: None,
                                });
                            } else if let Some((width_emu, height_emu, anchor, mut story)) =
                                text_box
                            {
                                story.story_ranges =
                                    textbox::element_ranges(&frag, b"w:txbxContent")
                                        .into_iter()
                                        .map(|(s, e)| (s as u32, e as u32))
                                        .collect();
                                story.host_range = p_start_byte
                                    .filter(|p| *p <= start)
                                    .map(|p| ((start - p) as u32, (end - p) as u32));
                                story.source_xml = String::from_utf8(frag).ok();
                                run_text.push('\u{FFFC}');
                                para_inline_objects.push(engine::InlineObject {
                                    at,
                                    kind: engine::InlineKind::TextBox {
                                        width_emu,
                                        height_emu,
                                        story: Box::new(story),
                                    },
                                    anchor,
                                    source_xml: None,
                                    drawing: None,
                                    look: None,
                                });
                            } else {
                                let (rel_id, width_emu, height_emu) = scan.image_fields();
                                /* A fragment whose prefixes the writer cannot
                                re-bind (declared on an intermediate ancestor,
                                not the part root) is not kept — the object
                                then regenerates as a picture when it has one
                                and is dropped otherwise, the pre-#119 outcome
                                rather than an unbound-prefix save. */
                                let keep_source = bound_by_root(&frag, &ns);
                                if !rel_id.is_empty() || keep_source {
                                    run_text.push('\u{FFFC}');
                                    let mut object = engine::InlineObject {
                                        at,
                                        kind: engine::InlineKind::Image {
                                            rel_id,
                                            width_emu,
                                            height_emu,
                                            media_key: None,
                                            framing: scan.framing,
                                        },
                                        anchor: scan.anchor,
                                        source_xml: Some(frag),
                                        drawing: None,
                                        look: None,
                                    };
                                    /* Issue #894 — the link it has itself. */
                                    para_hyperlinks.extend(object.own_link());
                                    if !keep_source {
                                        object.source_xml = None;
                                    }
                                    para_inline_objects.push(object);
                                }
                            }
                        }
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    /* Issue #119 rider (shipped with #69) — a drawing
                    sub-story outside a run (a text box's `<w:txbxContent>`,
                    the VML `<w:pict>` / `<mc:Fallback>` duplicate) is never
                    body content: skip it whole so its `<w:p>` cannot end
                    the enclosing paragraph. Inside a run the arm above
                    already captured it. */
                    b"w:txbxContent" | b"w:pict" | b"mc:Fallback" => {
                        let frag = capture_subtree(xml, prev_pos, &mut reader, &e)?;
                        if at_block_level && !in_run {
                            envelopes.push_verbatim(frag.unwrap_or_default());
                        }
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    /* Issue #120 — a block-level container (`<w:sdt>`
                    content control, `<w:customXml>`; issue #290 — any element
                    the walk does not know): its inner blocks stay body
                    blocks; the envelope around them is tracked. */
                    n if at_block_level
                        && !in_run
                        && !is_envelope_part(n)
                        && !matches!(n, b"w:p" | b"w:r" | b"w:sectPr") =>
                    {
                        envelopes.open_container(prev_pos);
                        envelopes.set_blocks_at_open(out_blocks.len());
                        wrappers.push(n.to_vec());
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    /* The container's property children carry `<w:rPr>` /
                    `<w:pPr>`-shaped content that must not leak into the
                    live state; the bytes are inside the envelope's opener. */
                    b"w:sdtPr" | b"w:sdtEndPr" | b"w:customXmlPr"
                        if at_block_level && envelopes.in_container() =>
                    {
                        let _ = capture_subtree(xml, prev_pos, &mut reader, &e)?;
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    /* Issue #112 — the block container opens. */
                    b"w:body" if root_is_document && !in_block_container && in_tbl == 0 => {
                        let pos = reader.buffer_position() as usize;
                        if envelope.body_tag.is_empty() {
                            envelope.root_to_body = xml[root_end..prev_pos].to_vec();
                            envelope.body_tag = xml[prev_pos..pos].to_vec();
                        } else {
                            joined_bodies.push(out_blocks.len());
                        }
                        in_block_container = true;
                        prev_pos = pos;
                        buf.clear();
                        continue;
                    }
                    b"w:footnote" | b"w:endnote" | b"w:comment"
                        if !in_block_container && p_start_byte.is_none() && in_tbl == 0 =>
                    {
                        in_block_container = true;
                        prev_pos = reader.buffer_position() as usize;
                        buf.clear();
                        continue;
                    }
                    /* Issue #290 — an element between two runs that the walk
                    does not know, or a marker in the long form: what it
                    holds is read, its tags keep their places. */
                    n if in_para && !in_ppr && is_inline_marker(n) => {
                        let end = reader.buffer_position() as usize;
                        let at = para_text.len() as u32;
                        let close = [b"</", n, b">"].concat();
                        inline_wrappers.push(n.to_vec());
                        markup.wrapper_start(prev_pos);
                        markup.wrapper_content_start(xml, end, at, &ns, false, &close);
                        prev_pos = end;
                        buf.clear();
                        continue;
                    }
                    _ => {}
                }
                match name.as_ref() {
                    b"w:p" => {
                        /* Issues #536 / #530 — a paragraph opens only where
                        a block may stand; one met outside the body or
                        inside an open paragraph used to overwrite
                        `p_start_byte`, so the outer paragraph's text was
                        saved with the inner one's bytes. */
                        if !at_block_level {
                            return Err(misplaced_block(
                                "paragraph",
                                prev_pos,
                                BlockPlace::in_body_walk(p_start_byte.is_some(), in_sect_pr),
                            ));
                        }
                        /* Capture the byte offset of the `<w:p` opening
                        delimiter — that's `prev_pos`, the position
                        *before* this event was read (= where the `<` of
                        `<w:p>` lives in the source). */
                        p_start_byte = Some(prev_pos);
                        envelopes.note_block_start(prev_pos);
                        markup.open_paragraph(&e, &ns, reader.buffer_position() as usize);
                        bidi_wrappers_open = 0;
                        p_style_id = None;
                        direct_ppr = ParaProperties::default();
                        pbdr_logical = PbdrLogical::default();
                        para_mark_revisions.clear();
                        para_mark_style = None;
                    }
                    b"w:r" => {
                        in_run = true;
                        run_start_byte = prev_pos;
                        r_style_id = None;
                        direct_rpr = SpanStyle::default();
                        run_format_change = None;
                        run_text.clear();
                        markup.open_run(&e, &ns, prev_pos, para_text.len() as u32);
                    }
                    b"w:rPr" if in_ppr && !in_run => {
                        /* Issue #84 — paragraph-mark run properties
                        (`<w:pPr>/<w:rPr>`). The WHOLE subtree rides the
                        paragraph's grab bag verbatim. Issue #369 — Word
                        applies them to the paragraph mark (the pilcrow)
                        only, never to the paragraph's runs, so they are
                        modeled as `Paragraph::mark_style` alone (#293:
                        typing into an EMPTY paragraph inherits them) and
                        no longer folded into every run's span style. */
                        if let Some(frag) = capture_subtree(xml, prev_pos, &mut reader, &e)? {
                            /* Issues #262 / #303 — the mark's tracked
                            changes are modeled (`Paragraph::mark_revisions`,
                            all of them); the bag keeps the rest and the
                            writer re-injects them. */
                            let (mut marks, frag) =
                                split_mark_revisions(frag, |tag| markup.change(tag, &ns));
                            let only_changes = !marks.is_empty() && holds_nothing(&frag);
                            /* Issue #372 — a recorded unmodeled child is
                            re-emitted with the record: only one whose
                            prefixes the root binds. */
                            for m in &mut marks {
                                if let Some(bag) = m
                                    .prev_attrs
                                    .as_mut()
                                    .and_then(|p| p.grab_bag.as_deref_mut())
                                {
                                    bag.fragments.retain(|f| bound_by_root(f, &ns));
                                }
                                if let Some(p) = m.prev_attrs.as_mut()
                                    && p.grab_bag.as_ref().is_some_and(|b| b.fragments.is_empty())
                                {
                                    p.grab_bag = None;
                                }
                            }
                            if para_mark_revisions.is_empty() {
                                para_mark_revisions = marks;
                            }
                            /* Issue #293 — modeled only while the bag keeps
                            the bytes it was folded from (the writer
                            verifies the one against the other). */
                            if bound_by_root(&frag, &ns) {
                                para_mark_style = Some(Box::new(mark_rpr_style(&frag)));
                            }
                            if !only_changes {
                                stash(&mut direct_ppr.grab_bag, frag, &ns);
                            }
                        }
                    }
                    b"w:rPr" => {
                        in_rpr = true;
                        if in_run {
                            markup.run_rpr_start(prev_pos);
                        }
                    }
                    /* A `<w:pPr>` only counts when it's the paragraph's own
                    properties — not a nested element under a `<w:r>`. */
                    b"w:pPr" if !in_run => in_ppr = true,
                    b"w:numPr" if in_ppr => in_num_pr = true,
                    /* Audit gap A.M4 — `<w:pBdr>` is a container element
                    holding per-edge `<w:top>` / `<w:left>` / `<w:bottom>`
                    / `<w:right>` empty children. Toggle the depth
                    tracker so the per-edge handlers below know to fold
                    into `direct_ppr.borders` instead of cell borders. */
                    b"w:pBdr" if in_ppr => in_pbdr = true,
                    /* Audit gap A.M3 — `<w:tabs>` container of `<w:tab/>`
                    children. The child handlers parse position + kind
                    and push onto `direct_ppr.tab_stops`. */
                    b"w:tabs" if in_ppr => in_tabs = true,
                    b"w:sectPr" => {
                        /* Phase 6 — open a fresh accumulator. Inline (inside
                        a `<w:pPr>`) and body-level both route here. Issue
                        #112 — remember where the element starts so its
                        bytes ride the section; at body level, whatever
                        block-level markup is still pending (whitespace,
                        a bookmark end) attaches after the last block, ahead
                        of the sectPr. */
                        in_sect_pr = true;
                        cur_sect = SectPrAccum::default();
                        sect_pr_start = Some(prev_pos);
                        if in_ppr {
                            markup.note_sect_in_ppr();
                        }
                        if at_block_level {
                            envelopes.finish(&mut out_blocks);
                        }
                    }
                    b"w:hyperlink" => {
                        let start = (para_text.len() + run_text.len()) as u32;
                        /* Issue #81 — an internal `w:anchor` link (a TOC
                        entry) rides as a `#name` target; a link with
                        neither pushes an empty marker so its end tag
                        pops the right entry. */
                        let target = attr_val(&e, b"r:id")
                            .or_else(|| attr_val(&e, b"w:anchor").map(|a| format!("#{a}")))
                            .unwrap_or_default();
                        /* Issue #242 — the source attributes (`r:id`, `w:history`,
                        `w:tooltip`, …) ride the link for regeneration. */
                        let attrs = crate::schema::source_markup::raw_attrs(&e, &ns);
                        hyperlink_stack.push((target, start, attrs));
                        /* Issue #384 — a wrapper start for marker slots. */
                        markup.wrapper_open(start);
                    }
                    /* Issue #357 — `<w:dir>` (§17.3.2.8, an embedding) and
                    `<w:bdo>` (§17.3.2.3, an override) wrap runs: their
                    UAX #9 control opens in the text here and U+202C closes
                    it at the end tag, so BiDi resolution applies them; the
                    writer turns each balanced pair back into the wrapper. */
                    b"w:dir" | b"w:bdo"
                        if p_start_byte.is_some()
                            && !in_run
                            && !field_code_hidden(&field_stack, &field_cap) =>
                    {
                        let rtl = attr_val(&e, b"w:val").is_some_and(|v| v.trim() == "rtl");
                        let wrapper = if name.as_ref() == b"w:dir" {
                            engine::run_content::BidiWrapper::Dir { rtl }
                        } else {
                            engine::run_content::BidiWrapper::Bdo { rtl }
                        };
                        para_text.push(wrapper.opener());
                        bidi_wrappers_open += 1;
                    }
                    /* Issue #482 — text only ever lives in a RUN's `<w:t>`
                    (`CT_R`). A stray `<w:t>` outside every run (one
                    wrapping `<w:body>`, junk spliced into the root) used
                    to raise the flag anyway: it stayed up into the next
                    run, whose `<w:rPr>` character data then read as text
                    until that run's own `</w:t>` — text the writer (which
                    never re-emits such character data) could not
                    reproduce. Its own text never reached a run either
                    (`run_text` restarts at every `<w:r>`). */
                    n @ (b"w:t" | b"w:delText") if in_run => {
                        if n == b"w:t" {
                            in_text_elt = true;
                        } else {
                            in_del_text_elt = true;
                        }
                        let tag = (prev_pos, reader.buffer_position() as usize);
                        markup.run_text_start(&e, &ns, xml, tag, run_text.len() as u32);
                    }
                    /* Issue #384 — a field inside a tracked deletion spells
                    its code `<w:delInstrText>`: the same instruction. */
                    b"w:instrText" | b"w:delInstrText" => {
                        in_instr_text = true;
                        markup.run_field_code();
                    }
                    /* Issue #350 — a field character past the nesting cap,
                    or one with no open field: not modeled, its run is kept
                    verbatim. */
                    /* Issue #358 — a field character outside every
                    paragraph (between blocks, before `<w:body>`) is not
                    modeled: #350's `</w:p>` close cannot reach a `begin`
                    that opened before the paragraph did, so it used to
                    hide the whole next paragraph. */
                    b"w:fldChar" if p_start_byte.is_none() => {
                        crate::error::warn(DocxWarning::StrayFieldChar {
                            kind: attr_val(&e, b"w:fldCharType").unwrap_or_default(),
                        });
                    }
                    b"w:fldChar" if field_cap.absorb(&e, field_stack.len()) => {
                        markup.run_keep_verbatim();
                    }
                    b"w:fldChar" => {
                        /* fldChar drives the field state machine. The
                        attribute value lives on the start tag's `w:fldCharType`
                        attribute. `Start(...)` and `Empty(...)` both end up
                        here — match `Empty` below as well for completeness. */
                        let depth_before = field_stack.len();
                        let fields_before = para_fields.len();
                        let here = (para_text.len() + run_text.len()) as u32;
                        let kind = attr_val(&e, b"w:fldCharType").unwrap_or_default();
                        let ending = (kind.trim() == "end")
                            .then(|| field_stack.last().cloned())
                            .flatten();
                        handle_fld_char(
                            &e,
                            &mut field_stack,
                            FieldCursor {
                                para_text: &para_text,
                                run_text: &mut run_text,
                                block_idx: out_blocks.len(),
                                in_table: in_tbl > 0,
                            },
                            &mut para_fields,
                            &mut out_blocks,
                        );
                        /* Issue #244 — a zero-result field (legacy form
                        field) is kept whole as a content marker. */
                        track_field_span(
                            &e,
                            &mut markup,
                            FieldSpanCtx {
                                depth_before,
                                stack: &field_stack,
                                here,
                                run_text_empty: run_text.is_empty(),
                                modeled: para_fields.len() != fields_before,
                            },
                        );
                        /* Issue #246 — the field's source form. */
                        let clean_run = (in_run && run_text.is_empty()).then_some(run_start_byte);
                        match kind.trim() {
                            "begin" if field_stack.len() > depth_before => {
                                field_sources.begin(
                                    &mut field_stack,
                                    clean_run.filter(|_| p_start_byte.is_some()),
                                    here,
                                    markup.markers_len(),
                                );
                            }
                            "separate" => {
                                field_sources.separate(
                                    &mut field_stack,
                                    here,
                                    run_text.len(),
                                    markup.markers_len(),
                                );
                            }
                            "end" => {
                                let local = (para_fields.len() == fields_before + 1
                                    && para_fields.last().is_some_and(|f| f.is_local()))
                                .then(|| para_fields.len() - 1);
                                /* Issue #384 — a TOC's source form. */
                                field_sources.span_end(
                                    ending.as_ref(),
                                    &mut para_fields,
                                    fields_before,
                                    &mut out_blocks,
                                    xml,
                                    &ns,
                                    &mut markup,
                                    clean_run,
                                );
                                field_sources.end(
                                    ending,
                                    &mut para_fields,
                                    local,
                                    xml,
                                    &ns,
                                    &mut markup,
                                    clean_run,
                                );
                            }
                            _ => {}
                        }
                    }
                    b"w:fldSimple" => {
                        let start = (para_text.len() + run_text.len()) as u32;
                        fld_simple_stack.push(SimpleField {
                            instruction: attr_val(&e, b"w:instr").unwrap_or_default(),
                            start,
                            tag: xml
                                .get(prev_pos..reader.buffer_position() as usize)
                                .filter(|t| bound_by_root(t, &ns))
                                .map(<[u8]>::to_vec),
                            locked: is_locked(&e),
                            whole: markup.whole_from(prev_pos, start),
                        });
                        markup.wrapper_open(start);
                    }
                    b"w:ins" | b"w:del" | b"w:moveFrom" | b"w:moveTo" => {
                        let kind = match name.as_ref() {
                            b"w:ins" => engine::RevisionKind::Insert,
                            b"w:del" => engine::RevisionKind::Delete,
                            b"w:moveFrom" => engine::RevisionKind::MoveFrom,
                            _ => engine::RevisionKind::MoveTo,
                        };
                        if let Some(tag) = xml.get(prev_pos..reader.buffer_position() as usize) {
                            markup.change(tag, &ns);
                        }
                        /* Issue #247 — a move wrapper names its move by
                        the innermost open range of its side. */
                        let move_name = moves.name(kind);
                        revision_stack.push(RevisionOpen {
                            kind,
                            author: attr_val(&e, b"w:author").unwrap_or_default(),
                            date: attr_val(&e, b"w:date").unwrap_or_default(),
                            id: attr_val(&e, b"w:id").and_then(|v| v.trim().parse().ok()),
                            start: (para_text.len() + run_text.len()) as u32,
                            move_name,
                        });
                        markup.wrapper_open((para_text.len() + run_text.len()) as u32);
                    }
                    b"w:pStyle" if in_ppr => {
                        p_style_id = attr_val(&e, b"w:val");
                    }
                    b"w:rStyle" if in_run && in_rpr => {
                        r_style_id = attr_val(&e, b"w:val");
                    }
                    b"w:numId" if in_num_pr => {
                        list_num_id = attr_val(&e, b"w:val").and_then(|v| v.parse().ok());
                    }
                    b"w:ilvl" if in_num_pr => {
                        list_ilvl = attr_val(&e, b"w:val").and_then(|v| v.parse().ok());
                    }
                    /* Issues #865 / #967 — a tracked section change holds
                    the page setup the section HAD, in a `<w:sectPr>` of its
                    own. */
                    b"w:sectPrChange" if in_sect_pr => {
                        let frag = capture_subtree(xml, prev_pos, &mut reader, &e)?;
                        let frag = frag.unwrap_or_default();
                        cur_sect.change = Some(section_change(&e, &frag, default_page_geometry));
                    }
                    n if in_sect_pr => cur_sect.apply(n, &e),
                    n if in_run && in_rpr && !rpr_child_is_modeled(n) => {
                        /* Issue #84 — unmodeled `<w:rPr>` container child
                        (`<w:rPrChange>`, `<w:bdr>` with content, `mc:`
                        wrappers, …): the whole subtree goes into the run's
                        grab bag and the parser skips it, so nothing inside
                        can masquerade as live run formatting. */
                        if let Some(frag) = capture_subtree(xml, prev_pos, &mut reader, &e)? {
                            /* Issue #295 — a tracked formatting change is
                            also modeled, for review. */
                            if n == b"w:rPrChange" {
                                run_format_change =
                                    Some(crate::parts::format_change::format_change_revision(
                                        &e, &frag, &ns,
                                    ));
                            }
                            if rpr_child_is_read(n) {
                                apply_rpr(n, &e, &mut direct_rpr);
                            }
                            if n == b"w14:stylisticSets" {
                                let sets = stylistic_sets(&frag);
                                direct_rpr.typography.stylistic_sets = Some(sets);
                            }
                            stash(&mut direct_rpr.grab_bag, frag, &ns);
                        }
                    }
                    n if in_run && in_rpr => apply_rpr(n, &e, &mut direct_rpr),
                    n if in_ppr
                        && !in_rpr
                        && !in_num_pr
                        && !in_pbdr
                        && !in_tabs
                        && !ppr_child_is_modeled(n) =>
                    {
                        /* Issue #84 — unmodeled `<w:pPr>` container child
                        (`<w:pPrChange>`, `<w:framePr>` with content, …). */
                        if let Some(frag) = capture_subtree(xml, prev_pos, &mut reader, &e)? {
                            /* Issue #382 — a tracked paragraph-property
                            change is also modeled, for review. */
                            if n == b"w:pPrChange" {
                                direct_ppr.change = crate::parts::format_change::para_props_change(
                                    &e, &frag, &ns, resolver,
                                )
                                .map(Box::new);
                            }
                            stash(&mut direct_ppr.grab_bag, frag, &ns);
                        }
                    }
                    n if in_ppr && !in_rpr && !in_num_pr => {
                        apply_ppr(n, &e, &mut direct_ppr);
                    }
                    _ => {}
                }
            }
            Event::Empty(e) => {
                let name = e.name();
                if in_tbl > 0 {
                    prev_pos = reader.buffer_position() as usize;
                    buf.clear();
                    continue;
                }
                let at_block_level =
                    in_block_container && p_start_byte.is_none() && in_tbl == 0 && !in_sect_pr;
                /* Issue #536 — a self-closing paragraph obeys the same
                placement rule as `<w:p>…</w:p>`. */
                if name.as_ref() == b"w:p" && !at_block_level {
                    return Err(misplaced_block(
                        "paragraph",
                        prev_pos,
                        BlockPlace::in_body_walk(p_start_byte.is_some(), in_sect_pr),
                    ));
                }
                if in_run && is_modeled_empty_run_child(name.as_ref()) {
                    markup.run_modeled();
                }
                if in_run && !in_rpr && name.as_ref() != b"w:rPr" {
                    markup.run_child_start();
                }
                /* Issues #199 / #106 — in-paragraph markup the model does
                not represent: the empty `<w:pPr/>`, an empty run `<w:rPr/>`,
                a leading `<w:lastRenderedPageBreak/>`, and the positioned
                markers (`<w:proofErr/>`, bookmarks, permission ranges). */
                let in_para = p_start_byte.is_some() && in_tbl == 0;
                let here = reader.buffer_position() as usize;
                match name.as_ref() {
                    /* Issue #245 — an empty run-level content control. */
                    b"w:sdtContent" if in_para && !in_run => {
                        markup.sdt_content_start(xml, here, para_text.len() as u32, &ns, true);
                    }
                    b"w:sdt" if in_para && !in_run => {
                        markup.sdt_start(prev_pos);
                        markup.sdt_end(xml, here, para_text.len() as u32, &ns);
                    }
                    /* Issue #351 — a self-closing branch of a tracked
                    `mc:AlternateContent`: taking it selects nothing. */
                    b"mc:Choice" | b"mc:Fallback"
                        if !in_run && alt_stack.last().is_some_and(|f| !f.in_branch) =>
                    {
                        let frame = alt_stack.last_mut().expect("guarded");
                        if !frame.selected
                            && (name.as_ref() == b"mc:Fallback"
                                || mce::choice_selectable(Some(&frame.tag), &e))
                        {
                            frame.selected = true;
                            if frame.level == AltLevel::Paragraph {
                                markup.wrapper_content_start(
                                    xml,
                                    here,
                                    para_text.len() as u32,
                                    &ns,
                                    true,
                                    b"</mc:AlternateContent>",
                                );
                            }
                        }
                    }
                    /* Issue #858 — `<m:oMath/>`: a formula with nothing in
                    it is markup. */
                    n if in_para
                        && !in_run
                        && !in_ppr
                        && (ns.ignores_element(n) || omml::is_formula(n)) =>
                    {
                        if let Some(frag) = slice_fragment(xml, prev_pos, here) {
                            markup.marker(para_text.len() as u32, frag, &ns);
                        }
                    }
                    b"w:pPr" if in_para && !in_run => markup.close_ppr(xml, here, &ns),
                    b"w:rPr" if in_para && in_run => {
                        if let Some(frag) = slice_fragment(xml, prev_pos, here) {
                            markup.run_rpr_empty(frag);
                        }
                    }
                    n if in_para
                        && in_run
                        && !in_rpr
                        && (is_unread_run_child(n)
                            || matches!(n, b"w:t" | b"w:delText")
                            || ns.ignores_element(n)) =>
                    {
                        if let Some(frag) = xml.get(prev_pos..here)
                            && !field_code_hidden(&field_stack, &field_cap)
                        {
                            markup.run_content(frag, run_text.len() as u32, &ns);
                        }
                    }
                    b"w:bookmarkEnd" if in_para && !in_run && !in_ppr => {
                        let toc = attr_val(&e, b"w:id").and_then(|id| toc_ids.get(&id).cloned());
                        if let Some(frag) = slice_fragment(xml, prev_pos, here) {
                            /* Issue #384 — a model-owned `_Toc*` bookmark's
                            end rides as a verified marker. */
                            match toc {
                                Some(name) => markup.toc_bookmark_marker(
                                    para_text.len() as u32,
                                    frag,
                                    name,
                                    &ns,
                                ),
                                None => markup.marker(para_text.len() as u32, frag, &ns),
                            }
                        }
                    }
                    b"w:fldSimple"
                        if p_start_byte.is_some()
                            && !in_run
                            && !in_ppr
                            && in_tbl == 0
                            && attr_val(&e, b"w:instr").is_some_and(|i| is_toc(&i)) =>
                    {
                        let at = para_text.len() as u32;
                        markup.wrapper_open(at);
                        markup.wrapper_close(true);
                        let instruction = attr_val(&e, b"w:instr").unwrap_or_default();
                        let instruction = instruction.trim().to_string();
                        push_toc(&mut para_fields, at, at, instruction, is_locked(&e));
                    }
                    b"w:fldSimple"
                        if p_start_byte.is_some()
                            && !in_run
                            && !in_ppr
                            && !is_locked(&e)
                            && attr_val(&e, b"w:instr").is_some_and(|i| needs_no_result(&i)) =>
                    {
                        let instruction = attr_val(&e, b"w:instr").unwrap_or_default();
                        let instruction = instruction.trim().to_string();
                        let at = para_text.len() as u32;
                        markup.wrapper_open(at);
                        para_text.push_str(PAGE_NUMBER);
                        markup.wrapper_close(true);
                        let source = xml
                            .get(prev_pos..here)
                            .filter(|t| bound_by_root(t, &ns))
                            .and_then(|t| t.strip_suffix(b"/>"))
                            .map(|t| {
                                Box::new(engine::FieldSource {
                                    instruction: instruction.clone(),
                                    open: [t, b">"].concat(),
                                    close: b"</w:fldSimple>".to_vec(),
                                    locked: false,
                                    by_hand: false,
                                })
                            });
                        para_fields.push(engine::Field {
                            start: at,
                            end: para_text.len() as u32,
                            instruction,
                            span: None,
                            source,
                        });
                    }
                    n if in_para
                        && !in_run
                        && !in_ppr
                        && n != b"w:bookmarkStart"
                        && is_empty_inline_marker(n) =>
                    {
                        if let Some(frag) = slice_fragment(xml, prev_pos, here) {
                            markup.marker(para_text.len() as u32, frag, &ns);
                        }
                    }
                    _ => {}
                }
                /* Issue #247 — move range names (the markers themselves
                are captured verbatim above / by the block envelope). */
                moves.note(&e);
                match name.as_ref() {
                    b"w:p" if at_block_level => {
                        /* Issue #120 — a self-closing `<w:p …/>` (an empty
                        paragraph whose properties are attributes only:
                        rsids, `w14:paraId`). quick-xml reports it as ONE
                        `Empty` event, so the Start / End arms never see it
                        and the paragraph used to vanish. Same block as an
                        empty `<w:p></w:p>`: default cascade, its own bytes
                        for the passthrough. */
                        let end = reader.buffer_position() as usize;
                        envelopes.note_block_start(prev_pos);
                        let source_xml = slice_element(xml, prev_pos, end, b"w:p");
                        let (props, _) =
                            resolver.resolve_paragraph(None, ParaProperties::default());
                        /* Issue #630 — the default style's list, if any;
                        nothing direct. */
                        let list_item = props.list_binding();
                        markup.open_paragraph(&e, &ns, end);
                        let source_markup =
                            markup.finish(0, &props, &ParaProperties::default(), &None, None);
                        out_blocks.push(Block::Paragraph(Paragraph {
                            props,
                            list_item,
                            source_xml,
                            source_markup,
                            body_xml: envelopes.take_before(),
                            ..Paragraph::default()
                        }));
                        envelopes.note_block_end(end);
                    }
                    b"w:sectPr" => {
                        /* An empty `<w:sectPr/>` — stock page setup. Issue
                        #112: its bytes ride the section like a full one. */
                        let end = reader.buffer_position() as usize;
                        if at_block_level {
                            envelopes.finish(&mut out_blocks);
                        }
                        let taken = SectPrAccum {
                            source_xml: slice_element(xml, prev_pos, end, b"w:sectPr"),
                            ..SectPrAccum::default()
                        };
                        if in_ppr {
                            markup.note_sect_in_ppr();
                            pending_paragraph_sect = Some(taken);
                        } else {
                            let block_end = out_blocks.len() as u32;
                            if block_end > sect_start_block {
                                out_sections.push(taken.into_section(
                                    sect_start_block,
                                    block_end,
                                    default_page_geometry,
                                ));
                                sect_start_block = block_end;
                                paragraph_ended_section = false;
                            } else {
                                trailing_sect_without_blocks = Some(taken);
                            }
                            if in_block_container {
                                tail_start = Some(end);
                            }
                        }
                    }
                    /* Issue #120 — block-level range markers and other
                    self-contained body children the model does not
                    represent: verbatim, attached to the following block
                    (or after the last one). Comment range markers are
                    ALSO recorded as ranges in their own arms below. */
                    /* Issues #358 / #290 — so does whatever else closes
                    itself between two blocks. */
                    n if at_block_level
                        && !in_run
                        && !is_envelope_part(n)
                        && !matches!(n, b"w:commentRangeStart" | b"w:commentRangeEnd") =>
                    {
                        let end = reader.buffer_position() as usize;
                        if let Some(frag) = slice_fragment(xml, prev_pos, end) {
                            envelopes.push_verbatim(frag);
                        }
                    }
                    b"w:pStyle" if in_ppr => {
                        p_style_id = attr_val(&e, b"w:val");
                    }
                    b"w:rStyle" if in_run && in_rpr => {
                        r_style_id = attr_val(&e, b"w:val");
                    }
                    b"w:numId" if in_num_pr => {
                        list_num_id = attr_val(&e, b"w:val").and_then(|v| v.parse().ok());
                    }
                    b"w:ilvl" if in_num_pr => {
                        list_ilvl = attr_val(&e, b"w:val").and_then(|v| v.parse().ok());
                    }
                    /* Issue #358 — a `<w:tab/>` / `<w:br/>` inside a
                    run's `<w:rPr>` is not content (CT_RPr has no such
                    child): it rides the rPr grab bag only. Counting it
                    as text too doubled it on every save. */
                    b"w:tab" | b"w:br" if in_rpr => {}
                    /* Issue #350 — inside field code: not visible. */
                    b"w:tab"
                    | b"w:br"
                    | b"w:softHyphen"
                    | b"w:noBreakHyphen"
                    | b"w:cr"
                    | b"w:sym"
                    | b"w:ptab"
                    | b"w:footnoteReference"
                    | b"w:endnoteReference"
                    | b"w:footnoteRef"
                    | b"w:endnoteRef"
                        if in_run && field_code_hidden(&field_stack, &field_cap) => {}
                    /* Issue #357 — `<w:cr/>` (§17.3.3.4) is a line break:
                    U+000D, laid out like `<w:br/>`, written back as itself. */
                    b"w:cr" if in_run => run_text.push(engine::run_content::CARRIAGE_RETURN),
                    /* Issue #357 — `<w:sym w:font w:char/>` (§17.3.3.30) and
                    `<w:ptab/>` (§17.3.3.23): a U+FFFC anchor and the typed
                    object (the symbol's attributes verbatim; the positional
                    tab's alignment / reference edges / leader). */
                    b"w:sym" | b"w:ptab" if in_run => {
                        let kind = if name.as_ref() == b"w:sym" {
                            engine::InlineKind::Symbol {
                                font: attr_val(&e, b"w:font").unwrap_or_default(),
                                char: attr_val(&e, b"w:char").unwrap_or_default(),
                            }
                        } else {
                            use engine::run_content::{PTabAlignment, PTabLeader, PTabRelativeTo};
                            let attr = |k: &[u8]| attr_val(&e, k).unwrap_or_default();
                            engine::InlineKind::PositionalTab {
                                alignment: PTabAlignment::parse(&attr(b"w:alignment")),
                                relative_to: PTabRelativeTo::parse(&attr(b"w:relativeTo")),
                                leader: PTabLeader::parse(&attr(b"w:leader")),
                            }
                        };
                        let at = (para_text.len() + run_text.len()) as u32;
                        run_text.push('\u{FFFC}');
                        para_inline_objects.push(engine::InlineObject {
                            at,
                            kind,
                            anchor: None,
                            source_xml: None,
                            drawing: None,
                            look: None,
                        });
                    }
                    /* Issue #335 — `<w:softHyphen/>` (ECMA-376 §17.3.3.29,
                    an optional hyphen: a break opportunity that shows a
                    hyphen only when the line breaks there) and
                    `<w:noBreakHyphen/>` (§17.3.3.18, a hyphen that never
                    breaks) enter the text as U+00AD SOFT HYPHEN / U+2011
                    NON-BREAKING HYPHEN. The writer turns both characters
                    back into the elements (never the raw characters). */
                    n @ (b"w:softHyphen" | b"w:noBreakHyphen") if in_run => {
                        if let Some(xml) = slice_fragment(xml, prev_pos, here) {
                            markup.run_hyphen_element(run_text.len() as u32, xml, &ns);
                        }
                        run_text.push(if n == b"w:softHyphen" {
                            engine::run_content::SOFT_HYPHEN
                        } else {
                            engine::run_content::NON_BREAKING_HYPHEN
                        });
                    }
                    b"w:tab" if in_run => {
                        /* Audit gap A.M5 — `<w:tab/>` inside a `<w:r>`.
                        Stored as the literal U+0009 TAB byte so the
                        writer can recognise the anchor and emit the
                        structural element back. Geometric tab-stop
                        layout (audit A.M3) is deferred to a later
                        sprint; the shaper substitutes U+0009 → U+0020
                        at shape time so the user sees a single space
                        instead of a `.notdef` tofu glyph. */
                        if let Some(xml) = slice_fragment(xml, prev_pos, here) {
                            markup.run_element(run_text.len() as u32, "<w:tab/>", xml, &ns);
                        }
                        run_text.push('\u{0009}');
                    }
                    b"w:br" if in_run => {
                        /* Phase 2 audit (gap A.12) — `<w:br/>` inside a
                        `<w:r>`. Maps to the Unicode mandatory-break
                        character that matches the requested break type:
                        U+2028 LINE SEPARATOR for line/textWrapping
                        breaks (UAX-14 BK class — ICU LineSegmenter
                        produces a hard break opportunity) and U+000C
                        FORM FEED for page breaks (same UAX-14 BK
                        class; the paginator inspects the cluster to
                        force a page flush). Issue #871 — a column break
                        is a character of its own, or an edit would save
                        it as a line break; what else the element says
                        (`w:clear`) rides the source markup. */
                        let kind = BreakKind::of_br(&e);
                        if let Some(xml) = slice_fragment(xml, prev_pos, here) {
                            markup.run_element(run_text.len() as u32, kind.element(), xml, &ns);
                        }
                        run_text.push(kind.character());
                    }
                    /* Issue #719 — like text (#482), a note reference lives
                    only in a RUN (`CT_R`). One outside every run used to
                    queue an inline object whose U+FFFC the next `<w:r>`
                    cleared (or, between blocks, that landed on the next
                    paragraph), so a zero-edit save changed the text. */
                    b"w:footnoteReference" | b"w:endnoteReference" if in_run => {
                        /* Phase 8a / issue #80 — inject U+FFFC at the
                        run's current byte offset and queue the reference
                        inline object. The displayed number is derived at
                        layout time in document order
                        (`DocumentTree::note_markers`); only the OOXML
                        `w:id` and the custom-mark flag are stored. */
                        if let Some(id) = attr_val(&e, b"w:id").and_then(|v| v.trim().parse().ok())
                        {
                            let custom_mark_follows = attr_val(&e, b"w:customMarkFollows")
                                .is_some_and(|v| {
                                    !matches!(
                                        v.trim().to_ascii_lowercase().as_str(),
                                        "false" | "0" | "off"
                                    )
                                });
                            let at = (para_text.len() + run_text.len()) as u32;
                            run_text.push('\u{FFFC}');
                            let kind = if name.as_ref() == b"w:footnoteReference" {
                                engine::InlineKind::FootnoteRef {
                                    id,
                                    custom_mark_follows,
                                }
                            } else {
                                engine::InlineKind::EndnoteRef {
                                    id,
                                    custom_mark_follows,
                                }
                            };
                            para_inline_objects.push(engine::InlineObject {
                                at,
                                kind,
                                anchor: None,
                                source_xml: None,
                                drawing: None,
                                look: None,
                            });
                        }
                    }
                    b"w:footnoteRef" | b"w:endnoteRef" if in_run => {
                        /* Issue #80 — the self-mark at the head of a note
                        body (only ever seen while parsing a note story).
                        Anchored like a reference so the body paints its
                        own number and a regenerated body re-emits the
                        element. */
                        let at = (para_text.len() + run_text.len()) as u32;
                        run_text.push('\u{FFFC}');
                        let kind = if name.as_ref() == b"w:footnoteRef" {
                            engine::NoteKind::Footnote
                        } else {
                            engine::NoteKind::Endnote
                        };
                        para_inline_objects.push(engine::InlineObject {
                            at,
                            kind: engine::InlineKind::NoteSelfRef { kind },
                            anchor: None,
                            source_xml: None,
                            drawing: None,
                            look: None,
                        });
                    }
                    b"w:bookmarkStart" if in_tbl == 0 && p_start_byte.is_some() => {
                        let raw_id = attr_val(&e, b"w:id");
                        let toc = attr_val(&e, b"w:name")
                            .filter(|name| engine::toc::is_toc_bookmark(name));
                        if let Some(name) = toc {
                            /* Modeled (issue #81): the writer re-emits the
                            start AND its end from `Paragraph::bookmarks`. */
                            if let Some(id) = &raw_id {
                                toc_ids.insert(id.clone(), name.clone());
                            }
                            /* Issue #384 — and its start keeps its source
                            position as a verified marker. */
                            if !in_run
                                && !in_ppr
                                && let Some(frag) =
                                    slice_fragment(xml, prev_pos, reader.buffer_position() as usize)
                            {
                                markup.toc_bookmark_marker(
                                    para_text.len() as u32,
                                    frag,
                                    name.clone(),
                                    &ns,
                                );
                            }
                            if !para_bookmarks.iter().any(|b| b.name == name) {
                                para_bookmarks.push(engine::Bookmark {
                                    name,
                                    id: raw_id.and_then(|v| v.trim().parse().ok()),
                                });
                            }
                        } else if !in_run
                            && !in_ppr
                            && let Some(frag) =
                                slice_fragment(xml, prev_pos, reader.buffer_position() as usize)
                        {
                            /* Issues #199 / #106 — any other bookmark rides
                            the regenerated paragraph as a marker. */
                            markup.marker(para_text.len() as u32, frag, &ns);
                        }
                    }
                    b"w:commentRangeStart" => {
                        let id: Option<u32> = attr_val(&e, b"w:id").and_then(|v| v.parse().ok());
                        if let Some(id) = id {
                            comment_events.push(CommentEvent {
                                kind: engine::CommentAnchorKind::RangeStart,
                                id,
                                pos: engine::LogicalPos {
                                    path: engine::BlockPath::top(out_blocks.len() as u32),
                                    offset: (para_text.len() + run_text.len()) as u32,
                                },
                            });
                        }
                        /* Issue #120 — between two blocks the marker is
                        body markup the writer never regenerates. */
                        if at_block_level {
                            let end = reader.buffer_position() as usize;
                            if let Some(frag) = slice_fragment(xml, prev_pos, end) {
                                envelopes.push_verbatim(frag);
                            }
                        } else if let Some(id) = id
                            && !in_run
                            && !in_ppr
                            && let Some(frag) =
                                slice_fragment(xml, prev_pos, reader.buffer_position() as usize)
                        {
                            /* Issue #243 — inside a paragraph: a comment-
                            anchor marker, verified against the tree. */
                            markup.comment_marker(
                                (para_text.len() + run_text.len()) as u32,
                                frag,
                                engine::CommentAnchor {
                                    kind: engine::CommentAnchorKind::RangeStart,
                                    id,
                                },
                                &ns,
                            );
                        }
                    }
                    b"w:commentRangeEnd" => {
                        let raw_id: Option<u32> =
                            attr_val(&e, b"w:id").and_then(|v| v.parse().ok());
                        if !at_block_level
                            && let Some(id) = raw_id
                            && !in_run
                            && !in_ppr
                            && let Some(frag) =
                                slice_fragment(xml, prev_pos, reader.buffer_position() as usize)
                        {
                            /* Issue #243 — see `w:commentRangeStart`. */
                            markup.comment_marker(
                                (para_text.len() + run_text.len()) as u32,
                                frag,
                                engine::CommentAnchor {
                                    kind: engine::CommentAnchorKind::RangeEnd,
                                    id,
                                },
                                &ns,
                            );
                        }
                        if let Some(id) = raw_id {
                            comment_events.push(CommentEvent {
                                kind: engine::CommentAnchorKind::RangeEnd,
                                id,
                                pos: engine::LogicalPos {
                                    path: engine::BlockPath::top(out_blocks.len() as u32),
                                    offset: (para_text.len() + run_text.len()) as u32,
                                },
                            });
                        }
                        if at_block_level {
                            let end = reader.buffer_position() as usize;
                            if let Some(frag) = slice_fragment(xml, prev_pos, end) {
                                envelopes.push_verbatim(frag);
                            }
                        }
                    }
                    b"w:commentReference" => {
                        /* The reference marker itself is invisible in the
                        canvas (the sidebar UI shows the comment). Issue
                        #243 — its run rides a regenerated paragraph as a
                        comment-anchor marker. */
                        if in_run
                            && let Some(id) = attr_val(&e, b"w:id").and_then(|v| v.parse().ok())
                        {
                            markup.run_comment_reference(id);
                            comment_events.push(CommentEvent {
                                kind: engine::CommentAnchorKind::Reference,
                                id,
                                pos: engine::LogicalPos {
                                    path: engine::BlockPath::top(out_blocks.len() as u32),
                                    offset: (para_text.len() + run_text.len()) as u32,
                                },
                            });
                        }
                    }
                    /* Issue #358 — a field character outside every
                    paragraph (between blocks, before `<w:body>`) is not
                    modeled: #350's `</w:p>` close cannot reach a `begin`
                    that opened before the paragraph did, so it used to
                    hide the whole next paragraph. */
                    b"w:fldChar" if p_start_byte.is_none() => {
                        crate::error::warn(DocxWarning::StrayFieldChar {
                            kind: attr_val(&e, b"w:fldCharType").unwrap_or_default(),
                        });
                    }
                    b"w:fldChar" if field_cap.absorb(&e, field_stack.len()) => {
                        markup.run_keep_verbatim();
                    }
                    b"w:fldChar" => {
                        let depth_before = field_stack.len();
                        let fields_before = para_fields.len();
                        let here = (para_text.len() + run_text.len()) as u32;
                        let kind = attr_val(&e, b"w:fldCharType").unwrap_or_default();
                        let ending = (kind.trim() == "end")
                            .then(|| field_stack.last().cloned())
                            .flatten();
                        handle_fld_char(
                            &e,
                            &mut field_stack,
                            FieldCursor {
                                para_text: &para_text,
                                run_text: &mut run_text,
                                block_idx: out_blocks.len(),
                                in_table: in_tbl > 0,
                            },
                            &mut para_fields,
                            &mut out_blocks,
                        );
                        /* Issue #244 — a zero-result field (legacy form
                        field) is kept whole as a content marker. */
                        track_field_span(
                            &e,
                            &mut markup,
                            FieldSpanCtx {
                                depth_before,
                                stack: &field_stack,
                                here,
                                run_text_empty: run_text.is_empty(),
                                modeled: para_fields.len() != fields_before,
                            },
                        );
                        /* Issue #246 — the field's source form. */
                        let clean_run = (in_run && run_text.is_empty()).then_some(run_start_byte);
                        match kind.trim() {
                            "begin" if field_stack.len() > depth_before => {
                                field_sources.begin(
                                    &mut field_stack,
                                    clean_run.filter(|_| p_start_byte.is_some()),
                                    here,
                                    markup.markers_len(),
                                );
                            }
                            "separate" => {
                                field_sources.separate(
                                    &mut field_stack,
                                    here,
                                    run_text.len(),
                                    markup.markers_len(),
                                );
                            }
                            "end" => {
                                let local = (para_fields.len() == fields_before + 1
                                    && para_fields.last().is_some_and(|f| f.is_local()))
                                .then(|| para_fields.len() - 1);
                                /* Issue #384 — a TOC's source form. */
                                field_sources.span_end(
                                    ending.as_ref(),
                                    &mut para_fields,
                                    fields_before,
                                    &mut out_blocks,
                                    xml,
                                    &ns,
                                    &mut markup,
                                    clean_run,
                                );
                                field_sources.end(
                                    ending,
                                    &mut para_fields,
                                    local,
                                    xml,
                                    &ns,
                                    &mut markup,
                                    clean_run,
                                );
                            }
                            _ => {}
                        }
                    }
                    b"w:rPr" if in_ppr && !in_run => {
                        /* Issue #84 — an empty paragraph-mark `<w:rPr/>`
                        still rides the bag (byte-stable regeneration). */
                        let end = reader.buffer_position() as usize;
                        if let Some(frag) = slice_fragment(xml, prev_pos, end) {
                            if bound_by_root(&frag, &ns) {
                                para_mark_style = Some(Box::default());
                            }
                            stash(&mut direct_ppr.grab_bag, frag, &ns);
                        }
                    }
                    b"w:sectPrChange" if in_sect_pr => {
                        cur_sect.change = Some(section_change(&e, &[], default_page_geometry));
                    }
                    n if in_sect_pr => cur_sect.apply(n, &e),
                    n if in_run && in_rpr && !rpr_child_is_modeled(n) => {
                        /* Issue #84 — unmodeled `<w:rPr>` leaf child
                        (`<w:lang>`, `<w:fitText>`, `<w:eastAsianLayout>`,
                        `<w14:glow>`, …) → the run's grab bag, verbatim. */
                        let end = reader.buffer_position() as usize;
                        if let Some(frag) = slice_fragment(xml, prev_pos, end) {
                            /* Issue #295 — an empty tracked formatting
                            change (no recorded rPr) is modeled too. */
                            if n == b"w:rPrChange" {
                                run_format_change =
                                    Some(crate::parts::format_change::format_change_revision(
                                        &e, &frag, &ns,
                                    ));
                            }
                            if rpr_child_is_read(n) {
                                apply_rpr(n, &e, &mut direct_rpr);
                            }
                            stash(&mut direct_rpr.grab_bag, frag, &ns);
                        }
                    }
                    n if in_run && in_rpr => apply_rpr(n, &e, &mut direct_rpr),
                    /* Audit gap A.M4 — `<w:pBdr>` per-edge children. */
                    /* Issue #352 — `accept` takes (and records) the logical
                    `start` / `end` edges; every other edge falls through. */
                    n if in_ppr && in_pbdr && pbdr_logical.accept(n, &e) => {}
                    n if in_ppr && in_pbdr => apply_pbdr_edge(n, &e, &mut direct_ppr),
                    /* Audit gap A.M3 — `<w:tabs>` per-stop children. */
                    n if in_ppr && in_tabs && n == b"w:tab" => {
                        tab_list.tab(&e, &mut direct_ppr.tab_stops);
                    }
                    n if in_ppr
                        && !in_rpr
                        && !in_num_pr
                        && !in_pbdr
                        && !in_tabs
                        && !ppr_child_is_modeled(n) =>
                    {
                        /* Issue #84 — unmodeled `<w:pPr>` leaf child
                        (`<w:framePr>`, `<w:cnfStyle>`, `<w:widowControl>`,
                        `<w:outlineLvl>`, …) → the paragraph's grab bag. */
                        /* The writer's source stays the bag; a switch the
                        model reads joins the direct properties too. */
                        if ppr_child_is_read_only(n) {
                            apply_ppr(n, &e, &mut direct_ppr);
                        }
                        let end = reader.buffer_position() as usize;
                        if let Some(frag) = slice_fragment(xml, prev_pos, end) {
                            stash(&mut direct_ppr.grab_bag, frag, &ns);
                        }
                    }
                    n if in_ppr && !in_rpr && !in_num_pr && !in_pbdr && !in_tabs => {
                        apply_ppr(n, &e, &mut direct_ppr);
                    }
                    _ => {}
                }
            }
            /* Issue #350 — field code (an instruction part, a nested
            field's result inside one) is never visible text; its runs
            ride the source markup / the field's source prologue. */
            Event::Text(_) | Event::CData(_)
                if (in_text_elt || in_del_text_elt)
                    && in_tbl == 0
                    && field_code_hidden(&field_stack, &field_cap) => {}
            Event::Text(t) if (in_text_elt || in_del_text_elt) && in_tbl == 0 => {
                push_run_text(&t.unescape()?, &mut run_text);
            }
            Event::CData(t) if (in_text_elt || in_del_text_elt) && in_tbl == 0 => {
                push_run_text(&String::from_utf8_lossy(&t), &mut run_text);
            }
            Event::Text(t)
                if in_block_container
                    && p_start_byte.is_none()
                    && in_tbl == 0
                    && !in_sect_pr
                    && tail_start.is_none()
                    && t.iter().all(u8::is_ascii_whitespace) =>
            {
                /* Issue #120 — character data between two blocks: the
                whitespace of a pretty-printed part. Anything else there
                is not schema-valid and is dropped as before. */
                let end = reader.buffer_position() as usize;
                if let Some(frag) = slice_fragment(xml, prev_pos, end) {
                    envelopes.push_verbatim(frag);
                }
            }
            Event::Comment(_) | Event::PI(_) | Event::CData(_)
                if in_block_container
                    && p_start_byte.is_none()
                    && in_tbl == 0
                    && !in_sect_pr
                    && tail_start.is_none() =>
            {
                /* Issue #120 — an XML comment / processing instruction
                between two blocks rides the following block verbatim. */
                let end = reader.buffer_position() as usize;
                if let Some(frag) = slice_fragment(xml, prev_pos, end) {
                    envelopes.push_verbatim(frag);
                }
            }
            Event::Text(t)
                if p_start_byte.is_some()
                    && in_tbl == 0
                    && !in_run
                    && !in_ppr
                    && t.iter().all(u8::is_ascii_whitespace) =>
            {
                /* Issues #199 / #106 — pretty-print whitespace between
                paragraph children rides a regenerated paragraph. */
                let end = reader.buffer_position() as usize;
                if let Some(frag) = slice_fragment(xml, prev_pos, end) {
                    markup.whitespace(para_text.len() as u32, frag);
                }
            }
            /* Issue #290 — a comment between two runs, and the text of an
            element the walk does not know. */
            Event::Comment(_) | Event::PI(_)
                if p_start_byte.is_some() && in_tbl == 0 && !in_run && !in_ppr =>
            {
                let end = reader.buffer_position() as usize;
                if let Some(frag) = slice_fragment(xml, prev_pos, end) {
                    markup.marker(para_text.len() as u32, frag, &ns);
                }
            }
            Event::Text(_) | Event::CData(_)
                if p_start_byte.is_some()
                    && in_tbl == 0
                    && !in_run
                    && !in_ppr
                    && !inline_wrappers.is_empty() =>
            {
                let end = reader.buffer_position() as usize;
                if let Some(frag) = slice_fragment(xml, prev_pos, end) {
                    markup.marker(para_text.len() as u32, frag, &ns);
                }
            }
            Event::Text(t)
                if p_start_byte.is_some()
                    && in_tbl == 0
                    && in_run
                    && !in_rpr
                    && !in_instr_text
                    && t.iter().all(u8::is_ascii_whitespace) =>
            {
                /* Issue #245 — pretty-print whitespace between a run's
                children rides the source run. */
                let end = reader.buffer_position() as usize;
                if let Some(frag) = xml.get(prev_pos..end) {
                    markup.run_whitespace(frag);
                }
            }
            Event::Text(t) if in_instr_text && in_tbl == 0 => {
                /* `<w:instrText>` content accumulates onto the innermost
                open field's instruction buffer. The text may straddle
                multiple `<w:r><w:instrText>` runs — accumulating across
                runs is exactly the point of the stack-based state
                machine, otherwise a `PAGE \* MERGEFORMAT` split across
                `PAGE` and ` \* MERGEFORMAT` runs would lose its switch. */
                if field_cap.overflow.get() == 0
                    && let Some(top) = field_stack.last_mut()
                {
                    top.instruction.push_str(&t.unescape()?);
                }
            }
            Event::End(e) => {
                let name = e.name();
                /* Match the outermost `</w:tbl>` first — bring `in_tbl`
                back to 0 and flush a `Block::Table` with captured source
                bytes. Nested table closes just decrement the depth. */
                if name.as_ref() == b"w:tbl" {
                    if in_tbl > 0 {
                        in_tbl -= 1;
                        if in_tbl == 0 {
                            let tbl_end_byte = reader.buffer_position() as usize;
                            let tbl_start = tbl_start_byte.take();
                            let source_xml = tbl_start
                                .and_then(|s| slice_element(xml, s, tbl_end_byte, b"w:tbl"));
                            /* Phase 5 PR 2 — full row/cell parse via
                            `parts::table::parse_table_bytes`. Source bytes
                            still ride the passthrough so the writer is
                            byte-stable for unedited tables. */
                            /* Audit gap A.M18 — thread the resolver into
                            cell parsing so cell paragraphs pick up the
                            doc-defaults + pStyle cascade. Without this,
                            cells silently drop list bindings + paragraph
                            styles, breaking visual fidelity on numbered
                            tables. */
                            /* Issue #284 — the cells' comment anchors, with
                            their full paths, in document order. */
                            let path = vec![engine::PathStep::Block(out_blocks.len() as u32)];
                            let open = std::mem::take(moves);
                            let mut sink = crate::parts::table::CommentSink::rooted(path, open);
                            /* Issue #564 — a block the table walk meets where
                            no block may stand refuses the part like the body
                            walk's own (`opaque_unless_refused`: every other table
                            walk error keeps the table opaque). */
                            let parsed = match (source_xml.as_deref(), tbl_start) {
                                (Some(b), Some(at)) => crate::error::opaque_unless_refused(
                                    parse_table_bytes_with_events(
                                        b, resolver, &ns, at, warnings, &mut sink,
                                    ),
                                )?
                                .inspect(|_| comment_events.append(&mut sink.events))
                                .unwrap_or_default(),
                                _ => Default::default(),
                            };
                            *moves = sink.moves;
                            out_blocks.push(Block::Table(
                                parsed.into_table(source_xml, envelopes.take_before()),
                            ));
                            envelopes.note_block_end(tbl_end_byte);
                        }
                    }
                    prev_pos = reader.buffer_position() as usize;
                    buf.clear();
                    continue;
                }
                if in_tbl > 0 {
                    prev_pos = reader.buffer_position() as usize;
                    buf.clear();
                    continue;
                }
                if in_run && !in_rpr && name.as_ref() != b"w:r" {
                    markup.run_child_end();
                }
                match name.as_ref() {
                    /* Issues #120 / #290 — a block-level container closes:
                    its envelope lands on its first / last inner block (or,
                    with no inner block, rides whole as one verbatim
                    fragment). A run-level `</w:sdt>` (inside a paragraph)
                    never gets here — `p_start_byte` is set. */
                    n if p_start_byte.is_none()
                        && !in_sect_pr
                        && !in_run
                        && wrappers.last().is_some_and(|w| w == n) =>
                    {
                        wrappers.pop();
                        let end = reader.buffer_position() as usize;
                        envelopes.close_container(xml, end, &mut out_blocks);
                    }
                    /* Issue #245 — the run-level content control's content
                    and element close. */
                    b"w:sdtContent" if p_start_byte.is_some() && !in_run => {
                        markup.sdt_content_end(prev_pos);
                    }
                    /* Issue #351 — the taken branch / the tracked
                    `mc:AlternateContent` close. */
                    b"mc:Choice" | b"mc:Fallback"
                        if !in_run && alt_stack.last().is_some_and(|f| f.in_branch) =>
                    {
                        if let Some(frame) = alt_stack.last_mut() {
                            frame.in_branch = false;
                            if frame.level == AltLevel::Paragraph {
                                markup.sdt_content_end(prev_pos);
                            }
                        }
                    }
                    b"mc:AlternateContent"
                        if !in_run && alt_stack.last().is_some_and(|f| !f.in_branch) =>
                    {
                        let end = reader.buffer_position() as usize;
                        match alt_stack.pop().map(|f| f.level) {
                            Some(AltLevel::Paragraph) => {
                                markup.sdt_end(xml, end, para_text.len() as u32, &ns);
                            }
                            Some(AltLevel::Block) => {
                                envelopes.close_container(xml, end, &mut out_blocks);
                            }
                            None => {}
                        }
                    }
                    b"w:sdt" if p_start_byte.is_some() && !in_run => {
                        markup.sdt_end(
                            xml,
                            reader.buffer_position() as usize,
                            para_text.len() as u32,
                            &ns,
                        );
                    }
                    n if p_start_byte.is_some()
                        && !in_run
                        && !in_ppr
                        && inline_wrappers.last().is_some_and(|w| w == n) =>
                    {
                        inline_wrappers.pop();
                        let end = reader.buffer_position() as usize;
                        markup.sdt_content_end(prev_pos);
                        markup.sdt_end(xml, end, para_text.len() as u32, &ns);
                    }
                    /* Issues #272 / #384 — the in-paragraph wrapper's close. */
                    b"w:smartTag" | b"w:customXml"
                        if p_start_byte.is_some() && !in_run && !in_ppr =>
                    {
                        markup.sdt_content_end(prev_pos);
                        markup.sdt_end(
                            xml,
                            reader.buffer_position() as usize,
                            para_text.len() as u32,
                            &ns,
                        );
                    }
                    n @ (b"w:t" | b"w:delText") => {
                        if n == b"w:t" {
                            in_text_elt = false;
                        } else {
                            in_del_text_elt = false;
                        }
                        if in_run && !field_code_hidden(&field_stack, &field_cap) {
                            let end = reader.buffer_position() as usize;
                            markup.run_text_end(xml, end, &run_text, &ns);
                        }
                    }
                    b"w:instrText" | b"w:delInstrText" => in_instr_text = false,
                    b"w:ins" | b"w:del" | b"w:moveFrom" | b"w:moveTo" => {
                        if let Some(open) = revision_stack.pop() {
                            let end = (para_text.len() + run_text.len()) as u32;
                            markup.wrapper_close(end > open.start);
                            if end > open.start {
                                para_revisions.push(engine::Revision {
                                    start: open.start,
                                    end,
                                    kind: open.kind,
                                    author: open.author,
                                    date: open.date,
                                    id: open.id,
                                    prev_attrs: None,
                                    move_name: open.move_name,
                                });
                            }
                        }
                    }
                    b"w:rPr" => {
                        in_rpr = false;
                        if in_run {
                            markup.run_rpr_end(xml, reader.buffer_position() as usize, &ns);
                        }
                    }
                    b"w:pPr" => {
                        if in_ppr && !in_run && p_start_byte.is_some() {
                            markup.close_ppr(xml, reader.buffer_position() as usize, &ns);
                        }
                        in_ppr = false;
                    }
                    b"w:numPr" => in_num_pr = false,
                    b"w:pBdr" => in_pbdr = false,
                    b"w:tabs" => {
                        in_tabs = false;
                        tab_list.end();
                    }
                    /* Issue #112 / #120 — the block container closes: pending
                    markers attach after the last block; for `<w:body>` the
                    tail (`</w:body>` … EOF, or from just after the trailing
                    sectPr) completes the document envelope. */
                    b"w:body" | b"w:hdr" | b"w:ftr" | b"w:footnote" | b"w:endnote"
                    | b"w:comment"
                        if in_block_container && p_start_byte.is_none() && !in_sect_pr =>
                    {
                        envelopes.finish(&mut out_blocks);
                        if name.as_ref() == b"w:body" && root_is_document {
                            let start = tail_start.take().unwrap_or(prev_pos);
                            if start <= xml.len() && valid_document_tail(&xml[start..]) {
                                envelope.tail = xml[start..].to_vec();
                            }
                        }
                        in_block_container = false;
                    }
                    b"w:fldSimple" => {
                        /* Issue #43 — seal the compact field. A result-
                        less or instruction-less fldSimple leaves no
                        anchor to re-evaluate: no field (matches the
                        fldChar machine's guards). */
                        if let Some(field) = fld_simple_stack.pop() {
                            let SimpleField {
                                instruction: instr,
                                start,
                                tag,
                                locked,
                                whole,
                            } = field;
                            let instr = instr.trim().to_string();
                            if (para_text.len() + run_text.len()) as u32 == start
                                && !locked
                                && needs_no_result(&instr)
                            {
                                para_text.push_str(PAGE_NUMBER);
                            }
                            let end = (para_text.len() + run_text.len()) as u32;
                            let toc = in_tbl == 0 && is_toc(&instr);
                            markup.wrapper_close(toc || end > start && !instr.is_empty());
                            /* One that shows nothing keeps its element, as
                            a field of the long form does (issue #244). */
                            if end == start && !toc {
                                let to = reader.buffer_position() as usize;
                                markup.keep_whole(whole, xml, to, end, &ns);
                            }
                            if toc {
                                push_toc(&mut para_fields, start, end, instr, locked);
                            } else if end > start && !instr.is_empty() {
                                /* Issue #246 — remember the simple form. */
                                let close = xml
                                    .get(prev_pos..reader.buffer_position() as usize)
                                    .map(<[u8]>::to_vec);
                                let source = tag.zip(close).map(|(open, close)| {
                                    Box::new(engine::FieldSource {
                                        instruction: instr.clone(),
                                        open,
                                        close,
                                        locked,
                                        by_hand: false,
                                    })
                                });
                                let source =
                                    source.or_else(|| engine::FieldSource::of_lock(locked));
                                para_fields.push(engine::Field {
                                    start,
                                    end,
                                    instruction: instr,
                                    span: None,
                                    source,
                                });
                            }
                        }
                    }
                    b"w:hyperlink" => {
                        if let Some((target, start, attrs)) = hyperlink_stack.pop() {
                            let end = (para_text.len() + run_text.len()) as u32;
                            markup.wrapper_close(end > start && !target.is_empty());
                            if end > start && !target.is_empty() {
                                para_hyperlinks.push(engine::Hyperlink {
                                    start,
                                    end,
                                    target,
                                    attrs,
                                    ..Default::default()
                                });
                            }
                        }
                    }
                    /* Issue #357 — the wrapper's end pops its control. */
                    b"w:dir" | b"w:bdo" if bidi_wrappers_open > 0 && !in_run => {
                        para_text.push(engine::run_content::POP_DIRECTIONAL);
                        bidi_wrappers_open -= 1;
                    }
                    b"w:footnotePr" | b"w:endnotePr" if in_sect_pr => {
                        /* Issue #80 — close the note-props scope. */
                        cur_sect.note_pr_scope = None;
                    }
                    b"w:pgBorders" if in_sect_pr => {
                        /* Issue #328 — close the page-border scope. */
                        cur_sect.in_pg_borders = false;
                    }
                    b"w:sectPr" => {
                        /* Inline (inside a paragraph's `<w:pPr>`) → stash for
                        the matching `</w:p>` end. Body-level (the sectPr that
                        lives directly under `<w:body>`, after every
                        paragraph) → finalize a section covering everything
                        from `sect_start_block` to the current block count. */
                        in_sect_pr = false;
                        let mut taken = std::mem::take(&mut cur_sect);
                        /* Issue #112 — the element's own bytes ride the
                        section for the writer's verified passthrough. */
                        let end_byte = reader.buffer_position() as usize;
                        taken.source_xml = sect_pr_start
                            .take()
                            .and_then(|s| slice_element(xml, s, end_byte, b"w:sectPr"));
                        if in_ppr {
                            pending_paragraph_sect = Some(taken);
                        } else {
                            let end = out_blocks.len() as u32;
                            if end > sect_start_block {
                                out_sections.push(taken.into_section(
                                    sect_start_block,
                                    end,
                                    default_page_geometry,
                                ));
                                sect_start_block = end;
                                paragraph_ended_section = false;
                            } else {
                                trailing_sect_without_blocks = Some(taken);
                            }
                            if in_block_container {
                                tail_start = Some(end_byte);
                            }
                        }
                    }
                    /* Issue #450 — the parts of a phonetic guide end, and
                    the run that was the guide's. */
                    b"w:rubyBase" if rubies.last() == Some(&ruby::Open::Alone) && !in_run => {
                        markup.sdt_content_end(prev_pos);
                    }
                    b"w:ruby" if !rubies.is_empty() => match rubies.last_mut() {
                        Some(guide @ ruby::Open::Alone) if !in_run => {
                            *guide = ruby::Open::AloneEnded;
                        }
                        _ => {
                            rubies.pop();
                        }
                    },
                    b"w:r" if !in_run && rubies.last() == Some(&ruby::Open::AloneEnded) => {
                        rubies.pop();
                        let end = reader.buffer_position() as usize;
                        markup.sdt_end(xml, end, para_text.len() as u32, &ns);
                    }
                    b"w:r" if matches!(rubies.last(), Some(ruby::Open::Beside { runs }) if *runs > 0) => {
                        if let Some(ruby::Open::Beside { runs }) = rubies.last_mut() {
                            *runs -= 1;
                        }
                    }
                    b"w:r" => {
                        /* Issue #719 — a run with content and no open
                        paragraph (see `misplaced_run`). */
                        if p_start_byte.is_none() && !run_text.is_empty() {
                            return Err(misplaced_run(run_start_byte, in_sect_pr));
                        }
                        /* One without content: markup between two blocks. */
                        if p_start_byte.is_none()
                            && in_block_container
                            && !in_sect_pr
                            && let Some(frag) = slice_fragment(
                                xml,
                                run_start_byte,
                                reader.buffer_position() as usize,
                            )
                        {
                            envelopes.push_verbatim(frag);
                        }
                        in_run = false;
                        let run_text_len = run_text.len();
                        let mut run_closed = |markup: &MarkupCapture, end| {
                            field_sources.run_closed(
                                &mut field_stack,
                                &mut para_fields,
                                xml,
                                end,
                                run_text_len,
                                markup.markers_len(),
                                &ns,
                            );
                        };
                        let start = para_text.len() as u32;
                        para_text.push_str(&run_text);
                        let end = para_text.len() as u32;
                        /* Issue #59 — clear immediately, not deferred to the
                        next `<w:r>` Start (`run_text.clear()` above). Every
                        paragraph-level wrapper that opens/closes AROUND
                        runs rather than inside one — `<w:hyperlink>`,
                        `<w:ins>`/`<w:del>`, `<w:commentRangeStart>`/`End` —
                        reads `para_text.len() + run_text.len()` at a moment
                        when no run is open, expecting that sum to equal
                        `para_text.len()` alone. Leaving the just-flushed
                        text sitting in `run_text` until the NEXT run's
                        Start event shifted every one of those byte ranges
                        by the length of whichever run most recently closed. */
                        run_text.clear();
                        if start == end {
                            /* Issues #199 / #106 — a text-less run with only
                            unmodeled content survives as a marker. */
                            let run_end = reader.buffer_position() as usize;
                            let whole_field = markup.close_textless_run(xml, run_end, start, &ns);
                            run_closed(&markup, run_end);
                            if whole_field
                                && let Some((field, source)) = markup.take_form_field(start)
                            {
                                let mut style =
                                    SpanStyle::default().merged_with(direct_rpr.clone());
                                style.char_style = r_style_id.clone();
                                push_form_field(
                                    (field, source),
                                    (style, run_format_change.take()),
                                    &mut para_text,
                                    &mut para_inline_objects,
                                    &mut spans,
                                    &mut para_revisions,
                                );
                            }
                            /* Issue #120 — keep `prev_pos` current (the
                            loop's tail is skipped): the next event may be
                            a captured element whose slice starts here. */
                            prev_pos = reader.buffer_position() as usize;
                            buf.clear();
                            continue;
                        }
                        /* Issues #29 / #801 — spans carry only what the
                        STYLE TABLE cannot re-derive: the run's direct rPr
                        and the id of the character style it names. The
                        docDefaults, pStyle-chain and rStyle-chain <w:rPr>
                        are NOT baked here — the engine folds them at
                        span-materialize time (`StyleCascade::text_style`),
                        which is what lets ModifyStyle re-format loaded
                        documents and stops dirty-paragraph saves from
                        writing style-derived props as direct formatting.
                        Final precedence: defaults → pStyle chain → rStyle →
                        direct. Issue #369 — the paragraph mark's
                        `<w:pPr><w:rPr>` is NOT in this cascade: Word formats
                        only the pilcrow with it (`Paragraph::mark_style`). */
                        let mut style = SpanStyle::default().merged_with(direct_rpr.clone());
                        style.char_style = r_style_id.clone();
                        markup.close_text_run(
                            start,
                            end,
                            &style,
                            &para_text[start as usize..end as usize],
                        );
                        run_closed(&markup, reader.buffer_position() as usize);
                        /* Issue #295 — the run's tracked formatting change
                        covers the run's text. */
                        if let Some(change) = run_format_change.take() {
                            para_revisions.push(engine::Revision {
                                start,
                                end,
                                ..change
                            });
                        }
                        if style != SpanStyle::default() {
                            match spans.last_mut() {
                                Some(last) if last.end == start && last.style == style => {
                                    last.end = end;
                                }
                                _ => spans.push(StyleRun { start, end, style }),
                            }
                        }
                    }
                    b"w:p" => {
                        /* Issue #351 — an `mc:AlternateContent` never spans
                        a paragraph end. */
                        alt_stack.retain(|f| f.level != AltLevel::Paragraph);
                        rubies.clear();
                        /* Issue #350 — unbalanced field code ends here. */
                        close_open_field_code(
                            &mut field_stack,
                            &field_cap,
                            &mut markup,
                            xml,
                            prev_pos,
                            &ns,
                        );
                        /* Read position after `</w:p>` — that's where the `>`
                        closes — gives us the end byte. */
                        let p_end_byte = reader.buffer_position() as usize;
                        let source_xml = p_start_byte
                            .take()
                            .and_then(|s| slice_element(xml, s, p_end_byte, b"w:p"));

                        /* Sprint 12 (#11) — preserve the direct `<w:pPr>`
                        and the `<w:pStyle>` reference on the Paragraph
                        so the live editor can re-resolve the cascade on
                        a future ApplyStyle. The resolver still consumes
                        the originals to produce the up-front resolved
                        view; we clone before consumption. */
                        let style_id_for_paragraph = p_style_id.clone();
                        /* Issues #352 / #395 — logical `<w:start>` /
                        `<w:end>` border edges join the direct pPr by its
                        OWN direction; the cascade turns them to the side
                        the RESOLVED direction names. */
                        std::mem::take(&mut pbdr_logical).fold_into(&mut direct_ppr);
                        /* The paragraph's OWN `<w:numPr>`, each half as
                        spelled (issue #651): a missing one comes from the
                        style chain — `<w:ilvl>` alone moves within the
                        style's list. Issue #630 — it joins the direct pPr,
                        so the engine tells the paragraph's own `<w:numPr>`
                        from one its style gives (a restyle keeps it; the
                        writer spells only it). */
                        let own = NumPr {
                            num_id: list_num_id.take(),
                            ilvl: list_ilvl.take(),
                        };
                        direct_ppr.list_item = (own != NumPr::default()).then_some(own);
                        let direct_list_item = direct_ppr.list_item;
                        let direct_overrides_for_paragraph = direct_ppr.clone();
                        /* Paragraph cascade: bake direct_ppr on top of doc
                        defaults + pStyle chain. */
                        let (props, _) = resolver.resolve_paragraph(
                            p_style_id.take().as_deref(),
                            std::mem::take(&mut direct_ppr),
                        );
                        /* Audit gap A.M17 / issue #630 — the list the
                        paragraph is in: its own numPr, else its style
                        cascade's (the cascade folded by
                        `resolve_paragraph` above — direct wins), `numId`
                        0 being none. The ONE rule the engine's cascade
                        applies too (`ParaProperties::list_binding`). */
                        let list_item = props.list_binding();
                        /* The recorded pPr bytes spell the DIRECT binding
                        (what the writer verifies them against). */
                        let mut source_markup = markup.finish(
                            para_text.len() as u32,
                            &props,
                            &direct_overrides_for_paragraph,
                            &style_id_for_paragraph,
                            direct_list_item,
                        );
                        /* Issue #1312 — the mark stands at the end of its
                        line and went with it: in the range that is open there
                        (Word opens one behind the `<w:pPr>`), else in that of
                        the text in front of it (LibreOffice closes it before
                        the `</w:p>`). */
                        for mark in &mut para_mark_revisions {
                            let end = para_text.len() as u32;
                            let beside =
                                |r: &&engine::Revision| r.kind == mark.kind && r.end == end;
                            mark.move_name = moves.name(mark.kind).or_else(|| {
                                let text = para_revisions.iter().rev().find(beside);
                                text.and_then(|r| r.move_name.clone())
                            });
                        }
                        /* Issues #262 / #303 — the recorded pPr bytes carry
                        the mark revisions: verified against them on write. */
                        if let Some(sp) = source_markup.as_deref_mut().and_then(|m| m.ppr.as_mut())
                        {
                            sp.mark_revisions = para_mark_revisions.clone();
                        }
                        out_blocks.push(Block::Paragraph(Paragraph {
                            text: std::mem::take(&mut para_text),
                            spans: std::mem::take(&mut spans),
                            props,
                            list_item,
                            /* Resolver fills this in a second pass once the full
                            doc order is known (see `opc::archive::read_docx`). */
                            resolved_marker: None,
                            resolved_list_indent: None,
                            dirty: false,
                            source_xml,
                            inline_objects: std::mem::take(&mut para_inline_objects),
                            hyperlinks: std::mem::take(&mut para_hyperlinks),
                            revisions: std::mem::take(&mut para_revisions),
                            fields: std::mem::take(&mut para_fields),
                            style_id: style_id_for_paragraph,
                            direct_overrides: direct_overrides_for_paragraph,
                            /* Phase 3 (#40) — the range→marker conversion
                            happens in `from_blocks_with_sections`; the
                            parser keeps emitting range-stamped `Section`s
                            below. */
                            section_end: None,
                            bookmarks: std::mem::take(&mut para_bookmarks),
                            /* Issue #120 — the block-level markup pending
                            since the previous block (bookmarks, an sdt
                            opener, whitespace) attaches before this one. */
                            body_xml: envelopes.take_before(),
                            source_markup,
                            mark_revisions: std::mem::take(&mut para_mark_revisions),
                            changed: Vec::new(),
                            mark_style: para_mark_style.take(),
                        }));
                        envelopes.note_block_end(p_end_byte);
                        /* Phase 6 — inline `<w:sectPr>` ends the section at this
                        paragraph. Emit a `Section` covering everything since
                        the last break; the next paragraph starts a fresh
                        section. */
                        if let Some(sect) = pending_paragraph_sect.take() {
                            let end = out_blocks.len() as u32;
                            if end > sect_start_block {
                                out_sections.push(sect.into_section(
                                    sect_start_block,
                                    end,
                                    default_page_geometry,
                                ));
                                sect_start_block = end;
                                paragraph_ended_section = true;
                            }
                        }
                    }
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
        prev_pos = reader.buffer_position() as usize;
        buf.clear();
    }

    /* Issues #466 / #1177 — the fields whose `end` stands in another
    paragraph of the table cell, beyond the edge of a table, or nowhere. */
    for field in &field_stack {
        field.stays_code(&mut out_blocks);
    }

    /* Phase 6 — close out any unsectioned trailing blocks. A document with
    no `<w:sectPr>` at all (rare — the spec requires at least one, but the
    reader is lenient) lands here with `sect_start_block == 0` and the
    block count as the upper bound, producing one implicit section. A
    document whose final body-level sectPr already covered every block
    leaves `sect_start_block == out_blocks.len()`, so this branch is a
    no-op. */
    let total = out_blocks.len() as u32;
    if total > sect_start_block {
        out_sections.push(SectPrAccum::default().into_section(
            sect_start_block,
            total,
            default_page_geometry,
        ));
    }
    /* A part that never closed its block container (truncated input):
    attach what is still pending rather than losing it. */
    if in_block_container {
        envelopes.finish(&mut out_blocks);
    }

    let no_sections = out_sections.is_empty();
    let mut tree = DocumentTree::from_blocks_with_sections(out_blocks, out_sections);
    let empty_last_section = (total > 0 && total == sect_start_block && paragraph_ended_section)
        .then(|| {
            let last = trailing_sect_without_blocks.take().unwrap_or_default();
            let last = last.into_section(0, 0, default_page_geometry);
            Box::new(engine::SectionProps::from(&last))
        });
    if no_sections && let Some(acc) = trailing_sect_without_blocks {
        tree.body_section =
            engine::SectionProps::from(&acc.into_section(0, 0, default_page_geometry));
    }
    join_bodies(&mut tree, &joined_bodies);
    tree.comment_ranges = pair_comment_events(&comment_events).into();
    tree.stand_comments_in_paragraphs();
    /* Issue #112 — only a complete envelope (root tag, `<w:body>` tag and
    a validated tail) is worth re-emitting; anything less means the
    writer synthesizes the stock header + footer as before. */
    if envelope.is_captured() {
        /* Issue #860 — the page colour stands before the body. */
        tree.settings.page_color = crate::page_background::read_color(&envelope.root_to_body);
        tree.document_envelope = envelope.into();
    }
    Ok(Walked {
        tree,
        comments: comment_events,
        empty_last_section,
        open_fields: field_stack.len(),
    })
}

/// Issue #200 — a part with several `<w:body>` elements (one of Apache POI's
/// test files) reads as one body, which is what a save writes: `ends` says how
/// many blocks stood in front of each later one. Where a body ended with a
/// `<w:sectPr>`, its last paragraph carries it now, and is written anew. The
/// caller names the part.
fn join_bodies(tree: &mut DocumentTree, ends: &[usize]) {
    let mut from = 0;
    for &end in ends {
        let paragraph = |i: &usize| matches!(tree.blocks.get(*i), Some(Block::Paragraph(p)) if p.section_end.is_some());
        if let Some(at) = (from..end).rev().find(paragraph)
            && let Some(Block::Paragraph(p)) = tree.blocks.get(at)
        {
            let mut p = p.clone();
            p.source_xml = None;
            tree.blocks.set(at, Block::Paragraph(p));
        }
        from = end;
    }
    if !ends.is_empty() {
        crate::error::warn(DocxWarning::MalformedPart {
            part: String::new(),
            detail: format!("{} <w:body> elements, read as one", ends.len() + 1),
            repaired: true,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::styles::StyleTable;

    /// Issue #110 — a `word/document.xml` that starts with a UTF-8 BOM
    /// (docx4j / Apache POI output) must still capture each `<w:p>`'s
    /// EXACT source bytes. quick-xml strips the BOM from its input without
    /// counting it in `buffer_position()`; the capture offsets have to
    /// live in the same byte space as the slice they index.
    #[test]
    fn bom_prefixed_part_captures_exact_paragraph_bytes() {
        let body = r#"<?xml version="1.0" encoding="utf-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>first</w:t></w:r></w:p><w:p><w:r><w:t>second</w:t></w:r></w:p><w:tbl><w:tblGrid><w:gridCol w:w="2400"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:sectPr/></w:body></w:document>"#;
        let mut xml = b"\xEF\xBB\xBF".to_vec();
        xml.extend_from_slice(body.as_bytes());

        let table = StyleTable::default();
        let resolver = StyleResolver::new(&table);
        let tree = parse_document_xml(&xml, &resolver).expect("parse");

        let p0 = tree.blocks[0].as_paragraph().expect("paragraph 0");
        assert_eq!(p0.text, "first");
        assert_eq!(
            p0.source_xml.as_deref(),
            Some(b"<w:p><w:r><w:t>first</w:t></w:r></w:p>".as_slice()),
            "paragraph 0 source bytes must be the exact <w:p> element"
        );
        let p1 = tree.blocks[1].as_paragraph().expect("paragraph 1");
        assert_eq!(
            p1.source_xml.as_deref(),
            Some(b"<w:p><w:r><w:t>second</w:t></w:r></w:p>".as_slice()),
        );
        let t = tree.blocks[2].as_table().expect("table");
        let raw = t.source_xml.as_deref().expect("table source bytes");
        assert!(
            raw.starts_with(b"<w:tbl>"),
            "{:?}",
            String::from_utf8_lossy(raw)
        );
        assert!(
            raw.ends_with(b"</w:tbl>"),
            "{:?}",
            String::from_utf8_lossy(raw)
        );
        assert_eq!(t.rows.len(), 1, "table rows must still parse behind a BOM");
    }

    /* ---------------------------------------------------------------
    Issue #69 — `<wp:anchor>` floating pictures.
    --------------------------------------------------------------- */

    const DRAWING_ROOT: &str = concat!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" "#,
        r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" "#,
        r#"xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" "#,
        r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" "#,
        r#"xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" "#,
        r#"xmlns:wp14="http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing">"#,
    );

    /// The `<a:graphic>` picture body Word writes (compact, no whitespace).
    const PIC_GRAPHIC: &str = concat!(
        r#"<wp:cNvGraphicFramePr/><a:graphic>"#,
        r#"<a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
        r#"<pic:pic><pic:nvPicPr><pic:cNvPr id="0" name="Image"/><pic:cNvPicPr/></pic:nvPicPr>"#,
        r#"<pic:blipFill><a:blip r:embed="rId5"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>"#,
        r#"<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="457200"/></a:xfrm>"#,
        r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>"#,
        r#"</a:graphicData></a:graphic>"#,
    );

    fn parse_body(body: &str) -> DocumentTree {
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>{DRAWING_ROOT}<w:body>{body}<w:sectPr/></w:body></w:document>"
        );
        let table = StyleTable::default();
        let resolver = StyleResolver::new(&table);
        parse_document_xml(xml.as_bytes(), &resolver).expect("parse")
    }

    #[test]
    fn anchored_picture_parses_into_a_floating_inline_object() {
        let body = format!(
            concat!(
                r#"<w:p><w:r><w:t xml:space="preserve">float </w:t></w:r><w:r><w:drawing>"#,
                r#"<wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="0" "#,
                r#"relativeHeight="251659264" behindDoc="1" locked="0" layoutInCell="1" allowOverlap="1">"#,
                r#"<wp:simplePos x="0" y="0"/>"#,
                r#"<wp:positionH relativeFrom="margin"><wp:align>center</wp:align></wp:positionH>"#,
                r#"<wp:positionV relativeFrom="page"><wp:posOffset>1828800</wp:posOffset></wp:positionV>"#,
                r#"<wp:extent cx="914400" cy="457200"/><wp:effectExtent l="0" t="0" r="0" b="0"/>"#,
                r#"<wp:wrapSquare wrapText="bothSides"/>"#,
                r#"<wp:docPr id="7" name="Picture 7" descr="a float"/>"#,
                "{pic}",
                r#"</wp:anchor></w:drawing></w:r><w:r><w:t>here</w:t></w:r></w:p>"#,
            ),
            pic = PIC_GRAPHIC
        );
        let tree = parse_body(&body);
        let p = tree.blocks[0].as_paragraph().expect("paragraph");
        assert_eq!(
            p.text, "float \u{FFFC}here",
            "the anchor takes the same sentinel as an inline"
        );
        assert_eq!(p.inline_objects.len(), 1);
        let obj = &p.inline_objects[0];
        assert_eq!(obj.at, 6);
        match &obj.kind {
            engine::InlineKind::Image {
                rel_id,
                width_emu,
                height_emu,
                ..
            } => {
                assert_eq!(rel_id, "rId5");
                assert_eq!((*width_emu, *height_emu), (914_400, 457_200));
            }
            other => panic!("expected an image, got {other:?}"),
        }
        let a = obj.anchor.as_deref().expect("floating");
        assert!(a.behind_doc);
        assert!(!a.locked);
        assert!(a.layout_in_cell);
        assert!(a.allow_overlap);
        assert!(!a.simple_pos);
        assert!(!a.hidden);
        assert_eq!(a.relative_height, 251_659_264);
        assert_eq!((a.dist_left_emu, a.dist_right_emu), (114_300, 114_300));
        assert_eq!((a.dist_top_emu, a.dist_bottom_emu), (0, 0));
        assert_eq!(a.position_h.relative_from, engine::HRelativeFrom::Margin);
        assert_eq!(
            a.position_h.offset,
            engine::FloatOffset::Align(engine::FloatAlign::Center)
        );
        assert_eq!(a.position_v.relative_from, engine::VRelativeFrom::Page);
        assert_eq!(a.position_v.offset, engine::FloatOffset::Emu(1_828_800));
        assert_eq!(a.wrap, engine::WrapKind::Square);
        assert_eq!(
            a.wrap_xml.as_deref(),
            Some(r#"<wp:wrapSquare wrapText="bothSides"/>"#),
            "the wrap element rides verbatim"
        );
        assert_eq!(
            a.doc_pr_xml.as_deref(),
            Some(r#"<wp:docPr id="7" name="Picture 7" descr="a float"/>"#),
            "docPr rides verbatim (id / name / descr are not modeled)"
        );
    }

    #[test]
    fn anchored_picture_reads_percent_offsets_simple_pos_and_wrap_polygon() {
        let wrap = concat!(
            r#"<wp:wrapTight wrapText="bothSides"><wp:wrapPolygon edited="1">"#,
            r#"<wp:start x="0" y="0"/><wp:lineTo x="0" y="21600"/><wp:lineTo x="21600" y="21600"/>"#,
            r#"<wp:lineTo x="21600" y="0"/><wp:lineTo x="0" y="0"/></wp:wrapPolygon></wp:wrapTight>"#,
        );
        let doc_pr = r#"<wp:docPr id="2" name="P"><a:hlinkClick r:id="rId9"/></wp:docPr>"#;
        let body = format!(
            concat!(
                r#"<w:p><w:r><w:drawing>"#,
                r#"<wp:anchor distT="10" distB="20" distL="30" distR="40" simplePos="1" "#,
                r#"relativeHeight="3" behindDoc="0" locked="1" layoutInCell="0" hidden="1" allowOverlap="0">"#,
                r#"<wp:simplePos x="100" y="200"/>"#,
                r#"<wp:positionH relativeFrom="page"><wp14:pctPosHOffset>25000</wp14:pctPosHOffset></wp:positionH>"#,
                r#"<wp:positionV relativeFrom="line"><wp:align>bottom</wp:align></wp:positionV>"#,
                r#"<wp:extent cx="914400" cy="457200"/><wp:effectExtent l="0" t="0" r="0" b="0"/>"#,
                "{wrap}{doc_pr}{pic}",
                r#"</wp:anchor></w:drawing></w:r></w:p>"#,
            ),
            wrap = wrap,
            doc_pr = doc_pr,
            pic = PIC_GRAPHIC
        );
        let tree = parse_body(&body);
        let p = tree.blocks[0].as_paragraph().expect("paragraph");
        assert_eq!(p.text, "\u{FFFC}");
        let a = p.inline_objects[0].anchor.as_deref().expect("floating");
        assert!(a.simple_pos);
        assert_eq!((a.simple_pos_x_emu, a.simple_pos_y_emu), (100, 200));
        assert!(a.locked);
        assert!(!a.layout_in_cell);
        assert!(a.hidden);
        assert!(!a.allow_overlap);
        assert_eq!(a.relative_height, 3);
        assert_eq!(
            (
                a.dist_top_emu,
                a.dist_bottom_emu,
                a.dist_left_emu,
                a.dist_right_emu
            ),
            (10, 20, 30, 40)
        );
        assert_eq!(a.position_h.relative_from, engine::HRelativeFrom::Page);
        assert_eq!(
            a.position_h.offset,
            engine::FloatOffset::PercentMilli(25_000)
        );
        assert_eq!(a.position_v.relative_from, engine::VRelativeFrom::Line);
        assert_eq!(
            a.position_v.offset,
            engine::FloatOffset::Align(engine::FloatAlign::Bottom)
        );
        assert_eq!(a.wrap, engine::WrapKind::Tight);
        assert_eq!(a.wrap_xml.as_deref(), Some(wrap), "polygon rides verbatim");
        /* Issue #82 — and is modeled too. */
        assert_eq!(a.wrap_text, engine::WrapText::BothSides);
        assert_eq!(
            a.wrap_polygon.as_deref(),
            Some(&[(0, 0), (0, 21600), (21600, 21600), (21600, 0), (0, 0)][..])
        );
        assert_eq!(
            a.doc_pr_xml.as_deref(),
            Some(doc_pr),
            "docPr children ride verbatim"
        );
    }

    /// Issue #82 — every wrap child parses into typed fields: kind, the
    /// `wrapText` side rule, and (tight / through) the polygon.
    #[test]
    fn anchored_picture_wrap_modes_parse_into_typed_fields() {
        let cases: &[(&str, engine::WrapKind, engine::WrapText, usize)] = &[
            (
                r#"<wp:wrapNone/>"#,
                engine::WrapKind::None,
                engine::WrapText::BothSides,
                0,
            ),
            (
                r#"<wp:wrapSquare wrapText="left"/>"#,
                engine::WrapKind::Square,
                engine::WrapText::Left,
                0,
            ),
            (
                r#"<wp:wrapSquare wrapText="largest"><wp:effectExtent l="0" t="0" r="0" b="0"/></wp:wrapSquare>"#,
                engine::WrapKind::Square,
                engine::WrapText::Largest,
                0,
            ),
            (
                concat!(
                    r#"<wp:wrapThrough wrapText="right"><wp:wrapPolygon edited="1">"#,
                    r#"<wp:start x="10" y="0"/><wp:lineTo x="21600" y="10800"/>"#,
                    r#"<wp:lineTo x="10" y="21600"/></wp:wrapPolygon></wp:wrapThrough>"#
                ),
                engine::WrapKind::Through,
                engine::WrapText::Right,
                3,
            ),
            (
                r#"<wp:wrapTopAndBottom distT="0" distB="0"/>"#,
                engine::WrapKind::TopAndBottom,
                engine::WrapText::BothSides,
                0,
            ),
        ];
        for &(wrap, kind, text, n) in cases {
            let body = format!(
                concat!(
                    r#"<w:p><w:r><w:drawing>"#,
                    r#"<wp:anchor distT="1" distB="2" distL="3" distR="4" simplePos="0" "#,
                    r#"relativeHeight="3" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1">"#,
                    r#"<wp:simplePos x="0" y="0"/>"#,
                    r#"<wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>"#,
                    r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>"#,
                    r#"<wp:extent cx="914400" cy="457200"/><wp:effectExtent l="0" t="0" r="0" b="0"/>"#,
                    "{wrap}",
                    r#"<wp:docPr id="2" name="P"/>{pic}"#,
                    r#"</wp:anchor></w:drawing></w:r></w:p>"#,
                ),
                wrap = wrap,
                pic = PIC_GRAPHIC
            );
            let tree = parse_body(&body);
            let p = tree.blocks[0].as_paragraph().expect("paragraph");
            let a = p.inline_objects[0].anchor.as_deref().expect("floating");
            assert_eq!(a.wrap, kind, "{wrap}");
            assert_eq!(a.wrap_text, text, "{wrap}");
            assert_eq!(a.wrap_polygon.as_ref().map_or(0, Vec::len), n, "{wrap}");
            assert_eq!(
                (
                    a.dist_top_emu,
                    a.dist_bottom_emu,
                    a.dist_left_emu,
                    a.dist_right_emu
                ),
                (1, 2, 3, 4)
            );
            assert_eq!(a.wrap_xml.as_deref(), Some(wrap));
        }
    }

    /// A `<wp:anchor>` around a shape / text box has no `<a:blip>`: issue
    /// #119 keeps it as an opaque object (its extent + anchor typed, no
    /// picture, the bytes verbatim) instead of dropping it, and the
    /// paragraph text around it survives with exactly one sentinel.
    #[test]
    fn anchored_shape_without_blip_is_preserved_not_misread_as_a_picture() {
        let body = concat!(
            r#"<w:p><w:r><w:t>a</w:t></w:r><w:r><w:drawing>"#,
            r#"<wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="1" "#,
            r#"behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1">"#,
            r#"<wp:simplePos x="0" y="0"/>"#,
            r#"<wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>"#,
            r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>"#,
            r#"<wp:extent cx="100" cy="100"/><wp:wrapNone/><wp:docPr id="1" name="Shape"/>"#,
            r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">"#,
            r#"<wps:wsp xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">"#,
            r#"<wps:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr></wps:wsp>"#,
            r#"</a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>"#,
            r#"<w:r><w:t>b</w:t></w:r></w:p>"#,
        );
        let tree = parse_body(body);
        let p = tree.blocks[0].as_paragraph().expect("paragraph");
        assert_eq!(p.text, "a\u{FFFC}b");
        assert_eq!(p.inline_objects.len(), 1);
        let obj = &p.inline_objects[0];
        assert!(
            matches!(&obj.kind, engine::InlineKind::Image { rel_id, width_emu: 100, height_emu: 100, .. } if rel_id.is_empty())
        );
        assert!(obj.anchor.is_some(), "the anchor placement is typed");
        assert!(
            obj.source_xml
                .as_deref()
                .is_some_and(|s| s.starts_with(b"<w:drawing>") && s.ends_with(b"</w:drawing>")),
            "the whole drawing rides the object verbatim"
        );
    }

    /// Issue #119 rider — a text box's `<w:txbxContent><w:p>` is a sub-
    /// story, never a body paragraph: the enclosing paragraph keeps its
    /// text AND its verbatim source capture (so a zero-edit resave keeps
    /// the drawing byte-for-byte), and the paragraph after it is still
    /// block 1.
    #[test]
    fn text_box_paragraphs_are_not_hoisted_into_the_body() {
        let body = concat!(
            r#"<w:p><w:r><w:t>a</w:t></w:r><w:r><w:drawing>"#,
            r#"<wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="1" "#,
            r#"behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1">"#,
            r#"<wp:simplePos x="0" y="0"/>"#,
            r#"<wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>"#,
            r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>"#,
            r#"<wp:extent cx="100" cy="100"/><wp:wrapNone/><wp:docPr id="1" name="Text Box 1"/>"#,
            r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">"#,
            r#"<wps:wsp xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">"#,
            r#"<wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="100" cy="100"/></a:xfrm>"#,
            r#"<a:solidFill><a:srgbClr val="FFFF00"/></a:solidFill>"#,
            r#"<a:ln w="12700"><a:solidFill><a:srgbClr val="0000FF"/></a:solidFill></a:ln></wps:spPr>"#,
            r#"<wps:txbx><w:txbxContent>"#,
            r#"<w:p><w:r><w:t>inside the box</w:t></w:r></w:p>"#,
            r#"<w:p><w:r><w:t>second box line</w:t></w:r></w:p>"#,
            r#"</w:txbxContent></wps:txbx>"#,
            r#"<wps:bodyPr lIns="0" tIns="12700" rIns="0" bIns="0" anchor="ctr"><a:spAutoFit/></wps:bodyPr></wps:wsp>"#,
            r#"</a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>"#,
            r#"<w:r><w:t>b</w:t></w:r></w:p>"#,
            r#"<w:p><w:r><w:t>second</w:t></w:r></w:p>"#,
        );
        let tree = parse_body(body);
        assert_eq!(tree.blocks.len(), 2, "only the two body paragraphs");
        let p0 = tree.blocks[0].as_paragraph().expect("paragraph 0");
        assert_eq!(p0.text, "a\u{FFFC}b");
        assert_eq!(p0.inline_objects.len(), 1, "the text box is one object");
        assert!(
            matches!(&p0.inline_objects[0].kind, engine::InlineKind::TextBox { story, .. }
                if story.source_xml.as_deref().is_some_and(|s| s.starts_with("<w:drawing>"))),
            "issue #83 — a story-carrying shape is a text box with its container verbatim"
        );
        let src = p0
            .source_xml
            .as_deref()
            .expect("passthrough capture intact");
        assert!(src.starts_with(b"<w:p>") && src.ends_with(b"</w:p>"));
        let src = std::str::from_utf8(src).unwrap();
        assert!(
            src.contains("inside the box"),
            "the drawing rides the enclosing paragraph's verbatim bytes"
        );
        let p1 = tree.blocks[1].as_paragraph().expect("paragraph 1");
        assert_eq!(p1.text, "second");

        /* Issue #83 — the shape is modeled as a floating text box. */
        assert_eq!(p0.inline_objects.len(), 1);
        let obj = &p0.inline_objects[0];
        assert_eq!(obj.at, 1);
        assert!(obj.anchor.is_some(), "a <wp:anchor> text box floats");
        let engine::InlineKind::TextBox {
            width_emu,
            height_emu,
            story,
        } = &obj.kind
        else {
            panic!("expected a text box, got {:?}", obj.kind);
        };
        assert_eq!((*width_emu, *height_emu), (100, 100));
        let texts: Vec<&str> = story
            .body
            .iter()
            .filter_map(Block::as_paragraph)
            .map(|p| p.text.as_str())
            .collect();
        assert_eq!(texts, ["inside the box", "second box line"]);
        assert_eq!(story.fill, Some([0xff, 0xff, 0, 0xff]));
        assert_eq!(
            story.outline,
            Some(engine::ShapeOutline {
                color: [0, 0, 0xff, 0xff],
                width_emu: 12_700
            })
        );
        assert_eq!(
            (
                story.inset_left_emu,
                story.inset_top_emu,
                story.inset_right_emu,
                story.inset_bottom_emu
            ),
            (0, 12_700, 0, 0)
        );
        assert_eq!(story.v_align, engine::TextBoxVAlign::Center);
        assert!(story.auto_fit);
        assert!(!story.dirty);
        let container = story.source_xml.as_deref().expect("verbatim container");
        assert!(container.starts_with("<w:drawing>") && container.ends_with("</w:drawing>"));
        assert_eq!(story.story_ranges.len(), 1);
        let (s0, e0) = story.story_ranges[0];
        assert!(container[s0 as usize..e0 as usize].starts_with("<w:txbxContent>"));
        let (hs, he) = story.host_range.expect("host range");
        assert_eq!(&src[hs as usize..he as usize], container);
    }

    /// Issue #83 — a bare VML `<w:pict>` text box models its geometry from
    /// the shape's CSS-ish `style` + attributes.
    #[test]
    fn vml_pict_text_box_parses_geometry_and_story() {
        let body = concat!(
            r#"<w:p><w:r><w:t>a</w:t></w:r><w:r><w:pict>"#,
            r##"<v:shape xmlns:v="urn:schemas-microsoft-com:vml" id="s1" type="#_x0000_t202" "##,
            r#"style="position:absolute;margin-left:10pt;margin-top:20pt;width:100pt;height:50pt;z-index:3;mso-position-horizontal-relative:page;v-text-anchor:bottom" "#,
            r##"fillcolor="#ff0000" strokeweight="2pt">"##,
            r#"<v:textbox inset="1pt,2pt,3pt,4pt"><w:txbxContent><w:p><w:r><w:t>vml text</w:t></w:r></w:p></w:txbxContent></v:textbox>"#,
            r#"<w10:wrap xmlns:w10="urn:schemas-microsoft-com:office:word" type="square"/>"#,
            r#"</v:shape></w:pict></w:r></w:p>"#,
        );
        let tree = parse_body(body);
        let p0 = tree.blocks[0].as_paragraph().expect("paragraph 0");
        assert_eq!(p0.text, "a\u{FFFC}");
        let obj = &p0.inline_objects[0];
        let engine::InlineKind::TextBox {
            width_emu,
            height_emu,
            story,
        } = &obj.kind
        else {
            panic!("expected a text box");
        };
        assert_eq!((*width_emu, *height_emu), (1_270_000, 635_000));
        assert_eq!(story.fill, Some([0xff, 0, 0, 0xff]));
        assert_eq!(story.outline.map(|o| o.width_emu), Some(25_400));
        assert_eq!(story.inset_left_emu, 12_700);
        assert_eq!(story.inset_bottom_emu, 50_800);
        assert_eq!(story.v_align, engine::TextBoxVAlign::Bottom);
        let a = obj.anchor.as_deref().expect("absolute ⇒ floating");
        assert_eq!(a.position_h.relative_from, engine::HRelativeFrom::Page);
        assert_eq!(a.position_h.offset, engine::FloatOffset::Emu(127_000));
        assert_eq!(a.position_v.offset, engine::FloatOffset::Emu(254_000));
        assert_eq!(a.wrap, engine::WrapKind::Square);
        assert_eq!(a.relative_height, 3);
        let container = story.source_xml.as_deref().expect("container");
        assert!(container.starts_with("<w:pict>"));
        assert_eq!(story.story_ranges.len(), 1);
    }

    /// Issue #83 self-defense — text boxes nested inside text boxes (Word
    /// never writes them; attacker input can) stop being modeled at the
    /// nesting cap instead of recursing without bound.
    #[test]
    fn nested_text_boxes_stop_at_the_nesting_cap() {
        fn wrap_in_box(inner: &str) -> String {
            format!(
                concat!(
                    r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="10" cy="10"/>"#,
                    r#"<a:graphic><a:graphicData><wps:wsp><wps:txbx><w:txbxContent>{}"#,
                    r#"</w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic>"#,
                    r#"</wp:inline></w:drawing></w:r></w:p>"#
                ),
                inner
            )
        }
        let mut body = String::from("<w:p><w:r><w:t>core</w:t></w:r></w:p>");
        for _ in 0..40 {
            body = wrap_in_box(&body);
        }
        let tree = parse_body(&body);
        let mut depth = 0;
        let mut para = tree.blocks[0].as_paragraph().cloned();
        while let Some(p) = para {
            match p.inline_objects.first().map(|o| &o.kind) {
                Some(engine::InlineKind::TextBox { story, .. }) => {
                    depth += 1;
                    para = story.body.first().and_then(Block::as_paragraph).cloned();
                }
                _ => break,
            }
        }
        assert_eq!(depth as u32, crate::parts::textbox::MAX_TEXT_BOX_NESTING);
    }

    /// The `mc:AlternateContent` shape: the Choice carries the DrawingML
    /// text box, the Fallback the VML `<w:pict><v:textbox>` duplicate —
    /// neither inner `<w:p>` may reach the body.
    #[test]
    fn alternate_content_fallback_and_vml_textbox_are_skipped() {
        let body = concat!(
            r#"<w:p><w:r><w:t>a</w:t></w:r>"#,
            r#"<w:r><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006">"#,
            r#"<mc:Choice Requires="wps"><w:drawing>"#,
            r#"<wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="1" "#,
            r#"behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1">"#,
            r#"<wp:simplePos x="0" y="0"/>"#,
            r#"<wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>"#,
            r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>"#,
            r#"<wp:extent cx="100" cy="100"/><wp:wrapNone/><wp:docPr id="1" name="Text Box 1"/>"#,
            r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">"#,
            r#"<wps:wsp xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">"#,
            r#"<wps:txbx><w:txbxContent><w:p><w:r><w:t>choice text</w:t></w:r></w:p></w:txbxContent></wps:txbx>"#,
            r#"</wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice>"#,
            r##"<mc:Fallback><w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml" id="s1" type="#_x0000_t202">"##,
            r#"<v:textbox><w:txbxContent><w:p><w:r><w:t>fallback text</w:t></w:r></w:p></w:txbxContent></v:textbox>"#,
            r#"</v:shape></w:pict></mc:Fallback>"#,
            r#"</mc:AlternateContent></w:r>"#,
            r#"<w:r><w:t>b</w:t></w:r></w:p>"#,
        );
        let tree = parse_body(body);
        assert_eq!(tree.blocks.len(), 1);
        let p0 = tree.blocks[0].as_paragraph().expect("paragraph 0");
        assert_eq!(p0.text, "a\u{FFFC}b");
        assert_eq!(
            p0.inline_objects.len(),
            1,
            "the AlternateContent is one object"
        );
        assert!(
            matches!(&p0.inline_objects[0].kind, engine::InlineKind::TextBox { story, .. }
                if story.source_xml.as_deref().is_some_and(|s| s.starts_with("<mc:AlternateContent") && s.ends_with("</mc:AlternateContent>"))),
            "choice + fallback ride the text box's container verbatim"
        );
        assert!(p0.source_xml.is_some(), "passthrough capture intact");
        /* Issue #83 — ONE text box (the choice); its container is the
        whole AlternateContent and both story elements are splice
        targets, so an edit rewrites the choice and the VML fallback. */
        assert_eq!(p0.inline_objects.len(), 1);
        let engine::InlineKind::TextBox { story, .. } = &p0.inline_objects[0].kind else {
            panic!("expected a text box");
        };
        let texts: Vec<&str> = story
            .body
            .iter()
            .filter_map(Block::as_paragraph)
            .map(|p| p.text.as_str())
            .collect();
        assert_eq!(texts, ["choice text"]);
        let container = story.source_xml.as_deref().expect("container");
        assert!(container.starts_with("<mc:AlternateContent"));
        assert!(container.ends_with("</mc:AlternateContent>"));
        assert_eq!(story.story_ranges.len(), 2);
        for (s, e) in &story.story_ranges {
            assert!(container[*s as usize..*e as usize].starts_with("<w:txbxContent>"));
        }
    }

    /// The same document WITHOUT a BOM is the control — identical capture.
    #[test]
    fn bom_free_part_captures_exact_paragraph_bytes() {
        let xml = br#"<?xml version="1.0" encoding="utf-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>first</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#;
        let table = StyleTable::default();
        let resolver = StyleResolver::new(&table);
        let tree = parse_document_xml(xml, &resolver).expect("parse");
        let p0 = tree.blocks[0].as_paragraph().expect("paragraph 0");
        assert_eq!(
            p0.source_xml.as_deref(),
            Some(b"<w:p><w:r><w:t>first</w:t></w:r></w:p>".as_slice()),
        );
    }

    /* ---------------------------------------------------------------
    Issues #120 / #112 — block-level passthrough + the document envelope.
    --------------------------------------------------------------- */

    fn parse_full(xml: &str) -> DocumentTree {
        let table = StyleTable::default();
        let resolver = StyleResolver::new(&table);
        parse_document_xml(xml.as_bytes(), &resolver).expect("parse")
    }

    #[test]
    fn self_closing_paragraph_is_a_block_with_its_bytes() {
        let tree = parse_body(
            r#"<w:p><w:r><w:t>a</w:t></w:r></w:p><w:p w:rsidR="00A1"/><w:p><w:r><w:t>c</w:t></w:r></w:p>"#,
        );
        assert_eq!(tree.blocks.len(), 3);
        let p1 = tree.blocks[1].as_paragraph().expect("empty paragraph");
        assert_eq!(p1.text, "");
        assert!(!p1.dirty);
        assert_eq!(
            p1.source_xml.as_deref(),
            Some(br#"<w:p w:rsidR="00A1"/>"#.as_slice())
        );
        assert_eq!(tree.blocks[2].as_paragraph().unwrap().text, "c");
    }

    #[test]
    fn body_level_markup_lands_on_the_neighbouring_blocks() {
        use engine::BodyFragment;
        let tree = parse_body(concat!(
            r#"<w:bookmarkStart w:id="0" w:name="b"/>"#,
            r#"<w:sdt><w:sdtPr><w:rPr><w:b/></w:rPr></w:sdtPr><w:sdtContent>"#,
            r#"<w:p><w:r><w:t>one</w:t></w:r></w:p>"#,
            " ",
            r#"<w:p><w:r><w:t>two</w:t></w:r></w:p>"#,
            r#"</w:sdtContent></w:sdt>"#,
            r#"<w:bookmarkEnd w:id="0"/>"#,
            r#"<w:p><w:r><w:t>three</w:t></w:r></w:p>"#,
            r#"<w:proofErr w:type="gramEnd"/>"#,
        ));
        assert_eq!(tree.blocks.len(), 3);
        let p0 = tree.blocks[0].as_paragraph().unwrap();
        assert_eq!(p0.text, "one");
        assert!(p0.spans.is_empty(), "the sdtPr rPr never leaks into runs");
        let b0 = p0.body_xml.as_deref().expect("markup before block 0");
        assert!(
            matches!(&b0.before[0], BodyFragment::Verbatim { xml } if xml == br#"<w:bookmarkStart w:id="0" w:name="b"/>"#)
        );
        assert!(
            matches!(&b0.before[1], BodyFragment::Open { id: 0, open_xml, close_xml }
            if open_xml == b"<w:sdt><w:sdtPr><w:rPr><w:b/></w:rPr></w:sdtPr><w:sdtContent>"
            && close_xml == b"</w:sdtContent></w:sdt>")
        );
        assert!(b0.after.is_empty());
        let p1 = tree.blocks[1].as_paragraph().unwrap();
        let b1 = p1.body_xml.as_deref().expect("markup around block 1");
        assert!(matches!(&b1.before[..], [BodyFragment::Verbatim { xml }] if xml == b" "));
        assert!(matches!(&b1.after[..], [BodyFragment::Close { id: 0 }]));
        /* A marker between two blocks attaches BEFORE the following block;
        only markup after the last block attaches after it. */
        let p2 = tree.blocks[2].as_paragraph().unwrap();
        let b2 = p2
            .body_xml
            .as_deref()
            .expect("markup around the last block");
        assert!(
            matches!(&b2.before[..], [BodyFragment::Verbatim { xml }] if xml == br#"<w:bookmarkEnd w:id="0"/>"#)
        );
        assert!(
            matches!(&b2.after[..], [BodyFragment::Verbatim { xml }] if xml == br#"<w:proofErr w:type="gramEnd"/>"#)
        );
    }

    #[test]
    fn document_envelope_and_section_source_are_captured_verbatim() {
        let xml = concat!(
            "\u{FEFF}<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
            r#"<w:document xmlns:mc="urn:mc" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" mc:Ignorable="w14">"#,
            "\r\n<w:body>",
            r#"<w:p><w:r><w:t>x</w:t></w:r></w:p>"#,
            r#"<w:sectPr w:rsidR="00B4"><w:pgSz w:w="11906" w:h="16838"/><w:docGrid w:linePitch="360"/></w:sectPr>"#,
            "\r\n</w:body>\r\n</w:document>\r\n",
        );
        let tree = parse_full(xml);
        let env = &tree.document_envelope;
        assert!(env.is_captured());
        assert_eq!(
            env.prolog,
            "\u{FEFF}<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n".as_bytes()
        );
        assert!(
            env.root_tag.starts_with(b"<w:document xmlns:mc=")
                && env.root_tag.ends_with(b"mc:Ignorable=\"w14\">")
        );
        assert_eq!(env.root_to_body, b"\r\n");
        assert_eq!(env.body_tag, b"<w:body>");
        assert_eq!(env.tail, b"\r\n</w:body>\r\n</w:document>\r\n");
        let src = tree
            .body_section
            .source_xml
            .as_deref()
            .expect("trailing sectPr bytes");
        assert!(src.starts_with(b"<w:sectPr w:rsidR=") && src.ends_with(b"</w:sectPr>"));
        /* The re-parse used by the writer's verified passthrough agrees
        with what the body parser lowered. */
        assert_eq!(
            parse_sect_pr_fragment(src, PageGeometry::a4()),
            tree.body_section.without_source()
        );
        /* An engine-authored tree has no envelope. */
        assert!(!DocumentTree::from_text("x").document_envelope.is_captured());
        /* A tail that is not `</w:body></w:document>` is refused. */
        assert!(valid_document_tail(b"\n</w:body >\n</w:document>\n"));
        assert!(!valid_document_tail(b"<w:p/></w:body></w:document>"));
        assert!(!valid_document_tail(b"</w:body></w:document><!-- x"));
        assert!(!valid_document_tail(b"</w:body></w:document><!-->"));
        /* A comment or a processing instruction says nothing the save would
        have to know: it stays where it is. */
        assert!(valid_document_tail(
            b"<!-- a --> <!---->\n</w:body><?b?><!-- </w:body> --></w:document>\n<!-- c -->"
        ));
    }

    /// Issue #119 — a text box (root-bound `wps`) is an object with its
    /// extent, no picture and its verbatim bytes; a VML picture inside a
    /// run is an object too (no longer skipped).
    #[test]
    fn drawing_objects_keep_their_source_and_extent() {
        let root = concat!(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" "#,
            r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" "#,
            r#"xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" "#,
            r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" "#,
            r#"xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" "#,
            r#"xmlns:v="urn:schemas-microsoft-com:vml">"#,
        );
        let text_box = concat!(
            r#"<w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="1" "#,
            r#"behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/>"#,
            r#"<wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>"#,
            r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>"#,
            r#"<wp:extent cx="100" cy="200"/><wp:wrapSquare wrapText="bothSides"/><wp:docPr id="1" name="Text Box 1"/>"#,
            r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">"#,
            r#"<wps:wsp><wps:txbx><w:txbxContent><w:p><w:r><w:t>inside</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp>"#,
            r#"</a:graphicData></a:graphic></wp:anchor></w:drawing>"#,
        );
        let pict = r#"<w:pict><v:shape id="i1" style="width:72pt;height:36pt"><v:imagedata r:id="rId8"/></v:shape></w:pict>"#;
        let xml = format!(
            r#"{root}<w:body><w:p><w:r><w:t>a</w:t></w:r><w:r>{text_box}</w:r><w:r>{pict}</w:r><w:r><w:t>b</w:t></w:r></w:p><w:p><w:r><w:t>second</w:t></w:r></w:p></w:body></w:document>"#
        );
        let tree = parse_full(&xml);
        assert_eq!(tree.blocks.len(), 2, "the text box story is not hoisted");
        let p = tree.blocks[0].as_paragraph().unwrap();
        assert_eq!(p.text, "a\u{FFFC}\u{FFFC}b");
        assert_eq!(p.inline_objects.len(), 2);
        let tb = &p.inline_objects[0];
        /* Issue #83 — a story-carrying shape is a text box; its container
        is the whole drawing, verbatim. */
        assert!(
            matches!(&tb.kind, engine::InlineKind::TextBox { width_emu: 100, height_emu: 200, story }
                if story.source_xml.as_deref() == Some(text_box) && story.body.len() == 1),
            "{:?}",
            tb.kind
        );
        let a = tb.anchor.as_deref().expect("floating text box");
        assert_eq!(a.wrap, engine::WrapKind::Square);
        let vml = &p.inline_objects[1];
        assert!(
            matches!(&vml.kind, engine::InlineKind::Image { rel_id, width_emu: 914_400, height_emu: 457_200, .. } if rel_id == "rId8")
        );
        assert!(vml.anchor.is_none());
        assert_eq!(vml.source_xml.as_deref(), Some(pict.as_bytes()));
        assert_eq!(tree.blocks[1].as_paragraph().unwrap().text, "second");
    }
}
