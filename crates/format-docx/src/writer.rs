//! `.docx` writer: serialize `DocumentTree` → `word/document.xml`, repack
//! into a ZIP archive. When called via `write_docx(archive, doc)`, the
//! original archive's other entries are written back verbatim; only
//! `word/document.xml` is regenerated.

use crate::error::DocxError;
use crate::error::WriteNote;
use crate::gone_parts::{Before, GoneParts, Rewritten};
#[cfg(test)]
use crate::opc::archive::RELS_XML;
use crate::opc::archive::{DOC_XML, DocxArchive, root_attributes};
use crate::opc::brought::Brought;
use crate::opc::rows::{
    CONTENT_TYPES_PART, EMPTY_RELS_XML, NewRel, NewType, RelIds, add_content_types,
    add_relationships,
};
use crate::opc::signature;
use crate::opc::splice::{
    NUMBERING_CONTENT_TYPE, NUMBERING_REL_TYPE, STYLES_CONTENT_TYPE, STYLES_REL_TYPE,
};
use crate::opc::word_file::{self, WordFile};
use crate::parts::document::parse_sect_pr_fragment;
use crate::parts::footnotes::emit_note_pr;
use crate::parts::omml;
use crate::parts::row_exceptions;
use crate::schema::NsFamily;
use crate::schema::block_envelope::EnvelopeStack;
use crate::schema::breaks::BreakKind;
use crate::schema::change_tag;
use crate::schema::comment_anchors;
use crate::schema::ct_ppr::ppr_child_rank;
use crate::schema::ct_rpr::{mark_rpr_style, rpr_child_rank};
use crate::schema::ct_shd::{push_theme_ref, shd_xml};
use crate::schema::ct_tbl::{tbl_pr_child_rank, tc_pr_child_rank, tr_pr_child_rank};
use crate::schema::drawing_patch::{
    is_current as drawing_is_current, patch_drawing, source_rect, transform_attrs,
};
use crate::schema::grab_bag::fragment_qname;
use crate::schema::personal_info::{self, signature_of};
use crate::schema::source_markup::{
    adopt_source_children, adopt_source_rpr_children, attrs_xml, text_needs_preserve, unread_twin,
};
use crate::schema::wp_anchor::{emit_anchor_open, emit_effect_extent};
use engine::char_styles::{CharacterStyle, DEFAULT_CHARACTER_STYLE, builtin_character_style};
use engine::file_record::FileRecord;
use engine::tab_stops;
use engine::text_ground::highlight_name;
use engine::{
    Alignment, Block, BorderStroke, COMMENT_MARK_STYLE, CellBorders, CellWidth, DocumentTree,
    Field, FontFamily, Hyperlink, InlineKind, InlineObject, LineHeight, ParaProperties, Paragraph,
    PathStep, Revision, RevisionKind, RowHeight, SourceMarkup, SourcePPr, SourceRun, SpanStyle,
    TabStop, Table, TableCell, TableRow, TextDirection, VMergeRole,
};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Write};
use zip::write::{SimpleFileOptions, ZipWriter};

/// Issue #295 — package-unique tracked-change annotation ids.
#[path = "writer_revision_ids.rs"]
mod revision_ids;

/// Issue #1129 — one drawing, one number.
#[path = "writer_drawing_ids.rs"]
pub(crate) mod drawing_ids;

/// Issue #384 — the paragraph regenerator measured on clean paragraphs.
#[path = "writer_regen_check.rs"]
pub mod regen_check;

/// Issue #419 — per-child verified reuse inside a regenerated `<w:pPr>`.
#[path = "writer_ppr_splice.rs"]
mod ppr_splice;

/// Issue #408 — a field's code, with the fields inside it.
#[path = "writer_nested_code.rs"]
mod nested_code;

/// Issues #112 / #136 — the start tag of a regenerated part's root.
#[path = "writer_roots.rs"]
mod roots;

/// Issue #371 — `styles.xml` patched, not regenerated.
#[path = "writer_styles_patch.rs"]
pub(crate) mod styles_patch;

/// Issue #306 — the start tags of tracked changes, as the file spelled them.
#[path = "writer_change_tags.rs"]
mod change_tags;

/// Issue #381 — engine-made tracked formatting changes as `<w:rPrChange>`.
#[path = "writer_format_change.rs"]
mod format_change;

/// Issue #354 — the settings toggles patched into the source part.
#[path = "writer_settings_patch.rs"]
mod settings_patch;

/// A source part edited in place: its root's children, the byte edits.
#[path = "writer_part_edit.rs"]
mod part_edit;

/// Issue #765 — `numbering.xml` patched, not regenerated.
#[path = "writer_numbering.rs"]
pub(crate) mod numbering;

/// Issues #578 / #581 — a drawing without source bytes, written from its model.
#[path = "writer_drawing.rs"]
mod drawing;
pub(crate) use drawing::{NAMESPACES, SHAPE_URI, drawing_xml, is_connector};
/// Issues #60 / #242 / #285 — the relationships of the links a save writes.
#[path = "writer_links.rs"]
mod links;
pub(crate) use links::lost_row_in;
/// Issues #272 / #458 — which of two wrappers that share an end is outside.
#[path = "writer_wrapper_sides.rs"]
mod wrapper_sides;

/// Issues #246 / #274 — a field's opening from its source, an edited code in it.
#[path = "writer_field_code.rs"]
mod field_code;
/// Issues #275 / #1014 — the runs of a legacy check box or list.
#[path = "writer_form_field.rs"]
mod form_field;

use form_field::form_field_xml;
/// Issues #1180 / #1181 / #386 — the comments parts.
#[path = "writer_comments.rs"]
mod comments;

use change_tags::ChangeTags;
use links::{LinkIds, any_paragraph, has_link_row, open_hyperlink};
use roots::RootAttrs;

/// Standard OOXML document namespace boilerplate (matches what Word emits).
const DOC_XML_HEADER: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    "\n",
    r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
    "<w:body>",
);
/// Header used for documents that carry inline drawings (images). Word
/// requires DrawingML, WordprocessingDrawing, picture, and relationships
/// namespaces declared at the document root before any `<w:drawing>`
/// child element references them. Issue #69 — `wp14` (Word 2010
/// WordprocessingDrawing extensions) is bound too: a floating picture's
/// percentage offset is `<wp14:pctPosHOffset>` / `<wp14:pctPosVOffset>`,
/// and an unbound prefix would make the part malformed. The image-free
/// header stays the minimal form so plain text round-trips byte-stable.
const DOC_XML_HEADER_WITH_DRAWING: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    "\n",
    r#"<w:document "#,
    r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" "#,
    r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" "#,
    r#"xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" "#,
    r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" "#,
    r#"xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" "#,
    r#"xmlns:wp14="http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing">"#,
    "<w:body>",
);

/// Issue #60 — header for documents that carry a `<w:hyperlink r:id>` but
/// no inline images: needs `xmlns:r` (which `<w:hyperlink>`'s `r:id`
/// attribute requires a binding for) without the DrawingML/picture
/// namespaces `DOC_XML_HEADER_WITH_DRAWING` adds for images specifically.
const DOC_XML_HEADER_WITH_RELS: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    "\n",
    r#"<w:document "#,
    r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" "#,
    r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
    "<w:body>",
);

/// `true` when the paragraph carries a picture — the part's root then binds
/// the DrawingML prefixes its `<w:drawing>` uses.
fn paragraph_has_image(p: &Paragraph) -> bool {
    p.inline_objects
        .iter()
        .any(|o| matches!(o.kind, InlineKind::Image { .. }))
}

/// Phase 3 (#40) — `true` when any section (an interior marker paragraph
/// or the trailing body section) references a header/footer part. The
/// emitted `<w:headerReference r:id>` needs `xmlns:r` at the root — and
/// so do the passthrough bytes of a CLEAN marker paragraph whose
/// `source_xml` carries the reference, mirroring [`has_link_row`]'s
/// dirty-or-not rationale. Markers are top-level-only, so no cell
/// descent.
fn doc_has_section_hf_refs(doc: &DocumentTree) -> bool {
    if !doc.body_section.header_refs.is_empty() || !doc.body_section.footer_refs.is_empty() {
        return true;
    }
    doc.blocks.iter().any(|b| match b {
        Block::Paragraph(p) => p
            .section_end
            .as_ref()
            .is_some_and(|s| !s.header_refs.is_empty() || !s.footer_refs.is_empty()),
        Block::Table(_) => false,
    })
}

fn family_docx_name(f: &FontFamily) -> &str {
    f.display_name()
}

/// XML-escape character data (`&`, `<`, `>`) into `out`. Quotes don't matter
/// inside character data.
///
/// Issue #467 — the last line of defence: a character XML 1.0 cannot carry
/// (a C0 control other than TAB / LF / CR, `U+FFFE`, `U+FFFF`) is written
/// as U+FFFD, never raw, and counted for the save report
/// ([`WriteNote::ForbiddenCharactersReplaced`]). The input boundary
/// (`engine::text_input`) keeps these out of the model; this only catches
/// what reached it another way (an old snapshot, a command nobody
/// classified).
pub(crate) fn push_escaped(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if !engine::text_input::is_xml_char(c) => push_replacement(out),
            _ => out.push(c),
        }
    }
}

/// Issue #467 — write U+FFFD for a forbidden character and count it.
fn push_replacement(out: &mut String) {
    out.push(engine::text_input::REPLACEMENT);
    FORBIDDEN_REPLACED.with(|n| n.set(n.get().saturating_add(1)));
}

/// Issue #84 — ordered child sink for one property container (`<w:rPr>`,
/// `<w:pPr>`, `<w:tblPr>`, `<w:trPr>`, `<w:tcPr>`).
///
/// Every modeled child is pushed with the rank its element name has in
/// the container's schema sequence (the `schema::ct_*` rank tables); the
/// container's grab-bag fragments are pushed at the rank of *their*
/// element name. `finish` stable-sorts by rank, so:
///
/// - the modeled children come out in schema order (the same order the
///   emitters produced before the sink existed — `CT_PPrBase` /
///   `CT_TcPrBase` / `CT_TblPrBase` are strict sequences and Word's
///   repair dialog rejects violations);
/// - a preserved `<w:framePr>` lands between `pageBreakBefore` and
///   `numPr`, a `<w:cnfStyle>` after `jc`, a `<w:tblLook>` after
///   `tblCellMar`, … exactly where the schema wants them;
/// - fragments of the same element (repeated `<w:ins>` rows in a
///   `<w:trPr>`) keep their source document order (stable sort);
/// - foreign-namespace extensions rank after every schema child but
///   before the `*Change` record, matching Word's own layout.
struct PrChildren {
    items: Vec<(u16, String)>,
}

impl PrChildren {
    fn new() -> Self {
        Self { items: Vec::new() }
    }

    fn push(&mut self, rank: u16, xml: String) {
        self.items.push((rank, xml));
    }

    /// `true` when no child was pushed.
    fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Append every grab-bag fragment at its element's schema rank.
    fn push_bag(&mut self, bag: &Option<Box<engine::GrabBag>>, rank_of: fn(&[u8]) -> u16) {
        /* Issue #104 — a bag captured before its element was modeled (a
        crash-recovery snapshot written by an older build still carries
        `<w:bCs/>` verbatim) never duplicates the child the model now
        emits itself: the modeled value wins. */
        let modeled: Vec<Vec<u8>> = self
            .items
            .iter()
            .map(|(_, xml)| fragment_qname(xml.as_bytes()).to_vec())
            .collect();
        for frag in engine::GrabBag::fragments_of(bag) {
            if modeled.iter().any(|m| m.as_slice() == fragment_qname(frag)) {
                continue;
            }
            /* Fragments are byte slices of a part quick-xml already
            decoded as UTF-8; a lossy decode can only differ on bytes the
            reader would have rejected. */
            let xml = String::from_utf8_lossy(frag).into_owned();
            self.push(rank_of(fragment_qname(frag)), xml);
        }
    }

    /// Issue #106 — let each regenerated empty child adopt its source twin
    /// from `source` (the raw element this set regenerates) when the twin
    /// says the same — issues #668 / #441: when `fold`, the container's
    /// reader applied to one child, reads the twin as the regenerated child
    /// ([`adopt_source_children`]).
    fn adopt<T: PartialEq + Default>(
        &mut self,
        source: Option<&[u8]>,
        fold: impl Fn(&[u8]) -> Option<T>,
    ) {
        if let Some(src) = source {
            adopt_source_children(&mut self.items, src, fold);
        }
    }

    /// Issue #249 — the `<w:rPr>` adoption: semantic (what the model
    /// reads), keeps unowned attributes across a changed value and never
    /// drops a source child the model reads as nothing
    /// ([`adopt_source_rpr_children`]).
    fn adopt_rpr(&mut self, source: Option<&[u8]>) {
        if let Some(src) = source {
            adopt_source_rpr_children(&mut self.items, src);
        }
    }

    /// `<elem>` + children in schema order + `</elem>`. Always emits the
    /// wrapper — every caller has already returned early for the
    /// nothing-to-say case, and an empty `<w:pPr></w:pPr>` is what the
    /// pre-sink emitters produced for a non-default struct whose set
    /// fields have no element of their own.
    fn finish(mut self, elem: &str, out: &mut String) {
        engine::sort::by_key(&mut self.items, |(rank, _)| *rank);
        out.push('<');
        out.push_str(elem);
        out.push('>');
        for (_, xml) in &self.items {
            out.push_str(xml);
        }
        out.push_str("</");
        out.push_str(elem);
        out.push('>');
    }
}

/// Emit a `<w:rPr>` block for `style`, or nothing when it is the default.
/// Children follow the CT_RPr schema order (rFonts, b, i, strike, color,
/// highlight, u, shd).
/// Issue #84 — grab-bag fragments (`<w:lang>`, `<w:fitText>`, …)
/// interleave at their own schema rank.
fn emit_rpr(style: &SpanStyle, out: &mut String) {
    emit_rpr_adopting(style, None, out);
}

/// Issue #355 — the `<w:rFonts>` theme attributes a regenerated run
/// writes: slot by slot from [`SpanStyle::font_bindings`] (exactly the
/// slots the source bound — a `w:cstheme="minorBidi"` stays `minorBidi`,
/// an unbound `w:eastAsiaTheme` is not synthesized), else — a style with
/// no bindings (an older snapshot) — the legacy single `font_theme` on
/// the three slots it always wrote. Never the resolved family: the
/// binding, not the face the theme currently names, is the document's
/// statement.
fn rfonts_theme_attrs(style: &SpanStyle) -> Vec<(&'static str, &str)> {
    match style.font_bindings.as_deref() {
        Some(b) => b.theme_attrs().collect(),
        None => style.font_theme.as_deref().map_or_else(Vec::new, |t| {
            vec![("w:asciiTheme", t), ("w:hAnsiTheme", t), ("w:cstheme", t)]
        }),
    }
}

/// Issue #415 — the name one slot of `style` says ([`engine::FontBinding`]):
/// the style's Latin family `own`, or one of its own.
fn rfonts_name_of<'a>(
    style: &'a SpanStyle,
    own: Option<&'a str>,
    slot: impl Fn(&'a engine::RunFontBindings) -> Option<&'a engine::FontBinding>,
) -> Option<&'a str> {
    match slot(style.font_bindings.as_deref()?)? {
        engine::FontBinding::Name => own,
        engine::FontBinding::Named(family) => Some(family_docx_name(family)),
        engine::FontBinding::Theme(_) => None,
    }
}

/// The `w:ascii` / `w:hAnsi` names of `style`, whose Latin family is `own`:
/// the slots it names, both when it names a family alone. A name beside a
/// theme reference is the producer's cache of it, unless it is the other
/// slot's name.
fn rfonts_latin_names<'a>(
    style: &'a SpanStyle,
    own: Option<&'a str>,
) -> impl Iterator<Item = (&'static str, &'a str)> {
    let slots = style.font_bindings.as_deref();
    let (ascii, h_ansi) = slots.map_or((None, None), |b| (b.ascii.as_ref(), b.h_ansi.as_ref()));
    let alone = ascii.is_none() && h_ansi.is_none();
    let is_name = |slot: Option<&engine::FontBinding>| slot == Some(&engine::FontBinding::Name);
    let cached = !is_name(ascii) && !is_name(h_ansi);
    let says = |slot: Option<&engine::FontBinding>| {
        own.filter(|_| alone || is_name(slot) || (cached && slot.is_some()))
    };
    let other = rfonts_name_of(style, own, |b| b.h_ansi.as_ref());
    [
        ("w:ascii", says(ascii)),
        ("w:hAnsi", other.or(says(h_ansi))),
    ]
    .into_iter()
    .filter_map(|(k, name)| Some((k, name?)))
}

/// [`emit_rpr`] for a run regenerated from a source `<w:rPr>` (`source`):
/// regenerated children keep the source spelling of an unchanged element
/// (issue #106, [`PrChildren::adopt`]).
fn emit_rpr_adopting(style: &SpanStyle, source: Option<&[u8]>, out: &mut String) {
    /* Issues #326 / #912 — `lang` and most of `typography` are read-only
    (their elements ride the grab bag): a style that differs from the default
    only there has nothing to write (text typed into an empty paragraph
    inherits the mark's language). */
    let read_only = style.lang.is_some() || !style.typography.is_unset();
    if *style == SpanStyle::default()
        || (read_only
            && SpanStyle {
                lang: None,
                typography: style.typography.settable(),
                ..style.clone()
            } == SpanStyle::default())
    {
        return;
    }
    let mut ch = rpr_children(style);
    ch.adopt_rpr(source);
    ch.finish("w:rPr", out);
}

/// Issue #912 — the elements for the kerning and the ligatures `style` says,
/// but for those its grab bag spells already.
fn typography_children(style: &SpanStyle) -> impl Iterator<Item = (&'static [u8], String)> {
    let look = &style.typography;
    let kern = look.kern_from_half_pt;
    let kern = kern.map(|from| (&b"w:kern"[..], format!("<w:kern w:val=\"{from}\"/>")));
    let ligatures = look.ligatures.map(|kinds| {
        let xml = format!("{} w14:val=\"{}\"/>", roots::OWN_LIGATURES, kinds.token());
        (&b"w14:ligatures"[..], xml)
    });
    let bag = engine::GrabBag::fragments_of(&style.grab_bag);
    let fold = crate::schema::source_markup::fold_rpr_child;
    let spelled = |name: &[u8], xml: &str| {
        let own = bag.iter().find(|f| fragment_qname(f) == name);
        own.is_some_and(|f| fold(f) == fold(xml.as_bytes()))
    };
    let mut open: Vec<_> = kern.into_iter().chain(ligatures).collect();
    open.retain(|(name, xml)| !spelled(name, xml));
    open.into_iter()
}

/// The `<w:rPr>` of a run that looks like `style`; empty when `style` says
/// nothing. For runs that are kept as bytes (issue #1083).
pub fn run_properties_xml(style: &SpanStyle) -> String {
    let mut out = String::new();
    emit_rpr_adopting(style, None, &mut out);
    out
}

/// The children [`emit_rpr_adopting`] writes for `style`, each at its
/// CT_RPr rank, the grab bag's included (no source adoption). Issue #371
/// — also what a style element's `<w:rPr>` splice compares.
fn rpr_children(style: &SpanStyle) -> PrChildren {
    let rank = rpr_child_rank;
    let mut ch = PrChildren::new();
    /* Issues #104 / #801 — the character style the run names; its
    properties stay in the style, what follows is the run's own. */
    if let Some(id) = style.char_style.as_deref().filter(|id| !id.is_empty()) {
        let mut s = String::from("<w:rStyle w:val=\"");
        push_escaped_attr(id, &mut s);
        s.push_str("\"/>");
        ch.push(rank(b"w:rStyle"), s);
    }
    /* Audit gap A.M2 — `<w:rFonts>` round-trips a known FontFamily,
    a verbatim raw name, and/or a theme binding. The reader splits
    the source's `w:ascii` either into `font_family` (recognised) or
    `raw_font_family` (verbatim string); the theme attrs ride the slot
    bindings (`font_bindings`, issue #355). Emit whichever slots are
    populated. */
    let rfonts_name: Option<String> = style
        .font_family
        .as_ref()
        .map(|f| family_docx_name(f).to_string())
        .or_else(|| style.raw_font_family.clone());
    /* Issue #249 — the complex-script slot writes `w:cs` from its own
    field: a run whose source named only a Latin face gains no
    synthesized `w:cs`, and an engine-authored font change (which sets
    both slots) still writes all three name attributes. Issue #355 —
    the theme attributes come from the slot bindings
    ([`rfonts_theme_attrs`]; `w:cstheme` is the `cs` slot's). */
    let cs_name = style.font_family_cs.as_ref().map(family_docx_name);
    let theme_attrs = rfonts_theme_attrs(style);
    let east_asia = rfonts_name_of(style, None, |b| b.east_asia.as_ref()).is_some();
    let hint = style.hints_east_asia();
    if rfonts_name.is_some() || cs_name.is_some() || east_asia || hint || !theme_attrs.is_empty() {
        let mut s = String::from("<w:rFonts");
        let mut attr = |k: &str, v: &str| {
            s.push(' ');
            s.push_str(k);
            s.push_str("=\"");
            push_escaped_attr(v, &mut s);
            s.push('"');
        };
        let own = rfonts_name.as_deref();
        for (k, n) in rfonts_latin_names(style, own) {
            attr(k, n);
        }
        if let Some(n) = cs_name {
            attr("w:cs", n);
        }
        if let Some(n) = rfonts_name_of(style, own, |b| b.east_asia.as_ref()) {
            attr("w:eastAsia", n);
        }
        for (k, v) in theme_attrs {
            attr(k, v);
        }
        if hint {
            attr("w:hint", "eastAsia");
        }
        s.push_str("/>");
        ch.push(rank(b"w:rFonts"), s);
    }
    /* On/off properties. Issue #249 — an explicit OFF is written too
    (`<w:b w:val="0"/>`): it overrides a bold paragraph / character style,
    and dropping it on regeneration turned the run bold in Word. Issue
    #104 — the complex-script twins (`bCs` / `iCs`) each from their own
    slot. CT_RPr ordering — caps/smallCaps sit between `<w:iCs/>` and
    `<w:strike/>` (OOXML §17.3.2); when both are on, Word's writer emits
    both and the shape-time transform prefers `caps`. */
    for (name, value) in [
        ("w:b", style.bold),
        ("w:bCs", style.bold_cs),
        ("w:i", style.italic),
        ("w:iCs", style.italic_cs),
        ("w:caps", style.caps),
        ("w:smallCaps", style.small_caps),
        ("w:strike", style.strike),
        ("w:dstrike", style.letters.double_strike),
        ("w:outline", style.letters.outline),
        ("w:shadow", style.letters.shadow),
        ("w:emboss", style.letters.emboss),
        ("w:imprint", style.letters.imprint),
        ("w:vanish", style.vanish),
        ("w:rtl", style.rtl),
    ] {
        match value {
            Some(true) => ch.push(rank(name.as_bytes()), format!("<{name}/>")),
            Some(false) => ch.push(rank(name.as_bytes()), format!("<{name} w:val=\"0\"/>")),
            None => {}
        }
    }
    if style.says_color() {
        ch.push(rank(b"w:color"), color_xml(style));
    }
    /* `<w:sz>` / `<w:szCs>` — Word's half-point encoding; round to nearest.
    Issue #359 — each slot writes its own element: a source run with only
    `<w:sz>` never gains a synthesized `<w:szCs>` (#249), and an
    engine-authored size change sets both slots (`SpanStyle::
    with_cs_twins`), so it still writes the pair Word writes. */
    /* Issue #501 - never spelled outside Word's 1..=3276 half-points
    (0.5..=1638 pt), whatever a model that bypassed a door holds. */
    let half_points = |pt: f32| (engine::clamp_font_size_pt(pt) * 2.0).round() as u32;
    if let Some(pt) = style.font_size {
        let half_pts = half_points(pt);
        ch.push(rank(b"w:sz"), format!("<w:sz w:val=\"{half_pts}\"/>"));
    }
    if let Some(pt) = style.font_size_cs {
        let half_pts = half_points(pt);
        ch.push(rank(b"w:szCs"), format!("<w:szCs w:val=\"{half_pts}\"/>"));
    }
    /* Issue #855 — an explicit 0 / 100 % is written: it overrides the
    style's. */
    let advanced = style.advanced.clamped();
    let mut measure = |name: &str, value: Option<i64>| {
        if let Some(v) = value {
            ch.push(rank(name.as_bytes()), format!("<{name} w:val=\"{v}\"/>"));
        }
    };
    measure("w:spacing", advanced.spacing_twips.map(i64::from));
    measure("w:w", advanced.scale_pct.map(i64::from));
    measure("w:position", advanced.position_half_pt.map(i64::from));
    /* Issue #1026 — by its name; "none" for a colour that has none. */
    if let Some(highlight) = style.highlight {
        let name = highlight_name(highlight).unwrap_or("none");
        ch.push(
            rank(b"w:highlight"),
            format!("<w:highlight w:val=\"{name}\"/>"),
        );
    }
    /* `<w:u w:val="…"/>` — emit only when the variant is visible. The
    explicit `none` round-trips when the engine carries it (overrides an
    inherited underline); a sticky `Some(None)` is rare but legal. */
    if let Some(u) = style.underline {
        let letters = &style.letters;
        let mut s = format!("<w:u w:val=\"{}\"", u.token());
        match letters.line_color {
            Some([.., 0]) => s.push_str(" w:color=\"auto\""),
            Some([r, g, b, _]) => s.push_str(&format!(" w:color=\"{r:02X}{g:02X}{b:02X}\"")),
            None => {}
        }
        push_theme_ref(
            letters.line_color_theme.as_deref(),
            ["Color", "Tint", "Shade"],
            &mut s,
        );
        s.push_str("/>");
        ch.push(rank(b"w:u"), s);
    }
    /* Issues #1208 / #912 — the box around the text and the marks on it. */
    if let Some(line) = style.letters.border.as_deref() {
        let mut s = String::new();
        emit_border_edge("w:bdr", &Some(line.clone()), &mut s);
        ch.push(rank(b"w:bdr"), s);
    }
    if let Some(mark) = style.letters.emphasis {
        ch.push(rank(b"w:em"), format!("<w:em w:val=\"{}\"/>", mark.token()));
    }
    if let Some(shd) = shd_xml(style.bg_color, style.bg_pattern.as_deref()) {
        ch.push(rank(b"w:shd"), shd);
    }
    /* Audit gap A.M1 — `<w:vertAlign>` after shading per OOXML §17.3.2.42
    ordering. Skip when the resolved value is the implicit baseline (the
    spec lets us omit it for noise reduction; explicit `Baseline` only
    appears when defeating an inherited super/subscript, in which case
    `<w:vertAlign w:val="baseline"/>` IS emitted). */
    if let Some(va) = style.vert_align {
        let v = match va {
            engine::VertAlign::Baseline => "baseline",
            engine::VertAlign::Superscript => "superscript",
            engine::VertAlign::Subscript => "subscript",
        };
        ch.push(
            rank(b"w:vertAlign"),
            format!("<w:vertAlign w:val=\"{v}\"/>"),
        );
    }
    for (name, xml) in typography_children(style) {
        ch.push(rank(name), xml);
    }
    ch.push_bag(&style.grab_bag, rpr_child_rank);
    ch
}

/// `<w:color>` of `style`, nothing when it says none. Issue #355 — `w:val`
/// stays the cached RGB (`auto` for the automatic colour and when only the
/// theme half is known); the theme attributes follow as read.
pub(crate) fn color_xml(style: &SpanStyle) -> String {
    if !style.says_color() {
        return String::new();
    }
    let mut s = match style.named_color() {
        Some([r, g, b, _]) => format!("<w:color w:val=\"{r:02X}{g:02X}{b:02X}\""),
        None => String::from("<w:color w:val=\"auto\""),
    };
    push_theme_ref(
        style.color_theme.as_deref(),
        ["Color", "Tint", "Shade"],
        &mut s,
    );
    s.push_str("/>");
    s
}

/// Serialize one run: `<w:r>[<w:rPr>…]<w:t xml:space="preserve">…</w:t></w:r>`.
/// `xml:space="preserve"` keeps leading/trailing whitespace; matters for
/// Arabic trailing-shadda etc.
fn serialize_run(text: &str, style: &SpanStyle, out: &mut String) {
    serialize_run_kind(text, style, false, out);
}

/// `serialize_run`, with a `delete_kind` flag that swaps `<w:t>` for
/// `<w:delText>` when the run sits inside a `<w:del>` wrapper. OOXML
/// requires the renamed element so the deleted bytes don't display as
/// live content in readers that strip tracked-change markup.
fn serialize_run_kind(text: &str, style: &SpanStyle, delete_kind: bool, out: &mut String) {
    out.push_str("<w:r>");
    emit_rpr(style, out);
    push_text_element(text, delete_kind, None, out);
    out.push_str("</w:r>");
}

/// Issues #199 / #106 — the source run a regenerated run segment lies in,
/// and whether the segment is the range's first (its leading unmodeled
/// content is re-emitted there, once).
#[derive(Clone, Copy)]
struct RunSource<'a> {
    run: &'a SourceRun,
    first: bool,
}

/// `<w:r …>` start tag + `<w:rPr>` (+ the source run's leading content)
/// for a run regenerated inside `src`: the source attributes always; the
/// source `<w:rPr>` bytes verbatim while the style is still the one they
/// produced (a verified passthrough — a span's character-style chain
/// never leaks into a run as direct formatting), else a regenerated rPr
/// that adopts the source spelling per child.
fn open_source_run(style: &SpanStyle, src: Option<RunSource<'_>>, out: &mut String) {
    let Some(RunSource { run, first }) = src else {
        out.push_str("<w:r>");
        emit_rpr(style, out);
        return;
    };
    out.push_str("<w:r");
    attrs_xml(&run.attrs, out);
    out.push('>');
    /* Issue #245 — a pretty-printed source run keeps its whitespace. */
    let pad = run.pad.as_deref();
    push_utf8(pad.map_or(&[], |p| p.open.as_slice()), out);
    let before_rpr = out.len();
    if run.style == *style && source_bytes_trusted() {
        if let Some(rpr) = &run.rpr {
            push_utf8(rpr, out);
        }
    } else {
        emit_rpr_adopting(style, run.rpr.as_deref(), out);
    }
    if out.len() > before_rpr {
        push_utf8(pad.map_or(&[], |p| p.after_rpr.as_slice()), out);
    }
    if first {
        push_utf8(&run.lead, out);
    }
}

/// How the source spells the text element a piece of text lies in: what its
/// start tag says behind the name, and whether the run it is in has text
/// with white space at an end without saying `xml:space`.
struct TextSpelling<'a> {
    attrs: Cow<'a, str>,
    bare_edge_ws: bool,
}

impl<'a> TextSpelling<'a> {
    /// `own`: the attributes of the element when it is not the run's first
    /// (issue #450); `None`: the source run has no text element.
    fn of(run: &SourceRun, own: Option<&'a str>) -> Option<Self> {
        let attrs = match (own, run.t_attrs.as_deref()) {
            (Some(own), _) => Cow::Borrowed(own),
            (None, Some(first)) => {
                let mut xml = String::new();
                attrs_xml(first, &mut xml);
                Cow::Owned(xml)
            }
            (None, None) => return None,
        };
        Some(Self {
            attrs,
            bare_edge_ws: run.bare_edge_ws,
        })
    }

    /// The attributes in the start tag `tag` of a text element, when it is
    /// one.
    fn attrs_of(tag: &'a [u8]) -> Option<&'a str> {
        let tag = std::str::from_utf8(tag).ok()?;
        let rest = tag
            .strip_prefix("<w:t")
            .or_else(|| tag.strip_prefix("<w:delText"))?;
        let attrs = rest.strip_suffix('>')?;
        (attrs.is_empty() || attrs.starts_with(|c: char| c.is_ascii_whitespace())).then_some(attrs)
    }
}

/// One `<w:t>` (`<w:delText>` inside a deletion) element. Inside a source
/// run it keeps the source `<w:t>`'s attributes; a source `<w:t>` that had
/// no `xml:space` gains `preserve` only when the text now has edge
/// whitespace (the invariant the unconditional `preserve` protects).
/// Engine-authored runs keep the unconditional `xml:space="preserve"`.
fn push_text_element(
    text: &str,
    delete_kind: bool,
    src: Option<TextSpelling<'_>>,
    out: &mut String,
) {
    let tag = if delete_kind { "w:delText" } else { "w:t" };
    out.push('<');
    out.push_str(tag);
    match src {
        Some(src) => {
            if text_needs_preserve(text) && !src.bare_edge_ws && !src.attrs.contains("xml:space") {
                out.push_str(" xml:space=\"preserve\"");
            }
            out.push_str(&src.attrs);
        }
        None => out.push_str(" xml:space=\"preserve\""),
    }
    out.push('>');
    push_escaped(text, out);
    out.push_str("</");
    out.push_str(tag);
    out.push('>');
}

/// Escape `&` `<` `>` `"` for an XML attribute value. Quotes matter here
/// (unlike character data) because attribute values are quote-delimited.
///
/// Issue #467 — forbidden characters become U+FFFD like in [`push_escaped`].
pub(crate) fn push_escaped_attr(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if !engine::text_input::is_xml_char(c) => push_replacement(out),
            _ => out.push(c),
        }
    }
}

fn emit_revision_close(kind: RevisionKind, out: &mut String) {
    let tag = change_tag::element(kind);
    out.push_str(&format!("</{tag}>"));
}

/// `<w:jc w:val="…"/>` token for an `Alignment`, in Word's own spelling
/// (issue #1203): `left` is the leading edge and `right` the trailing one,
/// right-to-left paragraphs included. Word for the web does not read `start`
/// / `end` in the Transitional namespace: the paragraph stands as if it had
/// none. A Strict package has only the two of its own schema.
fn jc_val(a: Alignment) -> &'static str {
    let strict = writes_strict();
    match a {
        Alignment::Start if strict => "start",
        Alignment::End if strict => "end",
        Alignment::Start => "left",
        Alignment::End => "right",
        Alignment::Center => "center",
        Alignment::Justify => "both",
        Alignment::Distribute => "distribute",
        Alignment::LowKashida => "lowKashida",
        Alignment::MediumKashida => "mediumKashida",
        Alignment::HighKashida => "highKashida",
    }
}

/// Emit `<w:pPr>` for `props`, or nothing when it is the default — a default
/// `ParaProperties` must produce an empty pPr to keep the Phase 1 plain
/// fixtures byte-stable. Children follow the CT_PPr schema order: keepNext,
/// keepLines, pageBreakBefore, spacing, shd, ind, jc, bidi.
///
/// Sprint 12 (#11) — `style_id` is `Some` when the paragraph references a
/// `<w:style>` entry. Emitted as the FIRST `<w:pPr>` child per OOXML
/// schema order (CT_PPrBase: `<w:pStyle>` before everything else).
/// Issue #21 — serialize the engine's style table back to
/// `word/styles.xml`: the part of a package that has none of its own (a
/// document made in the editor, a `.doc` import), or whose own cannot be
/// patched. Untouched documents ride the byte-identical passthrough.
/// Paragraph styles, then character styles (issues #801 / #627) —
/// matching the reader's mirror scope. Deterministic id order so identical
/// tables emit identical bytes.
pub(crate) fn build_styles_xml(doc: &engine::DocumentTree) -> Vec<u8> {
    let mut out = String::with_capacity(1024);
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>");
    out.push_str(&styles_root(doc_family(doc)));
    emit_doc_defaults(doc, &mut out);
    let mut ids: Vec<&String> = doc.styles.keys().collect();
    engine::sort::natural(&mut ids);
    for id in ids {
        styles_patch::emit_new(id, doc, &mut out);
    }
    for (id, style) in &character_styles_to_write(doc) {
        match style {
            Cow::Borrowed(_) => styles_patch::emit_new(id, doc, &mut out),
            Cow::Owned(style) => emit_character_style(style, &mut out),
        }
    }
    emit_new_table_styles(doc, |_| false, &mut out);
    out.push_str("</w:styles>");
    /* The root binds `w14` for all of them. */
    out.replace(roots::OWN_LIGATURES, "<w14:ligatures")
        .into_bytes()
}

/// The start tag of a styles part made here.
fn styles_root(family: NsFamily) -> Cow<'static, str> {
    let root = concat!(
        "<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"",
        " xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"",
        " xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\" mc:Ignorable=\"w14\">",
    );
    crate::schema::family::to_family(root, family)
}

/// Issues #801 / #627 — the character styles a `styles.xml` built from the
/// model defines, by id: the document's own and, so that no `<w:rStyle>` of
/// the package dangles, every other one its text names — as Word defines it
/// (`CommentReference`, the style of the runs the writer anchors a comment
/// with), or by its name alone for an id nothing knows.
fn character_styles_to_write(doc: &DocumentTree) -> BTreeMap<String, Cow<'_, CharacterStyle>> {
    let mut out: BTreeMap<String, Cow<'_, CharacterStyle>> = doc
        .char_styles
        .iter()
        .map(|(id, style)| (id.clone(), Cow::Borrowed(style)))
        .collect();
    let mut named = doc.named_character_styles();
    if !doc.comment_defs.is_empty() && doc.char_style_answering_to(COMMENT_MARK_STYLE).is_none() {
        named.insert(COMMENT_MARK_STYLE);
    }
    let default = doc.default_char_style_id();
    let parent = default.as_deref().unwrap_or(DEFAULT_CHARACTER_STYLE);
    let mut based_on_default = false;
    for id in named {
        /* An id names one style of any type: never a second definition. */
        if id.is_empty()
            || out.contains_key(id)
            || doc.styles.contains_key(id)
            || doc.table_styles.contains_key(id)
        {
            continue;
        }
        let style = doc
            .builtin_char_style(id, parent)
            .unwrap_or_else(|| CharacterStyle {
                id: id.to_owned(),
                name: id.to_owned(),
                ..CharacterStyle::default()
            });
        based_on_default |= style.based_on.is_some();
        out.insert(id.to_owned(), Cow::Owned(style));
    }
    if based_on_default
        && default.is_none()
        && let Some(style) = builtin_character_style(DEFAULT_CHARACTER_STYLE, "")
    {
        out.entry(style.id.clone()).or_insert(Cow::Owned(style));
    }
    out
}

/// Issue #864 — the definitions of the table styles the document took on (a
/// table given one from the gallery, an inserted or a pasted table). One the
/// source part holds (`in_source`) keeps its bytes there.
fn emit_new_table_styles(
    doc: &engine::DocumentTree,
    in_source: impl Fn(&str) -> bool,
    out: &mut String,
) {
    let mut ids: Vec<&String> = doc
        .table_styles
        .keys()
        .filter(|id| !in_source(id))
        .collect();
    engine::sort::natural(&mut ids);
    for id in ids {
        styles_patch::emit_new(id, doc, out);
    }
}

/// The definition of Word's own table style that `id` is, in the document's
/// theme colours. The style it is based on is the document's own `Normal
/// Table`, whatever its id.
fn emit_builtin_table_style(id: &str, doc: &engine::DocumentTree, out: &mut String) {
    use engine::builtin_table_styles::{TABLE_NORMAL, builtin_table_style_xml};
    /* Issue #1331 — a built-in under an id of its own. */
    let builtin = doc.builtin_table_style_of(id);
    let builtin = builtin.as_deref().unwrap_or(id);
    let Some(mut xml) = builtin_table_style_xml(builtin, doc.theme.as_deref()) else {
        return;
    };
    if builtin != id {
        let own = |id: &str| {
            let mut x = String::from(" w:styleId=\"");
            push_escaped_attr(id, &mut x);
            x + "\""
        };
        xml = xml.replacen(&own(builtin), &own(id), 1);
    }
    let based_on = |base: &str| {
        let mut x = String::from("<w:basedOn w:val=\"");
        push_escaped_attr(base, &mut x);
        x + "\"/>"
    };
    match doc.table_styles[id].based_on.as_deref() {
        Some(TABLE_NORMAL) => {}
        Some(base) => xml = xml.replacen(&based_on(TABLE_NORMAL), &based_on(base), 1),
        /* Issue #925 — the document has no such style. */
        None => xml = xml.replacen(&based_on(TABLE_NORMAL), "", 1),
    }
    /* The document's own default table style keeps its claim. */
    let xml = if doc.table_styles[id].is_default {
        xml
    } else {
        xml.replacen(" w:default=\"1\"", "", 1)
    };
    out.push_str(&crate::schema::family::to_family(&xml, doc_family(doc)));
}

/// `<w:docDefaults>` from the model's defaults.
fn emit_doc_defaults(doc: &engine::DocumentTree, out: &mut String) {
    out.push_str("<w:docDefaults><w:rPrDefault>");
    /* Issue #912 — what a file means that says nothing of it. */
    let mut run = doc.style_run_defaults.clone();
    let silent = engine::Typography::OF_SILENCE;
    let said = &mut run.typography;
    said.kern_from_half_pt
        .take_if(|v| Some(*v) == silent.kern_from_half_pt);
    said.ligatures.take_if(|v| Some(*v) == silent.ligatures);
    emit_rpr(&run, out);
    out.push_str("</w:rPrDefault><w:pPrDefault>");
    /* Issue #451 — a `<w:numPr>` the defaults carry is written back. */
    emit_ppr(
        &doc.style_defaults,
        None,
        doc.style_defaults.list_item,
        None,
        None,
        out,
    );
    out.push_str("</w:pPrDefault></w:docDefaults>");
}

/// One `<w:style w:type="paragraph">` from the model.
fn emit_paragraph_style(id: &str, def: &engine::ParagraphStyle, out: &mut String) {
    emit_style_open(
        &StyleHead {
            kind: "paragraph",
            id,
            is_default: def.is_default,
            name: &def.name,
            based_on: def.based_on.as_deref(),
            next: def.next.as_deref(),
            link: def.link.as_deref(),
            gallery: &def.gallery,
        },
        out,
    );
    /* Issue #451 — the style's list binding (`List Bullet`, a numbered
    heading) is its `<w:numPr>`, in schema order with the rest. */
    emit_ppr(&def.para, None, def.para.list_item, None, None, out);
    emit_style_rpr(&def.run, out);
    out.push_str("</w:style>");
}

/// Issue #801 — one `<w:style w:type="character">` from the model.
fn emit_character_style(def: &CharacterStyle, out: &mut String) {
    emit_style_open(
        &StyleHead {
            kind: "character",
            id: &def.id,
            is_default: def.is_default,
            name: &def.name,
            based_on: def.based_on.as_deref(),
            next: None,
            link: def.link.as_deref(),
            gallery: &def.gallery,
        },
        out,
    );
    emit_style_rpr(&def.run, out);
    out.push_str("</w:style>");
}

/// The `<w:rPr>` of a style.
fn emit_style_rpr(run: &SpanStyle, out: &mut String) {
    emit_rpr(&definition_run(run), out);
}

/// What a style says of text, with its languages, which are only read of a run.
/// A run brings their bytes along, and so does a style of a `.doc` (issue
/// #1365); one that was read from a `.docx` keeps none, so they are written from
/// what was read (#1375).
fn definition_run(run: &SpanStyle) -> SpanStyle {
    let mut run = run.clone();
    let kept = engine::GrabBag::fragments_of(&run.grab_bag);
    if let Some(lang) = run.lang.as_deref().map(lang_xml)
        && !kept.iter().any(|f| fragment_qname(f) == b"w:lang")
    {
        engine::GrabBag::push_into(&mut run.grab_bag, lang.into_bytes());
    }
    run
}

/// `<w:lang>`, as Word orders its attributes.
fn lang_xml(lang: &engine::Lang) -> String {
    let mut out = String::from("<w:lang");
    for (name, tag) in [
        ("w:val", &lang.val),
        ("w:eastAsia", &lang.east_asia),
        ("w:bidi", &lang.bidi),
    ] {
        if let Some(tag) = tag {
            out.push_str(&format!(" {name}=\""));
            push_escaped_attr(tag, &mut out);
            out.push('"');
        }
    }
    out.push_str("/>");
    out
}

/// What a `<w:style>` says before its properties.
struct StyleHead<'a> {
    kind: &'a str,
    id: &'a str,
    is_default: bool,
    name: &'a str,
    based_on: Option<&'a str>,
    next: Option<&'a str>,
    link: Option<&'a str>,
    gallery: &'a engine::style_gallery::StyleGallery,
}

/// The start tag of a `<w:style>` built from the model and its children up
/// to `<w:pPr>` / `<w:rPr>`, CT_Style order.
fn emit_style_open(head: &StyleHead<'_>, out: &mut String) {
    out.push_str("<w:style w:type=\"");
    out.push_str(head.kind);
    out.push('"');
    /* Issue #556 — the default style keeps its claim (Word's attribute
    order: type, default, styleId). */
    if head.is_default {
        out.push_str(" w:default=\"1\"");
    }
    /* Issue #1298 — a style Word has no name of its own for. */
    if !head.name.is_empty() && !engine::style_gallery::is_builtin_name(head.name) {
        out.push_str(" w:customStyle=\"1\"");
    }
    out.push_str(" w:styleId=\"");
    push_escaped_attr(head.id, out);
    out.push_str("\">");
    /* Issue #297 — the display name as read (`heading 1`), not the
    id; a style read without `<w:name>` (empty name) stays without.
    Issue #277 — CT_Style order: name, aliases, basedOn, next, link. */
    for (element, value) in [
        ("w:name", Some(head.name).filter(|n| !n.is_empty())),
        ("w:basedOn", head.based_on),
        ("w:next", head.next),
        ("w:link", head.link),
    ] {
        if let Some(value) = value {
            out.push('<');
            out.push_str(element);
            out.push_str(" w:val=\"");
            push_escaped_attr(value, out);
            out.push_str("\"/>");
        }
    }
    /* Issue #658 — the user-interface children, CT_Style order: hidden,
    uiPriority, semiHidden, unhideWhenUsed, qFormat (after
    autoRedefine, which is not modelled). A source style keeps the bytes of
    those that did not change through the styles.xml patch. */
    gallery_children(head.gallery).for_each(|(_, child)| out.push_str(&child));
}

/// The children of a `<w:style>` that say where a menu lists it, by name, in
/// their order.
fn gallery_children(
    g: &engine::StyleGallery,
) -> impl Iterator<Item = (&'static str, String)> + use<> {
    let flag = |name: &'static str, on: bool| on.then(|| (name, format!("<{name}/>")));
    let priority = |p: i32| ("w:uiPriority", format!("<w:uiPriority w:val=\"{p}\"/>"));
    let children = [
        flag("w:hidden", g.hidden),
        g.ui_priority.map(priority),
        flag("w:semiHidden", g.semi_hidden),
        flag("w:unhideWhenUsed", g.unhide_when_used),
        flag("w:qFormat", g.q_format),
    ];
    children.into_iter().flatten()
}

/// Emit a paragraph's `<w:pPr>`, children in the TRUE CT_PPrBase schema
/// sequence (ECMA-376 §17.3.1.26): pStyle → keepNext → keepLines →
/// pageBreakBefore → numPr → pBdr → shd → tabs → bidi → spacing → ind →
/// jc, then (CT_PPr) `sectPr` as the final child. Phase 3 (#40) fixed
/// the pre-existing ordering drift here (numPr used to trail; shd sat
/// after spacing; bidi after jc) — strict OOXML validators reject the
/// old sequence.
fn emit_ppr(
    props: &ParaProperties,
    style_id: Option<&str>,
    list_item: Option<engine::NumPr>,
    section_end: Option<&engine::SectionProps>,
    source: Option<&[u8]>,
    out: &mut String,
) {
    emit_ppr_in(
        is_rtl(props),
        props,
        style_id,
        list_item,
        section_end,
        source,
        out,
    );
}

/// [`emit_ppr`] of a paragraph that is right-to-left (`rtl`), whoever says so.
fn emit_ppr_in(
    rtl: bool,
    props: &ParaProperties,
    style_id: Option<&str>,
    list_item: Option<engine::NumPr>,
    section_end: Option<&engine::SectionProps>,
    source: Option<&[u8]>,
    out: &mut String,
) {
    if *props == ParaProperties::default()
        && style_id.is_none()
        && list_item.is_none()
        && section_end.is_none()
    {
        return;
    }
    let mut ch = ppr_children_in(rtl, props, style_id, list_item, section_end);
    ch.adopt(source, crate::schema::ct_ppr::fold_ppr_child);
    ch.finish("w:pPr", out);
}

fn is_rtl(props: &ParaProperties) -> bool {
    props.direction == Some(TextDirection::Rtl)
}

/// The children [`emit_ppr`] writes for this model state, each at its
/// CT_PPrBase rank, the grab bag's included (no source adoption). Issue
/// #419 — also what [`ppr_splice`] compares, for the recorded and the
/// live state, child by child.
fn ppr_children(
    props: &ParaProperties,
    style_id: Option<&str>,
    list_item: Option<engine::NumPr>,
    section_end: Option<&engine::SectionProps>,
) -> PrChildren {
    ppr_children_in(is_rtl(props), props, style_id, list_item, section_end)
}

/// [`ppr_children`] for a paragraph that is right-to-left (`rtl`) without
/// saying so itself: which side its `<w:start>` edge stands on follows the
/// direction it has, not the `<w:bidi>` it writes (issue #431).
fn ppr_children_in(
    rtl: bool,
    props: &ParaProperties,
    style_id: Option<&str>,
    list_item: Option<engine::NumPr>,
    section_end: Option<&engine::SectionProps>,
) -> PrChildren {
    /* Issue #84 — children are collected with their CT_PPrBase rank and
    emitted sorted, so preserved grab-bag fragments (`<w:framePr>`,
    `<w:widowControl>`, `<w:cnfStyle>`, the paragraph-mark `<w:rPr>`, …)
    slot in where the strict sequence requires them. */
    let rank = ppr_child_rank;
    let mut ch = PrChildren::new();
    if let Some(id) = style_id {
        let mut s = String::from("<w:pStyle w:val=\"");
        /* Style ids are XML names — no `<`/`>`/`&`/`"` per OOXML — but
        defensively escape so a malformed id can't break the file. */
        push_escaped_attr(id, &mut s);
        s.push_str("\"/>");
        ch.push(rank(b"w:pStyle"), s);
    }
    /* Issue #178 — tri-state: `Some(false)` must round-trip as an
    explicit `w:val="0"`, not silent omission (omission means "inherit",
    which a style cascade can resolve to ON). */
    for (name, said) in [
        ("w:keepNext", props.keep_next),
        ("w:keepLines", props.keep_lines),
        ("w:pageBreakBefore", props.page_break_before),
    ] {
        if let Some(on) = said {
            let off = if on { "" } else { " w:val=\"0\"" };
            ch.push(rank(name.as_bytes()), format!("<{name}{off}/>"));
        }
    }
    /* Sprint 13 (#12) — `<w:numPr>` carries list membership. CT_PPrBase
    places numPr directly after pageBreakBefore (framePr/widowControl,
    which we don't model, sit between — and now ride the grab bag). */
    if let Some(engine::NumPr { num_id, ilvl }) = list_item {
        /* Issue #651 — only the halves this level spells. */
        let mut s = String::from("<w:numPr>");
        if let Some(v) = ilvl {
            s.push_str(&format!("<w:ilvl w:val=\"{v}\"/>"));
        }
        if let Some(v) = num_id {
            s.push_str(&format!("<w:numId w:val=\"{v}\"/>"));
        }
        s.push_str("</w:numPr>");
        ch.push(rank(b"w:numPr"), s);
    }
    /* Audit gap A.M4 — `<w:pBdr>` paragraph borders. Each edge with a
    populated stroke emits as a child; absent edges silently omit. */
    if let Some(b) = props.borders.as_ref() {
        let mut s = String::from("<w:pBdr>");
        /* Issue #352 — an edge the source spelled `<w:start>` / `<w:end>`
        keeps that spelling: the leading edge (left in LTR, right in RTL)
        is `start`, the trailing one `end`. */
        let sp = props.border_spelling;
        let (left_name, right_name) = match (rtl, sp.start, sp.end) {
            (false, start, end) => (
                if start { "w:start" } else { "w:left" },
                if end { "w:end" } else { "w:right" },
            ),
            (true, start, end) => (
                if end { "w:end" } else { "w:left" },
                if start { "w:start" } else { "w:right" },
            ),
        };
        /* CT_PBdr is a sequence: top, start|left, bottom, end|right — rank
        by the NAME written, not the physical slot (an RTL `start` edge
        sits in the right slot but must precede `bottom`). */
        let name_rank = |n: &str| match n {
            "w:start" | "w:left" => 1,
            "w:end" | "w:right" => 3,
            _ => 0,
        };
        let mut edges = [
            (0, "w:top", &b.top),
            (name_rank(left_name), left_name, &b.left),
            (2, "w:bottom", &b.bottom),
            (name_rank(right_name), right_name, &b.right),
        ];
        engine::sort::by_key(&mut edges, |(rank, _, _)| *rank);
        for (_, name, stroke) in edges {
            emit_border_edge(name, stroke, &mut s);
        }
        emit_border_edge("w:between", &b.inside_h, &mut s);
        s.push_str("</w:pBdr>");
        ch.push(rank(b"w:pBdr"), s);
    }
    if let Some(shd) = shd_xml(props.shading, props.shading_pattern.as_ref()) {
        ch.push(rank(b"w:shd"), shd);
    }
    /* Audit gap A.M3 — `<w:tabs>` custom stops, child order preserved.
    Empty list ⇒ no element. `Clear` kind round-trips so a user-defined
    clear-of-an-inherited-stop survives a save. */
    if !props.tab_stops.is_empty() {
        let mut s = String::from("<w:tabs>");
        for stop in &props.tab_stops {
            let val = match stop.kind {
                engine::TabKind::Left => "left",
                engine::TabKind::Center => "center",
                engine::TabKind::Right => "right",
                engine::TabKind::Decimal => "decimal",
                engine::TabKind::Clear => "clear",
                engine::TabKind::Bar => "bar",
            };
            let pos_twips = (stop.position_pt * 20.0).round() as i32;
            /* Issue #81 — `w:leader` sits between `w:val` and `w:pos`
            (the attribute order Word writes). */
            let leader = if stop.leader.is_none() {
                String::new()
            } else {
                format!(" w:leader=\"{}\"", stop.leader.as_ooxml())
            };
            s.push_str(&format!(
                "<w:tab w:val=\"{val}\"{leader} w:pos=\"{pos_twips}\"/>"
            ));
        }
        s.push_str("</w:tabs>");
        ch.push(rank(b"w:tabs"), s);
    }
    if let Some(d) = props.direction {
        let s = match d {
            TextDirection::Rtl => "<w:bidi/>",
            /* LTR is the default; we still emit `<w:bidi w:val="false"/>` so
            an explicit user override round-trips faithfully. */
            TextDirection::Ltr => "<w:bidi w:val=\"false\"/>",
        };
        ch.push(rank(b"w:bidi"), s.into());
    }
    /* `<w:spacing>` carries both before/after gaps and the line rule. We
    omit the element entirely when none of its attributes are set. Issue
    #623 — an explicit zero IS set: it holds an inherited gap off. */
    let (before, after) = (props.names_space_before(), props.names_space_after());
    let auto = props.auto_spacing;
    if before || after || auto != engine::AutoSpacing::default() || props.line_height.is_some() {
        let mut s = String::from("<w:spacing");
        /* Issue #818 — an automatic gap beside its plain twin. */
        let push_auto = |s: &mut String, name: &str, on: Option<bool>| {
            if let Some(on) = on {
                s.push_str(&format!(" w:{name}Autospacing=\"{}\"", u8::from(on)));
            }
        };
        if before {
            s.push_str(&format!(" w:before=\"{}\"", props.spacing.before_twips));
        }
        push_auto(&mut s, "before", auto.before);
        if after {
            s.push_str(&format!(" w:after=\"{}\"", props.spacing.after_twips));
        }
        push_auto(&mut s, "after", auto.after);
        if let Some(lh) = props.line_height {
            let (line, rule) = match lh {
                LineHeight::Auto { twips } => (twips, "auto"),
                LineHeight::Exact { twips } => (twips, "exact"),
                LineHeight::AtLeast { twips } => (twips, "atLeast"),
            };
            s.push_str(&format!(" w:line=\"{line}\" w:lineRule=\"{rule}\""));
        }
        s.push_str("/>");
        ch.push(rank(b"w:spacing"), s);
    }
    if let Some(s) = ind_xml(&props.indent) {
        ch.push(rank(b"w:ind"), s);
    }
    if let Some(a) = props.alignment {
        ch.push(rank(b"w:jc"), format!("<w:jc w:val=\"{}\"/>", jc_val(a)));
    }
    /* Issue #81 — `<w:outlineLvl>` (the TOC heading cascade): a style's, or
    a paragraph's own where its bag does not spell it ([`keep_own_values`]:
    an inherited level must not be baked in). */
    if let Some(l) = props.outline_level
        && !engine::GrabBag::fragments_of(&props.grab_bag)
            .iter()
            .any(|f| f.starts_with(b"<w:outlineLvl"))
    {
        ch.push(
            rank(b"w:outlineLvl"),
            format!("<w:outlineLvl w:val=\"{l}\"/>"),
        );
    }
    /* Issue #95 — `<w:widowControl>`; same contract as `outlineLvl`
    above. */
    if let Some(on) = props.widow_control
        && !engine::GrabBag::fragments_of(&props.grab_bag)
            .iter()
            .any(|f| f.starts_with(b"<w:widowControl"))
    {
        ch.push(
            rank(b"w:widowControl"),
            if on {
                "<w:widowControl/>".into()
            } else {
                "<w:widowControl w:val=\"0\"/>".into()
            },
        );
    }
    /* Issue #818 — `<w:contextualSpacing>`; same contract as
    `widowControl` above. */
    if let Some(on) = props.contextual_spacing
        && !engine::GrabBag::fragments_of(&props.grab_bag)
            .iter()
            .any(|f| f.starts_with(b"<w:contextualSpacing"))
    {
        ch.push(
            rank(b"w:contextualSpacing"),
            if on {
                "<w:contextualSpacing/>".into()
            } else {
                "<w:contextualSpacing w:val=\"0\"/>".into()
            },
        );
    }
    /* Issue #326 — `<w:suppressAutoHyphens>`; same contract as
    `widowControl` above. */
    if let Some(on) = props.suppress_auto_hyphens
        && !engine::GrabBag::fragments_of(&props.grab_bag)
            .iter()
            .any(|f| f.starts_with(b"<w:suppressAutoHyphens"))
    {
        ch.push(
            rank(b"w:suppressAutoHyphens"),
            if on {
                "<w:suppressAutoHyphens/>".into()
            } else {
                "<w:suppressAutoHyphens w:val=\"0\"/>".into()
            },
        );
    }
    /* Issue #487 — `<w:suppressLineNumbers>`; same contract as
    `suppressAutoHyphens` above. */
    if let Some(on) = props.suppress_line_numbers
        && !engine::GrabBag::fragments_of(&props.grab_bag)
            .iter()
            .any(|f| f.starts_with(b"<w:suppressLineNumbers"))
    {
        ch.push(
            rank(b"w:suppressLineNumbers"),
            if on {
                "<w:suppressLineNumbers/>".into()
            } else {
                "<w:suppressLineNumbers w:val=\"0\"/>".into()
            },
        );
    }
    /* Phase 3 (#40) — a marker paragraph's interior `<w:sectPr>`: the
    genuinely-last CT_PPr content child (only the never-emitted
    pPrChange follows it in the schema). */
    if let Some(sect) = section_end {
        let mut s = String::new();
        emit_sect_pr(sect, &mut s);
        ch.push(rank(b"w:sectPr"), s);
    }
    ch.push_bag(&props.grab_bag, ppr_child_rank);
    ch
}

/// `props` with nothing inherited in the children the reader keeps as bytes
/// ([`crate::schema::ct_ppr::ppr_child_is_read_only`]): what the paragraph
/// says of them itself, `own`. Its bag spells it already where it was read
/// from a file; a pasted paragraph has no bag (issue #1103).
fn keep_own_values(props: &mut ParaProperties, own: &ParaProperties) {
    props.outline_level = own.outline_level;
    props.widow_control = own.widow_control;
    props.contextual_spacing = own.contextual_spacing;
    props.suppress_auto_hyphens = own.suppress_auto_hyphens;
    props.suppress_line_numbers = own.suppress_line_numbers;
}

/// Serialize one paragraph. A span-free paragraph with default `props` emits
/// a single default run — byte-identical to the pre-Phase-2 writer, so the
/// round-trip harness's plain fixtures see no drift. A styled paragraph
/// emits one `<w:r>` per maximal (range, style) segment, the default-styled
/// gaps included.
fn serialize_paragraph(para: &Paragraph, out: &mut String, hyperlink_rel_map: &LinkIds) {
    /* Issue #295 — every annotation id this paragraph writes (its verbatim
    or regenerated run / paragraph properties included) becomes a token
    the save resolves package-wide (`revision_ids`). */
    let from = out.len();
    serialize_paragraph_body(para, out, hyperlink_rel_map);
    revision_ids::tokenize_annotations(out, from);
}

fn serialize_paragraph_body(para: &Paragraph, out: &mut String, hyperlink_rel_map: &LinkIds) {
    /* Issues #199 / #106 — the source paragraph's attributes (rsids,
    `w14:paraId` / `w14:textId`) and markup survive regeneration. */
    let markup = para.source_markup.as_deref();
    out.push_str("<w:p");
    if let Some(m) = markup {
        attrs_xml(&m.attrs, out);
    }
    out.push('>');
    let body_from = out.len();
    let source_ppr = markup.and_then(|m| m.ppr.as_ref());
    match source_ppr {
        /* Verified passthrough: the model still holds exactly what these
        bytes produced, so they are the most faithful serialization (and
        the source never baked docDefaults / style spacing into a direct
        `<w:spacing>`). */
        Some(sp) if source_ppr_is_current(sp, para) => push_utf8(&sp.xml, out),
        _ => emit_edited_ppr(para, source_ppr, out),
    }
    /* Issue #81 — paragraph-scoped `_Toc*` bookmarks wrap the content
    (issue #384: unless a verified source marker carries that end). */
    for b in para
        .bookmarks
        .iter()
        .filter(|b| !toc_bookmark_carried(para, &b.name, false))
    {
        out.push_str(&format!(
            "<w:bookmarkStart w:id=\"{}\" w:name=\"",
            b.id.unwrap_or_else(|| bookmark_id(&b.name))
        ));
        push_escaped_attr(&b.name, out);
        out.push_str("\"/>");
    }
    /* `<w:br>` (Phase 2 audit, gap A.12) lives as U+2028 / U+000C in
    `para.text`; the structural `<w:r><w:br/></w:r>` emission needs
    the cut-point walk. The fast path stays open for plain
    paragraphs that carry no overlays AND no break characters. */
    let has_break = para.text.chars().any(|c| {
        BreakKind::of(c).is_some()
            /* Issue #335 — a hyphen element is a leaf of its own; the
            `<w:dir>` / `<w:bdo>` controls become wrappers. */
            || engine::run_content::is_bidi_wrapper_control(c)
            || run_leaf_element(c).is_some()
    });
    let has_source_runs = markup.is_some_and(|m| {
        if m.offsets_valid(para.text.len()) {
            !(m.runs.is_empty() && m.markers.is_empty())
        } else {
            m.markers.iter().any(|mk| mk.role.must_survive())
        }
    });
    if para.spans.is_empty()
        && para.inline_objects.is_empty()
        && para.revisions.is_empty()
        && para.fields.is_empty()
        && para.hyperlinks.is_empty()
        && !has_break
        && !has_source_runs
        && comment_anchors::paragraph_anchors(para)
            .synthesize
            .is_empty()
    {
        /* Issue #384 — a paragraph read from `.docx` with no text has no
        run in its source either: no empty `<w:r>` is minted for it. */
        if !(markup.is_some() && para.text.is_empty()) {
            serialize_run(&para.text, &SpanStyle::default(), out);
        }
    } else {
        emit_styled_runs_with_objects(para, out, hyperlink_rel_map);
    }
    for b in para
        .bookmarks
        .iter()
        .rev()
        .filter(|b| !toc_bookmark_carried(para, &b.name, true))
    {
        out.push_str(&format!(
            "<w:bookmarkEnd w:id=\"{}\"/>",
            b.id.unwrap_or_else(|| bookmark_id(&b.name))
        ));
    }
    /* Issue #384 — nothing inside a source paragraph: Word's (and every
    corpus producer's) self-closing `<w:p …/>`. */
    if markup.is_some() && out.len() == body_from {
        out.pop();
        out.push_str("/>");
        return;
    }
    out.push_str("</w:p>");
}

/// Issue #384 — the start (`end == false`) or end of the paragraph's
/// `_Toc*` bookmark `name` rides a verified source marker
/// ([`engine::SourceMarker::toc_bookmark`]) that the run walk replays at
/// its source position, so the bookmark does not wrap the content there.
fn toc_bookmark_carried(para: &Paragraph, name: &str, end: bool) -> bool {
    let tag: &[u8] = if end {
        b"<w:bookmarkEnd"
    } else {
        b"<w:bookmarkStart"
    };
    para.source_markup.as_deref().is_some_and(|m| {
        m.offsets_valid(para.text.len())
            && m.markers
                .iter()
                .any(|mk| mk.toc_bookmark.as_deref() == Some(name) && mk.xml.starts_with(tag))
    })
}

/// Issues #202 / #556 / #560 — the paragraph properties every style id
/// resolves to through the cascade (`docDefaults` → applied style's
/// `basedOn` chain — the engine's ONE `StyleCascade`), published for the
/// duration of one [`write_docx`] whose output carries the style table
/// (`serialize_paragraph` has no document in hand — the
/// [`WRITE_DEFAULT_GEOMETRY`] pattern). What a paragraph only inherits
/// stays on `styles.xml` ([`own_props`]).
struct InheritedProps {
    /// A paragraph naming no (defined) style: the docDefaults folded with
    /// the default paragraph style (#556).
    unstyled: ParaProperties,
    by_style: HashMap<String, ParaProperties>,
}

impl InheritedProps {
    /// The cascade a `style_id` paragraph is formatted with; an id the
    /// table lacks is formatted like no id at all (issue #556: the
    /// default paragraph style).
    fn of(&self, style_id: Option<&str>) -> &ParaProperties {
        style_id
            .and_then(|id| self.by_style.get(id))
            .unwrap_or(&self.unstyled)
    }
}

thread_local! {
    static WRITE_INHERITED_PROPS: std::cell::RefCell<Option<InheritedProps>> =
        const { std::cell::RefCell::new(None) };
}

/// Clears [`WRITE_INHERITED_PROPS`] when the write ends (early `?`
/// returns included).
struct InheritedPropsScope;

impl Drop for InheritedPropsScope {
    fn drop(&mut self) {
        WRITE_INHERITED_PROPS.with(|c| *c.borrow_mut() = None);
    }
}

/// Publish `doc`'s style cascades for this write. Only when a reader of the
/// written file finds them (`defaults_read_back`: in its `styles.xml`, or in
/// the look a reader gives a file without one, issue #932): otherwise the
/// resolved value stays baked on the paragraph.
fn publish_inherited_props(doc: &DocumentTree, defaults_read_back: bool) -> InheritedPropsScope {
    let table = defaults_read_back.then(|| {
        /* Issue #556 — a paragraph naming no style (or one the table
        lacks) is formatted with the default paragraph style. */
        let cascade = doc.style_cascade();
        InheritedProps {
            unstyled: cascade.para(&doc.style_defaults, None),
            by_style: doc
                .styles
                .keys()
                .map(|id| (id.clone(), cascade.para(&doc.style_defaults, Some(id))))
                .collect(),
        }
    });
    WRITE_INHERITED_PROPS.with(|c| *c.borrow_mut() = table);
    InheritedPropsScope
}

thread_local! {
    /// Issues #199 / #106 — set for the duration of a [`write_docx`]: the
    /// output keeps the source package (its `styles.xml` included, or its
    /// absence), so recorded source `<w:pPr>` / `<w:rPr>` bytes mean what
    /// they meant when read.
    static WRITE_AGAINST_SOURCE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Restores [`WRITE_AGAINST_SOURCE`] when the write ends.
struct AgainstSourceScope(bool);

impl AgainstSourceScope {
    fn enter(trusted: bool) -> Self {
        Self(WRITE_AGAINST_SOURCE.with(|c| c.replace(trusted)))
    }
}

impl Drop for AgainstSourceScope {
    fn drop(&mut self) {
        let prev = self.0;
        WRITE_AGAINST_SOURCE.with(|c| c.set(prev));
    }
}

/// `true` inside [`write_docx`] (see [`WRITE_AGAINST_SOURCE`]); `false` in
/// [`build_minimal_docx`].
pub(crate) fn source_bytes_trusted() -> bool {
    WRITE_AGAINST_SOURCE.with(|c| c.get())
}

/// Issues #217 / #431 / #556 / #560 / #202 — what a paragraph of `style_id`
/// says itself of the properties it shows: `props` (resolved) without what
/// it only INHERITS from its style cascade (`<w:docDefaults>`, the applied
/// paragraph style's chain; the default one, `Normal`, for a paragraph naming
/// no style or an undefined one). Writing an inherited value as direct
/// formatting would pin it against a later style edit, in Word or here.
///
/// A value stays out only when it is exactly the inherited one and the
/// paragraph does not say it (`direct`, its `direct_overrides`), so the
/// re-read resolves the same values from `styles.xml`. The gaps, the indents,
/// the tab stops and the borders cascade one by one and are left out one by
/// one.
///
/// The list binding needs no step here: the callers write the paragraph's OWN
/// `<w:numPr>` (`Paragraph::direct_list_binding`, issue #630). Outside a save
/// that carries the style table everything stays, but for the read-only
/// fields, whose elements ride the grab bag.
fn own_props(
    props: &ParaProperties,
    direct: Option<&ParaProperties>,
    style_id: Option<&str>,
) -> ParaProperties {
    let rtl = is_rtl(props);
    let mut p = props.clone();
    keep_own_values(&mut p, direct.unwrap_or(&ParaProperties::default()));
    WRITE_INHERITED_PROPS.with(|c| {
        let table = c.borrow();
        if let (Some(table), Some(direct)) = (table.as_ref(), direct) {
            leave_inherited(&mut p, direct, table.of(style_id), rtl);
        }
    });
    p
}

/// Clear (to "not written") every value of `p` (right-to-left when `rtl`) that
/// is exactly the `inherited` one and that `direct` does not name.
fn leave_inherited(
    p: &mut ParaProperties,
    direct: &ParaProperties,
    inherited: &ParaProperties,
    rtl: bool,
) {
    macro_rules! omit {
        ($($field:ident),+ ; $direct_unset:expr) => {
            if ($(&p.$field,)+) == ($(&inherited.$field,)+) && $direct_unset {
                $(p.$field = Default::default();)+
            }
        };
    }
    /* Exhaustive: a new `ParaProperties` field does not compile here until it
    is classified. */
    let ParaProperties {
        alignment,
        indent,
        spacing: _,
        spacing_zero: _,
        auto_spacing,
        line_height,
        keep_next,
        keep_lines,
        page_break_before,
        shading,
        shading_pattern,
        direction,
        tab_stops,
        // `leave_inherited_borders`.
        borders: _,
        border_spelling: _,
        // `Paragraph::direct_list_binding` is written (#630).
        list_item: _,
        // Direct only: style definitions carry no bag (issue #84).
        grab_bag: _,
        // Issue #382 — direct only, like the bag; the `<w:pPrChange>`
        // element itself rides `grab_bag`.
        change: _,
        // The paragraph's own already ([`keep_own_values`]).
        outline_level: _,
        widow_control: _,
        contextual_spacing: _,
        suppress_auto_hyphens: _,
        suppress_line_numbers: _,
    } = direct;
    omit!(alignment; alignment.is_none());
    /* Issue #819 — each part of the indent on its own. */
    p.indent = p.indent.without_inherited(&inherited.indent, indent);
    /* Issue #623 — `<w:spacing>` cascades per attribute, so each gap is left
    out on its own. */
    if !direct.names_space_before() && p.spacing.before_twips == inherited.spacing.before_twips {
        p.spacing.before_twips = 0;
        p.spacing_zero.before = false;
    }
    if !direct.names_space_after() && p.spacing.after_twips == inherited.spacing.after_twips {
        p.spacing.after_twips = 0;
        p.spacing_zero.after = false;
    }
    /* Issue #818 — the automatic gaps likewise, each on its own. */
    if auto_spacing.before.is_none() && p.auto_spacing.before == inherited.auto_spacing.before {
        p.auto_spacing.before = None;
    }
    if auto_spacing.after.is_none() && p.auto_spacing.after == inherited.auto_spacing.after {
        p.auto_spacing.after = None;
    }
    omit!(line_height; line_height.is_none());
    omit!(keep_next; keep_next.is_none());
    omit!(keep_lines; keep_lines.is_none());
    omit!(page_break_before; page_break_before.is_none());
    omit!(shading, shading_pattern; shading.is_none() && shading_pattern.is_none());
    omit!(direction; direction.is_none());
    p.tab_stops = own_tab_stops(&p.tab_stops, tab_stops, &inherited.tab_stops);
    p.leave_inherited_borders(direct, inherited, rtl);
}

/// The `<w:pPr>` of a paragraph that is not as it was read: what it says
/// itself ([`own_props`]), in its source element with only the changed
/// children replaced (issue #419), or, with no source to splice into, alone.
fn emit_edited_ppr(para: &Paragraph, source: Option<&SourcePPr>, out: &mut String) {
    /* A snapshot from before issue #841 does not know what its source said:
    both sides of the splice stay resolved. */
    let direct =
        Some(&para.direct_overrides).filter(|_| source.is_none_or(|sp| sp.direct.is_some()));
    let mut props = own_props(&para.props, direct, para.style_id.as_deref());
    /* Issue #293 — the mark's rPr spells the modeled mark style. */
    if let Some(p) = with_mark_style(&props, para.mark_style.as_deref()) {
        props = p;
    }
    /* Issues #262 / #303 — the paragraph-mark revisions re-enter the
    mark's rPr, all of them, in order. */
    let tags = ChangeTags::of(para);
    if !para.mark_revisions.is_empty() {
        props = with_mark_revisions(&props, &para.mark_revisions, &tags);
    }
    /* Issue #662 — an engine-made paragraph-property change is the
    `<w:pPrChange>` (its last child). */
    if let Some(p) = format_change::with_props_change(&props, para) {
        props = p;
    }
    match source.and_then(|sp| splice_source_ppr(sp, para, &props, &tags)) {
        Some(xml) => out.push_str(&xml),
        None => emit_ppr_in(
            is_rtl(&para.props),
            &props,
            para.style_id.as_deref(),
            /* Issue #630 — the paragraph's OWN `<w:numPr>`: a list only
            its style binds stays on `styles.xml`. */
            para.direct_list_binding(),
            para.section_end.as_deref(),
            source.map(|sp| sp.xml.as_slice()),
            out,
        ),
    }
}

/// Issue #1073 — the tab stops a paragraph that shows `shown` has to spell
/// where its styles give `inherited`: its `direct` ones, as long as the two
/// make up what it shows (a tree built by hand has none on record).
fn own_tab_stops(shown: &[TabStop], direct: &[TabStop], inherited: &[TabStop]) -> Vec<TabStop> {
    if tab_stops::over(inherited.to_vec(), direct.to_vec()) == shown {
        direct.to_vec()
    } else {
        tab_stops::own_for(shown, inherited, direct)
    }
}

/// `<w:ind>` for `ind`, `None` when it says nothing. Issue #819 — a part
/// set to zero on purpose is written as `"0"`: it holds an inherited indent
/// off. Shared by paragraphs, styles and the numbering levels.
///
/// Issue #1203 — `w:left` / `w:right` (the leading and the trailing side) are
/// Word's own spelling and the only one Word for the web reads: a list saved
/// with `w:start` stood there without its indent. `w:start` / `w:end` belong
/// to a Strict package.
pub(crate) fn ind_xml(ind: &engine::Indent) -> Option<String> {
    if !(ind.names_start() || ind.names_end() || ind.names_first_line()) {
        return None;
    }
    let (start, end) = if writes_strict() {
        ("w:start", "w:end")
    } else {
        ("w:left", "w:right")
    };
    let mut s = String::from("<w:ind");
    if ind.names_start() {
        s.push_str(&format!(" {start}=\"{}\"", ind.start_twips));
    }
    if ind.names_end() {
        s.push_str(&format!(" {end}=\"{}\"", ind.end_twips));
    }
    if ind.hanging_twips != 0 {
        s.push_str(&format!(" w:hanging=\"{}\"", ind.hanging_twips));
    } else if ind.names_first_line() {
        s.push_str(&format!(" w:firstLine=\"{}\"", ind.first_line_twips));
    }
    s.push_str("/>");
    Some(s)
}

/// Issues #199 / #106 — the recorded source `<w:pPr>` still describes the
/// paragraph: every model input of [`emit_ppr`] equals what the reader
/// built from those bytes, and no section marker rides the paragraph or
/// the bytes (issue #419: a section paragraph's pPr is recorded for the
/// per-child splice, never replayed whole).
///
/// Only inside [`write_docx`] ([`source_bytes_trusted`]): the recorded
/// bytes lean on the source package's `styles.xml` (a bare `<w:pStyle>`),
/// which an engine-authored minimal package does not ship — there the
/// resolved properties stay baked.
fn source_ppr_is_current(sp: &SourcePPr, para: &Paragraph) -> bool {
    source_bytes_trusted()
        && para.section_end.is_none()
        /* Issue #419 — a recorded pPr may hold the source section marker
        (a split's left half inherits it): never replayed whole. */
        && !sp.xml.windows(9).any(|w| w == b"<w:sectPr")
        && sp.props == para.props
        /* Issue #217 — a value the paragraph now says itself is written,
        also one that its style gives. */
        && sp.direct.as_deref().is_none_or(|d| *d == para.direct_overrides)
        && sp.style_id == para.style_id
        /* Issue #630 — the bytes spell the paragraph's own binding. */
        && sp.list_item == para.direct_list_binding()
        /* Issues #262 / #303 — the bytes spell the paragraph-mark
        revisions. */
        && sp.mark_revisions == para.mark_revisions
        /* Issue #293 — and the mark's run properties. */
        && mark_rpr_is_current(&para.props, para.mark_style.as_deref())
}

/// Issue #419 — `sp` (the paragraph's recorded `<w:pPr>`) with only the
/// children whose meaning changed re-emitted from `live` (what
/// [`emit_edited_ppr`] writes: the paragraph's own properties, mark style and
/// revisions folded in): see [`ppr_splice`]. The recorded side goes through
/// the same transformations, so an unchanged child compares equal. Only inside [`write_docx`] ([`source_bytes_trusted`]); `None`
/// when the source bytes cannot be split.
fn splice_source_ppr(
    sp: &SourcePPr,
    para: &Paragraph,
    live: &ParaProperties,
    tags: &ChangeTags,
) -> Option<String> {
    if !source_bytes_trusted() {
        return None;
    }
    /* Both sides stand on the paragraph's style of today (issue #841). */
    let mut rec = own_props(&sp.props, sp.direct.as_deref(), para.style_id.as_deref());
    if !sp.mark_revisions.is_empty() {
        rec = with_mark_revisions(&rec, &sp.mark_revisions, tags);
    }
    let live_children = ppr_children_in(
        is_rtl(&para.props),
        live,
        para.style_id.as_deref(),
        para.direct_list_binding(),
        para.section_end.as_deref(),
    );
    let rec_children = ppr_children_in(
        is_rtl(&sp.props),
        &rec,
        sp.style_id.as_deref(),
        sp.list_item,
        None,
    );
    ppr_splice::splice_ppr(&sp.xml, &rec_children.items, &live_children.items)
}

/// Issue #293 — the paragraph-mark `<w:rPr>` fragment riding the pPr
/// grab bag, if any.
pub(crate) fn mark_rpr_fragment(props: &ParaProperties) -> Option<&[u8]> {
    engine::GrabBag::fragments_of(&props.grab_bag)
        .iter()
        .find(|f| fragment_qname(f) == b"w:rPr")
        .map(Vec::as_slice)
}

/// Issue #293 — `true` while the mark `<w:rPr>` in `props`' bag (or its
/// absence) still spells `mark` (`Paragraph::mark_style`); a `None` mark is
/// not modeled — the bag is the truth.
fn mark_rpr_is_current(props: &ParaProperties, mark: Option<&SpanStyle>) -> bool {
    let spelled = || mark_rpr_fragment(props).map(mark_rpr_style);
    mark.is_none_or(|mark| spelled().unwrap_or_default() == *mark)
}

/// Issue #293 — `props` with the mark `<w:rPr>` fragment regenerated from
/// `mark` when the recorded one no longer spells it (`None` when it
/// still does), each unchanged child in its source spelling
/// ([`emit_rpr_adopting`]). A mark with nothing to say drops the fragment.
fn with_mark_style(props: &ParaProperties, mark: Option<&SpanStyle>) -> Option<ParaProperties> {
    if mark_rpr_is_current(props, mark) {
        return None;
    }
    let mut rpr = String::new();
    emit_rpr_adopting(mark?, mark_rpr_fragment(props), &mut rpr);
    let mut p = props.clone();
    let bag = p.grab_bag.get_or_insert_with(Default::default);
    let at = bag
        .fragments
        .iter()
        .position(|f| fragment_qname(f) == b"w:rPr");
    match (at, rpr.is_empty()) {
        (Some(i), true) => {
            bag.fragments.remove(i);
        }
        (Some(i), false) => bag.fragments[i] = rpr.into_bytes(),
        (None, false) => bag.fragments.push(rpr.into_bytes()),
        (None, true) => {}
    }
    if bag.fragments.is_empty() {
        p.grab_bag = None;
    }
    Some(p)
}

/// Issues #262 / #303 — `props` with the paragraph-mark revisions `revs`
/// put back into the mark's `<w:rPr>` (which rides the pPr grab bag):
/// the first children of the recorded rPr fragment (CT_ParaRPr opens
/// with the track-change elements), or a fresh `<w:rPr>` fragment when
/// the mark had none. Emitted in schema order (`EG_ParaRPrTrackChanges`:
/// `ins`, `del`, `moveFrom`, `moveTo`) — a model order that differs (an
/// engine-recorded deletion of a moved-in mark) is stably re-ranked.
///
/// Issue #372 — the mark's formatting change (a `FormatChange`, read from
/// or recorded as the mark `<w:rPrChange>`) goes LAST: CT_ParaRPr closes
/// with it. A fragment that still spells one (a snapshot from before the
/// reader lifted it) keeps its own.
fn with_mark_revisions(
    props: &ParaProperties,
    revs: &[Revision],
    tags: &ChangeTags,
) -> ParaProperties {
    let rank = |k: RevisionKind| match k {
        RevisionKind::Insert | RevisionKind::FormatChange => 0,
        RevisionKind::Delete => 1,
        RevisionKind::MoveFrom => 2,
        RevisionKind::MoveTo => 3,
    };
    let mut ordered: Vec<&Revision> = revs
        .iter()
        .filter(|r| r.kind != RevisionKind::FormatChange)
        .collect();
    engine::sort::by_key(&mut ordered, |r| rank(r.kind));
    let mut head = String::new();
    for rev in ordered {
        head.push_str(&tags.start(rev));
        head.push_str("/>");
    }
    let mut p = props.clone();
    let bag = p.grab_bag.get_or_insert_with(Default::default);
    let rpr = bag
        .fragments
        .iter_mut()
        .find(|f| fragment_qname(f) == b"w:rPr");
    let spells_change = rpr
        .as_deref()
        .is_some_and(|f| f.windows(12).any(|w| w == b"<w:rPrChange"));
    let tail = match revs.iter().find(|r| r.kind == RevisionKind::FormatChange) {
        Some(rev) if !spells_change => format_change::rpr_change_xml(rev, &tags.start(rev)),
        _ => String::new(),
    };
    if head.is_empty() && tail.is_empty() {
        return props.clone();
    }
    match rpr {
        Some(frag) => {
            let Some(gt) = frag.iter().position(|&b| b == b'>') else {
                return props.clone();
            };
            if frag[..gt].ends_with(b"/") {
                /* `<w:rPr …/>` → `<w:rPr …>REV</w:rPr>`. */
                let mut out = frag[..gt - 1].to_vec();
                out.push(b'>');
                out.extend_from_slice(head.as_bytes());
                out.extend_from_slice(tail.as_bytes());
                out.extend_from_slice(b"</w:rPr>");
                *frag = out;
            } else {
                if !tail.is_empty() {
                    let Some(close) = frag.windows(8).rposition(|w| w == b"</w:rPr>") else {
                        return props.clone();
                    };
                    frag.splice(close..close, tail.bytes());
                }
                frag.splice(gt + 1..gt + 1, head.bytes());
            }
        }
        None => bag
            .fragments
            .push(format!("<w:rPr>{head}{tail}</w:rPr>").into_bytes()),
    }
    p
}

/// Issue #81 — a stable `w:id` for an engine-emitted bookmark. Ids are
/// document-unique in OOXML; passthrough paragraphs keep their own small
/// ids, so engine ids live in a disjoint high range derived from the
/// (unique) name — stateless, deterministic across saves.
fn bookmark_id(name: &str) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    for b in name.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    1_000_000_000 + (h % 1_000_000_000)
}

/// Walk the paragraph as a single ordered pass weaving three orthogonal
/// overlays:
///
/// 1. **Style spans** — each contiguous byte range carries a `SpanStyle`
///    that becomes the run's `<w:rPr>`.
/// 2. **Inline objects** — anchored at a single U+FFFC byte; emit the
///    object's own run shape (`<w:drawing>`, `<w:footnoteReference>`, …)
///    in place of the anchor character.
/// 3. **Revisions** — `<w:ins>` / `<w:del>` wrappers covering byte
///    ranges that group one-or-more `<w:r>` children. When a run sits
///    inside a `<w:del>`, its `<w:t>` switches to `<w:delText>`.
///
/// **Emission algorithm.** All three overlays contribute *cut points*
/// into a sorted, deduped position set. The walk advances one segment
/// `[lo, hi)` at a time. Before emitting a segment we sync the open
/// revision stack to position `lo`:
///
/// - Pop (close) any revision whose `end <= lo`. Stack discipline
///   guarantees innermost-first close order, so the emitted XML is
///   well-formed for properly-nested input (reader builds the input
///   via its own balanced stack, so this invariant holds in practice).
/// - Push (open) any revision whose `start <= lo && end > lo` that is
///   not yet on the stack. Multiple revisions opening at the same
///   position are sorted `(start ASC, end DESC)` so the outermost
///   opens first — keeps `<w:ins><w:del>…</w:del></w:ins>` nesting
///   visually consistent with the reader's stack order.
///
/// After sync, the segment emits exactly one element: an inline object
/// (when `lo` is anchor-aligned) or a single `<w:r>` for `text[lo..hi)`
/// at the style resolved at `lo`. The `in_del` flag — true when *any*
/// `Delete` revision is currently on the stack — switches the `<w:t>`
/// element to `<w:delText>`.
///
/// At end-of-text every still-open revision flushes its close in
/// stack-LIFO order.
fn emit_styled_runs_with_objects(para: &Paragraph, sink: &mut String, hyperlink_rel_map: &LinkIds) {
    let len = para.text.len();
    let tags = ChangeTags::of(para);

    /* Cut-point set: paragraph bounds, every span edge, every inline
    object anchor + its 3-byte trailing edge, every revision boundary.
    BTreeSet sorts + dedups in one pass. */
    let mut cuts: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
    cuts.insert(0);
    cuts.insert(len);
    for s in &para.spans {
        cuts.insert((s.start as usize).min(len));
        cuts.insert((s.end as usize).min(len));
    }
    for o in &para.inline_objects {
        let at = (o.at as usize).min(len);
        cuts.insert(at);
        cuts.insert((at + OBJECT_REPLACE_UTF8.len()).min(len));
    }
    /* The pieces of a tracked change too: a control that is written wider than
    it was no longer cuts the text where the change is cut (issue #273). */
    let wrapping_revs = wrapping_revisions(para);
    for r in para.revisions.iter().chain(&wrapping_revs) {
        cuts.insert((r.start as usize).min(len));
        cuts.insert((r.end as usize).min(len));
    }
    for h in &para.hyperlinks {
        cuts.insert((h.start as usize).min(len));
        cuts.insert((h.end as usize).min(len));
    }
    for f in &para.fields {
        cuts.insert((f.start as usize).min(len));
        cuts.insert((f.end as usize).min(len));
    }
    /* Issues #199 / #106 — the source run boundaries (so adjacent source
    runs that coalesced into one span come back as their own `<w:r>`,
    each with its own attributes) and the in-paragraph markers. Only
    offsets still in sync with the text, on a char boundary. */
    let markup: Option<&SourceMarkup> = para
        .source_markup
        .as_deref()
        .filter(|m| m.offsets_valid(len));
    let source_runs: &[SourceRun] = markup.map_or(&[], |m| m.runs.as_slice());
    let markers = positioned_markers(para, &wrapper_ranges(para));
    let mut marker_cursor = 0usize;
    let synth = comment_anchors::paragraph_anchors(para).synthesize;
    let mut synth_cursor = 0usize;
    for a in &synth {
        if para.text.is_char_boundary(a.at as usize) {
            cuts.insert(a.at as usize);
        }
    }
    /* One positioned piece: a verbatim marker (an END of a comment may
    need its reference run synthesized right behind it) or a synthesized
    tree endpoint. */
    let push_marker = |m: &OutMarker<'_>, out: &mut String| {
        push_utf8(m.xml, out);
        if let Some(c) = m.comment
            && c.kind == engine::CommentAnchorKind::RangeEnd
        {
            comment_anchors::after_range_end(c.id, false, out);
        }
    };
    let push_synth = |a: &comment_anchors::TreeAnchor, out: &mut String| {
        comment_anchors::push_range_marker(a.kind, a.id, out);
        if a.kind == engine::CommentAnchorKind::RangeEnd {
            comment_anchors::after_range_end(a.id, true, out);
        }
    };
    for r in source_runs {
        for b in [r.start as usize, r.end as usize] {
            if b <= len && para.text.is_char_boundary(b) {
                cuts.insert(b);
            }
        }
    }
    for m in &markers {
        if para.text.is_char_boundary(m.at) {
            cuts.insert(m.at);
        }
    }
    let run_source = |lo: usize| -> Option<RunSource<'_>> {
        source_runs
            .iter()
            .find(|r| (r.start as usize) <= lo && lo < r.end as usize)
            .map(|run| RunSource {
                run,
                first: run.start as usize == lo,
            })
    };
    /* Audit gaps A.12 / A.M5 — a break and a tab are characters of the text
    here (U+2028, U+000C, U+000E, U+000D; U+0009) and elements of a run in
    the file, never the bare character, which Word would draw as a
    "missing-glyph" box. Issue #871 — a break the source spelled with more
    than its kind (`w:clear`) keeps its own element. */
    let source_elements: std::collections::HashMap<usize, &[u8]> = markup
        .map_or(&[][..], |m| m.markers.as_slice())
        .iter()
        .filter(|mk| mk.role == engine::MarkerRole::Break)
        .map(|mk| (mk.at as usize, mk.xml.as_slice()))
        .collect();
    let break_element = |at: usize, kind: BreakKind| -> &str {
        source_elements
            .get(&at)
            .filter(|xml| kind.is_spelled_by(xml))
            .and_then(|xml| std::str::from_utf8(xml).ok())
            .unwrap_or(kind.element())
    };
    /* Issue #335 — a tab and the soft / non-breaking hyphens ride the same
    mechanic: each is its own leaf (`<w:softHyphen/>` /
    `<w:noBreakHyphen/>`), never the raw character inside a `<w:t>` —
    except inside a source run that spelled them literally
    ([`SourceRun::literal_hyphens`]), which keeps its spelling, element by
    element where it has both (issue #458). */
    let own_element = |at: usize, leaf: &str| -> Option<&str> {
        let name = leaf.strip_suffix("/>")?;
        let xml = std::str::from_utf8(source_elements.get(&at)?).ok()?;
        let rest = xml.strip_prefix(name)?;
        (rest.ends_with("/>") && !rest.contains('<')).then_some(xml)
    };
    /* Issue #450 — what the source runs hold behind their text: where a
    further `<w:t>` of a run begins, with its attributes, and the children
    the model does not read. */
    let mut text_starts: BTreeMap<usize, &str> = BTreeMap::new();
    let mut run_content: BTreeMap<usize, Vec<&[u8]>> = BTreeMap::new();
    for mk in markup.map_or(&[][..], |m| m.markers.as_slice()) {
        let at = mk.at as usize;
        if mk.role != engine::MarkerRole::Inside || !para.text.is_char_boundary(at) {
            continue;
        }
        cuts.insert(at);
        match TextSpelling::attrs_of(&mk.xml).filter(|_| mk.starts_text()) {
            Some(attrs) => {
                text_starts.insert(at, attrs);
            }
            None if links::lost_row_in(&mk.xml) => {}
            None => run_content.entry(at).or_default().push(&mk.xml),
        }
    }
    let mut leaf_at: std::collections::HashMap<usize, &str> = std::collections::HashMap::new();
    let mut bidi_ctrl_at: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for (idx, ch) in para.text.char_indices() {
        if let Some(kind) = BreakKind::of(ch) {
            leaf_at.insert(idx, break_element(idx, kind));
            cuts.insert(idx);
            cuts.insert(idx + ch.len_utf8());
        }
        let literal = || {
            engine::run_content::is_hyphen_character(ch)
                && run_source(idx).is_some_and(|s| s.run.literal_hyphens)
        };
        let leaf = run_leaf_element(ch)
            .and_then(|leaf| own_element(idx, leaf).or_else(|| (!literal()).then_some(leaf)));
        if let Some(leaf) = leaf {
            leaf_at.insert(idx, leaf);
            cuts.insert(idx);
            cuts.insert(idx + ch.len_utf8());
        }
        /* Issue #357 — a `<w:dir>` / `<w:bdo>` control writes no text:
        the wrapper markers (`bidi_wrapper_markers`) carry it. */
        if engine::run_content::is_bidi_wrapper_control(ch) {
            bidi_ctrl_at.insert(idx);
            cuts.insert(idx);
            cuts.insert(idx + ch.len_utf8());
        }
    }
    let cuts: Vec<usize> = cuts.into_iter().collect();

    /* Revisions sorted for stable open-order at any shared start.
    Sprint 14 (#14) — only `Insert` / `Delete` wrap text with
    `<w:ins>` / `<w:del>`; `FormatChange` rides on `<w:rPr>` via
    `<w:rPrChange>` (emitted by `serialize_run`'s rPr block, NOT
    here), so the text-wrap stack must filter it out. */
    let mut sorted_revs: Vec<(usize, &Revision)> = wrapping_revs.iter().enumerate().collect();
    /* Issue #247 — two wrappers over the SAME range (`<w:moveTo><w:del>`
    in Tika-792) open in source order: the reader records a wrapper when
    it CLOSES, so the outer one sits later in `revisions`. */
    engine::sort::by(&mut sorted_revs, |(ia, a), (ib, b)| {
        a.start
            .cmp(&b.start)
            .then(b.end.cmp(&a.end))
            .then(ib.cmp(ia))
    });
    let sorted_revs: Vec<&Revision> = sorted_revs.into_iter().map(|(_, r)| r).collect();

    /* Issue #60 — hyperlinks sorted the same way as revisions. Nesting
    model: hyperlinks wrap revisions (`<w:hyperlink><w:ins>...`: a
    `<w:hyperlink>` may not stand in an `<w:ins>`, so `wrapping_revisions`
    has cut every tracked change at the ends of the links it reaches), so the
    hyperlink open emits *before* the revision open at any shared
    boundary and the hyperlink close emits *after* the revision close —
    the reverse of the field/revision relationship above. */
    let mut sorted_hyperlinks: Vec<&Hyperlink> = links::link_elements(para).collect();
    engine::sort::by(&mut sorted_hyperlinks, |a, b| {
        a.start.cmp(&b.start).then(b.end.cmp(&a.end))
    });

    /* Fields sorted the same way. Nesting model: of a revision and a field
    that start together the longer one is outside, a revision over exactly
    the field wraps it (`<w:ins><w:r><w:fldChar/></w:r></w:ins>`). So an
    updated result (issue #1095: the old one deleted, the new one inserted)
    stands between the field's own characters, which no decision about it
    takes. What was opened last closes first: the number beside each entry
    of the two stacks. Of two fields over the same text the reader names the
    inner one first, the one that ended first. */
    let local = para.fields.iter().filter(|f| f.is_local());
    let mut sorted_fields: Vec<&Field> = local.rev().collect();
    engine::sort::by(&mut sorted_fields, |a, b| {
        a.start.cmp(&b.start).then(b.end.cmp(&a.end))
    });
    /* Issue #81 — multi-paragraph field ends are POINT events, not a
    wrapper: a Head emits begin + instrText + separate at `start`, a
    Tail emits the end fldChar at `end`. They sit outside the hyperlink
    / revision wrappers (Word writes a TOC's begin before the first
    entry's `<w:hyperlink>` and its end after the last one's close). Of
    two at one offset the order is the paragraph's (issue #1171). */
    let ends = para.field_ends().into_iter();
    let span_events: Vec<(usize, &Field)> = ends
        .map(|(at, i)| ((at as usize).min(len), &para.fields[i]))
        .collect();
    let mut span_cursor = 0usize;

    /* Inline object lookup by anchor byte. */
    let obj_at: std::collections::HashMap<usize, &InlineObject> = para
        .inline_objects
        .iter()
        .map(|o| (o.at as usize, o))
        .collect();

    /* Issue #381 — a segment an engine-made tracked formatting change
    covers carries its `<w:rPrChange>` (`format_change`). The cut set
    already splits at every revision boundary. */
    let style_at = |off: usize| -> SpanStyle {
        let style = para
            .spans
            .iter()
            .find(|s| off >= s.start as usize && off < s.end as usize)
            .map(|s| s.style.clone())
            .unwrap_or_default();
        format_change::with_format_change(style, para, off)
    };

    let mut sides = wrapper_sides::Sides::default();
    let mut rev_stack: Vec<(usize, &Revision)> = Vec::new();
    /* Issue #246 — per open field, the source closing bytes chosen when
    it opened (`None`: the standard end run). */
    let mut field_stack: Vec<(usize, &Field, Option<&[u8]>)> = Vec::new();
    let mut opened = 0usize;
    let mut hyperlink_stack: Vec<&Hyperlink> = Vec::new();
    /* Issues #199 / #106 — the `<w:r>` still open in `sink`: consecutive
    text / tab / break segments of ONE source run (same style, same
    deletion state, no markup emitted between them) share it, the way the
    source wrote them (`<w:r><w:tab/><w:t>b</w:t></w:r>`). Every window
    collects its wrapper / marker markup in its own buffer first; any
    markup, and any leaf outside a source run, closes the open run. */
    let mut open_run: Option<(*const SourceRun, SpanStyle, bool)> = None;
    /* Issue #245 — the open source run's trailing pretty-print whitespace. */
    let mut open_run_pad: &[u8] = &[];
    let close_open_run = |open_run: &mut Option<(*const SourceRun, SpanStyle, bool)>,
                          pad: &[u8],
                          sink: &mut String| {
        if open_run.take().is_some() {
            push_utf8(pad, sink);
            sink.push_str("</w:r>");
        }
    };

    for win in cuts.windows(2) {
        let (lo, hi) = (win[0], win[1]);
        if lo >= hi {
            continue;
        }
        let mut window = String::new();
        let out = &mut window;
        /* Issue #384 — the wrapper boundaries at `lo`, each its own
        piece: the ends (innermost first), then the starts (outermost
        first). The source markers and comment endpoints due here are
        interleaved with them by slot ([`emit_boundaries`]). */
        let mut bounds = Boundaries::default();

        /* Close the fields and the revisions ending at or before `lo`, the
        one opened last first. */
        close_wrappers(&mut field_stack, &mut rev_stack, lo, &mut bounds);
        /* Close any hyperlinks ending at or before `lo` — hyperlinks are
        the outermost wrapper, so their close comes after every revision
        close above. */
        while let Some(top) = hyperlink_stack.last() {
            if (top.end as usize) <= lo {
                bounds.close(top.start, top.end).push_str("</w:hyperlink>");
                hyperlink_stack.pop();
            } else {
                break;
            }
        }
        /* Issue #81 — multi-paragraph field ends due at `lo`: tails after
        the ends above, heads before the starts below. */
        let span_from = span_cursor;
        while span_events
            .get(span_cursor)
            .is_some_and(|(at, _)| *at <= lo)
        {
            span_cursor += 1;
        }
        bounds.span_events(&span_events[span_from..span_cursor]);
        /* Open any hyperlinks that should be active at `lo`. A target the
        pre-pass didn't find a rel id for (should not happen — the pre-pass
        walks the same `dirty` paragraphs this function is called for —
        but defensive rather than emitting a dangling `r:id`) is skipped:
        the run(s) still emit as plain text rather than a broken link. */
        for h in &sorted_hyperlinks {
            let hs = h.start as usize;
            let he = h.end as usize;
            if hs <= lo
                && he > lo
                && !hyperlink_stack
                    .iter()
                    .any(|x| std::ptr::eq(*x as *const _, *h as *const _))
            {
                let mut piece = String::new();
                if open_hyperlink(h, hyperlink_rel_map, &mut piece) {
                    bounds.open(h.start, h.end).push_str(&piece);
                    hyperlink_stack.push(h);
                }
            }
        }
        /* Open the revisions and the fields that should be active at `lo`
        but are not on the stack yet, the longer first (`sorted_revs` and
        `sorted_fields` are in outermost-first order). */
        let mut due_revs = sorted_revs
            .iter()
            .copied()
            .filter(|r| {
                (r.start as usize) <= lo
                    && (r.end as usize) > lo
                    && !rev_stack.iter().any(|(_, x)| std::ptr::eq(*x, *r))
            })
            .collect::<Vec<_>>()
            .into_iter()
            .peekable();
        let due_fields = sorted_fields.iter().copied().filter(|f| {
            (f.start as usize) <= lo
                && (f.end as usize) > lo
                && !field_stack.iter().any(|(_, x, _)| std::ptr::eq(*x, *f))
        });
        let open_revision = |r: &Revision, bounds: &mut Boundaries| {
            let tag = bounds.open(r.start, r.end);
            tag.push_str(&tags.start(r));
            tag.push('>');
        };
        for f in due_fields.collect::<Vec<_>>() {
            while let Some(r) = due_revs.next_if(|r| r.end >= f.end) {
                open_revision(r, &mut bounds);
                rev_stack.push((opened, r));
                opened += 1;
            }
            let in_del = is_deleted(&rev_stack);
            let close = open_field(f, para, in_del, bounds.open(f.start, f.end));
            field_stack.push((opened, f, close));
            opened += 1;
        }
        for r in due_revs {
            open_revision(r, &mut bounds);
            rev_stack.push((opened, r));
            opened += 1;
        }
        let in_del = is_deleted(&rev_stack);
        /* Issues #199 / #106 / #384 — in-paragraph source markers due at
        `lo` (`<w:proofErr/>`, bookmarks, whitespace), each at its source
        slot among the boundaries above (default: between the ends and
        the starts — always a legal run-level position). Issue #243 —
        synthesized comment endpoints first, between the ends and the
        starts. */
        let synth_from = synth_cursor;
        while synth.get(synth_cursor).is_some_and(|a| a.at as usize <= lo) {
            synth_cursor += 1;
        }
        let marker_from = marker_cursor;
        while markers.get(marker_cursor).is_some_and(|m| m.at <= lo) {
            marker_cursor += 1;
        }
        emit_boundaries(
            &bounds,
            &synth[synth_from..synth_cursor],
            &markers[marker_from..marker_cursor],
            &mut sides,
            &push_synth,
            &push_marker,
            out,
        );

        let src = run_source(lo);
        /* Issue #357 — a `<w:sym>` / `<w:ptab>` object is a leaf of its
        run, written like a tab: inside its source run when it sits in
        one. */
        let object_leaf = obj_at.get(&lo).and_then(|o| object_leaf_xml(o));
        if let Some(obj) = obj_at.get(&lo)
            && object_leaf.is_none()
        {
            match form_field_xml(obj, Some(&style_at(lo)), in_del) {
                Some(runs) => out.push_str(&runs),
                None => {
                    let own_link = links::own_link_row(para, obj.at, hyperlink_rel_map);
                    emit_inline_object(obj, &style_at(lo), src, out, hyperlink_rel_map, own_link);
                }
            }
            /* Skip to the byte after the anchor's UTF-8 length — the
            object consumes the full anchor character. The cut set
            already placed a boundary at `lo + OBJECT_REPLACE_UTF8.len()`,
            so the next window picks up from there naturally. */
        } else if bidi_ctrl_at.contains(&lo) {
            /* Issue #357 — nothing: the wrapper ends were emitted as
            markers at this offset. */
        } else if let Some(src) = src {
            /* Issues #199 / #106 — a leaf inside a source run: continue the
            open `<w:r>` when nothing was emitted since and it is the same
            run in the same style, else open a new one. */
            let style = style_at(lo);
            let key = (src.run as *const SourceRun, style, in_del);
            let continues = window.is_empty() && open_run.as_ref() == Some(&key);
            /* Issue #384 — the source whitespace between the run's content
            children. */
            let inner_pad = src.run.pad.as_ref().map_or(&[][..], |p| &p.inner);
            if continues {
                push_utf8(inner_pad, sink);
            } else {
                close_open_run(&mut open_run, open_run_pad, sink);
                sink.push_str(&window);
                open_source_run(&key.1, Some(src), sink);
                open_run = Some(key);
                open_run_pad = src.run.pad.as_ref().map_or(&[], |p| p.close.as_slice());
            }
            if let Some(leaf) = leaf_at.get(&lo) {
                sink.push_str(leaf);
            } else if let Some(leaf) = &object_leaf {
                sink.push_str(leaf);
            } else {
                let begun = text_starts.range(..=lo).next_back();
                let own = begun
                    .filter(|(at, _)| **at > src.run.start as usize)
                    .map(|(_, attrs)| *attrs);
                let spelling = TextSpelling::of(src.run, own);
                push_text_element(&para.text[lo..hi], in_del, spelling, sink);
            }
            for xml in run_content.get(&hi).into_iter().flatten() {
                push_utf8(inner_pad, sink);
                push_utf8(xml, sink);
            }
            continue;
        } else if let Some(leaf) = leaf_at.get(&lo) {
            /* Audit gap A.M5 — the element, not the character, in a run
            with its formatting: a line that holds nothing but a tab or a
            break is as high as that says. */
            emit_leaf_run(&style_at(lo), leaf, out);
        } else if let Some(leaf) = &object_leaf {
            /* Issue #357 — `<w:sym>` / `<w:ptab>` outside a source run. */
            emit_leaf_run(&style_at(lo), leaf, out);
        } else {
            serialize_run_kind(&para.text[lo..hi], &style_at(lo), in_del, out);
        }
        close_open_run(&mut open_run, open_run_pad, sink);
        sink.push_str(&window);
    }
    close_open_run(&mut open_run, open_run_pad, sink);
    let out = sink;

    /* Drain whatever is still open; hyperlinks, the outermost wrapper,
    drain last. */
    let mut bounds = Boundaries::default();
    close_wrappers(&mut field_stack, &mut rev_stack, usize::MAX, &mut bounds);
    while let Some(top) = hyperlink_stack.pop() {
        bounds.close(top.start, top.end).push_str("</w:hyperlink>");
    }
    bounds.span_events(&span_events[span_cursor.min(span_events.len())..]);
    /* Markers at the paragraph end (a trailing `_GoBack` bookmark, the
    whitespace before `</w:p>`), synthesized comment endpoints first —
    each at its slot among the boundaries above (issue #384). */
    emit_boundaries(
        &bounds,
        &synth[synth_cursor.min(synth.len())..],
        &markers[marker_cursor.min(markers.len())..],
        &mut sides,
        &push_synth,
        &push_marker,
        out,
    );
}

fn is_deleted(open: &[(usize, &Revision)]) -> bool {
    open.iter().any(|(_, r)| r.kind == RevisionKind::Delete)
}

/// Close the open fields and revisions that end at or before `at`, the one
/// opened last first ([`emit_styled_runs_with_objects`]'s nesting model).
fn close_wrappers(
    fields: &mut Vec<(usize, &Field, Option<&[u8]>)>,
    revisions: &mut Vec<(usize, &Revision)>,
    at: usize,
    bounds: &mut Boundaries,
) {
    loop {
        let field = fields.last().filter(|(_, f, _)| f.end as usize <= at);
        let revision = revisions.last().filter(|(_, r)| r.end as usize <= at);
        match (field, revision) {
            (Some((_, f, close)), None) => {
                close_field(*close, bounds.close(f.start, f.end));
                fields.pop();
            }
            (Some((opened, f, close)), Some((then, _))) if opened > then => {
                close_field(*close, bounds.close(f.start, f.end));
                fields.pop();
            }
            (_, Some((_, r))) => {
                emit_revision_close(r.kind, bounds.close(r.start, r.end));
                revisions.pop();
            }
            (None, None) => return,
        }
    }
}

/// Issue #384 — the wrapper boundaries the writer emits at one text
/// offset: `closes` (field ends, revision ends, hyperlink ends, then
/// multi-paragraph field tails — innermost first) and `opens`
/// (multi-paragraph field heads, then hyperlink, revision and field
/// starts — outermost first), each one piece.
#[derive(Default)]
struct Boundaries {
    closes: Vec<Piece>,
    opens: Vec<Piece>,
}

/// One end or start of a wrapper the writer makes.
#[derive(Default)]
struct Piece {
    xml: String,
    /// The text the wrapper covers; `None` for one end of a field over
    /// several paragraphs.
    covers: Option<(usize, usize)>,
}

impl Boundaries {
    /// A fresh end piece of the wrapper around `[start, end)` to write into.
    fn close(&mut self, start: u32, end: u32) -> &mut String {
        Self::piece(&mut self.closes, start, end)
    }

    /// A fresh start piece of the wrapper around `[start, end)`.
    fn open(&mut self, start: u32, end: u32) -> &mut String {
        Self::piece(&mut self.opens, start, end)
    }

    fn piece(of: &mut Vec<Piece>, start: u32, end: u32) -> &mut String {
        of.push(Piece {
            covers: Some((start as usize, end as usize)),
            ..Piece::default()
        });
        &mut of.last_mut().expect("just pushed").xml
    }

    /// Issue #81 — the multi-paragraph field events due here: tails are
    /// ends (after the hyperlink ends), heads are starts (before the
    /// hyperlink starts). A head in front of a tail (a one-paragraph TOC
    /// with no result) stands among the ends with it.
    fn span_events(&mut self, due: &[(usize, &Field)]) {
        let is_tail = |(_, f): &(usize, &Field)| f.span == Some(engine::FieldSpan::Tail);
        let (ends, starts) = due.split_at(due.iter().rposition(is_tail).map_or(0, |i| i + 1));
        let piece = |(_, f): &(usize, &Field)| {
            let mut piece = Piece::default();
            emit_span_event(f, &mut piece.xml);
            piece
        };
        self.closes.extend(ends.iter().map(piece));
        self.opens.splice(0..0, starts.iter().map(piece));
    }
}

/// Issue #384 — write the boundaries at one offset with the comment
/// endpoints (`synth`) and source markers due there interleaved: a
/// marker after `opens_before` starts when that is non-zero, else before
/// the last `closes_after` ends (each clamped to what is there); the
/// synthesized endpoints, and every marker at the default slot, between
/// the ends and the starts — always a legal run-level position. The ends of
/// a source wrapper keep to their side of every boundary
/// ([`wrapper_sides`]).
fn emit_boundaries(
    bounds: &Boundaries,
    synth: &[comment_anchors::TreeAnchor],
    markers: &[OutMarker<'_>],
    sides: &mut wrapper_sides::Sides,
    push_synth: &impl Fn(&comment_anchors::TreeAnchor, &mut String),
    push_marker: &impl Fn(&OutMarker<'_>, &mut String),
    out: &mut String,
) {
    let n_c = bounds.closes.len();
    let total = n_c + bounds.opens.len();
    let places = wrapper_sides::places(bounds, markers, sides);
    for i in 0..=total {
        if i == n_c {
            for a in synth {
                push_synth(a, out);
            }
        }
        for (m, _) in markers.iter().zip(&places).filter(|(_, at)| **at == i) {
            push_marker(m, out);
        }
        if i < n_c {
            out.push_str(&bounds.closes[i].xml);
        } else if i < total {
            out.push_str(&bounds.opens[i - n_c].xml);
        }
    }
}

/// The tracked changes written as wrappers around runs (`<w:ins>`, `<w:del>`,
/// …), cut at the ends of every link they reach over or into. The schema lets
/// a `<w:hyperlink>` hold a tracked change but never the reverse, so Word
/// writes one that covers a link and the text around it as one wrapper per
/// side; uncut, a change that ended or began inside a link closed its wrapper
/// on the wrong side of `</w:hyperlink>` and the part was not well-formed.
/// One that ends or begins inside a wrapper of the source, a content control
/// say, is cut where it leaves that (issue #272): the control stays around
/// its own text.
fn wrapping_revisions(para: &Paragraph) -> Vec<Revision> {
    if !para.revisions.iter().any(|r| r.kind.wraps_text()) {
        return Vec::new();
    }
    let mut edges: Vec<u32> = links::link_elements(para)
        .filter(|h| h.start < h.end)
        .flat_map(|h| [h.start, h.end])
        .collect();
    edges.sort_unstable();
    edges.dedup();
    let crossed = wrapper_sides::Crossed::of(para);
    let mut out = Vec::new();
    for r in para.revisions.iter().filter(|r| r.kind.wraps_text()) {
        let mut start = r.start;
        let from = edges.partition_point(|&e| e <= r.start);
        let to = edges.partition_point(|&e| e < r.end).max(from);
        let mut cuts = edges[from..to].to_vec();
        /* Beside a link each piece is an element of its own. */
        let mut piece = r.start;
        for &end in edges[from..to].iter().chain([&r.end]) {
            crossed.by(piece, end, &mut cuts);
            piece = end;
        }
        cuts.sort_unstable();
        cuts.dedup();
        for edge in cuts {
            out.push(Revision {
                start,
                end: edge,
                ..r.clone()
            });
            start = edge;
        }
        out.push(Revision { start, ..r.clone() });
    }
    out
}

/// Issue #245 — the byte ranges of every wrapper the writer regenerates
/// around runs (hyperlinks, `<w:ins>` / `<w:del>`, local fields): a
/// source content control must nest with each of them.
fn wrapper_ranges(para: &Paragraph) -> Vec<(usize, usize)> {
    let len = para.text.len();
    let clamp = |a: u32, b: u32| ((a as usize).min(len), (b as usize).min(len));
    links::link_elements(para)
        .map(|h| clamp(h.start, h.end))
        .chain(
            wrapping_revisions(para)
                .iter()
                .map(|r| clamp(r.start, r.end)),
        )
        .chain(
            para.fields
                .iter()
                .filter(|f| f.is_local())
                .map(|f| clamp(f.start, f.end)),
        )
        .filter(|(s, e)| s < e)
        .collect()
}

/// One source marker on its way out of [`positioned_markers`].
#[derive(Clone, Copy)]
struct PlacedMarker<'a> {
    at: usize,
    xml: &'a [u8],
    kind: PlacedKind,
    /// Issue #243 — set on a comment-anchor marker.
    comment: Option<engine::CommentAnchor>,
    /// Issue #384 — `(closes_after, opens_before)`.
    slot: (u8, u8),
}

/// One source marker to re-emit, from [`positioned_markers`].
#[derive(Clone, Copy)]
struct OutMarker<'a> {
    at: usize,
    xml: &'a [u8],
    /// Issue #243 — set on a comment-anchor marker.
    comment: Option<engine::CommentAnchor>,
    /// Issue #384 — the marker's slot among the wrapper boundaries at
    /// `at` ([`engine::SourceMarker::closes_after`] / `opens_before`).
    closes_after: u8,
    opens_before: u8,
    /// Set on the two ends of a source wrapper.
    pair: Option<PairEnd>,
}

/// A source wrapper around `[start, end)` whose two ends were paired.
#[derive(Clone, Copy)]
struct Pair {
    /// The id its marks have in the source markup.
    id: u32,
    start: usize,
    end: usize,
    /// Issue #450 — a phonetic guide, in which no link may stand.
    guide: bool,
}

/// One end of source wrapper number `pair`.
#[derive(Clone, Copy)]
struct PairEnd {
    pair: usize,
    start: usize,
    end: usize,
    guide: bool,
    opens: bool,
}

impl<'a> OutMarker<'a> {
    fn new(p: PlacedMarker<'a>, pairs: &[Pair]) -> Self {
        let end_of = |pair: usize, opens| {
            let Pair {
                start, end, guide, ..
            } = pairs[pair];
            Some(PairEnd {
                pair,
                start,
                end,
                guide,
                opens,
            })
        };
        OutMarker {
            at: p.at,
            xml: p.xml,
            comment: p.comment,
            closes_after: p.slot.0,
            opens_before: p.slot.1,
            pair: match p.kind {
                PlacedKind::Plain => None,
                PlacedKind::Open(i) => end_of(i, true),
                PlacedKind::Close(i) => end_of(i, false),
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PlacedKind {
    Plain,
    /// Opener of pair `i` (index into the pair list).
    Open(usize),
    /// Closer of pair `i` (its own bytes, or the opener's `close_xml`).
    Close(usize),
}

/// One marker on its way into [`positioned_markers`]' pairing: a source
/// marker borrowed from the paragraph's markup, or (issue #357) a
/// `<w:dir>` / `<w:bdo>` wrapper end synthesized from a bidi control.
struct MarkIn<'a> {
    at: usize,
    xml: &'a [u8],
    role: MarkInRole<'a>,
    comment: Option<engine::CommentAnchor>,
    /// Issue #384 — `(closes_after, opens_before)` among the wrapper
    /// boundaries at the marker's offset (`(0, 0)` when stale).
    slot: (u8, u8),
}

enum MarkInRole<'a> {
    Plain,
    Open { id: u32, close_xml: &'a [u8] },
    Close { id: u32 },
}

/// Issue #357 — the wrapper markers the bidi controls of `text` stand for
/// (`engine::run_content`): each LRE / RLE / LRO / RLO opens a
/// `<w:dir>` / `<w:bdo>`, each U+202C closes the innermost open one. A
/// wrapper stands between its two characters, so the text itself says what
/// is around what: a hyperlink, a field or a tracked change that covers the
/// opening character is around the wrapper, one that begins behind it is
/// inside (issue #458). Ids count down from `u32::MAX` (source
/// content-control ids are byte offsets of a part, far below). An unmatched
/// pop is dropped and an unclosed opener closes at the paragraph end (the
/// pairing does it).
fn bidi_wrapper_markers(text: &str) -> Vec<MarkIn<'static>> {
    use engine::run_content::{BidiWrapper, POP_DIRECTIONAL};
    let mut out = Vec::new();
    let mut open: Vec<u32> = Vec::new();
    let mut next_id = u32::MAX;
    for (at, ch) in text.char_indices() {
        if let Some(w) = BidiWrapper::of_opener(ch) {
            let (xml, close_xml): (&'static [u8], &'static [u8]) = match w {
                BidiWrapper::Dir { rtl: true } => (b"<w:dir w:val=\"rtl\">", b"</w:dir>"),
                BidiWrapper::Dir { rtl: false } => (b"<w:dir w:val=\"ltr\">", b"</w:dir>"),
                BidiWrapper::Bdo { rtl: true } => (b"<w:bdo w:val=\"rtl\">", b"</w:bdo>"),
                BidiWrapper::Bdo { rtl: false } => (b"<w:bdo w:val=\"ltr\">", b"</w:bdo>"),
            };
            out.push(MarkIn {
                at: at + ch.len_utf8(),
                xml,
                role: MarkInRole::Open {
                    id: next_id,
                    close_xml,
                },
                comment: None,
                slot: (0, 0),
            });
            open.push(next_id);
            next_id -= 1;
        } else if ch == POP_DIRECTIONAL
            && let Some(id) = open.pop()
        {
            let close_xml: &'static [u8] = match out.iter().find_map(|m| match m.role {
                MarkInRole::Open { id: oid, close_xml } if oid == id => Some(close_xml),
                _ => None,
            }) {
                Some(c) => c,
                None => continue,
            };
            out.push(MarkIn {
                at,
                xml: close_xml,
                role: MarkInRole::Close { id },
                comment: None,
                slot: (0, 0),
            });
        }
    }
    out
}

/// `true` when the wrapper range `w` and the content control `[s, e)`
/// nest: disjoint, or one inside the other. Where they share an end,
/// [`wrapper_sides`] puts the one inside the other.
fn nests_with(s: usize, e: usize, (ws, we): (usize, usize)) -> bool {
    we <= s || ws >= e || (s <= ws && we <= e) || (ws <= s && we >= e)
}

/// Issues #199 / #244 / #245 — the paragraph's source markers to re-emit,
/// as `(text offset, bytes)` in emission order.
///
/// - In sync with the text: every marker at its offset. Stale (an edit
///   path that does not remap the markup): only the markup that must never
///   be lost ([`engine::MarkerRole::must_survive`] — a legacy form field, a
///   content control's ends) at its offset clamped to the text and floored
///   to a char boundary, noted as [`WriteNote::StaleMarkupClamped`].
/// - Content-control ends pair up through a stack in source order: a
///   closer without an opener is dropped, an opener that lost its closer
///   (a split) closes with its `close_xml` at the paragraph end (and an
///   inner opener still open when an outer closer arrives closes right
///   before it) — the output is balanced whatever an edit did.
/// - A pair whose range would cross a regenerated wrapper
///   ([`wrapper_ranges`], see [`nests_with`]) is widened until every pair
///   nests with every wrapper and with each other, and then emitted in a
///   constructed order (closes innermost first, plain markers, opens
///   outermost first) — the control keeps its content, at a slightly wider
///   range, noted as [`WriteNote::InlineWrapperWidened`]. On which side of
///   the boundaries at its own ends it stands is [`wrapper_sides`]'.
fn positioned_markers<'a>(para: &'a Paragraph, wrappers: &[(usize, usize)]) -> Vec<OutMarker<'a>> {
    let len = para.text.len();
    let floor = |at: u32| {
        let mut at = (at as usize).min(len);
        while !para.text.is_char_boundary(at) {
            at -= 1;
        }
        at
    };
    let mut kept: Vec<MarkIn<'a>> = Vec::new();
    let cut_guides = wrapper_sides::guides_cut_by_links(para);
    if let Some(m) = para.source_markup.as_deref() {
        let valid = m.offsets_valid(len);
        kept.extend(
            m.markers
                .iter()
                .filter(|mk| valid || mk.role.must_survive())
                /* Issues #871 / #450 — a break's element is written with
                its character, what stands in a run with the run. */
                .filter(|mk| mk.role.stands_between_runs())
                .filter(|mk| !links::lost_row_in(&mk.xml))
                .filter(|mk| !wrapper_sides::is_end_of(mk, &cut_guides))
                /* Issue #243 — a comment anchor only while the tree agrees. */
                .filter(|mk| comment_anchors::keep_marker(para, mk))
                /* Issue #384 — a `_Toc*` bookmark end only while the
                paragraph still owns the bookmark. */
                .filter(|mk| {
                    mk.toc_bookmark
                        .as_deref()
                        .is_none_or(|n| para.bookmarks.iter().any(|b| b.name == n))
                })
                .map(|mk| MarkIn {
                    at: floor(mk.at),
                    xml: &mk.xml,
                    role: match &mk.role {
                        engine::MarkerRole::Open { id, close_xml } => {
                            MarkInRole::Open { id: *id, close_xml }
                        }
                        engine::MarkerRole::Close { id } => MarkInRole::Close { id: *id },
                        _ => MarkInRole::Plain,
                    },
                    comment: mk.comment,
                    /* Issue #384 — a stale marker's slot no longer means
                    anything: between the ends and the starts. */
                    slot: if valid {
                        (mk.closes_after, mk.opens_before)
                    } else {
                        (0, 0)
                    },
                }),
        );
        if !valid && !kept.is_empty() {
            note(WriteNote::StaleMarkupClamped {
                markers: kept.len() as u32,
            });
        }
    }
    /* Issue #357 — the `<w:dir>` / `<w:bdo>` wrappers the paragraph's
    bidi controls stand for, merged in offset order: what the source had at
    an offset stood behind the start and in front of the end there. */
    let bidi = bidi_wrapper_markers(&para.text);
    if !bidi.is_empty() {
        let (starts, ends): (Vec<_>, Vec<_>) = bidi
            .into_iter()
            .partition(|mk| matches!(mk.role, MarkInRole::Open { .. }));
        kept.splice(0..0, starts);
        kept.extend(ends);
        engine::sort::by_key(&mut kept, |mk| mk.at);
    }
    if kept.is_empty() {
        return Vec::new();
    }
    /* Pair openers and closers in source order. */
    let mut placed: Vec<PlacedMarker<'a>> = Vec::with_capacity(kept.len());
    /* (opener id, close_xml, pair index) */
    let mut stack: Vec<(u32, &'a [u8], usize)> = Vec::new();
    let mut pairs: Vec<Pair> = Vec::new();
    for mk in kept {
        let (at, slot) = (mk.at, mk.slot);
        match mk.role {
            MarkInRole::Open { id, close_xml } => {
                stack.push((id, close_xml, pairs.len()));
                pairs.push(Pair {
                    id,
                    start: at,
                    end: len,
                    guide: engine::content_control::is_phonetic_guide(mk.xml),
                });
                placed.push(PlacedMarker {
                    at,
                    xml: mk.xml,
                    kind: PlacedKind::Open(pairs.len() - 1),
                    comment: None,
                    slot,
                });
            }
            MarkInRole::Close { id } => {
                if !stack.iter().any(|(sid, _, _)| *sid == id) {
                    continue;
                }
                while let Some((sid, close_xml, pi)) = stack.pop() {
                    pairs[pi].end = at;
                    let own = sid == id;
                    placed.push(PlacedMarker {
                        at,
                        xml: if own { mk.xml } else { close_xml },
                        kind: PlacedKind::Close(pi),
                        comment: None,
                        slot,
                    });
                    if own {
                        break;
                    }
                }
            }
            MarkInRole::Plain => placed.push(PlacedMarker {
                at,
                xml: mk.xml,
                kind: PlacedKind::Plain,
                comment: mk.comment,
                slot,
            }),
        }
    }
    while let Some((_, close_xml, pi)) = stack.pop() {
        placed.push(PlacedMarker {
            at: len,
            xml: close_xml,
            kind: PlacedKind::Close(pi),
            comment: None,
            slot: (0, 0),
        });
    }
    let conflict = |pairs: &[Pair]| {
        pairs
            .iter()
            .any(|p| p.start < p.end && wrappers.iter().any(|&w| !nests_with(p.start, p.end, w)))
    };
    if !conflict(&pairs) {
        /* Natural source order: stack-balanced, and monotone in offset. */
        engine::sort::by_key(&mut placed, |p| p.at);
        return placed
            .into_iter()
            .map(|p| OutMarker::new(p, &pairs))
            .collect();
    }
    /* Widen to a fixpoint (ranges only grow, bounded by [0, len]; the
    round cap is a backstop — at worst every pair spans the paragraph,
    which nests with anything). */
    let original = pairs.clone();
    let mut settled = false;
    for _ in 0..64 {
        let mut changed = false;
        for i in 0..pairs.len() {
            let (mut s, mut e) = (pairs[i].start, pairs[i].end);
            if s >= e {
                continue;
            }
            for &(ws, we) in wrappers {
                if !nests_with(s, e, (ws, we)) {
                    s = s.min(ws);
                    e = e.max(we);
                }
            }
            for (j, q) in pairs.iter().enumerate() {
                let (qs, qe) = (q.start, q.end);
                let partial = j != i
                    && qs < qe
                    && ((s < qs && qs < e && e < qe) || (qs < s && s < qe && qe < e));
                if partial {
                    s = s.min(qs);
                    e = e.max(qe);
                }
            }
            if (s, e) != (pairs[i].start, pairs[i].end) {
                pairs[i].start = s;
                pairs[i].end = e;
                changed = true;
            }
        }
        if !changed {
            settled = true;
            break;
        }
    }
    if !settled {
        for p in pairs.iter_mut().filter(|p| p.start < p.end) {
            p.start = 0;
            p.end = len;
        }
    }
    for (p, o) in pairs.iter().zip(&original) {
        if (p.start, p.end) != (o.start, o.end) {
            note(WriteNote::InlineWrapperWidened { id: p.id });
        }
    }
    /* Constructed order. Key: (offset, class, tie-break). An empty pair
    is emitted as a unit among the plain markers (opener, then closer). */
    let mut open_seq = vec![0i64; pairs.len()];
    for (seq, p) in placed.iter().enumerate() {
        if let PlacedKind::Open(i) = p.kind {
            open_seq[i] = seq as i64;
        }
    }
    let mut keyed: Vec<((usize, u8, i64, i64), PlacedMarker<'a>)> = placed
        .into_iter()
        .enumerate()
        .map(|(seq, p)| {
            let key = match p.kind {
                PlacedKind::Plain => (p.at, 1, seq as i64, 0),
                PlacedKind::Open(i) | PlacedKind::Close(i) if pairs[i].start >= pairs[i].end => {
                    let second = matches!(p.kind, PlacedKind::Close(_)) as i64;
                    (pairs[i].start, 1, open_seq[i], second)
                }
                PlacedKind::Close(i) => (pairs[i].end, 0, -(pairs[i].start as i64), -(i as i64)),
                PlacedKind::Open(i) => (pairs[i].start, 2, -(pairs[i].end as i64), i as i64),
            };
            let at = key.0;
            (key, PlacedMarker { at, ..p })
        })
        .collect();
    engine::sort::by_key(&mut keyed, |(k, _)| *k);
    keyed
        .into_iter()
        .map(|(_, p)| OutMarker::new(p, &pairs))
        .collect()
}

thread_local! {
    /// Issues #244 / #245 — the best-effort decisions of the running
    /// [`write_docx_with_notes`].
    /// `None` outside it (nothing collects, nothing accumulates).
    static WRITE_NOTES: std::cell::RefCell<Option<Vec<WriteNote>>> =
        const { std::cell::RefCell::new(None) };
}

fn note(n: WriteNote) {
    WRITE_NOTES.with(|c| {
        if let Some(v) = c.borrow_mut().as_mut() {
            v.push(n);
        }
    });
}

thread_local! {
    /// Issue #467 — characters XML cannot carry that the escape helpers
    /// ([`push_escaped`], [`push_escaped_attr`]) wrote as U+FFFD during the
    /// running save; drained into one
    /// [`WriteNote::ForbiddenCharactersReplaced`] by
    /// [`run_collecting_notes`].
    static FORBIDDEN_REPLACED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

thread_local! {
    /// Issue #860 — how many VML shapes the running save has written: Word
    /// wants their ids apart.
    static VML_SHAPES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn next_vml_id() -> u32 {
    VML_SHAPES.with(|n| {
        n.set(n.get().wrapping_add(1));
        n.get()
    })
}

/// Run one save with the writer's notes collected (restoring an enclosing
/// collector afterwards) and the #467 replacement count folded in as the
/// last note.
fn run_collecting_notes<T>(
    f: impl FnOnce() -> Result<T, DocxError>,
) -> Result<(T, Vec<WriteNote>), DocxError> {
    let outer = WRITE_NOTES.with(|c| c.borrow_mut().replace(Vec::new()));
    let outer_count = FORBIDDEN_REPLACED.with(|n| n.replace(0));
    /* Two saves of one document are the same bytes. */
    VML_SHAPES.with(|n| n.set(0));
    let res = f();
    let replaced = FORBIDDEN_REPLACED.with(|n| n.replace(outer_count));
    let notes = WRITE_NOTES.with(|c| std::mem::replace(&mut *c.borrow_mut(), outer));
    res.map(|v| {
        let mut notes = notes.unwrap_or_default();
        if replaced > 0 {
            notes.push(WriteNote::ForbiddenCharactersReplaced { count: replaced });
        }
        (v, notes)
    })
}

/// Issue #246 — open a local field in its source form
/// ([`engine::FieldSource`]), its code as it is now ([`field_code`]): a
/// `<w:fldSimple>` start tag, only when the element nests with every wrapper
/// the writer emits around it (see [`simple_field_nests`]), or the complex
/// field's source prologue. Else the standard complex prologue. Returns the
/// closing bytes to pair with it.
fn open_field<'a>(
    f: &'a Field,
    para: &Paragraph,
    in_del: bool,
    out: &mut String,
) -> Option<&'a [u8]> {
    if let Some(s) = f.source.as_deref()
        && (!field_code::is_simple(s) || simple_field_nests(f, para))
        && let Some(open) = field_code::opening(s, &f.instruction, in_del)
    {
        out.push_str(&open);
        return (!s.close.is_empty()).then_some(s.close.as_slice());
    }
    emit_field_prologue(f, in_del, out);
    None
}

/// The opening of the field `f` from its source, outside a tracked deletion,
/// its code as it is now ([`field_code`]).
pub(crate) fn field_opening(f: &Field) -> Option<Cow<'_, str>> {
    field_code::opening(f.source.as_deref()?, &f.instruction, false)
}

/// Issue #246 — close a field opened by [`open_field`].
fn close_field(close: Option<&[u8]>, out: &mut String) {
    match close {
        Some(bytes) => push_utf8(bytes, out),
        None => emit_field_epilogue(out),
    }
}

/// Issue #246 — `true` when a `<w:fldSimple>` element around `f` stays
/// well-formed among the wrappers the writer emits at shared offsets
/// (hyperlinks open before fields and close after them; revisions and other
/// fields nest by range): each is disjoint from `f`, contains it, lies
/// inside it (a hyperlink strictly), or is another field it nests with. No
/// tracked change contains it: one holds runs, never this element
/// (CT_RunTrackChange, ECMA-376 Part 1 §17.13.5.18), and a change over just
/// the field's text is written around it. A complex field has no element, so
/// it never needs this.
fn simple_field_nests(f: &Field, para: &Paragraph) -> bool {
    let (fs, fe) = (f.start, f.end);
    let beside = |ws: u32, we: u32| ws >= we || we <= fs || ws >= fe;
    let apart = |ws: u32, we: u32| beside(ws, we) || (ws <= fs && fe <= we);
    let in_it = |ws: u32, we: u32| fs <= ws && we <= fe && (ws, we) != (fs, fe);
    links::link_elements(para).all(|h| apart(h.start, h.end) || (fs < h.start && h.end < fe))
        && para
            .revisions
            .iter()
            .filter(|r| r.kind.wraps_text())
            .all(|r| beside(r.start, r.end) || in_it(r.start, r.end))
        && para.fields.iter().filter(|g| g.is_local()).all(|g| {
            std::ptr::eq(g, f)
                || g.end <= fs
                || g.start >= fe
                || (g.start <= fs && fe <= g.end)
                || (fs <= g.start && g.end <= fe)
        })
}

/// Issue #81 — one end of a multi-paragraph field. Issue #384 — in its
/// source form when it has one: a Head's prologue ([`field_code`]), a
/// Tail's end run.
fn emit_span_event(f: &Field, out: &mut String) {
    let src = f.source.as_deref();
    match f.span {
        /* A `<w:fldSimple>` holds its result: over two paragraphs it is runs. */
        Some(engine::FieldSpan::Head) => {
            match field_opening(f).filter(|_| !src.is_some_and(engine::FieldSource::is_element)) {
                Some(open) => out.push_str(&open),
                None => emit_field_prologue(f, false, out),
            }
        }
        Some(engine::FieldSpan::Tail) => match src {
            Some(s) if !s.close.is_empty() => push_utf8(&s.close, out),
            _ => emit_field_epilogue(out),
        },
        None => {}
    }
}

/// Emit the complex-field prologue runs — the begin fldChar, the
/// `<w:instrText>` carrier, and the separate fldChar. `delete_kind`
/// switches the inner element to `<w:delText>` when the field sits
/// inside a `<w:del>` wrapper (rare but legal — a reviewer can mark a
/// field for deletion). Each component lives in its own `<w:r>` because
/// Word emits it that way and round-tripping a file with the prologue
/// fused into one run would visibly drift on byte-stable harnesses.
fn emit_field_prologue(f: &Field, delete_kind: bool, out: &mut String) {
    out.push_str("<w:r><w:fldChar w:fldCharType=\"begin\"");
    if f.is_locked() {
        out.push_str(" w:fldLock=\"1\"");
    }
    out.push_str("/></w:r>");
    let tag = if delete_kind {
        "w:delInstrText"
    } else {
        "w:instrText"
    };
    nested_code::push(&f.instruction, tag, out);
    out.push_str("<w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>");
}

/// Emit the complex-field epilogue — the end fldChar run.
fn emit_field_epilogue(out: &mut String) {
    out.push_str("<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>");
}

/// Audit gap A.M5 — `<w:tab/>` and `<w:br/>` round-trip. Emitted as its own
/// `<w:r>` so the surrounding rPr applies (bold/italic on a tab is legal and
/// Word emits it that way). `delete_kind` flips the wrapping element
/// when the tab sits inside a `<w:del>` block — the tab element itself
/// has no body so it does not switch tag names, only the enclosing
/// run picks up `<w:delText>` semantics for any neighbouring text.
fn emit_leaf_run(style: &SpanStyle, leaf: &str, out: &mut String) {
    out.push_str("<w:r>");
    emit_rpr(style, out);
    out.push_str(leaf);
    out.push_str("</w:r>");
}

/// The empty run-content element a text character stands for (audit gap
/// A.M5 — `<w:tab/>`; issue #335 — `<w:softHyphen/>` /
/// `<w:noBreakHyphen/>`, see [`engine::run_content`]). `None` for text.
fn run_leaf_element(ch: char) -> Option<&'static str> {
    match ch {
        '\u{0009}' => Some("<w:tab/>"),
        engine::run_content::SOFT_HYPHEN => Some("<w:softHyphen/>"),
        engine::run_content::NON_BREAKING_HYPHEN => Some("<w:noBreakHyphen/>"),
        _ => None,
    }
}

/// UTF-8 encoding of U+FFFC OBJECT REPLACEMENT CHARACTER (the byte
/// anchor for `InlineObject` in a paragraph's `text`).
const OBJECT_REPLACE_UTF8: &str = "\u{FFFC}";

/// `own_link`: the relationship and the address of the link the object has
/// itself (issue #894); its bytes are written to say so.
fn emit_inline_object(
    obj: &InlineObject,
    style: &SpanStyle,
    src: Option<RunSource<'_>>,
    out: &mut String,
    hyperlink_rel_map: &LinkIds,
    own_link: Option<(&str, &str)>,
) {
    let linked = |xml: Cow<'_, str>| {
        let changed = own_link.and_then(|(row, address)| engine::with_link_row(&xml, row, address));
        changed.unwrap_or_else(|| xml.into_owned())
    };
    /* Issue #1237 — another file took the place of the one the bytes name. */
    let swapped = crate::schema::picture_swap::naming_its_file(obj);
    let obj = swapped.as_ref().unwrap_or(obj);
    match &obj.kind {
        /* Issue #83 — a text box re-emits its container: verbatim when
        clean, story-regenerated when dirty, synthesized when engine-
        authored (`parts::textbox::container_xml`). The story's blocks go
        through the body's own block emitter (passthrough included). */
        InlineKind::TextBox {
            width_emu,
            height_emu,
            story,
        } => {
            /* Issue #120 — a story's blocks carry block-level markup too
            (a content control inside the box), so they go through the
            envelope-aware block loop. */
            let emit_story = |blocks: &[Block], o: &mut String| {
                emit_blocks(blocks, o, hyperlink_rel_map);
            };
            open_source_run(style, src, out);
            let start = out.len();
            /* Issue #578 — a box an importer made that is more than a plain
            rectangle: its shape, or the group it stands in. */
            let drawn = obj
                .drawing
                .as_deref()
                .filter(|_| story.source_xml.is_none())
                .and_then(|d| {
                    let size = (*width_emu, *height_emu);
                    drawing::drawing_xml(d, size, obj.anchor.as_deref(), Some(story), &emit_story)
                });
            out.push_str(
                &drawn.unwrap_or_else(|| {
                    crate::parts::textbox::container_xml(obj, story, &emit_story)
                }),
            );
            drawing_ids::mint(obj, out, start);
            out.push_str("</w:r>");
        }
        InlineKind::Image {
            rel_id,
            width_emu,
            height_emu,
            framing,
            ..
        } => {
            /* Issue #119 — verified passthrough of the source element
            (`<w:drawing>`, `<mc:AlternateContent>`, `<w:pict>`,
            `<w:object>`): byte-for-byte while the model agrees with it.
            An object without a picture (a shape, chart, OLE object) has
            no typed regeneration and is ALWAYS written from its bytes —
            never dropped —, with the size and place it was given (issues
            #856 / #137). Issue #358 — bytes that are not UTF-8 (junk the
            reader never decoded) are written lossily instead of dropping
            the object. */
            let current = |bytes: &[u8]| drawing_is_current(obj, bytes);
            if let Some(bytes) = obj.source_xml.as_deref()
                && current(bytes)
            {
                open_source_run(style, src, out);
                out.push_str(&linked(String::from_utf8_lossy(bytes)));
                out.push_str("</w:r>");
                return;
            }
            /* Issues #191 / #853 / #869 — resized, dragged, cropped, turned,
            given another wrap: only what changed is re-written, so the
            alternative text, the outline and effects keep their source
            bytes. */
            if let Some(patched) = obj
                .source_xml
                .as_deref()
                .and_then(|bytes| patch_drawing(obj, bytes))
                .filter(|p| current(p.as_bytes()))
            {
                open_source_run(style, src, out);
                out.push_str(&linked(patched.into()));
                out.push_str("</w:r>");
                return;
            }
            if rel_id.is_empty() {
                /* An object changed in a way the patch cannot express keeps
                its old bytes. One that never had any
                (issue #581, an importer's) is written from its model. No
                picture, no bytes and no drawing (a pre-#119 snapshot, or a
                fragment the part root could not bind): nothing to write. */
                let emit_story = |blocks: &[Block], o: &mut String| {
                    emit_blocks(blocks, o, hyperlink_rel_map);
                };
                let xml = match obj.source_xml.as_deref() {
                    Some(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
                    None => obj.drawing.as_deref().and_then(|d| {
                        let size = (*width_emu, *height_emu);
                        drawing::drawing_xml(d, size, obj.anchor.as_deref(), None, &emit_story)
                    }),
                };
                if let Some(xml) = xml {
                    open_source_run(style, src, out);
                    let start = out.len();
                    out.push_str(&linked(xml.into()));
                    drawing_ids::mint(obj, out, start);
                    out.push_str("</w:r>");
                }
                return;
            }
            /* Issue #934 — a picture watermark is the shape Word knows. */
            if let Some(xml) = crate::parts::page_vml::picture_watermark(obj, next_vml_id) {
                open_source_run(style, src, out);
                out.push_str(&xml);
                out.push_str("</w:r>");
                return;
            }
            /* Issue #896 — a drawing made here says what the picture said
            about itself before: its description, the decorative mark. */
            let doc_pr = linked(obj.doc_pr_xml());
            let doc_pr = fam(&doc_pr);
            let size = (*width_emu, *height_emu);
            let shown = (framing, obj.look.as_deref());
            let start = out.len();
            match obj.anchor.as_deref() {
                /* Issue #69 — a floating picture is a `<wp:anchor>` run. */
                Some(anchor) => {
                    let anchor = engine::FloatAnchor {
                        doc_pr_xml: Some(doc_pr.into_owned()),
                        ..anchor.clone()
                    };
                    emit_anchored_image_drawing(rel_id, size, shown, &anchor, style, out);
                }
                None => emit_image_drawing(rel_id, size, shown, &doc_pr, style, out),
            }
            drawing_ids::mint(obj, out, start);
        }
        InlineKind::FootnoteRef {
            id,
            custom_mark_follows,
        }
        | InlineKind::EndnoteRef {
            id,
            custom_mark_follows,
        } => {
            /* Phase 8a / issue #80 — note reference. The number is not
            stored (layout derives it), so the element carries only the
            id and the custom-mark flag. Issue #1115 — its run is written
            like any other (issue #578): what raises it is the character
            style it names. */
            let elem = if matches!(obj.kind, InlineKind::FootnoteRef { .. }) {
                "w:footnoteReference"
            } else {
                "w:endnoteReference"
            };
            open_source_run(style, src, out);
            out.push('<');
            out.push_str(elem);
            if *custom_mark_follows {
                out.push_str(" w:customMarkFollows=\"1\"");
            }
            out.push_str(&format!(" w:id=\"{id}\"/></w:r>"));
        }
        InlineKind::NoteSelfRef { kind } => {
            /* Issue #80 — the self-mark heading a note body. */
            let elem = match kind {
                engine::NoteKind::Footnote => "w:footnoteRef",
                engine::NoteKind::Endnote => "w:endnoteRef",
            };
            open_source_run(style, src, out);
            out.push('<');
            out.push_str(elem);
            out.push_str("/></w:r>");
        }
        /* Issue #275 — a legacy form field without its runs
        (`form_field_xml`) is at least what it shows. */
        InlineKind::FormField { field } => {
            serialize_run_kind(&field.shown_text(), style, false, out)
        }
        /* Issue #858 — a formula stands between the runs, and is always
        written from its own bytes. */
        InlineKind::Math { formula } => {
            let xml = omml::formula_xml(obj.source_xml.as_deref(), formula, style);
            /* Issue #325 — one from the clipboard declares its namespaces
            itself, in the spelling of no particular package. */
            push_utf8(&mint_root(xml.into_owned()), out);
        }
        /* Issue #357 — run-content leaves (the window walk normally
        writes them inside their source run, see `object_leaf_xml`). */
        InlineKind::Symbol { .. } | InlineKind::PositionalTab { .. } => {
            if let Some(leaf) = object_leaf_xml(obj) {
                open_source_run(style, src, out);
                out.push_str(&leaf);
                out.push_str("</w:r>");
            }
        }
        /* Issue #860 — the source element while it says what the model
        says, else Word's own VML for it. */
        InlineKind::Watermark(_) | InlineKind::HorizontalLine(_) => {
            use crate::parts::page_vml;
            let source = obj
                .source_xml
                .as_deref()
                .filter(|s| page_vml::is_current(obj, s))
                .map(|s| String::from_utf8_lossy(s).into_owned());
            if let Some(xml) = source.or_else(|| page_vml::element(obj, next_vml_id())) {
                open_source_run(style, src, out);
                out.push_str(&xml);
                out.push_str("</w:r>");
            }
        }
    }
}

/// Issue #968 — `object` as a save of `doc` writes it, in the runs it stands
/// in, and the addresses of the links in it by the ids they get here. `None`
/// for a form field without its runs.
pub(crate) fn object_runs(
    doc: &DocumentTree,
    object: &InlineObject,
) -> Option<(String, Vec<(String, String)>)> {
    if matches!(object.kind, InlineKind::FormField { .. }) {
        return form_field_xml(object, None, false).map(|runs| (runs, Vec::new()));
    }
    let _family = FamilyScope::enter(doc_family(doc));
    let _source = AgainstSourceScope::enter(true);
    let _inherited = publish_inherited_props(doc, true);
    let host = Block::Paragraph(Paragraph {
        text: "\u{FFFC}".into(),
        inline_objects: vec![object.clone()],
        ..Default::default()
    });
    let mut minted = 0;
    let (ids, rows) = links::link_ids(
        &links::regenerated_links([&host], None),
        &Default::default(),
        || {
            minted += 1;
            format!("nge_link_{minted}")
        },
    );
    let mut out = String::new();
    emit_inline_object(object, &SpanStyle::default(), None, &mut out, &ids, None);
    let addresses = rows
        .into_iter()
        .map(|r| (r.id.into_owned(), r.target.into_owned()));
    Some((out, addresses.collect()))
}

/// Issue #357 — the run-content element an inline object that is a mere
/// leaf of its run stands for: `<w:sym w:font w:char/>` (the source
/// attribute values verbatim) or `<w:ptab w:relativeTo w:alignment
/// w:leader/>` (Word's attribute order). `None` for every object that
/// owns a run of its own (pictures, text boxes, note marks).
fn object_leaf_xml(obj: &InlineObject) -> Option<String> {
    let mut out = String::new();
    match &obj.kind {
        InlineKind::Symbol { font, char } => {
            out.push_str("<w:sym w:font=\"");
            push_escaped_attr(font, &mut out);
            out.push_str("\" w:char=\"");
            push_escaped_attr(char, &mut out);
            out.push_str("\"/>");
        }
        InlineKind::PositionalTab {
            alignment,
            relative_to,
            leader,
        } => {
            out.push_str(&format!(
                "<w:ptab w:relativeTo=\"{}\" w:alignment=\"{}\" w:leader=\"{}\"/>",
                relative_to.as_str(),
                alignment.as_str(),
                leader.as_str()
            ));
        }
        _ => return None,
    }
    Some(out)
}

/// How a picture lies in its frame, and [`InlineObject::look`].
type ShownPicture<'a> = (&'a engine::ImageFraming, Option<&'a engine::drawing::Shape>);

/// Emit the DrawingML inline-picture run for an image. Element order
/// matches Microsoft Word's own output exactly — the OOXML schema is
/// CT_Inline-strict: `extent` precedes `effectExtent` precedes `docPr`
/// precedes `cNvGraphicFramePr` precedes `graphic`. Re-ordering any
/// pair makes Word reject the file with the "unreadable content"
/// recovery prompt.
fn emit_image_drawing(
    rel_id: &str,
    (width_emu, height_emu): (i64, i64),
    shown: ShownPicture<'_>,
    doc_pr: &str,
    style: &SpanStyle,
    out: &mut String,
) {
    let cx = width_emu.max(1);
    let cy = height_emu.max(1);
    out.push_str("<w:r>");
    /* Issue #119 — the picture run's own `<w:rPr>` (`<w:noProof/>`, a
    grab-bagged `<w:lang>`, …) rides the span covering the sentinel. */
    emit_rpr(style, out);
    out.push_str("<w:drawing>");
    out.push_str(&format!(
        "<wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
         <wp:extent cx=\"{cx}\" cy=\"{cy}\"/>"
    ));
    /* Issue #191 — what a rotated picture reaches past its extent. */
    emit_effect_extent(shown.0.effect_extent_emu(cx, cy), out);
    out.push_str(doc_pr);
    emit_pic_graphic(rel_id, cx, cy, shown, out);
    out.push_str("</wp:inline></w:drawing></w:r>");
}

/// Issue #69 — the DrawingML anchored-picture run (`<wp:anchor>`). The
/// anchor attributes + positioning children come from
/// `schema::wp_anchor::emit_anchor_open` in `CT_Anchor` sequence order;
/// the picture graphic is the same `<a:graphic>` body an inline picture
/// uses, so a float and an inline of the same blob differ ONLY in their
/// placement wrapper.
fn emit_anchored_image_drawing(
    rel_id: &str,
    (width_emu, height_emu): (i64, i64),
    shown: ShownPicture<'_>,
    anchor: &engine::FloatAnchor,
    style: &SpanStyle,
    out: &mut String,
) {
    let cx = width_emu.max(1);
    let cy = height_emu.max(1);
    out.push_str("<w:r>");
    emit_rpr(style, out);
    out.push_str("<w:drawing>");
    emit_anchor_open(anchor, cx, cy, shown.0.effect_extent_emu(cx, cy), out);
    emit_pic_graphic(rel_id, cx, cy, shown, out);
    out.push_str("</wp:anchor></w:drawing></w:r>");
}

/// `<wp:cNvGraphicFramePr/>` + the `<a:graphic>` picture body shared by
/// the inline and anchored emitters. Byte-identical to the Phase 7 inline
/// output (the visual-diff / round-trip fixtures pin it) for an upright,
/// uncropped picture; issue #191 — else with its `<a:srcRect>` and the
/// attributes of its `<a:xfrm>`; issue #869 — with its look, when it has one.
fn emit_pic_graphic(
    rel_id: &str,
    cx: i64,
    cy: i64,
    (framing, look): ShownPicture<'_>,
    out: &mut String,
) {
    let graphic_data_uri = fam("http://schemas.openxmlformats.org/drawingml/2006/picture");
    let src_rect = if framing.crop.is_none() {
        String::new()
    } else {
        source_rect(&framing.crop)
    };
    let turn = transform_attrs(framing);
    /* Issue #1005: an id from the file is a value like any other. */
    let mut embed = String::new();
    push_escaped_attr(rel_id, &mut embed);
    /* Issue #934 — Word's washout. */
    let blip = if framing.washout {
        "><a:lum bright=\"70000\" contrast=\"-70000\"/></a:blip>"
    } else {
        "/>"
    };
    let look = drawing::look_xml(look);
    out.push_str(&format!(
        "<wp:cNvGraphicFramePr/>\
         <a:graphic>\
         <a:graphicData uri=\"{graphic_data_uri}\">\
         <pic:pic>\
         <pic:nvPicPr><pic:cNvPr id=\"0\" name=\"Image\"/><pic:cNvPicPr/></pic:nvPicPr>\
         <pic:blipFill>\
         <a:blip r:embed=\"{embed}\"{blip}{src_rect}\
         <a:stretch><a:fillRect/></a:stretch>\
         </pic:blipFill>\
         <pic:spPr>\
         <a:xfrm{turn}><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>\
         {look}</pic:spPr>\
         </pic:pic>\
         </a:graphicData>\
         </a:graphic>"
    ));
}

/// Phase 3 passthrough optimisation. A paragraph that was loaded from a
/// `.docx` (so `source_xml` is `Some`) and has not been mutated by the
/// engine (`dirty == false`) is re-emitted **verbatim** from its captured
/// source bytes. Every other paragraph regenerates via
/// `serialize_paragraph` — the lossy-vs-stylesheet but engine-state-
/// preserving fallback path.
///
/// This is what keeps stylesheet-heavy real-world `.docx` files
/// byte-stable on round-trip: paragraphs the user didn't touch carry
/// their original `<w:pStyle>` / `<w:rsidR>` / `<w:proofErr>` markup
/// unmodified.
fn emit_paragraph(para: &Paragraph, out: &mut String, hyperlink_rel_map: &LinkIds) {
    if !para.dirty
        && (source_bytes_trusted() || !links::names_a_row(para))
        && let Some(raw) = &para.source_xml
    {
        /* Source bytes are valid UTF-8 — they came out of a well-formed
        XML document that the reader already round-tripped through
        `quick_xml`'s decoder. Defensively fall back on regenerate if the
        bytes aren't UTF-8. */
        /* Issue #384 — the regeneration probe (off outside
        `regen_check`): a paragraph replayed as-is is also regenerated
        and compared with its bytes. */
        if regen_check::active()
            && let Ok(s) = std::str::from_utf8(raw)
            && !crate::parts::textbox::has_dirty_text_box(para)
            && !comment_anchors::needs_patch(para)
        {
            regen_check::check_paragraph(para, s, hyperlink_rel_map);
        }
        match std::str::from_utf8(raw) {
            Ok(s) if needs_splice(para) => match spliced_paragraph(para, s, hyperlink_rel_map) {
                Some(spliced) => out.push_str(&spliced),
                None => serialize_paragraph(para, out, hyperlink_rel_map),
            },
            /* Issue #1452 — one the file does not have, in another place than
            the one it was added in ([`emit_blocks`]). */
            Ok("") => serialize_paragraph(para, out, hyperlink_rel_map),
            Ok(s) => out.push_str(s),
            Err(_) => serialize_paragraph(para, out, hyperlink_rel_map),
        }
    } else {
        serialize_paragraph(para, out, hyperlink_rel_map);
    }
}

/// `true` when a clean paragraph is not written with its source bytes alone:
/// a text box in it was changed (issue #83; the edit leaves the host clean),
/// or a comment endpoint no source byte carries lands in it (issue #282: a
/// comment added to an untouched paragraph, a reply).
fn needs_splice(para: &Paragraph) -> bool {
    comment_anchors::needs_patch(para) || crate::parts::textbox::has_dirty_text_box(para)
}

/// Source bytes `src` of clean paragraph `para` with both of these put into
/// them. `None` when a box finds no place there: the paragraph is regenerated.
fn spliced_paragraph(para: &Paragraph, src: &str, hyperlink_rel_map: &LinkIds) -> Option<String> {
    let emit_blocks = |blocks: &[Block], o: &mut String| {
        for b in blocks {
            emit_block(b, o, hyperlink_rel_map);
        }
    };
    let boxed = crate::parts::textbox::splice_host(src, para, &emit_blocks)?;
    Some(match comment_anchors::needs_patch(para) {
        true => patch_clean_paragraph(para, &boxed, hyperlink_rel_map),
        false => boxed,
    })
}

/// Issue #282 — clean paragraph `para` (written from `src`, its source
/// bytes) with the comment endpoints no verbatim byte carries spliced in
/// as a pure insertion: the regenerate path places them
/// ([`comment_anchors::AnchorMode::Patch`]) and
/// [`crate::schema::anchor_patch::transplant`] re-applies what it inserted
/// to `src`. The splice is verified by re-reading it — same text,
/// formatting, links, fields and objects as `src`, and exactly the
/// expected anchor pieces at the expected offsets; when it cannot be
/// verified the regenerated paragraph is written instead (the anchors
/// are never lost, the paragraph is respelled like an edited one).
fn patch_clean_paragraph(para: &Paragraph, src: &str, hyperlink_rel_map: &LinkIds) -> String {
    let synth = comment_anchors::paragraph_anchors(para).synthesize;
    let regen = |mode| {
        comment_anchors::with_mode(mode, || {
            let mut o = String::new();
            serialize_paragraph(para, &mut o, hyperlink_rel_map);
            o
        })
    };
    let r0 = regen(comment_anchors::AnchorMode::Verbatim);
    let r1 = regen(comment_anchors::AnchorMode::Patch);
    if r0 == src {
        return r1;
    }
    crate::schema::anchor_patch::transplant(src, &r0, &r1)
        .filter(|patched| splice_is_faithful(src, patched, &synth))
        .unwrap_or(r1)
}

/// Issue #282 — re-read `src` and `patched` (one `<w:p>` each): the splice
/// is faithful when the paragraph content is unchanged and the anchor
/// pieces are `src`'s plus exactly the `synth` range markers (reference
/// runs may only be added).
fn splice_is_faithful(src: &str, patched: &str, synth: &[comment_anchors::TreeAnchor]) -> bool {
    let root = comment_anchors::root_attrs();
    /* Issue #295 — a piece the splice inserted may carry an annotation-id
    token (a run split inside a tracked change re-opens its wrapper /
    `<w:rPrChange>`); the save resolves it later, the re-read here sees
    the number it stands for. */
    let patched = revision_ids::detokenize(patched);
    let (Some((a, a_events)), Some((b, b_events))) = (
        crate::parts::document::reparse_paragraph(src.as_bytes(), &root),
        crate::parts::document::reparse_paragraph(patched.as_bytes(), &root),
    ) else {
        return false;
    };
    if paragraph_content(&a) != paragraph_content(&b) {
        return false;
    }
    let top = [PathStep::Block(0)];
    let synth: Vec<(&[PathStep], comment_anchors::TreeAnchor)> =
        synth.iter().map(|t| (&top[..], *t)).collect();
    anchor_pieces_are_faithful(&a_events, &b_events, &synth)
}

/// Issues #282 / #351 — a re-read paragraph's content for the splice
/// checks: everything but its source bytes, with equally styled adjacent
/// spans joined (a split run comes back as two).
fn paragraph_content(p: &Paragraph) -> String {
    let mut p = p.clone();
    p.source_xml = None;
    p.source_markup = None;
    p.body_xml = None;
    let mut spans: Vec<engine::StyleRun> = Vec::with_capacity(p.spans.len());
    for r in std::mem::take(&mut p.spans) {
        match spans.last_mut() {
            Some(last) if last.end == r.start && last.style == r.style => last.end = r.end,
            _ => spans.push(r),
        }
    }
    p.spans = spans;
    format!("{p:?}")
}

/// Issue #282 — the re-read anchor pieces `after` a splice are the ones
/// `before` it plus exactly the `synth` range markers (each at its path);
/// reference runs may only be added.
fn anchor_pieces_are_faithful(
    before: &[crate::parts::document::CommentEvent],
    after: &[crate::parts::document::CommentEvent],
    synth: &[(&[PathStep], comment_anchors::TreeAnchor)],
) -> bool {
    /* A sortable spelling of a path. */
    fn key(steps: &[PathStep]) -> Vec<(u32, u32, u32)> {
        steps
            .iter()
            .map(|s| match *s {
                PathStep::Block(i) => (0, i, 0),
                PathStep::Cell { row, col } => (1, row, col),
            })
            .collect()
    }
    type Piece = (u8, u32, Vec<(u32, u32, u32)>, u32);
    let pieces = |events: &[crate::parts::document::CommentEvent], kind_is_ref: bool| {
        let mut v: Vec<Piece> = events
            .iter()
            .filter(|e| (e.kind == engine::CommentAnchorKind::Reference) == kind_is_ref)
            .map(|e| (e.kind as u8, e.id, key(&e.pos.path.steps), e.pos.offset))
            .collect();
        v.sort_unstable();
        v
    };
    let mut expected = pieces(before, false);
    expected.extend(
        synth
            .iter()
            .map(|(path, t)| (t.kind as u8, t.id, key(path), t.at)),
    );
    expected.sort_unstable();
    let refs_before = pieces(before, true);
    let refs_after = pieces(after, true);
    expected == pieces(after, false) && refs_before.iter().all(|r| refs_after.contains(r))
}

/// Issue #120 — emit one block container's block list with the
/// block-level passthrough markup around each block: `before` fragments
/// (a `<w:sdt>` envelope opener, `<w:bookmarkStart/>`, inter-block
/// whitespace) ahead of the block, `after` fragments (the envelope
/// closer) behind it, clean or regenerated alike. The
/// [`EnvelopeStack`] keeps every envelope balanced whatever an edit did
/// to its ends. The one loop every container uses — body, table cell,
/// header / footer part, note story.
///
/// Issue #1452 — the paragraph the reader added behind a table that ends the
/// container ([`Paragraph::is_added`]) is left out there, and there alone.
fn emit_blocks<'a>(
    blocks: impl IntoIterator<Item = &'a Block>,
    out: &mut String,
    hyperlink_rel_map: &LinkIds,
) {
    let mut envelopes = EnvelopeStack::new();
    let mut blocks = blocks.into_iter().peekable();
    let mut behind_a_table = false;
    while let Some(block) = blocks.next() {
        let last = blocks.peek().is_none();
        let added = |p: &Paragraph| p.is_added() && !needs_splice(p);
        let left_out = behind_a_table && last && block.as_paragraph().is_some_and(added);
        behind_a_table = block.as_table().is_some();
        if let Some(bx) = block.body_xml() {
            envelopes.emit(&bx.before, out);
        }
        if !left_out {
            emit_block(block, out, hyperlink_rel_map);
        }
        if let Some(bx) = block.body_xml() {
            envelopes.emit(&bx.after, out);
        }
    }
    envelopes.finish(out);
}

/// Phase 5 PR 1 block dispatcher. `Block::Paragraph` rides the existing
/// `emit_paragraph` passthrough optimisation; `Block::Table` rides its
/// own opaque passthrough (`source_xml` if clean, else a stub —
/// regenerate-from-rows lands in Phase 5 PR 2).
fn emit_block(block: &Block, out: &mut String, hyperlink_rel_map: &LinkIds) {
    match block {
        Block::Paragraph(p) => emit_paragraph(p, out, hyperlink_rel_map),
        Block::Table(t) => emit_table(t, out, hyperlink_rel_map),
    }
}

fn emit_table(t: &Table, out: &mut String, hyperlink_rel_map: &LinkIds) {
    if !t.dirty
        && !links::names_a_lost_row(t.rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.blocks))
        && let Some(raw) = &t.source_xml
    {
        /* Source bytes captured by the Phase 5 PR 1 parser — already
        valid UTF-8 from `quick_xml`. Same defensive fall-back as
        `emit_paragraph`. */
        let cells = table_paragraphs(t);
        match std::str::from_utf8(raw) {
            /* One of its paragraphs is not written with its source bytes
            alone: splice what it is written with in. */
            Ok(s) if cells.iter().any(|(_, p)| needs_splice(p)) => {
                match patch_clean_table(t, s, hyperlink_rel_map) {
                    Some(patched) => out.push_str(&patched),
                    None => regenerate_table(t, out, hyperlink_rel_map),
                }
                return;
            }
            Ok(s) => {
                /* Issue #384 — the regeneration probe: every clean cell
                paragraph, at any depth. */
                if regen_check::active() {
                    for (_, p) in cells {
                        if !p.dirty
                            && let Some(Ok(ps)) = p.source_xml.as_deref().map(std::str::from_utf8)
                        {
                            regen_check::check_paragraph(p, ps, hyperlink_rel_map);
                        }
                    }
                }
                out.push_str(s);
                return;
            }
            Err(_) => { /* fall through to regenerate */ }
        }
    }
    regenerate_table(t, out, hyperlink_rel_map);
}

/// Issues #282 / #162 — clean table `t` (source bytes `src`) with every
/// paragraph that [`needs_splice`] replaced by what it is written with
/// ([`spliced_paragraph`]). A cell paragraph's `source_xml` is the
/// verbatim slice of the table's bytes, and the paragraphs appear in
/// those bytes in depth-first order, so each one is located as the first
/// occurrence of its bytes after the previous one — a prediction, checked
/// by re-reading the result (issue #351: an unselected `mc:Choice` the
/// reader skips may spell the same bytes first). `None` (the caller
/// regenerates the table) when a paragraph is not clean or cannot be
/// located — decided before any paragraph is patched — or when the
/// re-read disagrees, after rolling back what the attempt synthesized, so
/// nothing is synthesized twice or lost.
fn patch_clean_table(t: &Table, src: &str, hyperlink_rel_map: &LinkIds) -> Option<String> {
    let mut cursor = 0usize;
    let mut hits: Vec<(usize, &str, Vec<PathStep>, &Paragraph)> = Vec::new();
    let mut synth: Vec<(Vec<PathStep>, comment_anchors::TreeAnchor)> = Vec::new();
    for (path, p) in table_paragraphs(t) {
        if p.dirty {
            return None;
        }
        let bytes = std::str::from_utf8(p.source_xml.as_deref()?).ok()?;
        let at = cursor + src.get(cursor..)?.find(bytes)?;
        cursor = at + bytes.len();
        if needs_splice(p) {
            synth.extend(
                comment_anchors::paragraph_anchors(p)
                    .synthesize
                    .into_iter()
                    .map(|a| (path.clone(), a)),
            );
            hits.push((at, bytes, path, p));
        }
    }
    let synth: Vec<(&[PathStep], comment_anchors::TreeAnchor)> =
        synth.iter().map(|(p, a)| (p.as_slice(), *a)).collect();
    let checkpoint = comment_anchors::checkpoint();
    let splice = || {
        let mut out = String::with_capacity(src.len() + 256 * hits.len());
        let mut copied = 0usize;
        let mut boxed: Vec<(&[PathStep], String)> = Vec::new();
        for (at, bytes, path, p) in &hits {
            let new = spliced_paragraph(p, bytes, hyperlink_rel_map)?;
            out.push_str(&src[copied..*at]);
            out.push_str(&new);
            copied = at + bytes.len();
            if crate::parts::textbox::has_dirty_text_box(p) {
                boxed.push((path, revision_ids::detokenize(&new)));
            }
        }
        out.push_str(&src[copied..]);
        table_splice_is_faithful(src, &out, &synth, &boxed).then_some(out)
    };
    let out = splice();
    if out.is_none() {
        comment_anchors::rollback(checkpoint);
    }
    out
}

/// Every cell paragraph of `t`, depth first, with its path under a table
/// at `top(0)` (the path a [`crate::parts::document::reparse_block`] of
/// the table gives it).
fn table_paragraphs(t: &Table) -> Vec<(Vec<PathStep>, &Paragraph)> {
    fn walk<'a>(
        t: &'a Table,
        prefix: &mut Vec<PathStep>,
        out: &mut Vec<(Vec<PathStep>, &'a Paragraph)>,
    ) {
        for (r, row) in t.rows.iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate() {
                for (i, b) in cell.blocks.iter().enumerate() {
                    prefix.push(PathStep::Cell {
                        row: r as u32,
                        col: c as u32,
                    });
                    prefix.push(PathStep::Block(i as u32));
                    match b {
                        Block::Paragraph(p) => out.push((prefix.clone(), p)),
                        Block::Table(inner) => walk(inner, prefix, out),
                    }
                    prefix.truncate(prefix.len() - 2);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(t, &mut vec![PathStep::Block(0)], &mut out);
    out
}

/// Issue #351 × #282 — re-read `src` and `patched` (one `<w:tbl>` each):
/// the table splice is faithful when every cell paragraph's content is
/// unchanged and the anchor pieces are `src`'s plus exactly `synth`. A
/// paragraph with a changed box (`boxed`: its place, the bytes it was given)
/// has to be those bytes.
/// [`patch_clean_table`] locates a cell paragraph by searching for its
/// bytes, and a branch the reader skips (an unselected `mc:Choice` of a
/// row- or cell-level `mc:AlternateContent`, an opaque over-deep nested
/// table) can spell the same bytes first: the re-read is what tells
/// whether the splice landed in the paragraph the reader reads.
fn table_splice_is_faithful(
    src: &str,
    patched: &str,
    synth: &[(&[PathStep], comment_anchors::TreeAnchor)],
    boxed: &[(&[PathStep], String)],
) -> bool {
    let root = comment_anchors::root_attrs();
    let patched = revision_ids::detokenize(patched);
    let (Some((Block::Table(a), a_events)), Some((Block::Table(b), b_events))) = (
        crate::parts::document::reparse_block(src.as_bytes(), &root),
        crate::parts::document::reparse_block(patched.as_bytes(), &root),
    ) else {
        return false;
    };
    let given = |path: &[PathStep]| boxed.iter().find(|(at, _)| *at == path);
    let wanted = table_paragraphs(&a)
        .into_iter()
        .map(|(path, p)| match given(&path) {
            Some((_, bytes)) => (path, bytes.clone()),
            None => (path, paragraph_content(p)),
        });
    let got = table_paragraphs(&b)
        .into_iter()
        .map(|(path, p)| match given(&path) {
            Some(_) => {
                let bytes = p.source_xml.as_deref().unwrap_or_default();
                (path, String::from_utf8_lossy(bytes).into_owned())
            }
            None => (path, paragraph_content(p)),
        });
    wanted.eq(got) && anchor_pieces_are_faithful(&a_events, &b_events, synth)
}

/// Phase 5 PR 3 — full table regeneration. Emits `<w:tbl>` with
/// `<w:tblPr>` (when non-default), `<w:tblGrid>`, then each `<w:tr>`
/// with `<w:trPr>` and `<w:tc>` cells carrying `<w:tcPr>` (gridSpan,
/// vMerge, tcW, shd, tcBorders, vAlign) and nested block content via
/// `emit_block` for true recursion.
///
/// Issue #248 — a table read from `.docx` carries its source markup
/// ([`engine::TableSourceMarkup`] and the row / cell twins): the
/// `<w:tbl>` / `<w:tr>` / `<w:tc>` attributes, the whitespace before every
/// property element, the passthrough between rows and between cells
/// (whitespace, range markers, `<w:sdt>` wrappers — balanced by an
/// [`EnvelopeStack`] per level) and `<w:tblPrEx>` are always re-emitted;
/// the `<w:tblPr>` / `<w:tblGrid>` / `<w:trPr>` / `<w:tcPr>` bytes only
/// while the live model still equals what they produced
/// ([`source_element_current`]), else the element regenerates and adopts
/// its unchanged empty children's source spelling.
fn regenerate_table(t: &Table, out: &mut String, hyperlink_rel_map: &LinkIds) {
    let markup = t.source_markup.as_deref();
    out.push_str("<w:tbl");
    if let Some(m) = markup {
        attrs_xml(&m.attrs, out);
    }
    out.push('>');
    let source_pr = markup.and_then(|m| m.tbl_pr.as_ref());
    emit_source_element(source_pr, &t.props, out, |src, s| {
        emit_tbl_pr(&t.props, src, s);
        /* `CT_Tbl` always has one: the file's stays when it says nothing any
        more, as after a rejection (#660). */
        if s.is_empty() && src.is_some() {
            s.push_str("<w:tblPr/>");
        }
    });
    /* Issue #660 — the widths a tracked change recorded. */
    let recorded = t.props.change.as_deref().map_or(&[][..], |c| &c.grid);
    let source_grid = markup.and_then(|m| m.grid.as_ref());
    let source_grid = source_grid.map(|el| match recorded.is_empty() || records_a_grid(&el.xml) {
        true => std::borrow::Cow::Borrowed(el),
        /* Its bytes say nothing about them: written anew, for all that the
        columns are as it says. */
        false => std::borrow::Cow::Owned(engine::SourceElement {
            model: Vec::new(),
            ..el.clone()
        }),
    });
    emit_source_element(source_grid.as_deref(), &t.grid, out, |_, s| {
        /* `<w:tblGrid>` — one `<w:gridCol w:w="…"/>` per template column. */
        if !t.grid.is_empty() {
            s.push_str("<w:tblGrid>");
            for w in &t.grid {
                s.push_str(&format!("<w:gridCol w:w=\"{w}\"/>"));
            }
            if !recorded.is_empty() {
                s.push_str(&format_change::grid_change_xml(recorded));
            }
            s.push_str("</w:tblGrid>");
        }
    });
    let mut envelopes = EnvelopeStack::new();
    for row in &t.rows {
        let bx = row
            .source_markup
            .as_deref()
            .and_then(|m| m.body_xml.as_deref());
        if let Some(bx) = bx {
            envelopes.emit(&bx.before, out);
        }
        emit_table_row(row, out, hyperlink_rel_map);
        if let Some(bx) = bx {
            envelopes.emit(&bx.after, out);
        }
    }
    envelopes.finish(out);
    out.push_str("</w:tbl>");
}

/// Issue #660 — the bytes of a `<w:tblGrid>` say how wide its columns were.
fn records_a_grid(grid: &[u8]) -> bool {
    let tag = b"<w:tblGridChange";
    grid.windows(tag.len()).any(|bytes| bytes == tag)
}

/// Issue #248 — the source bytes of a table property element still
/// describe the live model (the #199 verified-passthrough rule). Only
/// inside [`write_docx`] ([`source_bytes_trusted`]): a `<w:tblStyle>` /
/// `<w:cnfStyle>` leans on the source package's `styles.xml`.
fn source_element_current<T: PartialEq>(el: &engine::SourceElement<T>, live: &T) -> bool {
    source_bytes_trusted() && el.model == *live
}

/// Issue #248 — write one table property element: `lead` (the source
/// whitespace before it) + its verified source bytes, else `regen` (which
/// receives the source bytes to adopt from). A regeneration that writes
/// nothing (the model went default) drops the `lead` too.
fn emit_source_element<T: PartialEq>(
    source: Option<&engine::SourceElement<T>>,
    live: &T,
    out: &mut String,
    regen: impl FnOnce(Option<&[u8]>, &mut String),
) {
    match source {
        Some(el) if source_element_current(el, live) => {
            push_utf8(&el.lead, out);
            push_utf8(&el.xml, out);
        }
        Some(el) => {
            let mut s = String::new();
            regen(Some(&el.xml), &mut s);
            if !s.is_empty() {
                push_utf8(&el.lead, out);
                out.push_str(&s);
            }
        }
        None => regen(None, out),
    }
}

fn emit_tbl_pr(props: &engine::TableProperties, source: Option<&[u8]>, out: &mut String) {
    let fold = |xml: &[u8]| crate::parts::table::fold_property_child(b"w:tblPr", xml);
    let has_margins = props.cell_margins != engine::CellMargins::default();
    let indent = props.own_indent();
    let unread_indent = source
        .filter(|_| indent.is_none())
        .and_then(|src| unread_twin(src, b"w:tblInd", fold));
    let has_content = props.width.is_some()
        || props.alignment.is_some()
        || indent.is_some()
        || unread_indent.is_some()
        || props.borders.is_some()
        || props.table_style_id.is_some()
        || props.grab_bag.is_some()
        || props.bidi_visual
        || props.bidi_visual_off
        || has_margins
        || props.own_layout().is_some()
        || props.cell_spacing.is_some()
        || props.change.is_some();
    if !has_content {
        return;
    }
    /* Issue #84 — CT_TblPrBase is a strict sequence; the sink orders the
    modeled children (tblStyle, bidiVisual, tblW, jc, tblInd, tblBorders,
    tblLayout, tblCellMar) and slots grab-bag fragments (`<w:tblLook>`,
    `<w:tblpPr>`, …) at their own rank. */
    let rank = tbl_pr_child_rank;
    let mut ch = PrChildren::new();
    if let Some(id) = &props.table_style_id {
        /* Issue #736 — the reader holds the id UNESCAPED; an `&` / `"`
        in it must not reach the part raw (the #468 save gate refuses
        the whole save). */
        let mut s = String::from("<w:tblStyle w:val=\"");
        push_escaped_attr(id, &mut s);
        s.push_str("\"/>");
        ch.push(rank(b"w:tblStyle"), s);
    }
    /* Issue #79 — the RTL-table flag. */
    push_toggle(
        &mut ch,
        rank,
        "w:bidiVisual",
        props.bidi_visual,
        props.bidi_visual_off,
    );
    if let Some(w) = props.width {
        let mut s = String::new();
        emit_w_width("w:tblW", w, &mut s);
        ch.push(rank(b"w:tblW"), s);
    }
    if let Some(w) = props.cell_spacing {
        let mut s = String::new();
        emit_w_width("w:tblCellSpacing", w, &mut s);
        ch.push(rank(b"w:tblCellSpacing"), s);
    }
    if let Some(twips) = indent {
        ch.push(
            rank(b"w:tblInd"),
            format!("<w:tblInd w:w=\"{twips}\" w:type=\"dxa\"/>"),
        );
    } else if let Some(xml) = unread_indent {
        ch.push(rank(b"w:tblInd"), xml);
    }
    if let Some(a) = props.alignment {
        ch.push(rank(b"w:jc"), format!("<w:jc w:val=\"{}\"/>", jc_val(a)));
    }
    if let Some(layout) = props.own_layout() {
        let kind = match layout {
            engine::TableLayout::Fixed => "fixed",
            engine::TableLayout::Autofit => "autofit",
        };
        ch.push(
            rank(b"w:tblLayout"),
            format!("<w:tblLayout w:type=\"{kind}\"/>"),
        );
    }
    if let Some(b) = &props.borders {
        let mut s = String::new();
        emit_cell_borders("w:tblBorders", b, &mut s);
        ch.push(rank(b"w:tblBorders"), s);
    }
    if has_margins {
        let mut s = String::new();
        emit_cell_margins("w:tblCellMar", &props.cell_margins, &mut s);
        ch.push(rank(b"w:tblCellMar"), s);
    }
    ch.push_bag(&props.grab_bag, tbl_pr_child_rank);
    ch.adopt(source, fold);
    format_change::push_table_change(&mut ch, props, rank, source, emit_tbl_pr);
    ch.finish("w:tblPr", out);
}

/// A toggle a table style can turn on: `<tag/>`, or issue #735 — for one the
/// table or row switches OFF itself, over its style — `<tag w:val="0"/>`,
/// which [`PrChildren::adopt`] gives the source's spelling back. One nobody
/// states writes nothing.
fn push_toggle(ch: &mut PrChildren, rank: fn(&[u8]) -> u16, tag: &str, on: bool, off: bool) {
    let val = match (on, off) {
        (true, _) => "",
        (false, true) => " w:val=\"0\"",
        (false, false) => return,
    };
    ch.push(rank(tag.as_bytes()), format!("<{tag}{val}/>"));
}

fn emit_table_row(row: &TableRow, out: &mut String, hyperlink_rel_map: &LinkIds) {
    let markup = row.source_markup.as_deref();
    out.push_str("<w:tr");
    if let Some(m) = markup {
        attrs_xml(&m.attrs, out);
    }
    out.push('>');
    /* Issues #103 / #1062 — `<w:tblPrEx>` (CT_Row: tblPrEx?, trPr?, cells):
    its source bytes, or what an edit left of it. */
    let own = row.props.exceptions.as_deref();
    let source = markup.and_then(|m| m.tbl_pr_ex.as_ref());
    match source.filter(|ex| row_exceptions::still_says(&ex.xml, own)) {
        Some(ex) => {
            push_utf8(&ex.lead, out);
            push_utf8(&ex.xml, out);
        }
        None => {
            if let Some(own) = own {
                row_exceptions::emit_row_exceptions(&own.children, out);
            }
        }
    }
    emit_source_element(
        markup.and_then(|m| m.tr_pr.as_ref()),
        &row.props,
        out,
        |src, s| emit_tr_pr(&row.props, src, s),
    );
    let mut envelopes = EnvelopeStack::new();
    for cell in &row.cells {
        let bx = cell
            .source_markup
            .as_deref()
            .and_then(|m| m.body_xml.as_deref());
        if let Some(bx) = bx {
            envelopes.emit(&bx.before, out);
        }
        emit_table_cell(cell, out, hyperlink_rel_map);
        if let Some(bx) = bx {
            envelopes.emit(&bx.after, out);
        }
    }
    envelopes.finish(out);
    out.push_str("</w:tr>");
}

fn emit_tr_pr(props: &engine::RowProperties, source: Option<&[u8]>, out: &mut String) {
    let has = props.own_styled() != engine::StyledRowProps::default()
        || props.grab_bag.is_some()
        || !props.revisions.is_empty()
        || props.grid_before > 0
        || props.grid_after > 0
        || props.width_before.is_some()
        || props.width_after.is_some()
        || props.cell_spacing.is_some()
        || props.change.is_some();
    if !has {
        return;
    }
    /* Issue #84 — EG_TrPrBase is a choice (any order validates); the
    sink still emits the listed order — cantSplit, trHeight, tblHeader —
    which is what Word writes, with grab-bag fragments (`<w:cnfStyle>`,
    `<w:jc>`, …) at their own rank. */
    let rank = tr_pr_child_rank;
    let mut ch = PrChildren::new();
    /* Issue #986 — the columns the row skips at its ends. */
    for (tag, columns) in [
        ("w:gridBefore", props.grid_before),
        ("w:gridAfter", props.grid_after),
    ] {
        if columns > 0 {
            ch.push(
                rank(tag.as_bytes()),
                format!("<{tag} w:val=\"{columns}\"/>"),
            );
        }
    }
    for (tag, width) in [
        ("w:wBefore", props.width_before),
        ("w:wAfter", props.width_after),
        ("w:tblCellSpacing", props.cell_spacing),
    ] {
        if let Some(width) = width {
            let mut child = String::new();
            emit_w_width(tag, width, &mut child);
            ch.push(rank(tag.as_bytes()), child);
        }
    }
    if let Some(h) = props.height {
        let (twips, rule) = match h {
            RowHeight::Auto => (0, "auto"),
            RowHeight::AtLeast { twips } => (twips, "atLeast"),
            RowHeight::Exact { twips } => (twips, "exact"),
        };
        ch.push(
            rank(b"w:trHeight"),
            format!("<w:trHeight w:val=\"{twips}\" w:hRule=\"{rule}\"/>"),
        );
    }
    push_toggle(
        &mut ch,
        rank,
        "w:cantSplit",
        props.cant_split,
        props.cant_split_off,
    );
    push_toggle(&mut ch, rank, "w:tblHeader", props.header, props.header_off);
    /* Issue #365 — the tracked row insertion / deletion (`CT_TrPr`'s
    `ins` / `del` tail, before `trPrChange`); the id is a #295 token. */
    for rev in &props.revisions {
        let tag: &[u8] = match rev.kind {
            RevisionKind::Insert | RevisionKind::MoveTo => b"w:ins",
            RevisionKind::Delete | RevisionKind::MoveFrom => b"w:del",
            RevisionKind::FormatChange => continue,
        };
        ch.push(rank(tag), empty_track_change(rev, tag));
    }
    ch.push_bag(&props.grab_bag, tr_pr_child_rank);
    /* Issue #306 — read with the id it is about to get, or no change of the
    row is ever the one its source spells. */
    ch.adopt(source, |xml| {
        let xml = String::from_utf8_lossy(xml);
        crate::parts::table::fold_property_child(
            b"w:trPr",
            revision_ids::detokenize(&xml).as_bytes(),
        )
    });
    format_change::push_table_change(&mut ch, props, rank, source, emit_tr_pr);
    ch.finish("w:trPr", out);
}

/// Issue #365 — an empty `CT_TrackChange` element `<tag w:id w:author
/// w:date/>` for `rev` (a table row's `<w:trPr><w:del/>`); the id is a
/// [`revision_ids::token`] like every regenerated annotation id.
fn empty_track_change(rev: &Revision, tag: &[u8]) -> String {
    let mut s = String::new();
    s.push('<');
    push_utf8(tag, &mut s);
    s.push_str(" w:id=\"");
    s.push_str(&revision_ids::token(rev.id));
    s.push('"');
    let (author, date) = signature_of(rev);
    /* Required, also of a change nobody signed. */
    s.push_str(" w:author=\"");
    push_escaped_attr(author, &mut s);
    s.push('"');
    if !date.is_empty() {
        s.push_str(" w:date=\"");
        push_escaped_attr(date, &mut s);
        s.push('"');
    }
    s.push_str("/>");
    s
}

fn emit_table_cell(cell: &TableCell, out: &mut String, hyperlink_rel_map: &LinkIds) {
    let markup = cell.source_markup.as_deref();
    out.push_str("<w:tc");
    if let Some(m) = markup {
        attrs_xml(&m.attrs, out);
    }
    out.push('>');
    emit_source_element(
        markup.and_then(|m| m.tc_pr.as_ref()),
        &cell.props,
        out,
        |src, s| emit_tc_pr(&cell.props, src, s),
    );
    /* A cell must contain at least one paragraph (Word repair dialog
    fires on empty cells); inject a default `<w:p>` when blocks are
    empty. */
    if cell.blocks.is_empty() {
        out.push_str("<w:p/>");
    } else {
        emit_blocks(&cell.blocks, out, hyperlink_rel_map);
    }
    out.push_str("</w:tc>");
}

fn emit_tc_pr(props: &engine::CellProperties, source: Option<&[u8]>, out: &mut String) {
    let has = props.grid_span > 1
        || !matches!(props.v_merge, VMergeRole::None)
        || props.width.is_some()
        || props.borders.is_some()
        || props.shading.is_some()
        || props.shading_pattern.is_some()
        || props.own_v_align().is_some()
        || !props.text.is_silent()
        || props.cell_margins.is_some()
        || props.grab_bag.is_some()
        || props.change.is_some();
    if !has {
        return;
    }
    /* Issue #84 — CT_TcPrBase is a strict sequence; the sink orders the
    modeled children (tcW, gridSpan, vMerge, tcBorders, shd, tcMar,
    vAlign — `tcMar` precedes `vAlign` in the schema) and slots grab-bag
    fragments (`<w:cnfStyle>`, `<w:hideMark>`, …) at their own rank. */
    let rank = tc_pr_child_rank;
    let mut ch = PrChildren::new();
    if let Some(w) = props.width {
        let mut s = String::new();
        emit_w_width("w:tcW", w, &mut s);
        ch.push(rank(b"w:tcW"), s);
    }
    if props.grid_span > 1 {
        ch.push(
            rank(b"w:gridSpan"),
            format!("<w:gridSpan w:val=\"{}\"/>", props.grid_span),
        );
    }
    match props.v_merge {
        VMergeRole::Restart => ch.push(rank(b"w:vMerge"), "<w:vMerge w:val=\"restart\"/>".into()),
        VMergeRole::Continue => ch.push(rank(b"w:vMerge"), "<w:vMerge/>".into()),
        VMergeRole::None => {}
    }
    if let Some(b) = &props.borders {
        let mut s = String::new();
        emit_cell_borders("w:tcBorders", b, &mut s);
        ch.push(rank(b"w:tcBorders"), s);
    }
    if let Some(shd) = shd_xml(props.shading, props.shading_pattern.as_deref()) {
        ch.push(rank(b"w:shd"), shd);
    }
    if let Some(place) = props.own_v_align() {
        let val = match place {
            engine::VerticalAlign::Top => "top",
            engine::VerticalAlign::Center => "center",
            engine::VerticalAlign::Bottom => "bottom",
        };
        ch.push(rank(b"w:vAlign"), format!("<w:vAlign w:val=\"{val}\"/>"));
    }
    if let Some(m) = &props.cell_margins {
        let mut s = String::new();
        emit_cell_margins("w:tcMar", m, &mut s);
        ch.push(rank(b"w:tcMar"), s);
    }
    /* Issue #1061 — how the text runs. */
    if let Some(way) = props.text.direction {
        ch.push(
            rank(b"w:textDirection"),
            format!("<w:textDirection w:val=\"{}\"/>", way.token()),
        );
    }
    for (name, said) in [
        ("w:noWrap", props.text.no_wrap),
        ("w:tcFitText", props.text.fit),
    ] {
        if let Some(on) = said {
            let off = if on { "" } else { " w:val=\"0\"" };
            ch.push(rank(name.as_bytes()), format!("<{name}{off}/>"));
        }
    }
    ch.push_bag(&props.grab_bag, tc_pr_child_rank);
    ch.adopt(source, |xml| {
        crate::parts::table::fold_property_child(b"w:tcPr", xml)
    });
    format_change::push_table_change(&mut ch, props, rank, source, emit_tc_pr);
    ch.finish("w:tcPr", out);
}

/// Phase 2 audit (gap B.1/B.2) — emit `<w:tblCellMar>` or `<w:tcMar>`.
/// Only edges with a value emit a sub-element; absent edges (the
/// `Option<i32>` is `None`) round-trip as inheritance markers, matching
/// how the reader captured them. A `<w:tcMar>` with only `<w:left>` and
/// `<w:right>` set re-emits the same shape, preserving Word's inherit
/// semantics for top + bottom.
fn emit_cell_margins(elem: &str, m: &engine::CellMargins, out: &mut String) {
    out.push_str(&format!("<{elem}>"));
    if let Some(v) = m.top_twips {
        out.push_str(&format!("<w:top w:w=\"{v}\" w:type=\"dxa\"/>"));
    }
    if let Some(v) = m.left_twips {
        out.push_str(&format!("<w:left w:w=\"{v}\" w:type=\"dxa\"/>"));
    }
    if let Some(v) = m.bottom_twips {
        out.push_str(&format!("<w:bottom w:w=\"{v}\" w:type=\"dxa\"/>"));
    }
    if let Some(v) = m.right_twips {
        out.push_str(&format!("<w:right w:w=\"{v}\" w:type=\"dxa\"/>"));
    }
    out.push_str(&format!("</{elem}>"));
}

fn emit_w_width(elem: &str, w: CellWidth, out: &mut String) {
    let (val, typ) = match w {
        CellWidth::Dxa(v) => (v.to_string(), "dxa"),
        CellWidth::Pct(v) => (v.to_string(), "pct"),
        CellWidth::Auto => ("0".to_string(), "auto"),
        CellWidth::Nil => ("0".to_string(), "nil"),
    };
    out.push_str(&format!("<{elem} w:w=\"{val}\" w:type=\"{typ}\"/>"));
}

fn emit_cell_borders(elem: &str, b: &CellBorders, out: &mut String) {
    out.push_str(&format!("<{elem}>"));
    emit_border_edge("w:top", &b.top, out);
    emit_border_edge("w:left", &b.left, out);
    emit_border_edge("w:bottom", &b.bottom, out);
    emit_border_edge("w:right", &b.right, out);
    emit_border_edge("w:insideH", &b.inside_h, out);
    emit_border_edge("w:insideV", &b.inside_v, out);
    emit_border_edge("w:tl2br", &b.tl2br, out);
    emit_border_edge("w:tr2bl", &b.tr2bl, out);
    out.push_str(&format!("</{elem}>"));
}

pub(crate) fn emit_border_edge(elem: &str, edge: &Option<BorderStroke>, out: &mut String) {
    let Some(s) = edge else { return };
    /* Issue #487 — a line style in its canonical `ST_Border` spelling
    (a pre-#487 read stored some lowercased), an artwork name verbatim. */
    /* Issue #736 — an artwork name is document text: escaped. */
    let mut attrs = String::from(" w:val=\"");
    push_escaped_attr(s.style.token(), &mut attrs);
    attrs.push_str(&format!("\" w:sz=\"{}\"", s.size_eighth_pt));
    /* Issue #419 — Word's attribute order: val, sz, space, color, …,
    shadow, frame. */
    if let Some(space) = s.space_pt {
        attrs.push_str(&format!(" w:space=\"{space}\""));
    }
    if let Some([r, g, b, _]) = s.color {
        attrs.push_str(&format!(" w:color=\"{r:02X}{g:02X}{b:02X}\""));
    }
    push_theme_ref(
        s.color_theme.as_deref(),
        ["Color", "Tint", "Shade"],
        &mut attrs,
    );
    if s.shadow {
        attrs.push_str(" w:shadow=\"1\"");
    }
    if s.frame {
        attrs.push_str(" w:frame=\"1\"");
    }
    out.push_str(&format!("<{elem}{attrs}/>"));
}

/// Issue #84 — the attributes a synthesized root must ADD to re-declare
/// what the source part's root carried: every `(name, value)` in `extra`
/// (the `xmlns:*` bindings + `mc:Ignorable` Word puts on `<w:document>`)
/// that `declared` — the writer's own root text so far — does not already
/// declare. Skipping duplicates is load-bearing: a repeated attribute is
/// a fatal XML error. Empty for engine-authored archives and for source
/// roots that declared nothing beyond the writer's own set, so the
/// existing byte-stable fixtures are untouched.
fn extra_root_attrs(declared: &str, extra: &[(String, String)]) -> String {
    let mut s = String::new();
    for (k, v) in extra {
        let probe = format!(" {k}=\"");
        if declared.contains(&probe) || s.contains(&probe) {
            continue;
        }
        s.push_str(&probe);
        s.push_str(v);
        s.push('"');
    }
    s
}

/// Test-only shorthand: `build_document_xml_with_root` for an
/// engine-authored document (no source root to re-declare). Production
/// goes through `write_docx`, which always has the archive in hand.
#[cfg(test)]
fn build_document_xml(doc: &DocumentTree, hyperlink_rel_map: &LinkIds) -> String {
    /* Issue #295 — standalone (no package save around it): resolve the
    annotation-id tokens over this one part. */
    let xml = build_document_xml_with_root(doc, hyperlink_rel_map, &[]);
    let mut part = revision_ids::finalize_one(xml).into_bytes();
    drawing_ids::number(&mut [&mut part], std::iter::empty(), &[]);
    String::from_utf8(part).expect("numbers are ASCII")
}

/// `build_document_xml` re-declaring `root_attrs` (the source
/// `<w:document>` attributes captured in `DocxArchive::document_root_attrs`)
/// on the synthesized root, so passthrough paragraphs and grab-bag
/// fragments that use a root-bound prefix (`w14:paraId`, `<w14:glow>`,
/// `mc:AlternateContent`, …) stay namespace-well-formed.
fn build_document_xml_with_root(
    doc: &DocumentTree,
    hyperlink_rel_map: &LinkIds,
    root_attrs: &[(String, String)],
) -> String {
    let mut out = String::with_capacity(2048);
    /* Issue #325 — mint in the document's own namespace family. */
    let _family = FamilyScope::enter(doc_family(doc));
    /* Issue #112 — the read-time page-size fallback (issue #109) the
    verified sectPr passthrough re-parses against; see
    `sect_pr_from_source`. */
    WRITE_DEFAULT_GEOMETRY.with(|g| g.set(doc.settings.default_page_size.geometry()));
    let top: Vec<Block> = doc.blocks.iter().cloned().collect();
    /* Issue #83 — a text box is DrawingML too: its container (verbatim or
    synthesized) uses the `wp` / `a` / `r` prefixes the drawing header
    binds, and an engine-authored one also needs `wps`. */
    let has_text_box = crate::parts::textbox::blocks_have_text_box(&top);
    let needs_wps = crate::parts::textbox::blocks_need_wps(&top);
    let mut root_attrs: Vec<(String, String)> = root_attrs.to_vec();
    if needs_wps {
        root_attrs.push((
            "xmlns:wps".to_string(),
            crate::parts::textbox::NS_WPS.to_string(),
        ));
    }
    let root_attrs = root_attrs.as_slice();
    let has_images = has_text_box || any_paragraph(&top, &paragraph_has_image);
    let has_rels = any_paragraph(&top, &has_link_row) || doc_has_section_hf_refs(doc);
    /* Issue #112 — a document read from `.docx` carries its source
    prolog, root start tag, `<w:body>` tag and tail on the tree; re-emit
    them verbatim (adding only a binding the body actually USES that the
    source root never declared — a Word 2007 root has no `wp14`, and a
    zero-edit resave regenerates nothing that would need it) so a
    zero-edit resave is byte-identical. An engine-authored document
    synthesizes the stock header exactly as before. The body is rendered
    first so the bindings can be derived from it. */
    let envelope = &doc.document_envelope;
    let captured = envelope.is_captured() && std::str::from_utf8(&envelope.root_tag).is_ok();
    let mut body = String::with_capacity(2048);
    /* Issue #243 — comment anchors of regenerated paragraphs come from
    the tree (verified source bytes where they still match). */
    let comment_scope = comment_anchors::publish(doc, root_attrs);
    emit_blocks(doc.blocks.iter(), &mut body, hyperlink_rel_map);
    /* Issue #282 — a deleted comment's anchors still ride replayed
    source bytes (clean paragraphs and tables, block-level fragments,
    always-kept spans); strip them from the whole body. */
    comment_anchors::strip_deleted(&mut body);
    drop(comment_scope);
    emit_trailing_sect_pr(doc, captured, &mut body);
    if captured {
        push_utf8(&envelope.prolog, &mut out);
        let known = known_roots(doc);
        let tag = String::from_utf8_lossy(&envelope.root_tag);
        let tag = roots::share_ligatures(&tag, &mut body);
        out.push_str(&roots::complete(tag.as_bytes(), &body, needs_wps, &known));
        push_utf8(
            &crate::page_background::patched(
                &envelope.root_to_body,
                &doc.settings,
                doc.theme.as_deref(),
            ),
            &mut out,
        );
        push_utf8(&envelope.body_tag, &mut out);
        out.push_str(&body);
        push_utf8(&envelope.tail, &mut out);
    } else {
        let header = if has_images {
            DOC_XML_HEADER_WITH_DRAWING
        } else if has_rels {
            /* Phase 3 (#40) — `<w:headerReference r:id>` (freshly emitted OR
            riding a clean marker paragraph's passthrough bytes) needs
            `xmlns:r` bound at the root exactly like `<w:hyperlink r:id>`. */
            DOC_XML_HEADER_WITH_RELS
        } else {
            DOC_XML_HEADER
        };
        let header = fam(header);
        let extra = extra_root_attrs(&header, root_attrs);
        /* Every header constant ends with the root tag and `<w:body>`; the
        carried declarations go into the tag. */
        let root = header.strip_suffix("><w:body>").unwrap_or(&header);
        let (prolog, tag) = root.split_at(root.rfind('<').unwrap_or(0));
        out.push_str(prolog);
        let tag = format!("{tag}{extra}>");
        out.push_str(&roots::share_ligatures(&tag, &mut body));
        out.push_str("<w:body>");
        if doc.settings.page_color.is_some() {
            debug_assert!(out.ends_with("<w:body>"));
            out.truncate(out.len() - "<w:body>".len());
            out.push_str(&crate::page_background::element(&doc.settings));
            out.push_str("<w:body>");
        }
        out.push_str(&body);
        out.push_str("</w:body></w:document>");
    }
    out
}

/// The roots the text of `doc` was read under, the document's first.
fn known_roots(doc: &DocumentTree) -> Vec<&RootAttrs> {
    let parts = doc.part_root_attrs.values().map(Vec::as_slice);
    std::iter::once(&doc.document_root_attrs[..])
        .chain(parts)
        .collect()
}

/// The body-level `<w:sectPr>` at the end: the BODY's section, also when the
/// last paragraph ends one of its own and this one has no content (issue
/// #1278). The sections before it stand in the `<w:pPr>` of the paragraph that
/// ends them (`emit_ppr`).
///
/// Issue #1295 - a document made here says its page, or every program takes one
/// of its own and breaks lines and pages somewhere else. One that was opened
/// says what its file says: where that has no element, or an empty one, nobody
/// told it about a page, and only what somebody changed goes into it.
fn emit_trailing_sect_pr(doc: &DocumentTree, captured: bool, out: &mut String) {
    let trailing = &doc.body_section;
    let opened = captured || doc.source_package.is_some();
    if !opened || trailing.source_xml.is_some() {
        emit_sect_pr(trailing, out);
    } else if !is_unsaid(trailing) {
        let changed = engine::SectionProps {
            source_xml: Some(NO_SECT_PR.to_vec()),
            ..trailing.clone()
        };
        emit_sect_pr(&changed, out);
    } else if !captured {
        push_utf8(NO_SECT_PR, out);
    }
}

/// The section of a body that says nothing about it.
const NO_SECT_PR: &[u8] = b"<w:sectPr/>";

/// Whether `section` is what a body reads as that has no `<w:sectPr>`: the
/// page of the host's default, and nothing else.
fn is_unsaid(section: &engine::SectionProps) -> bool {
    let geometry = WRITE_DEFAULT_GEOMETRY.with(|g| g.get());
    same_section_props(section, &parse_sect_pr_fragment(NO_SECT_PR, geometry))
}

/// Append raw source bytes. They are sliced out of a part quick-xml
/// parsed, but quick-xml only decodes what the reader asks it to (`<w:t>`
/// text, attribute values): character data the reader never decodes — junk
/// inside an unselected `mc:Fallback`, say — may be invalid UTF-8. Issue
/// #358 — such bytes used to be SKIPPED, which dropped a whole marker (an
/// `mc:AlternateContent` closer) and wrote an ill-formed part the reader
/// then refused; they are now written lossily (U+FFFD per invalid
/// sequence), so the structure always survives.
fn push_utf8(bytes: &[u8], out: &mut String) {
    out.push_str(&String::from_utf8_lossy(bytes));
}

/// Issue #112 — the section's source bytes, when a re-parse of them yields
/// exactly its live properties: they stand in for a regenerated
/// `<w:sectPr>`. Issue #102 — else the source element with only the children
/// that say something else now ([`ppr_splice::splice_sect_pr`]): the line
/// grid, the paper tray and whatever else the model does not know stay. `None` when that would not read back as the
/// live section (a malformed element): it is written anew.
fn sect_pr_from_source(props: &engine::SectionProps) -> Option<Cow<'_, str>> {
    /* The re-parse fills a `<w:sectPr>` that omits `<w:pgSz>` / `<w:pgMar>`
    with the same fallback the reader used (issue #109's default page
    size, stamped on the tree and published by `build_document_xml_with_root`
    for this write), so an untouched section compares equal and an edited
    one does not. */
    let default_geometry = WRITE_DEFAULT_GEOMETRY.with(|g| g.get());
    let src = std::str::from_utf8(props.source_xml.as_deref()?).ok()?;
    let read = parse_sect_pr_fragment(src.as_bytes(), default_geometry);
    if same_section_props(&read, props) {
        return Some(Cow::Borrowed(src));
    }
    let live = sect_pr_children(props);
    let spliced = ppr_splice::splice_sect_pr(src, &sect_pr_children(&read), &live)?;
    /* Compared as it is written: a margin typed between two twips reads back
    as the twip it was rounded to. */
    let mut again = parse_sect_pr_fragment(spliced.as_bytes(), default_geometry);
    if !same_section_change(again.change.as_deref(), props.change.as_deref()) {
        return None;
    }
    again.change.clone_from(&props.change);
    (sect_pr_children(&again) == live).then_some(Cow::Owned(spliced))
}

/// Issue #349 — verified-reuse equality of two sections' properties
/// (`source_xml` ignored). Floats compare by their bits, never with `==`:
/// a re-parse of the same bytes yields the same bits, and a `NaN` (which
/// `==` never equals — it regenerated the section on every save) or a
/// `-0.0` can neither defeat nor fool the check. Destructured so a new
/// field cannot be silently left out.
fn same_section_props(a: &engine::SectionProps, b: &engine::SectionProps) -> bool {
    let engine::SectionProps {
        geometry: ga,
        header_refs,
        footer_refs,
        title_pg,
        columns,
        bidi,
        page_num,
        section_type,
        footnote_props,
        endnote_props,
        page_borders,
        line_numbering,
        v_align,
        note_columns,
        change,
        source_xml: _,
    } = a;
    let same = |x: f32, y: f32| x.to_bits() == y.to_bits();
    let geometry_bits = |g: &engine::PageGeometry| {
        let engine::PageGeometry {
            width,
            height,
            margin_top,
            margin_right,
            margin_bottom,
            margin_left,
            header_offset,
            footer_offset,
            gutter,
            rtl_gutter,
        } = *g;
        let measures = [
            width,
            height,
            margin_top,
            margin_right,
            margin_bottom,
            margin_left,
            header_offset,
            footer_offset,
            gutter,
        ]
        .map(f32::to_bits);
        (measures, rtl_gutter)
    };
    let engine::ColumnSpec {
        count,
        gutter_pt,
        equal_width,
        cols,
        separator,
    } = columns;
    geometry_bits(ga) == geometry_bits(&b.geometry)
        && *header_refs == b.header_refs
        && *footer_refs == b.footer_refs
        && *title_pg == b.title_pg
        && *count == b.columns.count
        /* Issue #705 — one column has no space beside it: the one it keeps
        for the next columns is no reason to respell the section. */
        && (!columns.is_multi() || same(*gutter_pt, b.columns.gutter_pt))
        /* Issue #460 — explicit widths, the separator and the section's
        direction decide the layout too: a change regenerates. */
        && *equal_width == b.columns.equal_width
        && cols.len() == b.columns.cols.len()
        && cols
            .iter()
            .zip(&b.columns.cols)
            .all(|(x, y)| same(x.width_pt, y.width_pt) && same(x.space_pt, y.space_pt))
        && *separator == b.columns.separator
        && *bidi == b.bidi
        && *page_num == b.page_num
        && *section_type == b.section_type
        && *footnote_props == b.footnote_props
        && *endnote_props == b.endnote_props
        && *page_borders == b.page_borders
        && same_line_numbering(line_numbering, &b.line_numbering)
        && *v_align == b.v_align
        && *note_columns == b.note_columns
        && same_section_change(change.as_deref(), b.change.as_deref())
}

/// Whether two records of a section change (issue #967) say the same. The
/// `w:id` is not asked: what is being written has a token for it
/// ([`revision_ids`]).
fn same_section_change(
    a: Option<&engine::SectionChange>,
    b: Option<&engine::SectionChange>,
) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            signature_of(&a.revision) == signature_of(&b.revision)
                && same_section_props(&a.before, &b.before)
        }
        _ => false,
    }
}

/// Issue #328 — `<w:lnNumType>` equality with the distance compared by
/// bits (the #349 rule: verified reuse never uses float `==`).
fn same_line_numbering(
    a: &Option<engine::LineNumbering>,
    b: &Option<engine::LineNumbering>,
) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => {
            x.count_by == y.count_by
                && x.start == y.start
                && x.restart == y.restart
                && x.distance_pt.map(f32::to_bits) == y.distance_pt.map(f32::to_bits)
        }
        _ => false,
    }
}

/// Issue #328 — `<w:pgBorders>` (CT_PageBorders) from the typed model.
fn emit_pg_borders(b: &engine::PageBorders, out: &mut String) {
    out.push_str("<w:pgBorders");
    if b.z_back {
        out.push_str(" w:zOrder=\"back\"");
    }
    match b.display {
        engine::PageBorderDisplay::AllPages => {}
        engine::PageBorderDisplay::FirstPage => out.push_str(" w:display=\"firstPage\""),
        engine::PageBorderDisplay::NotFirstPage => out.push_str(" w:display=\"notFirstPage\""),
    }
    if b.offset_from == engine::PageBorderOffset::Page {
        out.push_str(" w:offsetFrom=\"page\"");
    }
    out.push('>');
    emit_border_edge("w:top", &b.top, out);
    emit_border_edge("w:left", &b.left, out);
    emit_border_edge("w:bottom", &b.bottom, out);
    emit_border_edge("w:right", &b.right, out);
    out.push_str("</w:pgBorders>");
}

/// Issue #328 — `<w:lnNumType>` from the typed model.
fn emit_ln_num_type(n: &engine::LineNumbering, out: &mut String) {
    out.push_str(&format!("<w:lnNumType w:countBy=\"{}\"", n.count_by));
    if n.start != 0 {
        out.push_str(&format!(" w:start=\"{}\"", n.start));
    }
    if let Some(d) = n.distance_pt {
        out.push_str(&format!(" w:distance=\"{}\"", (d * 20.0).round() as i64));
    }
    match n.restart {
        engine::LineNumberRestart::NewPage => {}
        engine::LineNumberRestart::NewSection => out.push_str(" w:restart=\"newSection\""),
        engine::LineNumberRestart::Continuous => out.push_str(" w:restart=\"continuous\""),
    }
    out.push_str("/>");
}

thread_local! {
    /// Issue #112 — the page-size fallback of the document currently being
    /// written (see [`sect_pr_from_source`]); `emit_sect_pr` has no
    /// document in hand.
    static WRITE_DEFAULT_GEOMETRY: std::cell::Cell<engine::PageGeometry> =
        const { std::cell::Cell::new(engine::PageGeometry::a4()) };
    /// Issue #325 — the ISO 29500 namespace family of the document being
    /// written (its `w` URI): every namespace URI / relationship type the
    /// writer MINTS goes through [`fam`] / [`mint_root`], so a saved Strict
    /// package never becomes a Transitional / Strict hybrid.
    static WRITE_FAMILY: std::cell::Cell<NsFamily> =
        const { std::cell::Cell::new(NsFamily::Transitional) };
}

/// RAII guard: sets [`WRITE_FAMILY`] for the duration of one write.
struct FamilyScope(NsFamily);

impl FamilyScope {
    fn enter(family: NsFamily) -> Self {
        Self(WRITE_FAMILY.with(|f| f.replace(family)))
    }
}

impl Drop for FamilyScope {
    fn drop(&mut self) {
        WRITE_FAMILY.with(|f| f.set(self.0));
    }
}

/// The family a tree was read in: the `w` URI of its captured root tag,
/// else of its recorded root attributes; Transitional for an
/// engine-authored tree.
pub(crate) fn doc_family(doc: &DocumentTree) -> NsFamily {
    if doc.document_envelope.is_captured() {
        return crate::schema::family::family_of_root_tag(&doc.document_envelope.root_tag);
    }
    doc.document_root_attrs
        .iter()
        .find(|(k, _)| k == "xmlns:w")
        .and_then(|(_, v)| crate::schema::family::family_of_w_uri(v))
        .unwrap_or_default()
}

/// Whether the current write is one of a Strict package.
fn writes_strict() -> bool {
    WRITE_FAMILY.with(|f| f.get()) == NsFamily::Strict
}

/// A minted string (Transitional spelling in source) in the current
/// write's namespace family.
fn fam(s: &str) -> Cow<'_, str> {
    crate::schema::family::to_family(s, WRITE_FAMILY.with(|f| f.get()))
}

/// A minted part's root start tag in the current write's family.
fn mint_root(part: Vec<u8>) -> Vec<u8> {
    crate::schema::family::root_tag_to_family(part, WRITE_FAMILY.with(|f| f.get()))
}

/// Audit gap A.M11 — emit `<w:pgNumType w:start w:fmt/>`, with the chapter in
/// front of the number (issue #1194). Skips entirely when all of it is at its
/// defaults (no `start` override, decimal format) to keep the trailing sectPr
/// lean for plain documents.
fn emit_pg_num_type(p: engine::PageNumType, out: &mut String) {
    if p == engine::PageNumType::default() {
        return;
    }
    out.push_str("<w:pgNumType");
    if let Some(n) = p.start {
        out.push_str(&format!(" w:start=\"{n}\""));
    }
    if p.format != engine::PageNumFormat::Decimal {
        out.push_str(&format!(" w:fmt=\"{}\"", p.format.token()));
    }
    if let Some(engine::InChapter { level, separator }) = p.chapter {
        out.push_str(&format!(" w:chapStyle=\"{level}\""));
        if separator != engine::ChapterSeparator::Hyphen {
            out.push_str(&format!(" w:chapSep=\"{}\"", separator.token()));
        }
    }
    out.push_str("/>");
}

/// Audit gap A.M12 — emit `<w:type w:val>`. `NextPage` is the implicit
/// default; omit. Other variants round-trip explicitly.
fn emit_sect_type(t: engine::SectionType, out: &mut String) {
    let v = match t {
        engine::SectionType::NextPage => return,
        engine::SectionType::Continuous => "continuous",
        engine::SectionType::EvenPage => "evenPage",
        engine::SectionType::OddPage => "oddPage",
    };
    out.push_str(&format!("<w:type w:val=\"{v}\"/>"));
}

/// Audit gap A.H2 — emit `<w:cols w:num w:space/>`. Caller has already
/// confirmed the section has columns to describe. `w:space` is round-tripped in
/// twips to avoid pt → twip rounding drift on a value Word stamps as an
/// exact integer (720, 360, etc.). Issue #460 — `w:sep="1"` for the line
/// between, and `w:equalWidth="0"` with one `<w:col w:w w:space>` per
/// column (Word's own spelling: the last column carries no space, and one
/// column no `w:num`).
fn emit_cols(cols: &engine::ColumnSpec, out: &mut String) {
    let tw = |pt: f32| (pt * 20.0).round() as i64;
    out.push_str("<w:cols");
    if cols.is_multi() {
        out.push_str(&format!(" w:num=\"{}\"", cols.column_count()));
    }
    if cols.separator {
        out.push_str(" w:sep=\"1\"");
    }
    out.push_str(&format!(" w:space=\"{}\"", tw(cols.gutter_pt)));
    if !cols.equal_width {
        out.push_str(" w:equalWidth=\"0\"");
    }
    if !cols.has_explicit_widths() {
        out.push_str("/>");
        return;
    }
    out.push('>');
    let last = cols.cols.len() - 1;
    for (i, c) in cols.cols.iter().enumerate() {
        out.push_str(&format!("<w:col w:w=\"{}\"", tw(c.width_pt)));
        if i < last {
            out.push_str(&format!(" w:space=\"{}\"", tw(c.space_pt)));
        }
        out.push_str("/>");
    }
    out.push_str("</w:cols>");
}

/// Phase 3 (#40) — one `<w:headerReference|w:footerReference w:type
/// r:id/>` per populated role slot, stable default → first → even order.
/// Requires `xmlns:r` bound at the document root
/// ([`doc_has_section_hf_refs`] feeds the root-variant selection).
fn hf_references(elem: &str, refs: &engine::HeaderFooterRefs) -> Vec<String> {
    [
        ("default", refs.default.as_deref()),
        ("first", refs.first.as_deref()),
        ("even", refs.even.as_deref()),
    ]
    .into_iter()
    .filter_map(|(role, rid)| {
        let mut out = format!("<{elem} w:type=\"{role}\" r:id=\"");
        push_escaped_attr(rid?, &mut out);
        out.push_str("\"/>");
        Some(out)
    })
    .collect()
}

/// Phase 3 (#40) — emit one complete `<w:sectPr>…</w:sectPr>` from a
/// [`engine::SectionProps`]: its source, with what changed in it
/// ([`sect_pr_from_source`]), else its children one after the other.
fn emit_sect_pr(props: &engine::SectionProps, out: &mut String) {
    if let Some(source) = sect_pr_from_source(props) {
        out.push_str(&source);
        return;
    }
    out.push_str("<w:sectPr>");
    for (_, child) in sect_pr_children(props) {
        out.push_str(&child);
    }
    out.push_str("</w:sectPr>");
}

/// [`emit_sect_pr`] on its own.
pub(crate) fn section_markup(props: &engine::SectionProps) -> String {
    let mut out = String::new();
    emit_sect_pr(props, &mut out);
    out
}

/// The children a `<w:sectPr>` with these properties has, each with its
/// place in the TRUE CT_SectPr sequence (ECMA-376 §17.6.17,
/// [`crate::schema::ct_sectpr::sect_pr_child_rank`]). `pgSz`/`pgMar` always
/// emit (Word stamps them in every sectPr it writes — dropping them makes
/// Word fall back to Letter on reopen); the remaining children skip their
/// defaults. `w:orient="landscape"` rides pgSz when width exceeds height,
/// closing audit gap C.5's metadata loss.
fn sect_pr_children(props: &engine::SectionProps) -> Vec<(u16, String)> {
    let mut children: Vec<(u16, String)> = Vec::new();
    let mut push = |xml: String| {
        if !xml.is_empty() {
            let rank = crate::schema::ct_sectpr::sect_pr_child_rank(fragment_qname(xml.as_bytes()));
            children.push((rank, xml));
        }
    };
    let emitted = |emit: &dyn Fn(&mut String)| {
        let mut xml = String::new();
        emit(&mut xml);
        xml
    };
    for (elem, refs) in [
        ("w:headerReference", &props.header_refs),
        ("w:footerReference", &props.footer_refs),
    ] {
        for reference in hf_references(elem, refs) {
            push(reference);
        }
    }
    /* Issue #80 — CT_SectPr order: footnotePr, endnotePr precede type. */
    push(emitted(&|out| {
        emit_note_pr("w:footnotePr", &props.footnote_props, out)
    }));
    push(emitted(&|out| {
        emit_note_pr("w:endnotePr", &props.endnote_props, out)
    }));
    push(emitted(&|out| emit_sect_type(props.section_type, out)));
    let g = &props.geometry;
    let tw = |pt: f32| (pt * 20.0).round() as i64;
    let orient = if g.width > g.height {
        " w:orient=\"landscape\""
    } else {
        ""
    };
    push(format!(
        "<w:pgSz w:w=\"{}\" w:h=\"{}\"{orient}/>",
        tw(g.width),
        tw(g.height)
    ));
    /* CT_PageMar asks for all seven, the binding gutter (issue #610) of
    nothing too. */
    push(format!(
        "<w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"{}\" w:footer=\"{}\" w:gutter=\"{}\"/>",
        tw(g.margin_top),
        tw(g.margin_right),
        tw(g.margin_bottom),
        tw(g.margin_left),
        tw(g.header_offset),
        tw(g.footer_offset),
        tw(g.gutter)
    ));
    /* Issue #328 — CT_SectPr order: pgMar, paperSrc, pgBorders,
    lnNumType, pgNumType. */
    if let Some(b) = &props.page_borders {
        push(emitted(&|out| emit_pg_borders(b, out)));
    }
    if let Some(n) = &props.line_numbering {
        push(emitted(&|out| emit_ln_num_type(n, out)));
    }
    push(emitted(&|out| emit_pg_num_type(props.page_num, out)));
    /* Issue #705 — one column that keeps a "Line between" or a space of
    its own says so: both come back with the second column, as in Word. */
    if !props.columns.is_implicit() {
        push(emitted(&|out| emit_cols(&props.columns, out)));
    }
    /* Issue #929 — where the root binds the prefix the file's own element
    stays; one written anew brings the binding along. */
    if props.note_columns != 0 {
        push(format!(
            "<w15:footnoteColumns xmlns:w15=\"{}\" w:val=\"{}\"/>",
            comments::NS_W15,
            props.note_columns
        ));
    }
    /* Issue #1080 — the default stays unsaid. */
    if !props.v_align.is_top() {
        push(format!("<w:vAlign w:val=\"{}\"/>", props.v_align.token()));
    }
    /* Issue #460 — CT_SectPr order: titlePg, textDirection, bidi,
    rtlGutter (#610). */
    for (on, xml) in [
        (props.title_pg, "<w:titlePg/>"),
        (props.bidi, "<w:bidi/>"),
        (g.rtl_gutter, "<w:rtlGutter/>"),
    ] {
        if on {
            push(xml.to_string());
        }
    }
    if let Some(change) = props.change.as_deref() {
        push(format_change::sect_change_xml(change));
    }
    children
}

/// Repack `archive`'s sibling entries verbatim + a freshly serialized
/// `word/document.xml` from `doc`. Returns the assembled `.docx` bytes.
pub fn write_docx(archive: &DocxArchive, doc: &DocumentTree) -> Result<Vec<u8>, DocxError> {
    write_docx_with_notes(archive, doc).map(|(bytes, _)| bytes)
}

/// [`write_docx`], also returning the writer's best-effort decisions
/// ([`WriteNote`]): unmodeled content kept at a clamped position because
/// the paragraph's source offsets went stale, a content control widened to
/// stay well-formed around a regenerated wrapper. Never an error — the
/// content was written.
pub fn write_docx_with_notes(
    archive: &DocxArchive,
    doc: &DocumentTree,
) -> Result<(Vec<u8>, Vec<WriteNote>), DocxError> {
    let _source_scope = AgainstSourceScope::enter(true);
    /* Issue #325 — every URI / rel type minted below follows the source's family. */
    let _family = FamilyScope::enter(doc_family(doc));
    run_collecting_notes(|| write_docx_inner(archive, doc, None))
}

/// [`write_docx`] without choosing whether recorded source markup is
/// trusted — the caller has set [`WRITE_AGAINST_SOURCE`].
///
/// `cut_from` is the package `doc`'s lists and styles were read from when
/// `archive` does not hold it (a clipboard fragment, issues #765 / #801).
fn write_docx_inner(
    archive: &DocxArchive,
    doc: &DocumentTree,
    cut_from: Option<&engine::SourcePackage>,
) -> Result<Vec<u8>, DocxError> {
    let bytes = write_docx_raw(archive, doc, cut_from)?;

    /* Issue #468 — never hand back a package whose regenerated parts the
    reader's own strict scan would have to repair (a corrupt file is worse
    than a typed refusal). Parts copied byte-identical from the source are
    not re-scanned. */
    crate::opc::well_formed::verify_saved(
        &bytes,
        &archive.other_entries,
        archive.part_names.main.as_str(),
    )?;
    Ok(bytes)
}

fn write_docx_raw(
    archive: &DocxArchive,
    doc: &DocumentTree,
    cut_from: Option<&engine::SourcePackage>,
) -> Result<Vec<u8>, DocxError> {
    /* Issue #1340 — a note of the other kind now brings its rows along. */
    let Some(moved) = crate::moved_notes::plan(archive, doc)? else {
        return write_docx_parts(archive, doc, cut_from, Vec::new());
    };
    let archive = DocxArchive {
        other_entries: moved.entries,
        document: DocumentTree::default(),
        document_root_attrs: archive.document_root_attrs.clone(),
        warnings: Vec::new(),
        part_names: archive.part_names.clone(),
    };
    write_docx_parts(&archive, &moved.doc, cut_from, moved.shown)
}

/// `shown`: parts the notes lead to, which nothing in `archive` may lead to.
fn write_docx_parts(
    archive: &DocxArchive,
    doc: &DocumentTree,
    cut_from: Option<&engine::SourcePackage>,
    shown: Vec<String>,
) -> Result<Vec<u8>, DocxError> {
    let names = &archive.part_names;
    let settings_part = archive
        .other_entries
        .iter()
        .find(|(n, _)| n == names.settings.as_str())
        .and_then(|(_, xml)| crate::parts::settings::parse_settings_xml(xml).ok())
        .unwrap_or_default();
    let _names_kept = personal_info::publish(&settings_part);
    let main_dir_prefix = match names.main.rsplit_once('/') {
        Some((dir, _)) => format!("{dir}/"),
        None => String::new(),
    };
    /* Issue #135 — pictures the package does not have: plan their media
    parts, the rows of the parts that show them and their content types, and
    write from a copy of the tree in which each has the id its part knows. */
    let media_plan = crate::media_plan::plan_new_media(&archive.other_entries, doc, names);
    let renamed_doc = media_plan.applied_to(doc);
    let doc: &DocumentTree = &renamed_doc;
    let mut buf: Vec<u8> = Vec::with_capacity(8192);
    {
        let mut zip = ZipWriter::new(Cursor::new(&mut buf));
        let opts = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .unix_permissions(0o644);

        /* Sprint 13 (#12) / issue #765 — `word/numbering.xml` with what the
        list commands added or changed; `None` keeps the package's part (or
        its absence) as it is. */
        let existing_numbering = archive
            .other_entries
            .iter()
            .find(|(n, _)| n == names.numbering.as_str())
            .map(|(_, b)| b.as_slice());
        let of_source = |part: &str| cut_from.and_then(|package| package.entry(part));
        let numbering_bytes = numbering::saved_part(
            existing_numbering.or_else(|| of_source(crate::opc::archive::NUMBERING_XML)),
            doc,
        );
        /* Issue #21 — `ModifyStyle` flips `styles_dirty`; regenerate
        `word/styles.xml` from the in-memory table. Same discipline as
        numbering: untouched documents pass the part through verbatim.
        Issue #371 — a source part is PATCHED: only the edited style
        elements are re-written (`styles_patch`); the model alone builds
        the part only when there is none (or it cannot be followed).
        Issue #627 — a package made from the tree alone (a `.doc` import,
        a document typed here) defines the styles its paragraphs and runs
        name, edited or not. Issue #932 — and says its look: a reader gives
        a package without the part Word's own
        ([`engine::word_defaults::without_a_styles_part`]). */
        let source = archive
            .other_entries
            .iter()
            .find(|(n, _)| n == names.styles.as_str())
            .map(|(_, b)| b.as_slice())
            .or_else(|| of_source(crate::opc::archive::STYLES_XML));
        let look_without_part = engine::word_defaults::without_a_styles_part();
        let new_package_names_styles = || {
            source.is_none()
                && !source_bytes_trusted()
                && (!doc.styles.is_empty()
                    || !character_styles_to_write(doc).is_empty()
                    || doc.style_defaults != look_without_part.0
                    || doc.style_run_defaults != look_without_part.1)
        };
        let styles_bytes: Option<Vec<u8>> = if doc.styles_dirty || new_package_names_styles() {
            Some(
                source
                    .and_then(|src| styles_patch::patch_styles_xml(src, doc))
                    .unwrap_or_else(|| build_styles_xml(doc)),
            )
        } else {
            None
        };
        let styles_already_present = archive
            .other_entries
            .iter()
            .any(|(n, _)| n == names.styles.as_str());
        /* Issue #202 — paragraphs only inheriting their direction keep it
        on styles.xml, not as a direct `<w:bidi/>`. */
        let _inherited_props = publish_inherited_props(
            doc,
            styles_already_present
                || styles_bytes.is_some()
                || doc.style_defaults == look_without_part.0,
        );
        /* Issue #80 — regenerate a note part when the engine touched a
        story (`notes_dirty` flips on add / edit / remove, `NoteStory::dirty`
        per entry), when a note lost its last reference (issue #1117) OR when
        the engine holds referenced notes but the archive never carried the
        part (a fresh document saved through `build_minimal_docx`). Untouched
        parts ride the passthrough. */
        let referred_notes = doc.all_note_reference_anchors();
        /* Issues #72 / #285 — the rels files of the story parts (headers,
        footers, notes) that gain link rows: in-place replacements for the
        parts whose rels file exists (rows are only added, so foreign rows —
        pictures — and the ids replayed paragraphs spell survive), fresh
        appends otherwise. */
        let mut part_rels = links::PartRels::default();
        let mut notes_plan = |kind: engine::NoteKind,
                              entry: &str,
                              dirty: bool|
         -> Result<(bool, Option<Vec<u8>>), DocxError> {
            let existing = archive.other_entries.iter().find(|(n, _)| n == entry);
            let present = existing.is_some();
            let stories = doc.note_stories(kind);
            let any_normal = stories
                .values()
                .any(|s| s.note_type == engine::NoteType::Normal);
            let regen = dirty
                || stories.values().any(|s| s.dirty)
                || (!present && any_normal)
                || doc.lost_a_note(kind, &referred_notes);
            /* Nothing of it is left to write (a note put in and taken back):
            a part there is keeps its bytes, and none is made. */
            let written = written_notes(kind, doc, &referred_notes);
            if !regen || !notes_differ(kind, existing.map(|(_, bytes)| &bytes[..]), &written) {
                return Ok((present, None));
            }
            /* Issue #100 — no source part in the archive (the UI save
            path, `build_minimal_docx`): the part's own root bindings
            recorded on the tree at read time, else the document's. */
            let root_attrs: Vec<(String, String)> = match existing {
                Some((_, bytes)) => root_attributes(bytes),
                None => doc
                    .part_root_attrs
                    .get(entry)
                    .cloned()
                    .unwrap_or_else(|| archive.document_root_attrs.clone()),
            };
            /* Issue #285 — a link of a regenerated note is a row of the
            note part's own rels. */
            let regenerated = written
                .iter()
                .filter(|(_, s)| note_source(s).is_none())
                .flat_map(|(_, s)| links::regenerated_links(&s.body, None))
                .collect::<Vec<_>>();
            let ids = part_rels.link_ids(entry, &regenerated, &archive.other_entries)?;
            /* Issue #1340 — and what a note of the other part uses is bound
            as that one binds it. */
            let other = match kind.other() {
                engine::NoteKind::Footnote => &names.footnotes,
                engine::NoteKind::Endnote => &names.endnotes,
            };
            let mut others = archive.other_entries.iter();
            let other = match others.find(|(n, _)| n == other) {
                Some((_, bytes)) => root_attributes(bytes),
                None => doc.part_root_attrs.get(other).cloned().unwrap_or_default(),
            };
            let known: [&RootAttrs; 2] = [&other, &archive.document_root_attrs];
            Ok((
                present,
                Some(build_notes_xml(
                    kind,
                    doc,
                    &written,
                    &ids,
                    (&root_attrs, &known),
                )),
            ))
        };
        let (footnotes_present, mut footnotes_bytes) = notes_plan(
            engine::NoteKind::Footnote,
            names.footnotes.as_str(),
            doc.notes_dirty.footnotes,
        )?;
        let (endnotes_present, mut endnotes_bytes) = notes_plan(
            engine::NoteKind::Endnote,
            names.endnotes.as_str(),
            doc.notes_dirty.endnotes,
        )?;
        /* Issues #74 / #354 — the settings toggles the engine owns
        (`evenAndOddHeaders`, `trackRevisions`, `mirrorMargins`) are
        patched into `word/settings.xml` IN PLACE, and only those whose
        live value differs from what the source part reads as (a full
        regenerate would drop every unmodeled sibling — zoom, proofState,
        compat; an unchanged flag keeps the part byte-identical). A
        minimal part is synthesized only when the archive never had one
        and the document has something to say in it. */
        let existing_settings = archive
            .other_entries
            .iter()
            .find(|(n, _)| n == names.settings.as_str());
        let settings_already_present = existing_settings.is_some();
        let notes = [&doc.footnote_props, &doc.endnote_props];
        /* Issue #1263 — Word takes a separator of the notes part only when
        the settings name it: the ones this save puts there. */
        let added = [
            (engine::NoteKind::Footnote, &footnotes_bytes),
            (engine::NoteKind::Endnote, &endnotes_bytes),
        ]
        .map(|(kind, part)| match part {
            Some(_) => own_separators(kind, doc)
                .iter()
                .map(|(id, _)| *id)
                .collect(),
            None => Vec::new(),
        });
        let added = [&added[0][..], &added[1][..]];
        let settings_bytes: Option<Vec<u8>> = match existing_settings {
            Some((_, xml)) => settings_patch::patch_settings_xml(xml, &doc.settings, notes, added),
            None => settings_patch::build_settings_xml(&doc.settings, notes, added)
                .map(|xml| fam(&xml).into_owned().into_bytes()),
        };
        let synth_settings = !settings_already_present && settings_bytes.is_some();
        let synth_footnotes = !footnotes_present && footnotes_bytes.is_some();
        let synth_endnotes = !endnotes_present && endnotes_bytes.is_some();
        let synth_styles = !styles_already_present && styles_bytes.is_some();
        let synth_numbering = existing_numbering.is_none() && numbering_bytes.is_some();

        let rels_entry = archive
            .other_entries
            .iter()
            .find(|(n, _)| n == names.main_rels.as_str())
            .map(|(_, b)| b.as_slice());
        let existing_rels = rels_entry
            .and_then(|xml| crate::opc::relationships::parse_relationships(xml).ok())
            .unwrap_or_default();
        /* Every id this save mints for the main part's rels comes from one
        counter, above the source's ids, the new pictures' (issue #135) and
        the headers' and footers': the parts below, then the links. */
        let mut rel_ids = RelIds::new(
            existing_rels
                .items
                .iter()
                .map(|r| r.id.clone())
                .chain(media_plan.minted_ids())
                .chain(doc.headers.keys().chain(doc.footers.keys()).cloned()),
        );
        /* Phase 3 (#39) — regenerate every DIRTY header/footer part.
        A dirty rid with an existing rels entry replaces that part's
        bytes in the passthrough loop below (an edited imported
        header); a dirty rid unknown to the rels (an engine-minted
        `ngeHfN`) becomes a fresh `word/headerN.xml` / `footerN.xml`
        appended after the loop, with its `<Relationship>` +
        `<Override>` rows spliced in. Clean parts ride the passthrough
        byte-identical; one the package does not have (a recovered document
        whose package was lost) is written like an edited one. */
        let mut hf_replacements: HashMap<String, Vec<u8>> = HashMap::new();
        /* (rid, part name, bytes, rel type, content type) */
        let mut hf_new_parts: Vec<(String, String, Vec<u8>, &str, &str)> = Vec::new();
        {
            /* Issue #70 — plan only rids REFERENCED by some section's
            own slots. A relinked-away engine part stays in the tree
            for undo but must not become an orphan archive entry. */
            let sections = doc.effective_sections();
            let mut referenced: Vec<&str> = Vec::new();
            for sect in &sections {
                for slot in [
                    &sect.header_refs.default,
                    &sect.header_refs.first,
                    &sect.header_refs.even,
                    &sect.footer_refs.default,
                    &sect.footer_refs.first,
                    &sect.footer_refs.even,
                ]
                .into_iter()
                .flatten()
                {
                    if !referenced.contains(&slot.as_str()) {
                        referenced.push(slot);
                    }
                }
            }
            let mut planned: Vec<String> = Vec::new();
            let mut plan = |rid: &String,
                            blocks: &Vec<Block>,
                            header: bool,
                            planned: &mut Vec<String>|
             -> Result<(), DocxError> {
                /* Resolve the part's archive name first — its rels
                file name derives from it. */
                let (part_name, exists, source) =
                    match existing_rels.items.iter().find(|r| &r.id == rid) {
                        Some(rel) => {
                            /* Rels targets are relative to the main part
                            (issue #353: `word/` for the usual layout). */
                            let target = crate::opc::archive::resolve_in_package(
                                &archive.other_entries,
                                names.main.as_str(),
                                &rel.target,
                            );
                            (target.clone(), true, Some(target))
                        }
                        None => {
                            let prefix = if header { "header" } else { "footer" };
                            /* "Link to Previous" off: the part is a copy, its
                            markup names rows of the original's rels. It stands
                            beside the original, so that their targets hold. */
                            let original = doc
                                .copied_from(rid)
                                .find_map(|from| existing_rels.by_id(from))
                                .map(|rel| {
                                    crate::opc::archive::resolve_in_package(
                                        &archive.other_entries,
                                        names.main.as_str(),
                                        &rel.target,
                                    )
                                });
                            let dir = match &original {
                                Some(part) => &part[..part.rfind('/').map_or(0, |i| i + 1)],
                                None => main_dir_prefix.as_str(),
                            };
                            let name =
                                next_hf_part_name(prefix, &archive.other_entries, planned, dir);
                            if let Some(original) = &original {
                                part_rels.copy(original, &name, &archive.other_entries);
                            }
                            planned.push(name.clone());
                            (name, false, original)
                        }
                    };
                /* Issue #72 — a link of a regenerated paragraph is a row
                of the PART's rels. */
                let ids = part_rels.link_ids(
                    &part_name,
                    &links::regenerated_links(blocks, None),
                    &archive.other_entries,
                )?;
                /* Issue #136 — the part it replaces or is a copy of; without
                its package, what the tree remembers of that part's root. */
                let mut entries = archive.other_entries.iter();
                let source = source.and_then(|name| entries.find(|(n, _)| *n == name));
                let recorded = std::iter::once(rid.as_str())
                    .chain(doc.copied_from(rid))
                    .find_map(|rid| doc.part_root_attrs.get(rid));
                let known = known_roots(doc);
                let bytes = build_hf_xml(
                    blocks,
                    header,
                    &ids,
                    source.map(|(_, bytes)| bytes.as_slice()),
                    recorded.map_or(&[], Vec::as_slice),
                    &known,
                );
                if exists {
                    hf_replacements.insert(part_name, bytes);
                } else {
                    let (rel_type, content_type) = if header {
                        (HEADER_REL_TYPE, HEADER_CONTENT_TYPE)
                    } else {
                        (FOOTER_REL_TYPE, FOOTER_CONTENT_TYPE)
                    };
                    hf_new_parts.push((rid.clone(), part_name, bytes, rel_type, content_type));
                }
                Ok(())
            };
            for (parts, dirty, header) in [
                (&doc.headers, &doc.hf_dirty.headers, true),
                (&doc.footers, &doc.hf_dirty.footers, false),
            ] {
                let mut to_write: Vec<_> = parts
                    .iter()
                    .filter(|(rid, _)| referenced.contains(&rid.as_str()))
                    .filter(|(rid, _)| dirty.contains(*rid) || existing_rels.by_id(rid).is_none())
                    .collect();
                engine::sort::by_key(&mut to_write, |(rid, _)| *rid);
                for (rid, blocks) in to_write {
                    plan(rid, blocks, header, &mut planned)?;
                }
            }
        }
        let source_of = |part: &str| {
            let mut entries = archive.other_entries.iter();
            entries.find(|(n, _)| n == part).map(|(_, b)| b.as_slice())
        };
        /* Issue #1286 — a comment goes with the text it was on. */
        let notes = [
            (&names.footnotes, &footnotes_bytes),
            (&names.endnotes, &endnotes_bytes),
        ];
        let notes = notes.map(|(part, written)| (source_of(part), written.as_deref()));
        let bands = (hf_replacements.iter())
            .map(|(part, written)| (source_of(part), Some(written.as_slice())))
            .chain(
                (hf_new_parts.iter()).map(|(_, _, written, ..)| (None, Some(written.as_slice()))),
            );
        let stories: Vec<comments::StoryPart<'_>> = notes.into_iter().chain(bands).collect();
        let commented = comments::with_their_text(doc, &stories);
        let mut comment_parts = comments::plan(archive, &commented, &mut part_rels)?;
        /* Issue #636 — the parts this save creates that the main part
        reaches by relationship TYPE (nothing in the content names their
        id): each needs its row in the main part's rels and its content
        type, or a consumer that follows relationships never finds it — a
        new list's `numbering.xml` and an edited `styles.xml` were written
        with neither, reachable only through our own reader's fixed-name
        fallback. */
        let of_comments =
            (comment_parts.new.iter()).map(|p| (true, p.name.as_str(), p.rel_type, p.content_type));
        let others = [
            /* Issue #74 (design review M2) / #354. */
            (
                synth_settings,
                names.settings.as_str(),
                SETTINGS_REL_TYPE,
                SETTINGS_CONTENT_TYPE,
            ),
            /* Issue #80. */
            (
                synth_footnotes,
                names.footnotes.as_str(),
                FOOTNOTES_REL_TYPE,
                FOOTNOTES_CONTENT_TYPE,
            ),
            (
                synth_endnotes,
                names.endnotes.as_str(),
                ENDNOTES_REL_TYPE,
                ENDNOTES_CONTENT_TYPE,
            ),
            (
                synth_styles,
                names.styles.as_str(),
                STYLES_REL_TYPE,
                STYLES_CONTENT_TYPE,
            ),
            (
                synth_numbering,
                names.numbering.as_str(),
                NUMBERING_REL_TYPE,
                NUMBERING_CONTENT_TYPE,
            ),
        ];
        let implicit_parts: Vec<(String, &str, &str, &str)> = (of_comments.chain(others))
            .filter(|(new, ..)| *new)
            .map(|(_, part, rel_type, content_type)| (rel_ids.mint(), part, rel_type, content_type))
            .collect();

        /* Issue #60 — resolve the links of every paragraph the body
        regenerates to an `r:id` of the main part. */
        let comment_plan = (!doc.comment_ranges.is_empty())
            .then(|| comment_anchors::CommentPlan::for_document(doc, &[]));
        let (body_link_ids, new_body_links) = links::link_ids(
            &links::regenerated_links(&doc.blocks, comment_plan.as_ref()),
            &existing_rels,
            || rel_ids.mint(),
        );

        /* Issue #135 — the `<Relationship>` rows of what each story part
        shows, keyed by the part's rels entry name. */
        let mut media_rels_rows: BTreeMap<String, Vec<NewRel<'_>>> = BTreeMap::new();
        for (part, rows) in &media_plan.rows {
            use crate::media_plan::StoryPart;
            let part_name = match part {
                StoryPart::Body => Some(names.main.clone()),
                StoryPart::Header(rid) | StoryPart::Footer(rid) => hf_new_parts
                    .iter()
                    .find(|(r, ..)| r == rid)
                    .map(|(_, part_name, ..)| part_name.clone())
                    .or_else(|| {
                        existing_rels.by_id(rid).map(|rel| {
                            crate::opc::archive::resolve_in_package(
                                &archive.other_entries,
                                names.main.as_str(),
                                &rel.target,
                            )
                        })
                    }),
                StoryPart::Footnotes => Some(names.footnotes.clone()),
                StoryPart::Endnotes => Some(names.endnotes.clone()),
            };
            let Some(part_name) = part_name else {
                continue;
            };
            media_rels_rows
                .entry(hf_part_rels_name(&part_name))
                .or_default()
                .extend(rows.iter().map(|row| NewRel {
                    id: row.id.as_str().into(),
                    rel_type: fam(&row.rel_type),
                    target: match row.external {
                        true => row.entry.as_str().into(),
                        false => crate::media_plan::target_from(&part_name, &row.entry).into(),
                    },
                    external: row.external,
                    named: true,
                }));
        }

        let mut media_rels_written: Vec<String> = Vec::new();

        /* Issue #295 — build the body now (it is still written last) and
        resolve the tracked-change annotation-id tokens of every part this
        save regenerates together, in document order (body, headers /
        footers, notes), so no `w:id` repeats across the package; the parts
        written through untouched reserve the ids they spell. */
        let mut doc_xml =
            build_document_xml_with_root(doc, &body_link_ids, &archive.document_root_attrs)
                .into_bytes();
        {
            let mut reserved = std::collections::HashSet::new();
            let mut kept: Vec<&[u8]> = Vec::new();
            for (name, bytes) in &archive.other_entries {
                let regenerated = hf_replacements.contains_key(name.as_str())
                    || (name == names.footnotes.as_str() && footnotes_bytes.is_some())
                    || (name == names.endnotes.as_str() && endnotes_bytes.is_some())
                    || (name == names.styles.as_str() && styles_bytes.is_some())
                    || comment_parts.replaced.contains_key(name);
                if !regenerated
                    && name.starts_with(main_dir_prefix.as_str())
                    && name.ends_with(".xml")
                {
                    revision_ids::literal_ids(bytes, &mut reserved);
                    kept.push(bytes);
                }
            }
            let mut hf: Vec<(&String, &mut Vec<u8>)> = hf_replacements
                .iter_mut()
                .chain(
                    hf_new_parts
                        .iter_mut()
                        .map(|(_, name, bytes, ..)| (&*name, bytes)),
                )
                .collect();
            engine::sort::by(&mut hf, |a, b| a.0.cmp(b.0));
            let mut parts: Vec<&mut Vec<u8>> = vec![&mut doc_xml];
            parts.extend(hf.into_iter().map(|(_, bytes)| bytes));
            parts.extend(footnotes_bytes.as_mut());
            parts.extend(endnotes_bytes.as_mut());
            parts.extend(comment_parts.replaced.get_mut(&names.comments));
            revision_ids::finalize(&mut parts, &reserved);
            let alike = doc.source_package.as_deref().map(|p| &p.drawings_alike[..]);
            drawing_ids::number(&mut parts, kept.into_iter(), alike.unwrap_or_default());
        }
        /* Issue #264 — the marks of a deleted comment leave the headers,
        footers and notes too: a part written anew, and one that would go
        through as it came. */
        let deleted = comment_anchors::deleted_ids(doc);
        if !deleted.is_empty() {
            let without = |xml: &[u8]| comment_anchors::without_deleted(xml, &deleted);
            let anew = (hf_replacements.values_mut())
                .chain(hf_new_parts.iter_mut().map(|(_, _, bytes, ..)| bytes))
                .chain(footnotes_bytes.as_mut())
                .chain(endnotes_bytes.as_mut());
            for bytes in anew {
                if let Some(stripped) = without(bytes) {
                    *bytes = stripped;
                }
            }
            let of_rid = |rid| {
                let target = &existing_rels.by_id(rid)?.target;
                let (parts, main) = (&archive.other_entries, names.main.as_str());
                Some(crate::opc::archive::resolve_in_package(parts, main, target))
            };
            let rids = doc.headers.keys().chain(doc.footers.keys());
            let mut stories: Vec<String> = rids.filter_map(|rid| of_rid(rid)).collect();
            stories.extend([&names.footnotes, &names.endnotes].map(|name| name.to_string()));
            for (name, bytes) in &archive.other_entries {
                if stories.contains(name)
                    && !hf_replacements.contains_key(name)
                    && let Some(stripped) = without(bytes)
                {
                    hf_replacements.insert(name.clone(), stripped);
                }
            }
        }

        /* Issues #1117 / #299 — what a deleted note showed goes with it, and
        what was deleted from a header or a footer. */
        let notes = [
            (&names.footnotes, &footnotes_bytes),
            (&names.endnotes, &endnotes_bytes),
        ];
        let notes = notes
            .into_iter()
            .filter_map(|(n, b)| Some((n, b.as_ref()?)));
        let mut rewritten: Vec<Rewritten<'_>> = notes
            .chain(&hf_replacements)
            .filter_map(|(part, written)| {
                Some(Rewritten {
                    part,
                    before: Before::In(source_of(part)?),
                    written,
                })
            })
            .collect();
        /* The source of the main part is not kept. What was deleted from it
        (issues #299 / #1443), and the file another picture took the place of
        (issue #1237), are known by their relationships. */
        let mut before = crate::media_plan::replaced_files(doc);
        let named = doc.source_package.iter().flat_map(|p| &p.rows_named);
        before.extend(named.cloned());
        if !before.is_empty() {
            rewritten.push(Rewritten {
                part: &names.main,
                before: Before::Only(&before),
                written: &doc_xml,
            });
        }
        /* Issue #636 — the main part's new relationships and the package's
        new content types, each spliced once through the ONE row helper
        (`opc::rows`), whatever the source calls the root. */
        let rel_target = |part: &str| -> String {
            match part.strip_prefix(main_dir_prefix.as_str()) {
                Some(below) => below.to_string(),
                None => format!("/{part}"),
            }
        };
        let mut main_rows: Vec<NewRel<'_>> = media_rels_rows
            .remove(names.main_rels.as_str())
            .unwrap_or_default();
        main_rows.extend(implicit_parts.iter().map(|(id, part, rel_type, _)| NewRel {
            id: id.as_str().into(),
            rel_type: fam(rel_type),
            target: rel_target(part).into(),
            external: false,
            named: false,
        }));
        main_rows.extend(new_body_links);
        /* Phase 3 (#39) — a fresh header / footer part carries the ENGINE's
        rid verbatim (`ngeHfN` — collision-proof against Word's `rIdN`
        sequence by prefix). */
        main_rows.extend(
            hf_new_parts
                .iter()
                .map(|(rid, part_name, _, rel_type, _)| NewRel {
                    id: rid.as_str().into(),
                    rel_type: fam(rel_type),
                    target: rel_target(part_name).into(),
                    external: false,
                    named: true,
                }),
        );
        /* The main part's own rows are out of `media_rels_rows` by now, and
        with them come those of a new header, list or link. */
        let gains = |rels: &str| match rels == names.main_rels.as_str() {
            true => !main_rows.is_empty(),
            false => media_rels_rows.contains_key(rels),
        };
        let gone = GoneParts::plan(
            &archive.other_entries,
            names,
            &rewritten,
            media_plan.entries().chain(shown).collect(),
            &mut part_rels.replaced,
            &gains,
        )?;

        let main_rels_left = part_rels.replaced.remove(names.main_rels.as_str());
        let main_rels = add_relationships(
            &names.main_rels,
            (main_rels_left.as_deref().or(rels_entry)).unwrap_or(EMPTY_RELS_XML.as_bytes()),
            &main_rows,
        )?;
        let mut type_rows: Vec<NewType<'_>> = Vec::new();
        /* Issue #135 — what the new pictures and charts are. */
        type_rows.extend(media_plan.parts.iter().map(|p| p.type_row()));
        let new_parts = implicit_parts
            .iter()
            .map(|&(_, part, _, content_type)| (part, content_type))
            .chain(
                hf_new_parts
                    .iter()
                    .map(|(_, part, _, _, content_type)| (part.as_str(), *content_type)),
            );
        type_rows.extend(new_parts.map(|(part, content_type)| NewType::Override {
            part: part.into(),
            content_type,
        }));

        /* Write sibling entries verbatim, in original order — except
        for parts we have a regenerated copy for (replace in-place).
        `[Content_Types].xml` and `word/_rels/document.xml.rels` may
        also receive additive splices when L1.2 synthesizes a new
        part on a fresh document. */
        for (name, bytes) in &archive.other_entries {
            if gone.holds(name) {
                continue;
            }
            zip.start_file(name, crate::opc::packing(name))?;
            if let Some(new_bytes) = comment_parts.replaced.get(name) {
                zip.write_all(new_bytes)?;
            } else if let Some(new_bytes) = crate::chart_edit::saved_file(doc, name) {
                /* Issue #947 — a chart whose numbers were changed. */
                zip.write_all(new_bytes)?;
            } else if name == names.numbering.as_str()
                && let Some(new_bytes) = numbering_bytes.as_deref()
            {
                zip.write_all(new_bytes)?;
            } else if name == names.styles.as_str()
                && let Some(new_bytes) = styles_bytes.as_deref()
            {
                zip.write_all(new_bytes)?;
            } else if name == names.footnotes.as_str()
                && let Some(new_bytes) = footnotes_bytes.as_deref()
            {
                /* Issue #80 — an edited note part. */
                zip.write_all(new_bytes)?;
            } else if name == names.endnotes.as_str()
                && let Some(new_bytes) = endnotes_bytes.as_deref()
            {
                zip.write_all(new_bytes)?;
            } else if let Some(new_bytes) = hf_replacements.get(name.as_str()) {
                /* Phase 3 (#39) — an edited imported header/footer part. */
                zip.write_all(new_bytes)?;
            } else if let Some(rows) = media_rels_rows.get(name.as_str()) {
                /* Issue #135 — a header / footer / note part's rels gains
                the rows of the new pictures it references (on top of a
                hyperlink splice when the part was regenerated). */
                let base = part_rels
                    .replaced
                    .get(name.as_str())
                    .map(Vec::as_slice)
                    .unwrap_or(bytes.as_slice());
                zip.write_all(&add_relationships(name, base, rows)?)?;
                media_rels_written.push(name.clone());
            } else if let Some(new_bytes) = part_rels.replaced.get(name.as_str()) {
                /* Issue #72 — a regenerated part's rels file (additive
                splice; foreign rows survive). */
                zip.write_all(new_bytes)?;
            } else if name == names.settings.as_str()
                && let Some(new_bytes) = settings_bytes.as_deref()
            {
                /* Issue #74 — patched-in-place settings.xml. */
                zip.write_all(new_bytes)?;
            } else if name == CONTENT_TYPES_PART {
                let types = gone.content_types(bytes)?;
                zip.write_all(&add_content_types(&types, &type_rows)?)?;
            } else if name == names.main_rels.as_str() {
                zip.write_all(&main_rels)?;
            } else {
                zip.write_all(bytes)?;
            }
        }
        /* The parts this save creates (their content types and
        relationship rows were spliced above, issue #636): styles.xml
        (issue #21, a ModifyStyle on a document that never had one) and
        numbering.xml (Sprint 13 #12, its first list). */
        if synth_styles && let Some(new_bytes) = styles_bytes.as_deref() {
            zip.start_file(names.styles.as_str(), opts)?;
            zip.write_all(new_bytes)?;
        }
        if synth_numbering && let Some(new_bytes) = numbering_bytes.as_deref() {
            zip.start_file(names.numbering.as_str(), opts)?;
            zip.write_all(new_bytes)?;
        }
        for part in &comment_parts.new {
            zip.start_file(part.name.as_str(), opts)?;
            zip.write_all(&part.bytes)?;
        }
        /* Issue #80 — append fresh note parts. */
        if synth_footnotes && let Some(new_bytes) = footnotes_bytes.as_deref() {
            zip.start_file(names.footnotes.as_str(), opts)?;
            zip.write_all(new_bytes)?;
        }
        if synth_endnotes && let Some(new_bytes) = endnotes_bytes.as_deref() {
            zip.start_file(names.endnotes.as_str(), opts)?;
            zip.write_all(new_bytes)?;
        }
        /* Issue #60 — a document with no rels part at all gets one with its
        first relationship (`.rels` rides the `Default Extension="rels"`
        every package carries). */
        if rels_entry.is_none() && !main_rows.is_empty() {
            zip.start_file(names.main_rels.as_str(), opts)?;
            zip.write_all(&main_rels)?;
        }

        /* Phase 3 (#39) — append every freshly-minted header/footer
        part. */
        for (_, part_name, bytes, _, _) in &hf_new_parts {
            zip.start_file(part_name, opts)?;
            zip.write_all(bytes)?;
        }
        /* Issue #72 — fresh part-local rels files (`.rels` rides the
        `Default Extension="rels"` rule — no Content_Types Override). */
        for (name, bytes) in &part_rels.new {
            zip.start_file(name, opts)?;
            match media_rels_rows.get(name.as_str()) {
                Some(rows) => {
                    zip.write_all(&add_relationships(name, bytes, rows)?)?;
                    media_rels_written.push(name.clone());
                }
                None => zip.write_all(bytes)?,
            }
        }
        /* Issue #135 — a part referencing a new picture that had no rels
        file at all gets a fresh one. */
        for (name, rows) in &media_rels_rows {
            if media_rels_written.contains(name) {
                continue;
            }
            zip.start_file(name, opts)?;
            zip.write_all(&add_relationships(name, EMPTY_RELS_XML.as_bytes(), rows)?)?;
        }
        /* Issue #135 — the new media parts themselves. */
        for part in &media_plan.parts {
            zip.start_file(&part.entry_name, crate::opc::packing(&part.entry_name))?;
            zip.write_all(&part.data)?;
        }
        /* Issue #74 — synthesized settings.xml on a document that never
        had one. */
        if synth_settings && let Some(new_bytes) = settings_bytes.as_deref() {
            zip.start_file(names.settings.as_str(), opts)?;
            zip.write_all(new_bytes)?;
        }

        /* Write the regenerated document.xml (built and finalized above,
        issue #295). Issue #468 — scanned in memory, before it is deflated:
        the biggest part is the one the gate must not inflate again. */
        crate::opc::well_formed::verify_part(names.main.as_str(), &doc_xml)?;
        zip.start_file(names.main.as_str(), opts)?;
        zip.write_all(&doc_xml)?;

        zip.finish()?;
    }
    Ok(buf)
}

/// Issue #134 — the live editor's save path (engine-wasm `SaveDocx` /
/// `SaveDocument`), which holds only the tree. A document opened from
/// `.docx` carries its source package (`DocumentTree::source_package`):
/// it saves through [`write_docx`] against that package, so every sibling
/// part (headers/footers, styles, numbering, settings, theme, fontTable,
/// comments, custom XML, media) is re-emitted byte-identical and only the
/// additive OPC splices `write_docx` owns (new media, new parts) touch
/// `[Content_Types].xml` / rels. An engine-authored document (no package)
/// saves through [`build_minimal_docx`], unchanged.
pub fn save_docx(doc: &DocumentTree) -> Result<Vec<u8>, DocxError> {
    save_docx_with_notes(doc).map(|(bytes, _)| bytes)
}

/// [`save_docx`], also returning the writer's best-effort decisions
/// ([`WriteNote`]) — the save report. Issue #467 — among them, how many
/// characters XML cannot carry were written as U+FFFD
/// ([`WriteNote::ForbiddenCharactersReplaced`]).
pub fn save_docx_with_notes(doc: &DocumentTree) -> Result<(Vec<u8>, Vec<WriteNote>), DocxError> {
    save_word_file_with_notes(doc, WordFile::Document)
}

/// [`save_docx_with_notes`] for any kind of Word file (issue #1193): what a
/// document, a template or their macro kinds may not hold is left out and
/// said ([`WriteNote::MacrosLeftOut`]). A file saved as what it is keeps its
/// macro project byte for byte.
pub fn save_word_file_with_notes(
    doc: &DocumentTree,
    kind: WordFile,
) -> Result<(Vec<u8>, Vec<WriteNote>), DocxError> {
    match save_as_signed(doc, kind)? {
        Some(as_it_was) => Ok(as_it_was),
        None => save_unsigned(doc, kind, None),
    }
}

/// The bytes of a file, and what is to be said about them.
type Written = (Vec<u8>, Vec<WriteNote>);

/// The file of a digitally signed document in which nothing changed, its
/// signature with it: every part is the one that was read. `None` when one is
/// not, or without a signature (issue #1197).
pub fn save_as_signed(doc: &DocumentTree, kind: WordFile) -> Result<Option<Written>, DocxError> {
    let package = doc.source_package.as_deref();
    let Some(read) = package.and_then(|p| p.signed_as.as_ref()) else {
        return Ok(None);
    };
    let saved = save_package(doc, kind, false, None)?;
    let same = signature::digest_of(&saved.0)? == *read;
    Ok(same.then_some(saved))
}

/// The file of a document that is not, or no longer, the one somebody signed:
/// without their signature, and [`WriteNote::SignatureRemoved`] says so.
/// `record` is what this save says of the file (issue #127); without one the
/// file says what it said.
pub fn save_unsigned(
    doc: &DocumentTree,
    kind: WordFile,
    record: Option<&FileRecord>,
) -> Result<(Vec<u8>, Vec<WriteNote>), DocxError> {
    let (bytes, mut notes) = save_package(doc, kind, true, record)?;
    let count = doc.settings.bound.dropped;
    notes.extend((count > 0).then_some(WriteNote::BindingsRemoved { count }));
    Ok((bytes, notes))
}

fn save_package(
    doc: &DocumentTree,
    kind: WordFile,
    unsigned: bool,
    record: Option<&FileRecord>,
) -> Result<(Vec<u8>, Vec<WriteNote>), DocxError> {
    let Some(package) = doc.source_package.as_deref() else {
        return run_collecting_notes(|| build_package(doc, None, kind, record));
    };
    let mut other_entries: Vec<(String, Vec<u8>)> = package
        .entries
        .iter()
        .map(|e| (e.name.clone(), e.data.to_vec()))
        .collect();
    /* Issue #353 — the package carries every entry but the main part, so
    its name is re-derived from `_rels/.rels` (the main part is trusted to
    exist; the fixed name is the fallback). */
    let part_names =
        crate::opc::part_names::PartNames::discover(&other_entries, &|_| true, &mut Vec::new())
            .unwrap_or_default();
    let signature_left_out = unsigned && signature::leave_out(&mut other_entries)?;
    let macros_left_out = word_file::make(&mut other_entries, &part_names.main, kind)?;
    crate::parts::bound_data::write_into(&mut other_entries, &doc.settings.bound.changed);
    if let Some(record) = record {
        let settings = other_entries
            .iter()
            .find(|(n, _)| *n == part_names.settings);
        let settings =
            settings.and_then(|(_, xml)| crate::parts::settings::parse_settings_xml(xml).ok());
        let _names_kept = settings.as_ref().map(personal_info::publish);
        crate::parts::core_props::write_into(&mut other_entries, record);
    }
    let archive = DocxArchive {
        other_entries,
        /* `write_docx` writes `doc`, never `archive.document`. */
        document: DocumentTree::default(),
        document_root_attrs: doc.document_root_attrs.to_vec(),
        warnings: Vec::new(),
        part_names,
    };
    let (bytes, mut notes) = write_docx_with_notes(&archive, doc)?;
    notes.extend(macros_left_out.then_some(WriteNote::MacrosLeftOut));
    notes.extend(signature_left_out.then_some(WriteNote::SignatureRemoved));
    Ok((bytes, notes))
}

/// Build a minimal valid `.docx` from a freshly created document — no
/// existing archive to base on.
pub fn build_minimal_docx(doc: &DocumentTree) -> Result<Vec<u8>, DocxError> {
    build_fragment_docx(doc, None, WordFile::Document)
}

/// [`build_minimal_docx`] for a fragment of a document: `cut_from` is the
/// package that document was read from, and what the fragment takes along from
/// it. The lists and the styles the editor added or changed go into a copy of
/// its `numbering.xml` / `styles.xml`, like on a save; with nothing to add the
/// fragment gets no such part of its own.
pub(crate) fn build_fragment_docx(
    doc: &DocumentTree,
    cut_from: Option<(&engine::SourcePackage, &Brought)>,
    kind: WordFile,
) -> Result<Vec<u8>, DocxError> {
    build_package(doc, cut_from, kind, None)
}

/// [`build_fragment_docx`]; a whole document says of itself what `record`
/// knows (issue #127).
fn build_package(
    doc: &DocumentTree,
    cut_from: Option<(&engine::SourcePackage, &Brought)>,
    kind: WordFile,
    record: Option<&FileRecord>,
) -> Result<Vec<u8>, DocxError> {
    /* The pictures are new to this package like one put into an opened
    document: `media_plan` gives each its part and its rows. */
    let mut other_entries = empty_package();
    word_file::make(&mut other_entries, DOC_XML, kind)?;
    if let Some((_, along)) = cut_from {
        along.put_into(&mut other_entries, "word/_rels/document.xml.rels")?;
    }
    if let Some(record) = record {
        crate::parts::core_props::add_part(&mut other_entries)?;
        crate::parts::core_props::write_into(&mut other_entries, record);
    }
    let archive = DocxArchive {
        other_entries,
        document: doc.clone(),
        /* Issue #100 — this is the live editor's save path (engine-wasm
        `SaveDocx` / `SaveDocument`). A document opened from `.docx`
        carries its source root's bindings on the tree; re-declare them
        on the synthesized `word/document.xml` and header/footer roots
        exactly as `write_docx` does for an archive, or passthrough
        `w14:paraId` paragraphs are written with an unbound prefix. Empty
        for an engine-authored document (minimal root unchanged). */
        document_root_attrs: doc.document_root_attrs.to_vec(),
        warnings: Vec::new(),
        part_names: Default::default(),
    };
    /* Issues #199 / #106 — no source `styles.xml` travels in a minimal
    package, so recorded source `<w:pPr>` / `<w:rPr>` bytes (a bare
    `<w:pStyle>`) would lose their meaning: regenerate them. */
    let _source_scope = AgainstSourceScope::enter(false);
    write_docx_inner(&archive, doc, cut_from.map(|(package, _)| package))
}

/// The parts every package starts from, with nothing in them yet.
pub(crate) fn empty_package() -> Vec<(String, Vec<u8>)> {
    [
        (CONTENT_TYPES_PART, CONTENT_TYPES_XML),
        ("_rels/.rels", DOT_RELS_XML),
        ("word/_rels/document.xml.rels", EMPTY_RELS_XML),
    ]
    .map(|(name, xml)| (name.to_owned(), xml.as_bytes().to_vec()))
    .to_vec()
}

const CONTENT_TYPES_XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
     <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\n\
     <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\n\
     <Default Extension=\"xml\" ContentType=\"application/xml\"/>\n\
     <Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\n\
     </Types>";

const DOT_RELS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;

/// Issue #60 — rel-type IRI for an external `<w:hyperlink r:id>` target.
const HYPERLINK_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";

/* Phase 3 (#39) — OPC plumbing for header/footer parts. */
const HEADER_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml";
const FOOTER_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml";
const HEADER_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/header";
const FOOTER_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer";

/* Issue #80 — OPC plumbing for the note parts (synthesized only when the
archive never carried one and the engine authored a note). */
const FOOTNOTES_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml";
const ENDNOTES_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.endnotes+xml";
const FOOTNOTES_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes";
const ENDNOTES_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/endnotes";

/* Issue #74 — settings.xml OPC identity (synthesized only when the
archive never carried one). */
const SETTINGS_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml";
const SETTINGS_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings";

/// Issue #72 — the OPC rels entry name for a part:
/// `word/header1.xml` → `word/_rels/header1.xml.rels`.
pub(crate) fn hf_part_rels_name(part_entry: &str) -> String {
    match part_entry.rsplit_once('/') {
        Some((dir, base)) => format!("{dir}/_rels/{base}.rels"),
        None => format!("_rels/{part_entry}.rels"),
    }
}

/// `xmlns:wps` on a part's root, when a text box of `blocks` is written from
/// its model (`parts::textbox::synthesize` relies on the root for it).
fn push_wps_binding<'a>(blocks: impl IntoIterator<Item = &'a Block>, root: &mut String) {
    use crate::parts::textbox::{NS_WPS, blocks_need_wps};
    if blocks
        .into_iter()
        .any(|b| blocks_need_wps(std::slice::from_ref(b)))
    {
        root.push_str(&format!(" xmlns:wps=\"{NS_WPS}\""));
    }
}

/// Phase 3 (#39) — serialize one header/footer story into a complete
/// `word/headerN.xml` / `word/footerN.xml` part.
///
/// Issue #136 — `source`, the part it replaces or is a copy of, keeps
/// everything around its blocks: its root can bind what the document's does
/// not, and its paragraphs use it. A part without one gets a root that picks
/// its OWN xmlns variant by scanning the part's paragraphs — a header can carry
/// a logo image or a hyperlink the body doesn't have — and declares what
/// `recorded` (the root its text was read under, if known) and the document's
/// root, the first of `known`, declare.
fn build_hf_xml(
    blocks: &[Block],
    header: bool,
    hyperlink_rel_map: &LinkIds,
    source: Option<&[u8]>,
    recorded: &RootAttrs,
    known: &[&RootAttrs],
) -> Vec<u8> {
    /* Issue #72 — parts are block lists now; `emit_block` gives table
    support AND the clean-paragraph `source_xml` passthrough, so
    unedited paragraphs inside an edited story keep their original
    markup (rsids, proofErr) instead of force-regenerating.
    `hyperlink_rel_map` is the PART-LOCAL target→r:id table (the
    caller minted/spliced `word/_rels/<part>.xml.rels`) — hyperlinks
    in regenerated paragraphs keep working instead of degrading to
    plain text. */
    let mut body = String::with_capacity(512);
    emit_blocks(blocks, &mut body, hyperlink_rel_map);
    let needs_wps = crate::parts::textbox::blocks_need_wps(blocks);
    let around = source.and_then(|xml| {
        let layout = [b"w:hdr", b"w:ftr"].map(|root| part_edit::scan(xml, root));
        layout.into_iter().flatten().next()?.envelope(xml)
    });
    if let Some(around) = around {
        let root = String::from_utf8_lossy(&around.root_tag);
        let root = roots::share_ligatures(&root, &mut body);
        let root = roots::complete(root.as_bytes(), &body, needs_wps, known);
        return [
            around.prolog,
            root.as_bytes(),
            body.as_bytes(),
            &around.tail,
        ]
        .concat();
    }
    /* Issue #83 — a text box is DrawingML too, and one without source bytes
    needs `wps` (as in the main part). */
    let has_image = any_paragraph(blocks, &paragraph_has_image)
        || crate::parts::textbox::blocks_have_text_box(blocks);
    let has_link = any_paragraph(blocks, &has_link_row);
    let tag = if header { "w:hdr" } else { "w:ftr" };
    let mut out = String::with_capacity(512);
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
    out.push('<');
    out.push_str(tag);
    out.push_str(&fam(
        " xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"",
    ));
    if has_image {
        /* Issue #69 — `wp14` for a floating picture's percentage offsets. */
        out.push_str(&fam(
            " xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"\
             \u{20}xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\"\
             \u{20}xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"\
             \u{20}xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"\
             \u{20}xmlns:wp14=\"http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing\"",
        ));
        push_wps_binding(blocks, &mut out);
    } else if has_link {
        out.push_str(&fam(
            " xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"",
        ));
    }
    /* Issue #84 — Word binds the same prefix set on every part root; a
    header story's passthrough paragraphs and grab-bag fragments need
    the document root's foreign bindings (`w14`, `mc`, …) here too. */
    for root in std::iter::once(recorded).chain(known.first().copied()) {
        let extra = extra_root_attrs(&out, root);
        out.push_str(&extra);
    }
    out.push('>');
    let start = out.rfind("<w:").unwrap_or(0);
    let root = roots::share_ligatures(&out[start..], &mut body);
    let root = roots::complete(root.as_bytes(), &body, needs_wps, known);
    out.replace_range(start.., &root);
    out.push_str(&body);
    out.push_str("</");
    out.push_str(tag);
    out.push('>');
    out.into_bytes()
}

/// Issue #80 — serialize `word/footnotes.xml` / `word/endnotes.xml` from
/// the engine's story map. Entries emit in ascending `w:id` order (Word's
/// own layout: the `-1` / `0` separator sentinels first). A clean entry
/// with captured source bytes passes through verbatim; a dirty one (or an
/// engine-authored one) regenerates from its block model, where clean
/// paragraphs still ride their own `source_xml`. Normal notes no body
/// reference addresses any more are dropped — Word would otherwise show
/// orphaned notes — while the special separator stories always survive;
/// a part synthesized from scratch gets Word's two stock separators
/// ([`own_separators`]), on the side its first note put them (issue #1269).
///
/// `written` is [`written_notes`], `link_ids` the note part's own link ids
/// (issue #285). The root gets `root_attrs`, and what its notes use besides
/// from the roots in `known`.
fn build_notes_xml(
    kind: engine::NoteKind,
    doc: &DocumentTree,
    written: &[(i32, &engine::NoteStory)],
    link_ids: &LinkIds,
    (root_attrs, known): (&[(String, String)], &[&RootAttrs]),
) -> Vec<u8> {
    let (root, entry) = match kind {
        engine::NoteKind::Footnote => ("w:footnotes", "w:footnote"),
        engine::NoteKind::Endnote => ("w:endnotes", "w:endnote"),
    };
    let bodies = || written.iter().flat_map(|(_, s)| &s.body);
    let has_text_box = written
        .iter()
        .any(|(_, s)| crate::parts::textbox::blocks_have_text_box(&s.body));
    let has_image = has_text_box || any_paragraph(bodies(), &paragraph_has_image);
    let has_link = any_paragraph(bodies(), &has_link_row);
    let mut out = String::with_capacity(1024);
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
    out.push('<');
    out.push_str(root);
    out.push_str(&fam(
        " xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"",
    ));
    if has_image {
        out.push_str(&fam(
            " xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"\
             \u{20}xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\"\
             \u{20}xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"\
             \u{20}xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"",
        ));
        push_wps_binding(bodies(), &mut out);
    } else if has_link {
        out.push_str(&fam(
            " xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"",
        ));
    }
    let extra = extra_root_attrs(&out, root_attrs);
    out.push_str(&extra);
    out.push('>');
    let bidi = match doc.settings.separators(kind).on_the_right {
        true => "<w:bidi/>",
        false => "",
    };
    let notes_from = out.len();
    for (id, line) in own_separators(kind, doc) {
        out.push_str(&format!(
            "<{entry} w:type=\"{line}\" w:id=\"{id}\"><w:p><w:pPr>{bidi}<w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr><w:r><w:{line}/></w:r></w:p></{entry}>"
        ));
    }
    for &(id, story) in written {
        if let Some(src) = note_source(story) {
            out.push_str(&String::from_utf8_lossy(src));
            continue;
        }
        out.push('<');
        out.push_str(entry);
        match story.note_type {
            engine::NoteType::Normal => {}
            engine::NoteType::Separator => out.push_str(" w:type=\"separator\""),
            engine::NoteType::ContinuationSeparator => {
                out.push_str(" w:type=\"continuationSeparator\"")
            }
            engine::NoteType::ContinuationNotice => out.push_str(" w:type=\"continuationNotice\""),
        }
        out.push_str(&format!(" w:id=\"{id}\">"));
        emit_blocks(&story.body, &mut out, link_ids);
        out.push_str("</");
        out.push_str(entry);
        out.push('>');
    }
    let mut notes = out.split_off(notes_from);
    let tag = out.split_off(out.rfind("<w:").unwrap_or(0));
    let tag = roots::share_ligatures(&tag, &mut notes);
    out.push_str(&roots::complete(tag.as_bytes(), &notes, false, known));
    out.push_str(&notes);
    out.push_str("</");
    out.push_str(root);
    out.push('>');
    out.into_bytes()
}

/// The separators a notes part gets from us because the document has no story
/// for them, as `(w:id, element)`: in Word's files they are -1 and 0, here
/// another number where a note has theirs.
fn own_separators(kind: engine::NoteKind, doc: &DocumentTree) -> Vec<(i32, &'static str)> {
    let stories = doc.note_stories(kind);
    let mut taken: std::collections::HashSet<i32> = stories.keys().copied().collect();
    [
        (engine::NoteType::Separator, -1, "separator"),
        (
            engine::NoteType::ContinuationSeparator,
            0,
            "continuationSeparator",
        ),
    ]
    .into_iter()
    .filter(|(line, ..)| !stories.values().any(|s| s.note_type == *line))
    .map(|(_, usual, element)| {
        let mut ids = std::iter::once(usual).chain((i32::MIN..-1).rev());
        let id = ids.find(|id| taken.insert(*id)).unwrap_or(usual);
        (id, element)
    })
    .collect()
}

/// The notes of `kind` a regenerated note part holds, in ascending `w:id`
/// order: the special separator stories, and every normal note something
/// still refers to (`referred`: `DocumentTree::all_note_reference_anchors`).
pub(crate) fn written_notes<'d>(
    kind: engine::NoteKind,
    doc: &'d DocumentTree,
    referred: &std::collections::HashSet<engine::NoteAnchor>,
) -> Vec<(i32, &'d engine::NoteStory)> {
    let mut notes: Vec<(i32, &engine::NoteStory)> = doc
        .note_stories(kind)
        .iter()
        .map(|(id, story)| (*id, story))
        .filter(|(id, story)| {
            story.note_type != engine::NoteType::Normal
                || referred.contains(&engine::NoteAnchor::to_note(kind, *id))
        })
        .collect();
    notes.sort_unstable_by_key(|(id, _)| *id);
    notes
}

/// Whether a notes part holding `written` says anything else than `source`,
/// the part the document came with: another note, or one that was edited.
fn notes_differ(
    kind: engine::NoteKind,
    source: Option<&[u8]>,
    written: &[(i32, &engine::NoteStory)],
) -> bool {
    let Some(source) = source else {
        let normal = engine::NoteType::Normal;
        return written.iter().any(|(_, s)| s.note_type == normal);
    };
    let root: &[u8] = match kind {
        engine::NoteKind::Footnote => b"w:footnotes",
        engine::NoteKind::Endnote => b"w:endnotes",
    };
    let Some(layout) = part_edit::scan(source, root) else {
        return true;
    };
    let there: std::collections::HashSet<&[u8]> = layout
        .children
        .iter()
        .map(|c| &source[c.start..c.end])
        .collect();
    layout.children.len() != written.len()
        || !written
            .iter()
            .all(|(_, s)| note_source(s).is_some_and(|src| there.contains(src)))
}

/// `true` when a text box is not written with its source bytes: its story
/// was edited, or they name a relationship this save does not have.
pub(crate) fn text_box_rewritten(story: &engine::TextBoxStory) -> bool {
    story.dirty || links::names_a_lost_row(&story.body)
}

/// The source bytes an untouched note is written with; `None` when it is
/// regenerated.
fn note_source(story: &engine::NoteStory) -> Option<&[u8]> {
    let kept = !story.dirty && !links::names_a_lost_row(&story.body);
    story.source_xml.as_deref().filter(|_| kept)
}

/// Phase 3 (#39) — smallest positive N such that `word/{prefix}N.xml`
/// collides with neither an existing archive entry nor an
/// already-planned fresh part.
fn next_hf_part_name(
    prefix: &str,
    existing: &[(String, Vec<u8>)],
    planned: &[String],
    dir_prefix: &str,
) -> String {
    let mut n = 1u32;
    loop {
        let candidate = format!("{dir_prefix}{prefix}{n}.xml");
        let taken = existing.iter().any(|(name, _)| name == &candidate)
            || planned.iter().any(|name| name == &candidate);
        if !taken {
            return candidate;
        }
        n = n.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opc::archive::read_docx;
    use engine::{ParaProperties, Paragraph, StyleRun, UnderlineStyle};

    #[test]
    fn round_trip_run_properties() {
        /* "hello world": bold + red over "hello", underline over "world". */
        let bold_red = SpanStyle {
            bold: Some(true),
            color: Some([255, 0, 0, 255]),
            ..Default::default()
        };
        let ul = SpanStyle {
            underline: Some(UnderlineStyle::Single),
            ..Default::default()
        };
        let para = Paragraph {
            text: "hello world".into(),
            spans: vec![
                StyleRun {
                    start: 0,
                    end: 5,
                    style: bold_red.clone(),
                },
                StyleRun {
                    start: 6,
                    end: 11,
                    style: ul.clone(),
                },
            ],
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: false,
            source_xml: None,
            inline_objects: Vec::new(),
            hyperlinks: Vec::new(),
            revisions: Vec::new(),
            fields: Vec::new(),
            style_id: None,
            direct_overrides: engine::ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        };
        let doc = DocumentTree::from_rich_paragraphs([para]);
        let bytes = build_minimal_docx(&doc).expect("build");
        let parsed = read_docx(&bytes).expect("read");
        let p = &parsed.document.nth_paragraph(0).unwrap();
        assert_eq!(p.text, "hello world");
        assert_eq!(p.style_at(0), bold_red);
        assert_eq!(p.style_at(4), bold_red);
        assert_eq!(p.style_at(5), SpanStyle::default());
        assert_eq!(p.style_at(6), ul);
    }

    #[test]
    fn round_trip_highlight_and_family() {
        let styled = SpanStyle {
            bg_color: Some([255, 235, 120, 255]),
            font_family: Some(FontFamily::LiberationSans),
            ..Default::default()
        };
        let para = Paragraph {
            text: "abc".into(),
            spans: vec![StyleRun {
                start: 0,
                end: 3,
                style: styled.clone(),
            }],
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: false,
            source_xml: None,
            inline_objects: Vec::new(),
            hyperlinks: Vec::new(),
            revisions: Vec::new(),
            fields: Vec::new(),
            style_id: None,
            direct_overrides: engine::ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        };
        let doc = DocumentTree::from_rich_paragraphs([para]);
        let bytes = build_minimal_docx(&doc).expect("build");
        let parsed = read_docx(&bytes).expect("read");
        assert_eq!(
            parsed.document.nth_paragraph(0).unwrap().style_at(1),
            styled
        );
    }

    /* Issue #23 — a custom (string-backed) font family survives a full
    write → read cycle, resolves to a `Custom` face on read, and re-saves to a
    byte-identical `word/document.xml` (the verbatim display name is preserved
    rather than dropped into `raw_font_family`). */
    #[test]
    fn round_trip_custom_font_family() {
        let styled = SpanStyle {
            font_family: Some(FontFamily::Custom {
                id: "cairo".into(),
                display: "Cairo".into(),
            }),
            ..Default::default()
        };
        let para = Paragraph {
            text: "abc".into(),
            spans: vec![StyleRun {
                start: 0,
                end: 3,
                style: styled.clone(),
            }],
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: false,
            source_xml: None,
            inline_objects: Vec::new(),
            hyperlinks: Vec::new(),
            revisions: Vec::new(),
            fields: Vec::new(),
            style_id: None,
            direct_overrides: engine::ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        };
        let mut doc = DocumentTree::from_rich_paragraphs([para]);
        engine::word_defaults::complete_run_defaults(&mut doc.style_run_defaults);
        let bytes = build_minimal_docx(&doc).expect("build");
        let parsed = read_docx(&bytes).expect("read");
        // Resolves to the Custom face — not parked in `raw_font_family`.
        assert_eq!(
            parsed.document.nth_paragraph(0).unwrap().style_at(1),
            styled
        );
        assert!(
            parsed
                .document
                .nth_paragraph(0)
                .unwrap()
                .style_at(1)
                .raw_font_family
                .is_none()
        );
        // Re-save is byte-identical: the verbatim "Cairo" round-trips.
        let resaved = build_minimal_docx(&parsed.document).expect("re-build");
        assert_eq!(bytes, resaved);
    }

    /* Issue #23 regression — a custom `<w:rFonts>` name carrying surrounding
    whitespace must round-trip BYTE-IDENTICALLY. `FontFamily::from_display_name`
    stores the verbatim display (it trims only to derive the resolution id), so
    a trailing space survives read → re-save. Before the fix the reader trimmed
    the stored display and the re-save dropped the space. */
    #[test]
    fn round_trip_custom_font_family_preserves_surrounding_whitespace() {
        let styled = SpanStyle {
            font_family: Some(FontFamily::Custom {
                id: "calibri".into(),
                display: "Calibri ".into(), // trailing space is data, not noise
            }),
            ..Default::default()
        };
        let para = Paragraph {
            text: "abc".into(),
            spans: vec![StyleRun {
                start: 0,
                end: 3,
                style: styled.clone(),
            }],
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: false,
            source_xml: None,
            inline_objects: Vec::new(),
            hyperlinks: Vec::new(),
            revisions: Vec::new(),
            fields: Vec::new(),
            style_id: None,
            direct_overrides: engine::ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        };
        let mut doc = DocumentTree::from_rich_paragraphs([para]);
        engine::word_defaults::complete_run_defaults(&mut doc.style_run_defaults);
        let bytes = build_minimal_docx(&doc).expect("build");
        let parsed = read_docx(&bytes).expect("read");
        // The reader reconstructs the same Custom face, trailing space intact.
        assert_eq!(
            parsed.document.nth_paragraph(0).unwrap().style_at(1),
            styled
        );
        // And a regenerated re-save is byte-identical — no whitespace drift.
        let resaved = build_minimal_docx(&parsed.document).expect("re-build");
        assert_eq!(bytes, resaved);
    }

    #[test]
    fn round_trip_font_size_sz_szcs() {
        /* Issue #359 — the reader lifts `<w:sz>` into `font_size` and
        `<w:szCs>` into `font_size_cs`; the writer emits each slot it
        holds (an engine-authored size sets both — `with_cs_twins`), so
        Latin and complex-script text agree on the size. Half-point math:
        13.5 pt = w:val="27". */
        let sized = SpanStyle {
            font_size: Some(13.5),
            ..Default::default()
        }
        .with_cs_twins();
        let para = Paragraph {
            text: "abc".into(),
            spans: vec![StyleRun {
                start: 0,
                end: 3,
                style: sized,
            }],
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: false,
            source_xml: None,
            inline_objects: Vec::new(),
            hyperlinks: Vec::new(),
            revisions: Vec::new(),
            fields: Vec::new(),
            style_id: None,
            direct_overrides: engine::ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        };
        let doc = DocumentTree::from_rich_paragraphs([para]);
        let bytes = build_minimal_docx(&doc).expect("build");
        /* Inspect the regenerated document.xml directly — both elements
        must be present at the matching half-point value. */
        let saved_doc_xml = {
            let mut z = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
            let mut f = z.by_name("word/document.xml").unwrap();
            let mut s = String::new();
            std::io::Read::read_to_string(&mut f, &mut s).unwrap();
            s
        };
        assert!(
            saved_doc_xml.contains("<w:sz w:val=\"27\"/>"),
            "ASCII font-size element missing: {saved_doc_xml}"
        );
        assert!(
            saved_doc_xml.contains("<w:szCs w:val=\"27\"/>"),
            "complex-script font-size element missing: {saved_doc_xml}"
        );
        /* Reader round-trip — both slots come back as 13.5 pt. */
        let parsed = read_docx(&bytes).expect("read");
        let back = parsed.document.nth_paragraph(0).unwrap().style_at(1);
        assert_eq!(back.font_size, Some(13.5));
        assert_eq!(back.font_size_cs, Some(13.5));
        /* A Latin-only size never synthesizes `<w:szCs>` (#249). */
        let latin_only = DocumentTree::from_rich_paragraphs([Paragraph {
            text: "abc".into(),
            spans: vec![StyleRun {
                start: 0,
                end: 3,
                style: SpanStyle {
                    font_size: Some(11.0),
                    ..Default::default()
                },
            }],
            ..Default::default()
        }]);
        let bytes = build_minimal_docx(&latin_only).expect("build");
        let xml = {
            let mut z = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
            let mut f = z.by_name("word/document.xml").unwrap();
            let mut s = String::new();
            std::io::Read::read_to_string(&mut f, &mut s).unwrap();
            s
        };
        assert!(xml.contains("<w:sz w:val=\"22\"/>"), "{xml}");
        assert!(!xml.contains("<w:szCs"), "{xml}");
    }

    #[test]
    fn reader_keeps_sz_and_szcs_apart() {
        /* Issue #359 — OOXML sizes Latin text by `<w:sz>` and
        complex-script text by `<w:szCs>`; Arabic documents routinely
        carry `w:sz="22" w:szCs="28"` on one run. The old single slot let
        `szCs` win and laid the Latin text out at 14 pt. */
        use crate::schema::ct_rpr::apply_rpr;
        use quick_xml::events::Event;
        use quick_xml::reader::Reader;
        let xml = br#"<w:rPr><w:sz w:val="20"/><w:szCs w:val="28"/></w:rPr>"#;
        let mut r = Reader::from_reader(&xml[..]);
        r.config_mut().trim_text(true);
        let mut style = SpanStyle::default();
        let mut buf = Vec::new();
        loop {
            match r.read_event_into(&mut buf).unwrap() {
                Event::Empty(e) | Event::Start(e) if e.name().as_ref() != b"w:rPr" => {
                    apply_rpr(e.name().as_ref(), &e, &mut style);
                }
                Event::Eof => break,
                _ => {}
            }
            buf.clear();
        }
        assert_eq!(style.font_size, Some(10.0));
        assert_eq!(style.font_size_cs, Some(14.0));
    }

    #[test]
    fn revision_writer_wraps_insert_and_delete_with_attrs() {
        /* Paragraph: "hello bold world". `<w:ins>` covers "hello "
        (live insertion); `<w:del>` covers "bold " (tracked deletion).
        The writer must emit both wrappers around the matching `<w:r>`
        runs, switch the deleted text's element to `<w:delText>`, and
        propagate the `w:author` / `w:date` / `w:id` attributes. */
        let para = Paragraph {
            text: "hello bold world".into(),
            spans: Vec::new(),
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: true,
            source_xml: None,
            inline_objects: Vec::new(),
            hyperlinks: Vec::new(),
            revisions: vec![
                Revision {
                    start: 0,
                    end: 6,
                    kind: RevisionKind::Insert,
                    author: "Alice".into(),
                    date: "2026-01-01T00:00:00Z".into(),
                    id: Some(7),
                    prev_attrs: None,
                    move_name: None,
                },
                Revision {
                    start: 6,
                    end: 11,
                    kind: RevisionKind::Delete,
                    author: "Bob".into(),
                    date: "2026-01-02T00:00:00Z".into(),
                    id: Some(8),
                    prev_attrs: None,
                    move_name: None,
                },
            ],
            fields: Vec::new(),
            style_id: None,
            direct_overrides: engine::ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        };
        let doc = DocumentTree::from_rich_paragraphs([para]);
        let xml = build_document_xml(&doc, &HashMap::new());
        /* Insertion: `<w:ins>` with attrs wraps a `<w:r>` carrying
        "hello " inside a `<w:t>` (live text). */
        assert!(
            xml.contains(
                "<w:ins w:id=\"7\" w:author=\"Alice\" w:date=\"2026-01-01T00:00:00Z\">\
                 <w:r><w:t xml:space=\"preserve\">hello </w:t></w:r>\
                 </w:ins>"
            ),
            "insert wrapper missing or malformed: {xml}"
        );
        /* Deletion: `<w:del>` with attrs wraps a `<w:r>` carrying
        "bold " inside `<w:delText>` (deleted text). */
        assert!(
            xml.contains(
                "<w:del w:id=\"8\" w:author=\"Bob\" w:date=\"2026-01-02T00:00:00Z\">\
                 <w:r><w:delText xml:space=\"preserve\">bold </w:delText></w:r>\
                 </w:del>"
            ),
            "delete wrapper missing or malformed: {xml}"
        );
        /* Trailing "world" lives outside both wrappers as a plain run. */
        assert!(xml.contains("<w:r><w:t xml:space=\"preserve\">world</w:t></w:r>"));
    }

    #[test]
    fn revision_reader_captures_id_attribute() {
        /* Read a document carrying a `<w:ins w:id="42">` wrapper and
        verify the engine model preserves the id. */
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:ins w:id="42" w:author="A" w:date="2026-01-01T00:00:00Z"><w:r><w:t xml:space="preserve">inserted</w:t></w:r></w:ins></w:p><w:sectPr/></w:body></w:document>"#;
        let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#;
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut zip = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o644);
            for (name, body) in [
                ("[Content_Types].xml", content_types),
                ("_rels/.rels", DOT_RELS_XML),
                ("word/document.xml", document_xml),
            ] {
                zip.start_file(name, opts).unwrap();
                zip.write_all(body.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        let parsed = read_docx(&buf).expect("read");
        let p = parsed.document.nth_paragraph(0).unwrap();
        assert_eq!(p.revisions.len(), 1);
        assert_eq!(p.revisions[0].id, Some(42));
        assert_eq!(p.revisions[0].kind, RevisionKind::Insert);
        assert_eq!(p.revisions[0].author, "A");
    }

    /* ================================================================
    Issue #84 — in-part grab bags.
    ================================================================ */

    /// Read `document_xml` (wrapped in a minimal archive), flip every
    /// top-level paragraph + table dirty, and regenerate.
    fn regenerate_dirty(document_xml: &str) -> (DocxArchive, String) {
        let parsed = read_docx(&zip_minimal_docx(document_xml, None)).expect("read");
        let mut owned = parsed.document.clone();
        for b in owned.blocks.iter_mut() {
            match b {
                engine::Block::Paragraph(p) => {
                    p.dirty = true;
                    p.source_xml = None;
                }
                engine::Block::Table(t) => {
                    t.dirty = true;
                    t.source_xml = None;
                }
            }
        }
        let xml = build_document_xml(&owned, &HashMap::new());
        (parsed, xml)
    }

    fn assert_in_order(xml: &str, from: &str, tags: &[&str]) {
        let mut cursor = xml
            .find(from)
            .unwrap_or_else(|| panic!("`{from}` missing in {xml}"));
        for tag in tags {
            let off = xml[cursor..]
                .find(tag)
                .unwrap_or_else(|| panic!("expected `{tag}` after offset {cursor}; xml={xml}"));
            cursor += off + tag.len();
        }
    }

    #[test]
    fn rpr_grab_bag_survives_dirty_regeneration_in_schema_order() {
        /* Source children deliberately out of schema order (`noProof`
        before `b`), plus a `<w:rPrChange>` whose nested `<w:rPr><w:i/>`
        used to leak into the live run as italic. */
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:rPr><w:noProof/><w:b/><w:lang w:val="en-GB"/><w:rPrChange w:id="1" w:author="A" w:date="2026-01-01T00:00:00Z"><w:rPr><w:i/></w:rPr></w:rPrChange></w:rPr><w:t xml:space="preserve">x</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#;
        let (parsed, xml) = regenerate_dirty(document_xml);
        let span = &parsed.document.nth_paragraph(0).unwrap().spans[0];
        assert_eq!(span.style.bold, Some(true));
        assert_eq!(
            span.style.italic, None,
            "the rPrChange history must not pollute the live style"
        );
        let frags: Vec<&[u8]> = engine::GrabBag::fragments_of(&span.style.grab_bag)
            .iter()
            .map(Vec::as_slice)
            .collect();
        assert_eq!(
            frags,
            vec![
                &b"<w:noProof/>"[..],
                &br#"<w:lang w:val="en-GB"/>"#[..],
                &br#"<w:rPrChange w:id="1" w:author="A" w:date="2026-01-01T00:00:00Z"><w:rPr><w:i/></w:rPr></w:rPrChange>"#[..],
            ]
        );
        assert!(
            xml.contains(
                r#"<w:rPr><w:b/><w:noProof/><w:lang w:val="en-GB"/><w:rPrChange w:id="1" w:author="A" w:date="2026-01-01T00:00:00Z"><w:rPr><w:i/></w:rPr></w:rPrChange></w:rPr>"#
            ),
            "regenerated rPr must interleave bag fragments at schema rank: {xml}"
        );
    }

    #[test]
    fn ppr_grab_bag_interleaves_and_pmark_rpr_rides_whole() {
        /* Scrambled source order; a `<w:pPrChange>` carrying a stale
        `<w:jc w:val="right"/>` that must not override the live centre
        alignment; the paragraph-mark `<w:rPr>` rides the bag as one
        fragment — and (issue #369) formats the mark only: its `<w:b/>`
        never reaches the plain run. */
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:cnfStyle w:val="000000100000"/><w:jc w:val="center"/><w:pPrChange w:id="2" w:author="A" w:date="2026-01-01T00:00:00Z"><w:pPr><w:jc w:val="right"/></w:pPr></w:pPrChange><w:framePr w:w="2880"/><w:keepNext/><w:rPr><w:b/><w:lang w:val="ar-SA"/></w:rPr></w:pPr><w:r><w:t xml:space="preserve">x</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#;
        let (parsed, xml) = regenerate_dirty(document_xml);
        let para = parsed.document.nth_paragraph(0).unwrap();
        assert_eq!(para.props.alignment, Some(engine::Alignment::Center));
        assert_eq!(para.props.keep_next, Some(true));
        assert!(
            para.spans.is_empty(),
            "issue #369 — the mark's <w:b/> is not folded into the run: {:?}",
            para.spans
        );
        assert_eq!(
            para.mark_style.as_deref().and_then(|m| m.bold),
            Some(true),
            "the mark keeps it"
        );
        assert_eq!(
            para.direct_overrides.grab_bag, para.props.grab_bag,
            "the bag rides direct_overrides so a style re-cascade keeps it"
        );
        assert_eq!(
            engine::GrabBag::fragments_of(&para.props.grab_bag).len(),
            4,
            "cnfStyle, pPrChange, framePr, pmark rPr"
        );
        assert_in_order(
            &xml,
            "<w:pPr>",
            &[
                "<w:keepNext/>",
                r#"<w:framePr w:w="2880"/>"#,
                r#"<w:jc w:val="center"/>"#,
                r#"<w:cnfStyle w:val="000000100000"/>"#,
                r#"<w:rPr><w:b/><w:lang w:val="ar-SA"/></w:rPr>"#,
                r#"<w:pPrChange w:id="2""#,
                "</w:pPr>",
            ],
        );
    }

    #[test]
    fn empty_pmark_rpr_and_foreign_namespace_children_round_trip() {
        /* `w14` is bound on the ROOT (Word's layout) and `mc:Ignorable`
        rides beside it. The fragment is captured byte-for-byte; the
        writer's synthesized root re-declares the source root's bindings
        (`DocxArchive::document_root_attrs`) so the output stays
        namespace-well-formed for the passthrough paragraph AND the
        regenerated one — and a second read captures the identical
        fragment. */
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" mc:Ignorable="w14"><w:body><w:p><w:pPr><w:rPr/></w:pPr><w:r><w:rPr><w:b/><w14:ligatures w14:val="standard"/></w:rPr><w:t xml:space="preserve">x</w:t></w:r></w:p><w:p w14:paraId="1A2B3C4D"><w:r><w:t xml:space="preserve">clean</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#;
        let parsed = read_docx(&zip_minimal_docx(document_xml, None)).expect("read");
        assert_eq!(
            parsed.document_root_attrs,
            vec![
                (
                    "xmlns:w".to_string(),
                    "http://schemas.openxmlformats.org/wordprocessingml/2006/main".to_string()
                ),
                (
                    "xmlns:mc".to_string(),
                    "http://schemas.openxmlformats.org/markup-compatibility/2006".to_string()
                ),
                (
                    "xmlns:w14".to_string(),
                    "http://schemas.microsoft.com/office/word/2010/wordml".to_string()
                ),
                ("mc:Ignorable".to_string(), "w14".to_string()),
            ]
        );
        let para = parsed.document.nth_paragraph(0).unwrap();
        assert_eq!(
            engine::GrabBag::fragments_of(&para.props.grab_bag),
            &[b"<w:rPr/>".to_vec()]
        );
        let frag = r#"<w14:ligatures w14:val="standard"/>"#;
        assert_eq!(
            engine::GrabBag::fragments_of(&para.spans[0].style.grab_bag),
            &[frag.as_bytes().to_vec()],
            "foreign-namespace fragment is captured verbatim"
        );

        /* Dirty the first paragraph only; the second rides the
        passthrough with its `w14:paraId`. */
        let mut owned = parsed.document.clone();
        let mut p0 = owned.nth_paragraph(0).unwrap().clone();
        p0.dirty = true;
        p0.source_xml = None;
        owned.blocks[0] = engine::Block::Paragraph(p0);
        let bytes = write_docx(&parsed, &owned).expect("write");
        let xml = {
            let mut z = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
            let mut f = z.by_name("word/document.xml").unwrap();
            let mut s = String::new();
            std::io::Read::read_to_string(&mut f, &mut s).unwrap();
            s
        };
        assert!(
            xml.contains(
                r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" mc:Ignorable="w14">"#
            ),
            "root must re-declare the source bindings exactly once each: {xml}"
        );
        assert!(
            xml.contains(&format!("<w:rPr><w:b/>{frag}</w:rPr>")),
            "fragment re-emitted verbatim: {xml}"
        );
        assert!(xml.contains("<w:pPr><w:rPr/></w:pPr>"), "{xml}");
        assert!(xml.contains(r#"<w:p w14:paraId="1A2B3C4D">"#), "{xml}");
        let again = read_docx(&bytes).expect("re-read");
        assert_eq!(
            again.document.nth_paragraph(0).unwrap().spans[0]
                .style
                .grab_bag,
            para.spans[0].style.grab_bag,
            "second read captures the identical fragment"
        );
        assert_eq!(again.document_root_attrs, parsed.document_root_attrs);
    }

    /// Issue #84 — a fragment whose prefix the root never bound cannot be
    /// re-bound by the writer; it is dropped at capture rather than
    /// written unbound (a namespace error would make Word reject the
    /// whole part).
    #[test]
    fn unbound_prefix_fragment_is_dropped_not_corrupting() {
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:rPr xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml"><w:b/><w14:glow w14:rad="63500"/><w:lang w:val="en-GB"/></w:rPr><w:t xml:space="preserve">x</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#;
        let (parsed, xml) = regenerate_dirty(document_xml);
        let para = parsed.document.nth_paragraph(0).unwrap();
        assert_eq!(
            engine::GrabBag::fragments_of(&para.spans[0].style.grab_bag),
            &[br#"<w:lang w:val="en-GB"/>"#.to_vec()],
            "the ancestor-bound w14 fragment is dropped, the w: one kept"
        );
        assert!(!xml.contains("w14:"), "{xml}");
    }

    /// Issue #79 — `<w:bidiVisual>` is modeled: read on/off (including an
    /// explicit `w:val="false"`), emitted at its schema rank for a dirty
    /// table, never duplicated through the grab bag.
    #[test]
    fn bidi_visual_is_modeled_and_regenerated_at_its_rank() {
        let on = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/><w:bidiVisual/><w:tblW w:w="0" w:type="auto"/><w:tblLook w:val="04A0"/></w:tblPr><w:tblGrid><w:gridCol w:w="1440"/><w:gridCol w:w="1440"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t xml:space="preserve">a</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t xml:space="preserve">b</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:sectPr/></w:body></w:document>"#;
        let (parsed, xml) = regenerate_dirty(on);
        let t = parsed
            .document
            .blocks
            .iter()
            .find_map(|b| b.as_table())
            .unwrap();
        assert!(t.props.bidi_visual);
        assert_eq!(
            engine::GrabBag::fragments_of(&t.props.grab_bag),
            &[br#"<w:tblLook w:val="04A0"/>"#.to_vec()]
        );
        assert!(
            xml.contains(
                r#"<w:tblPr><w:tblStyle w:val="TableGrid"/><w:bidiVisual/><w:tblW w:w="0" w:type="auto"/><w:tblLook w:val="04A0"/></w:tblPr>"#
            ),
            "{xml}"
        );
        assert_eq!(xml.matches("<w:bidiVisual").count(), 1, "{xml}");

        for off in [
            r#"<w:bidiVisual w:val="false"/>"#,
            r#"<w:bidiVisual w:val="0"/>"#,
        ] {
            let doc = on.replace("<w:bidiVisual/>", off);
            let (parsed, xml) = regenerate_dirty(&doc);
            let t = parsed
                .document
                .blocks
                .iter()
                .find_map(|b| b.as_table())
                .unwrap();
            assert!(!t.props.bidi_visual, "{off} reads as off");
            /* Issue #786 — an explicit OFF is a statement (it overrides a
            table style's ON), never dropped. */
            assert!(xml.contains(off), "{off} kept: {xml}");
            assert_eq!(xml.matches("<w:bidiVisual").count(), 1, "{xml}");
        }
    }

    /// Issue #79 — a flag set on an engine-synthesised table (no source
    /// `<w:tblPr>` at all) still produces a `<w:tblPr>` carrying it.
    #[test]
    fn bidi_visual_set_by_the_engine_is_emitted() {
        let doc = engine::DocumentTree::from_text("x")
            .insert_table(engine::BlockPath::top(1), 1, 2)
            .set_table_bidi_visual(engine::BlockPath::top(1), true);
        let xml = build_document_xml(&doc, &HashMap::new());
        assert!(
            xml.contains("<w:tblPr><w:tblStyle w:val=\"TableGrid\"/><w:bidiVisual/>"),
            "{xml}"
        );
    }

    #[test]
    fn table_property_grab_bags_survive_regeneration_in_schema_order() {
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tblPr><w:tblLook w:val="04A0"/><w:tblW w:w="0" w:type="auto"/><w:bidiVisual/><w:jc w:val="center"/></w:tblPr><w:tblGrid><w:gridCol w:w="2880"/></w:tblGrid><w:tr><w:trPr><w:jc w:val="center"/><w:trHeight w:val="400" w:hRule="atLeast"/><w:cnfStyle w:val="100000000000"/></w:trPr><w:tc><w:tcPr><w:hideMark/><w:noWrap/><w:tcW w:w="2880" w:type="dxa"/></w:tcPr><w:p><w:r><w:t xml:space="preserve">c</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:r><w:t xml:space="preserve">after</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#;
        let (parsed, xml) = regenerate_dirty(document_xml);
        let table = parsed
            .document
            .blocks
            .iter()
            .find_map(|b| b.as_table())
            .expect("table");
        assert_eq!(
            table.props.alignment,
            Some(engine::Alignment::Center),
            "tblPr <w:jc> is now read (was write-only)"
        );
        assert_eq!(
            engine::GrabBag::fragments_of(&table.props.grab_bag),
            &[br#"<w:tblLook w:val="04A0"/>"#.to_vec()],
            "issue #79 — bidiVisual is modeled, no longer bagged"
        );
        assert!(table.props.bidi_visual);
        assert_eq!(
            engine::GrabBag::fragments_of(&table.rows[0].props.grab_bag),
            &[
                br#"<w:jc w:val="center"/>"#.to_vec(),
                br#"<w:cnfStyle w:val="100000000000"/>"#.to_vec()
            ]
        );
        assert_eq!(
            engine::GrabBag::fragments_of(&table.rows[0].cells[0].props.grab_bag),
            &[b"<w:hideMark/>".to_vec()],
            "issue #1061 — noWrap is modeled"
        );
        assert_eq!(table.rows[0].cells[0].props.text.no_wrap, Some(true));
        assert!(
            xml.contains(
                r#"<w:tblPr><w:bidiVisual/><w:tblW w:w="0" w:type="auto"/><w:jc w:val="center"/><w:tblLook w:val="04A0"/></w:tblPr>"#
            ),
            "{xml}"
        );
        assert!(
            xml.contains(
                r#"<w:trPr><w:cnfStyle w:val="100000000000"/><w:trHeight w:val="400" w:hRule="atLeast"/><w:jc w:val="center"/></w:trPr>"#
            ),
            "{xml}"
        );
        assert!(
            xml.contains(
                r#"<w:tcPr><w:tcW w:w="2880" w:type="dxa"/><w:noWrap/><w:hideMark/></w:tcPr>"#
            ),
            "{xml}"
        );
    }

    /// Issue #59 test helper — zip up a minimal `.docx` from just a
    /// `word/document.xml` body (+ optional `word/_rels/document.xml.rels`,
    /// needed whenever the body carries a `<w:hyperlink r:id>` — the
    /// archive resolver drops any hyperlink whose rId isn't in the rels
    /// map).
    fn zip_minimal_docx(document_xml: &str, doc_rels: Option<&str>) -> Vec<u8> {
        let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#;
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut zip = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o644);
            zip.start_file("[Content_Types].xml", opts).unwrap();
            zip.write_all(content_types.as_bytes()).unwrap();
            zip.start_file("_rels/.rels", opts).unwrap();
            zip.write_all(DOT_RELS_XML.as_bytes()).unwrap();
            if let Some(rels) = doc_rels {
                zip.start_file("word/_rels/document.xml.rels", opts)
                    .unwrap();
                zip.write_all(rels.as_bytes()).unwrap();
            }
            zip.start_file("word/document.xml", opts).unwrap();
            zip.write_all(document_xml.as_bytes()).unwrap();
            zip.finish().unwrap();
        }
        buf
    }

    /// Issue #110 — a BOM-prefixed `word/document.xml` (docx4j / Apache
    /// POI output) used to resave as unparseable XML: every passthrough
    /// paragraph was captured three bytes early (`dy><w:p>…</w` instead of
    /// `<w:p>…</w:p>`), so the writer spliced `</w<w:sectPr/>` /
    /// `</wdy>` into the body. A zero-edit resave must re-read cleanly with
    /// every paragraph's bytes intact.
    #[test]
    fn bom_prefixed_document_resaves_well_formed() {
        let document_xml = concat!(
            "\u{FEFF}",
            r#"<?xml version="1.0" encoding="utf-8"?>"#,
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
            r#"<w:body><w:p><w:r><w:t>first</w:t></w:r></w:p><w:p><w:r><w:t>second</w:t></w:r></w:p></w:body></w:document>"#,
        );
        let parsed = read_docx(&zip_minimal_docx(document_xml, None)).expect("read");
        let resaved = write_docx(&parsed, &parsed.document).expect("write");
        let reread = read_docx(&resaved).expect("a zero-edit resave must re-read");
        assert_eq!(reread.document.paragraph_count(), 2);
        assert_eq!(reread.document.paragraph_text(0), Some("first"));
        assert_eq!(reread.document.paragraph_text(1), Some("second"));

        let xml = {
            let mut zip = zip::ZipArchive::new(Cursor::new(&resaved)).expect("zip");
            let mut part = zip.by_name(DOC_XML).expect("document.xml");
            let mut s = String::new();
            std::io::Read::read_to_string(&mut part, &mut s).expect("utf-8");
            s
        };
        assert!(
            xml.contains("<w:body><w:p><w:r><w:t>first</w:t></w:r></w:p><w:p><w:r><w:t>second</w:t></w:r></w:p></w:body>"),
            "passthrough paragraphs must be spliced byte-exact: {xml}"
        );
        /* Issue #112 — the prolog (BOM + declaration), the root tag and
        the tail are the source's own bytes: a zero-edit resave is the
        original part, byte for byte (a body without a `<w:sectPr>` gets
        none back). */
        assert_eq!(xml, document_xml, "zero-edit resave must be byte-identical");
    }

    const HYPERLINK_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com" TargetMode="External"/>
<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.org" TargetMode="External"/>
</Relationships>"#;

    const DOC_XML_NS: &str = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#;

    /// Issue #59 — a hyperlink preceded by a plain-text run in the same
    /// paragraph must parse to its OWN byte range, not one shifted by the
    /// preceding run's length. This is the exact repro that surfaced the
    /// bug: `run_text` was only cleared on the NEXT `<w:r>` Start, so both
    /// `<w:hyperlink>`'s open and close reads saw stale leftover text from
    /// whichever run had most recently flushed.
    #[test]
    fn hyperlink_preceded_by_run_gets_correct_byte_range() {
        let document_xml = format!(
            "{DOC_XML_NS}<w:body><w:p>\
             <w:r><w:t xml:space=\"preserve\">Visit our </w:t></w:r>\
             <w:hyperlink r:id=\"rId2\"><w:r><w:t xml:space=\"preserve\">website</w:t></w:r></w:hyperlink>\
             <w:r><w:t xml:space=\"preserve\"> for details</w:t></w:r>\
             </w:p><w:sectPr/></w:body></w:document>"
        );
        let buf = zip_minimal_docx(&document_xml, Some(HYPERLINK_RELS));
        let parsed = read_docx(&buf).expect("read");
        let p = parsed.document.nth_paragraph(0).unwrap();
        assert_eq!(p.text, "Visit our website for details");
        assert_eq!(p.hyperlinks.len(), 1);
        assert_eq!(p.hyperlinks[0].start, 10);
        assert_eq!(p.hyperlinks[0].end, 17);
        assert_eq!(&p.text[10..17], "website");
        assert_eq!(p.hyperlinks[0].target, "https://example.com");
    }

    /// Issue #59 — a hyperlink as the paragraph's very first element (no
    /// preceding run to go stale) must keep working exactly as before.
    #[test]
    fn hyperlink_as_first_element_gets_correct_byte_range() {
        let document_xml = format!(
            "{DOC_XML_NS}<w:body><w:p>\
             <w:hyperlink r:id=\"rId2\"><w:r><w:t xml:space=\"preserve\">Home</w:t></w:r></w:hyperlink>\
             <w:r><w:t xml:space=\"preserve\"> page</w:t></w:r>\
             </w:p><w:sectPr/></w:body></w:document>"
        );
        let buf = zip_minimal_docx(&document_xml, Some(HYPERLINK_RELS));
        let parsed = read_docx(&buf).expect("read");
        let p = parsed.document.nth_paragraph(0).unwrap();
        assert_eq!(p.text, "Home page");
        assert_eq!(p.hyperlinks.len(), 1);
        assert_eq!(p.hyperlinks[0].start, 0);
        assert_eq!(p.hyperlinks[0].end, 4);
    }

    /// Issue #59 — two independent hyperlinks in the same paragraph each
    /// get their own correct range; the second must not inherit drift
    /// from the first.
    #[test]
    fn two_hyperlinks_in_one_paragraph_each_get_correct_ranges() {
        let document_xml = format!(
            "{DOC_XML_NS}<w:body><w:p>\
             <w:r><w:t xml:space=\"preserve\">See </w:t></w:r>\
             <w:hyperlink r:id=\"rId2\"><w:r><w:t xml:space=\"preserve\">Alpha</w:t></w:r></w:hyperlink>\
             <w:r><w:t xml:space=\"preserve\"> and </w:t></w:r>\
             <w:hyperlink r:id=\"rId3\"><w:r><w:t xml:space=\"preserve\">Beta</w:t></w:r></w:hyperlink>\
             <w:r><w:t xml:space=\"preserve\">.</w:t></w:r>\
             </w:p><w:sectPr/></w:body></w:document>"
        );
        let buf = zip_minimal_docx(&document_xml, Some(HYPERLINK_RELS));
        let parsed = read_docx(&buf).expect("read");
        let p = parsed.document.nth_paragraph(0).unwrap();
        assert_eq!(p.text, "See Alpha and Beta.");
        assert_eq!(p.hyperlinks.len(), 2);
        assert_eq!((p.hyperlinks[0].start, p.hyperlinks[0].end), (4, 9));
        assert_eq!(&p.text[4..9], "Alpha");
        assert_eq!(p.hyperlinks[0].target, "https://example.com");
        assert_eq!((p.hyperlinks[1].start, p.hyperlinks[1].end), (14, 18));
        assert_eq!(&p.text[14..18], "Beta");
        assert_eq!(p.hyperlinks[1].target, "https://example.org");
    }

    /// Issue #59 (blast radius) — `<w:ins>` is the SAME class of
    /// paragraph-level wrapper as `<w:hyperlink>` (opens before / closes
    /// after its child run rather than living inside one), so it was
    /// exposed to the identical stale-`run_text` bug. A revision preceded
    /// by a plain-text run must anchor to its own range.
    #[test]
    fn revision_preceded_by_run_gets_correct_byte_range() {
        let document_xml = format!(
            "{DOC_XML_NS}<w:body><w:p>\
             <w:r><w:t xml:space=\"preserve\">hello </w:t></w:r>\
             <w:ins w:id=\"1\" w:author=\"A\" w:date=\"2026-01-01T00:00:00Z\">\
             <w:r><w:t xml:space=\"preserve\">world</w:t></w:r></w:ins>\
             </w:p><w:sectPr/></w:body></w:document>"
        );
        let buf = zip_minimal_docx(&document_xml, None);
        let parsed = read_docx(&buf).expect("read");
        let p = parsed.document.nth_paragraph(0).unwrap();
        assert_eq!(p.text, "hello world");
        assert_eq!(p.revisions.len(), 1);
        assert_eq!(p.revisions[0].start, 6);
        assert_eq!(p.revisions[0].end, 11);
    }

    /// Issue #59 (blast radius) — `<w:commentRangeStart>`/`End` are also
    /// paragraph-level siblings, not run-internal; same stale-window bug.
    ///
    /// Issue #61 — this now goes through the FULL `read_docx` archive
    /// pipeline (not `parse_document_xml` directly): `read_docx`'s
    /// hyperlink-resolution pass unconditionally rebuilds the tree via
    /// `DocumentTree::from_blocks_with_sections`, which used to zero
    /// `comment_ranges` on every single document regardless of whether it
    /// had hyperlinks or numbering. Exercising the real entry point here
    /// pins both fixes together: the byte offsets AND that the range
    /// actually survives to the caller.
    #[test]
    fn comment_range_preceded_by_run_gets_correct_byte_range() {
        let document_xml = format!(
            "{DOC_XML_NS}<w:body><w:p>\
             <w:r><w:t xml:space=\"preserve\">hello </w:t></w:r>\
             <w:commentRangeStart w:id=\"1\"/>\
             <w:r><w:t xml:space=\"preserve\">world</w:t></w:r>\
             <w:commentRangeEnd w:id=\"1\"/>\
             </w:p><w:sectPr/></w:body></w:document>"
        );
        let buf = zip_minimal_docx(&document_xml, None);
        let parsed = read_docx(&buf).expect("read");
        assert_eq!(
            parsed.document.comment_ranges.len(),
            1,
            "comment range must survive the full read_docx rebuild pipeline"
        );
        let r = &parsed.document.comment_ranges[0];
        assert_eq!(r.start.offset, 6);
        assert_eq!(r.end.offset, 11);
    }

    /// Issue #61 — the hyperlink-resolution rebuild inside `read_docx`
    /// runs UNCONDITIONALLY (every document goes through it, whether or
    /// not it has hyperlinks), so a comment range must survive even in a
    /// document that has neither hyperlinks nor numbering — the exact
    /// "nothing else is going on" case that first exposed the bug: the
    /// clobber wasn't gated on any feature actually being used.
    #[test]
    fn comment_ranges_survive_read_docx_with_no_hyperlinks_or_numbering() {
        let document_xml = format!(
            "{DOC_XML_NS}<w:body><w:p>\
             <w:commentRangeStart w:id=\"7\"/>\
             <w:r><w:t xml:space=\"preserve\">plain text, nothing else going on</w:t></w:r>\
             <w:commentRangeEnd w:id=\"7\"/>\
             </w:p><w:sectPr/></w:body></w:document>"
        );
        let buf = zip_minimal_docx(&document_xml, None);
        let parsed = read_docx(&buf).expect("read");
        assert_eq!(parsed.document.comment_ranges.len(), 1);
        assert_eq!(parsed.document.comment_ranges[0].start.offset, 0);
        assert_eq!(parsed.document.comment_ranges[0].end.offset, 33);
        /* Sanity: this document also round-trips through the writer
        without the comment range causing any drift (comment_ranges is
        read-only metadata today; nothing in the writer emits
        <w:commentRangeStart/End>, so a re-save is unaffected). */
        let resaved = write_docx(&parsed, &parsed.document).expect("write");
        let reread = read_docx(&resaved).expect("re-read");
        assert_eq!(reread.document.comment_ranges.len(), 1);
    }

    /// Issue #60 — the epic's own manual-QA scenario: load a `.docx` with
    /// a hyperlink, dirty the paragraph via `apply_style` (bold), save,
    /// and reopen. The hyperlink must survive the ACTUAL SAVE — not just
    /// the in-memory model #56 already fixed. This exercises the common
    /// real-world path: the hyperlink's `rId` already exists in the
    /// original rels (that's how it was read in the first place), so the
    /// writer REUSES it rather than minting a new one.
    #[test]
    fn hyperlink_survives_dirty_paragraph_save_and_reload() {
        let document_xml = format!(
            "{DOC_XML_NS}<w:body><w:p>\
             <w:r><w:t xml:space=\"preserve\">Visit our </w:t></w:r>\
             <w:hyperlink r:id=\"rId2\"><w:r><w:t xml:space=\"preserve\">website</w:t></w:r></w:hyperlink>\
             <w:r><w:t xml:space=\"preserve\"> for details</w:t></w:r>\
             </w:p><w:sectPr/></w:body></w:document>"
        );
        let buf = zip_minimal_docx(&document_xml, Some(HYPERLINK_RELS));
        let archive = read_docx(&buf).expect("read");
        assert_eq!(
            archive.document.nth_paragraph(0).unwrap().hyperlinks.len(),
            1
        );

        /* Bold the whole paragraph — dirties it. Issue #56 already
        guarantees the in-memory hyperlink survives this; this test is
        about what happens AFTER, at save time. */
        let full_len = archive.document.nth_paragraph(0).unwrap().text.len() as u32;
        let edited = archive.document.apply_style(
            engine::LogicalPos {
                path: engine::BlockPath::top(0),
                offset: 0,
            },
            engine::LogicalPos {
                path: engine::BlockPath::top(0),
                offset: full_len,
            },
            SpanStyle {
                bold: Some(true),
                ..Default::default()
            },
        );
        let edited_para = edited.nth_paragraph(0).unwrap();
        assert!(edited_para.dirty, "apply_style must dirty the paragraph");
        assert_eq!(edited_para.hyperlinks.len(), 1);

        let saved = write_docx(&archive, &edited).expect("write");
        let reopened = read_docx(&saved).expect("reread");
        let reopened_para = reopened.document.nth_paragraph(0).unwrap();
        assert_eq!(reopened_para.text, "Visit our website for details");
        assert_eq!(
            reopened_para.hyperlinks.len(),
            1,
            "the hyperlink must survive the actual save, not just the in-memory model"
        );
        assert_eq!(
            &reopened_para.text[reopened_para.hyperlinks[0].start as usize
                ..reopened_para.hyperlinks[0].end as usize],
            "website"
        );
        assert_eq!(reopened_para.hyperlinks[0].target, "https://example.com");

        /* The reused rId2 relationship is still the ONLY entry for that
        target — no spurious duplicate was minted for an id that already
        resolved correctly. */
        let rels_bytes = reopened
            .other_entries
            .iter()
            .find(|(n, _)| n == RELS_XML)
            .map(|(_, b)| b.clone())
            .expect("rels present");
        let rels_str = String::from_utf8(rels_bytes).unwrap();
        assert_eq!(
            rels_str.matches("Target=\"https://example.com\"").count(),
            1,
            "reusing the existing rId must not duplicate its relationship entry"
        );
    }

    /// Issue #60 — when NO existing rels entry already points at the
    /// hyperlink's target (the fresh-mint path — e.g. a document built
    /// without any relationships yet), the writer must mint a new
    /// sequential `rId`, splice a `<Relationship TargetMode="External">`
    /// row for it, and the saved paragraph's `<w:hyperlink r:id>` must
    /// reference that exact id.
    #[test]
    fn hyperlink_with_no_existing_rel_mints_a_fresh_one() {
        let mut para = Paragraph {
            text: "Visit our website for details".into(),
            ..Default::default()
        };
        para.hyperlinks.push(Hyperlink {
            start: 10,
            end: 17,
            target: "https://fresh-example.com".to_string(),
            ..Default::default()
        });
        para.dirty = true;
        let doc = DocumentTree::from_rich_paragraphs([para]);
        let archive = DocxArchive {
            other_entries: Vec::new(),
            document: doc.clone(),
            document_root_attrs: Vec::new(),
            warnings: Vec::new(),
            part_names: Default::default(),
        };

        let saved = write_docx(&archive, &doc).expect("write");
        let reopened = read_docx(&saved).expect("reread");
        let reopened_para = reopened.document.nth_paragraph(0).unwrap();
        assert_eq!(reopened_para.hyperlinks.len(), 1);
        assert_eq!(
            reopened_para.hyperlinks[0].target,
            "https://fresh-example.com"
        );

        let rels_bytes = reopened
            .other_entries
            .iter()
            .find(|(n, _)| n == RELS_XML)
            .map(|(_, b)| b.clone())
            .expect("a fresh rels part must be created");
        let rels_str = String::from_utf8(rels_bytes).unwrap();
        assert!(rels_str.contains(HYPERLINK_REL_TYPE));
        assert!(rels_str.contains("TargetMode=\"External\""));
        assert!(rels_str.contains("Target=\"https://fresh-example.com\""));
    }

    /// Issue #60 — the sibling of the fresh-mint test above: an EXISTING
    /// `word/_rels/document.xml.rels` with unrelated entries (none
    /// matching the hyperlink's target) must get the new relationship
    /// SPLICED in (the entries-loop branch), not just appended when the
    /// whole part is missing (the post-loop branch the previous test
    /// covers). The pre-existing entry must survive untouched.
    #[test]
    fn hyperlink_mints_fresh_rel_into_an_existing_non_matching_rels_file() {
        let existing_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#;
        let mut para = Paragraph {
            text: "Visit our website for details".into(),
            ..Default::default()
        };
        para.hyperlinks.push(Hyperlink {
            start: 10,
            end: 17,
            target: "https://fresh-example.com".to_string(),
            ..Default::default()
        });
        para.dirty = true;
        let doc = DocumentTree::from_rich_paragraphs([para]);
        let archive = DocxArchive {
            other_entries: vec![(RELS_XML.to_string(), existing_rels.as_bytes().to_vec())],
            document: doc.clone(),
            document_root_attrs: Vec::new(),
            warnings: Vec::new(),
            part_names: Default::default(),
        };

        let saved = write_docx(&archive, &doc).expect("write");
        let reopened = read_docx(&saved).expect("reread");
        assert_eq!(
            reopened.document.nth_paragraph(0).unwrap().hyperlinks[0].target,
            "https://fresh-example.com"
        );

        let rels_bytes = reopened
            .other_entries
            .iter()
            .find(|(n, _)| n == RELS_XML)
            .map(|(_, b)| b.clone())
            .expect("rels present");
        let rels_str = String::from_utf8(rels_bytes).unwrap();
        assert!(
            rels_str.contains("Target=\"styles.xml\""),
            "the pre-existing unrelated relationship must survive: {rels_str}"
        );
        assert!(rels_str.contains("Target=\"https://fresh-example.com\""));
        assert!(rels_str.contains("TargetMode=\"External\""));
        /* The freshly-minted id must not collide with the pre-existing rId1. */
        assert!(!rels_str.contains("Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\""));
    }

    #[test]
    fn section_captures_header_footer_roles_and_title_pg() {
        /* `<w:sectPr>` carries three `<w:headerReference>` (default /
        first / even), one `<w:footerReference>` (default), and
        `<w:titlePg/>`. The reader must split the headers across the
        per-role `HeaderFooterRefs` slots and capture `title_pg`. */
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<w:body>
<w:p><w:r><w:t xml:space="preserve">body</w:t></w:r></w:p>
<w:sectPr>
<w:headerReference w:type="default" r:id="rIdH1"/>
<w:headerReference w:type="first" r:id="rIdH2"/>
<w:headerReference w:type="even" r:id="rIdH3"/>
<w:footerReference w:type="default" r:id="rIdF1"/>
<w:titlePg/>
</w:sectPr>
</w:body>
</w:document>"#;
        let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#;
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut zip = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o644);
            for (name, body) in [
                ("[Content_Types].xml", content_types),
                ("_rels/.rels", DOT_RELS_XML),
                ("word/document.xml", document_xml),
            ] {
                zip.start_file(name, opts).unwrap();
                zip.write_all(body.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        let parsed = read_docx(&buf).expect("read");
        let sections = parsed.document.effective_sections();
        assert_eq!(sections.len(), 1, "expected one section");
        let s = &sections[0];
        assert_eq!(s.header_refs.default.as_deref(), Some("rIdH1"));
        assert_eq!(s.header_refs.first.as_deref(), Some("rIdH2"));
        assert_eq!(s.header_refs.even.as_deref(), Some("rIdH3"));
        assert_eq!(s.footer_refs.default.as_deref(), Some("rIdF1"));
        assert!(s.footer_refs.first.is_none());
        assert!(s.footer_refs.even.is_none());
        assert!(s.title_pg, "<w:titlePg/> toggle must capture as on");
    }

    /* ================================================================
    Phase 3 (#40) — full sectPr emission (bug B3). Interior sections
    emit through their marker paragraph's <w:pPr>; the trailing body
    section emits its complete payload.
    ================================================================ */

    /// The page of a new document, as a save says it (issue #1295).
    const A4_SECT_PR: &str = concat!(
        r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/>"#,
        r#"<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/>"#,
        "</w:sectPr>",
    );

    #[test]
    fn authored_mid_document_section_break_round_trips() {
        /* Engine-authored two-section document (synthesised paragraphs,
        no source_xml → the serialize path, not passthrough): the
        interior section's geometry + the second section's Continuous
        type must survive write → re-read. Pre-Phase-3 the writer
        dropped every non-trailing section on save. */
        let blocks = vec![
            Block::Paragraph(Paragraph {
                text: "first section".into(),
                ..Default::default()
            }),
            Block::Paragraph(Paragraph {
                text: "second section".into(),
                ..Default::default()
            }),
        ];
        let mut narrow = engine::PageGeometry::a4();
        narrow.margin_left = 30.0;
        let sections = vec![
            engine::Section {
                geometry: narrow,
                start_block: 0,
                end_block: 1,
                ..Default::default()
            },
            engine::Section {
                start_block: 1,
                end_block: 2,
                section_type: engine::SectionType::Continuous,
                ..Default::default()
            },
        ];
        let doc = DocumentTree::from_blocks_with_sections(blocks, sections);
        let archive = DocxArchive {
            other_entries: Vec::new(),
            document: doc.clone(),
            document_root_attrs: Vec::new(),
            warnings: Vec::new(),
            part_names: Default::default(),
        };
        let saved = write_docx(&archive, &doc).expect("write");
        let reopened = read_docx(&saved).expect("reread");
        let sections = reopened.document.effective_sections();
        assert_eq!(sections.len(), 2, "both sections survive the round trip");
        assert!((sections[0].geometry.margin_left - 30.0).abs() < 0.1);
        assert_eq!(sections[1].section_type, engine::SectionType::Continuous);
        /* And the boundary sits between the two paragraphs. */
        assert_eq!((sections[0].start_block, sections[0].end_block), (0, 1));
        assert_eq!((sections[1].start_block, sections[1].end_block), (1, 2));
    }

    #[test]
    fn imported_mid_document_section_survives_edit_and_save() {
        /* Reader → marker conversion → hyperlink-resolution rebuild →
        writer, with an EDIT above the boundary in between: the classic
        pre-Phase-3 desync + writer-drop double bug. */
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:body>
<w:p><w:pPr><w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="2880" w:header="720" w:footer="720"/></w:sectPr></w:pPr><w:r><w:t xml:space="preserve">one</w:t></w:r></w:p>
<w:p><w:r><w:t xml:space="preserve">two</w:t></w:r></w:p>
<w:sectPr/>
</w:body>
</w:document>"#;
        let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#;
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut zip = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o644);
            for (name, body) in [
                ("[Content_Types].xml", content_types),
                ("_rels/.rels", DOT_RELS_XML),
                ("word/document.xml", document_xml),
            ] {
                zip.start_file(name, opts).unwrap();
                zip.write_all(body.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        let parsed = read_docx(&buf).expect("read");
        assert_eq!(parsed.document.effective_sections().len(), 2);
        /* Split the FIRST paragraph — the marker paragraph itself. The
        marker rides the right half; both derived boundaries shift. */
        let edited = parsed
            .document
            .split_paragraph(engine::LogicalPos::new(engine::BlockPath::top(0), 1));
        let sections = edited.effective_sections();
        assert_eq!(sections.len(), 2, "boundary survived the edit");
        assert_eq!((sections[0].start_block, sections[0].end_block), (0, 2));
        let saved = write_docx(&parsed, &edited).expect("write");
        let reopened = read_docx(&saved).expect("reread");
        let sections = reopened.document.effective_sections();
        assert_eq!(sections.len(), 2, "boundary survived the save");
        assert!(
            (sections[0].geometry.margin_left - 144.0).abs() < 0.1,
            "interior section's 2880-twip left margin survives: {:?}",
            sections[0].geometry
        );
    }

    #[test]
    fn trailing_sectpr_emits_full_payload_and_binds_xmlns_r() {
        let mut doc = DocumentTree::from_text("hello");
        doc.body_section.geometry.margin_left = 100.0;
        doc.body_section.header_refs.default = Some("rIdH9".to_string());
        doc.body_section.title_pg = true;
        let xml = build_document_xml(&doc, &HashMap::new());
        assert!(
            xml.contains("xmlns:r="),
            "headerReference needs xmlns:r bound at the root: {xml}"
        );
        assert!(xml.contains(r#"<w:headerReference w:type="default" r:id="rIdH9"/>"#));
        assert!(
            xml.contains(r#"w:left="2000""#),
            "100pt = 2000 twips: {xml}"
        );
        assert!(xml.contains("<w:titlePg/>"));
        /* CT_SectPr order: the reference precedes pgSz. */
        let r = xml.find("<w:headerReference").unwrap();
        let s = xml.find("<w:pgSz").unwrap();
        assert!(r < s, "headerReference must precede pgSz");
    }

    /// Issue #1295 - a document made here says its page.
    #[test]
    fn a_document_made_here_says_its_page() {
        let doc = DocumentTree::from_text("hello");
        let xml = build_document_xml(&doc, &HashMap::new());
        assert!(
            xml.ends_with(&format!("{A4_SECT_PR}</w:body></w:document>")),
            "{xml}"
        );
    }

    #[test]
    fn landscape_trailing_geometry_emits_orient() {
        let mut doc = DocumentTree::from_text("hello");
        let g = &mut doc.body_section.geometry;
        std::mem::swap(&mut g.width, &mut g.height);
        let xml = build_document_xml(&doc, &HashMap::new());
        assert!(
            xml.contains(r#"w:orient="landscape""#),
            "audit gap C.5 — landscape must stamp w:orient: {xml}"
        );
    }

    #[test]
    fn sect_pr_children_follow_schema_order() {
        let mut props = engine::SectionProps::default();
        props.header_refs.default = Some("rId1".into());
        props.footer_refs.default = Some("rId2".into());
        props.section_type = engine::SectionType::Continuous;
        props.page_num.start = Some(5);
        props.columns = engine::ColumnSpec::equal(2, 36.0);
        props.title_pg = true;
        let mut out = String::new();
        emit_sect_pr(&props, &mut out);
        let order = [
            "<w:headerReference",
            "<w:footerReference",
            "<w:type",
            "<w:pgSz",
            "<w:pgMar",
            "<w:pgNumType",
            "<w:cols",
            "<w:titlePg/>",
            "</w:sectPr>",
        ];
        let mut cursor = 0usize;
        for tag in order {
            let off = out[cursor..]
                .find(tag)
                .unwrap_or_else(|| panic!("expected {tag} after {cursor}; xml={out}"));
            cursor += off + tag.len();
        }
    }

    /* ================================================================
    Phase 3 (#39) — header/footer part write-back.
    ================================================================ */

    #[test]
    fn engine_authored_header_full_opc_round_trip() {
        /* The #39 money path: a story-authored header on a fresh
        document must mint the part + rels row + content-type Override
        + headerReference, and survive a full write → re-read. */
        let doc = DocumentTree::from_text("body text")
            .with_updated_header_part(
                "ngeHf1",
                vec![Block::Paragraph(Paragraph {
                    text: "Header A".into(),
                    ..Default::default()
                })],
            )
            .set_section_hf_default_ref_at(
                engine::LogicalPos::new(engine::BlockPath::top(0), 0),
                true,
                "ngeHf1",
            );
        let bytes = build_minimal_docx(&doc).expect("build");
        let reopened = read_docx(&bytes).expect("reread");
        assert_eq!(
            reopened.document.headers["ngeHf1"][0]
                .as_paragraph()
                .expect("paragraph block")
                .text,
            "Header A",
            "header content survives the OPC round trip"
        );
        let sections = reopened.document.effective_sections();
        assert_eq!(
            sections[0].header_refs.default.as_deref(),
            Some("ngeHf1"),
            "sectPr headerReference survives"
        );
        /* The plumbing rows landed. */
        let ct = reopened
            .other_entries
            .iter()
            .find(|(n, _)| n == "[Content_Types].xml")
            .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
            .expect("content types");
        assert!(ct.contains("/word/header1.xml"));
        assert!(ct.contains(HEADER_CONTENT_TYPE));
        let rels = reopened
            .other_entries
            .iter()
            .find(|(n, _)| n == RELS_XML)
            .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
            .expect("rels");
        assert!(rels.contains("Id=\"ngeHf1\""));
        assert!(rels.contains(HEADER_REL_TYPE));
    }

    /// Shared fixture: an archive with one imported header part wired
    /// through rels + content types + a body-level headerReference.
    fn archive_with_imported_header() -> DocxArchive {
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<w:body>
<w:p><w:r><w:t xml:space="preserve">body</w:t></w:r></w:p>
<w:sectPr><w:headerReference w:type="default" r:id="rId7"/></w:sectPr>
</w:body>
</w:document>"#;
        let header_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t xml:space="preserve">Imported</w:t></w:r></w:p></w:hdr>"#;
        let rels_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId7" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/>
</Relationships>"#;
        let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
<Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/>
</Types>"#;
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut zip = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o644);
            for (name, body) in [
                ("[Content_Types].xml", content_types),
                ("_rels/.rels", DOT_RELS_XML),
                ("word/_rels/document.xml.rels", rels_xml),
                ("word/header1.xml", header_xml),
                ("word/document.xml", document_xml),
            ] {
                zip.start_file(name, opts).unwrap();
                zip.write_all(body.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        read_docx(&buf).expect("read fixture")
    }

    #[test]
    fn edited_imported_header_regenerates_only_its_part() {
        let archive = archive_with_imported_header();
        assert_eq!(
            archive.document.headers["rId7"][0]
                .as_paragraph()
                .expect("paragraph block")
                .text,
            "Imported"
        );
        let edited = archive.document.with_updated_header_part(
            "rId7",
            vec![Block::Paragraph(Paragraph {
                text: "Edited header".into(),
                ..Default::default()
            })],
        );
        let saved = write_docx(&archive, &edited).expect("write");
        let reopened = read_docx(&saved).expect("reread");
        assert_eq!(
            reopened.document.headers["rId7"][0]
                .as_paragraph()
                .expect("paragraph block")
                .text,
            "Edited header"
        );
        /* Sibling entries stay byte-identical (docx.md invariant). */
        for (name, bytes) in &archive.other_entries {
            if name == "word/header1.xml" {
                continue;
            }
            let after = reopened
                .other_entries
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, b)| b);
            assert_eq!(after, Some(bytes), "{name} must ride the passthrough");
        }
    }

    #[test]
    fn clean_imported_header_rides_the_passthrough() {
        let archive = archive_with_imported_header();
        let saved = write_docx(&archive, &archive.document).expect("write");
        let reopened = read_docx(&saved).expect("reread");
        let before = archive
            .other_entries
            .iter()
            .find(|(n, _)| n == "word/header1.xml")
            .map(|(_, b)| b.clone())
            .expect("fixture header");
        let after = reopened
            .other_entries
            .iter()
            .find(|(n, _)| n == "word/header1.xml")
            .map(|(_, b)| b.clone())
            .expect("header survives");
        assert_eq!(before, after, "clean header part must be byte-identical");
    }

    /// Audit gap A.H2 — `<w:cols w:num w:space/>` round-trip. Reader
    /// produces a multi-column `ColumnSpec`; writer re-emits the
    /// element inside the trailing body `<w:sectPr>` for a multi-column
    /// document.
    #[test]
    fn section_round_trips_multi_column_descriptor() {
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:body>
<w:p><w:r><w:t xml:space="preserve">body</w:t></w:r></w:p>
<w:sectPr><w:cols w:num="2" w:space="360"/></w:sectPr>
</w:body>
</w:document>"#;
        let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#;
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut zip = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o644);
            for (name, body) in [
                ("[Content_Types].xml", content_types),
                ("_rels/.rels", DOT_RELS_XML),
                ("word/document.xml", document_xml),
            ] {
                zip.start_file(name, opts).unwrap();
                zip.write_all(body.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        let parsed = read_docx(&buf).expect("read");
        let sections = parsed.document.effective_sections();
        let sect = sections.last().expect("section");
        assert_eq!(sect.columns.count, 2);
        assert!(
            (sect.columns.gutter_pt - 18.0).abs() < 0.001,
            "360 twips = 18 pt, got {}",
            sect.columns.gutter_pt
        );
        /* Writer round-trip: the regenerated document.xml must contain
        the structural `<w:cols ...>` element inside `<w:sectPr>`. */
        let resaved = write_docx(&parsed, &parsed.document).expect("write");
        let archive = read_docx(&resaved).expect("re-read");
        let xml = archive
            .other_entries
            .iter()
            .find(|(n, _)| n == "word/document.xml")
            .map(|(_, b)| std::str::from_utf8(b).unwrap_or("").to_string())
            .unwrap_or_else(|| {
                /* Writer rebuilds `word/document.xml` instead of stashing
                it in `other_entries`; pull the bytes from the resaved
                zip directly. */
                let mut zip = zip::ZipArchive::new(Cursor::new(&resaved)).expect("zip");
                let mut file = zip.by_name("word/document.xml").expect("doc");
                let mut s = String::new();
                std::io::Read::read_to_string(&mut file, &mut s).expect("read");
                s
            });
        assert!(
            xml.contains("<w:cols w:num=\"2\" w:space=\"360\"/>"),
            "writer dropped `<w:cols>` on round-trip; got: {xml}"
        );
        let sections2 = archive.document.effective_sections();
        let sect2 = sections2.last().expect("section after");
        assert_eq!(sect2.columns.count, 2);
    }

    #[test]
    fn settings_captures_even_and_odd_headers() {
        /* `<w:evenAndOddHeaders/>` in settings.xml must lift into
        `DocumentSettings.even_and_odd_headers`. */
        let settings_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:evenAndOddHeaders/>
</w:settings>"#;
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t xml:space="preserve">x</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#;
        let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
<Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/>
</Types>"#;
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut zip = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o644);
            for (name, body) in [
                ("[Content_Types].xml", content_types),
                ("_rels/.rels", DOT_RELS_XML),
                ("word/document.xml", document_xml),
                ("word/settings.xml", settings_xml),
            ] {
                zip.start_file(name, opts).unwrap();
                zip.write_all(body.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        let parsed = read_docx(&buf).expect("read");
        assert!(
            parsed.document.settings.even_and_odd_headers,
            "even/odd toggle must lift from settings.xml"
        );
    }

    #[test]
    fn round_trip_br_line_and_page_break() {
        /* Reader maps `<w:br/>` to U+2028 and `<w:br w:type="page"/>`
        to U+000C; writer regenerates the structural runs around
        those chars when the paragraph is dirty. Verify both:
        text bytes survive the round-trip, and the regenerated XML
        emits a `<w:r><w:br…/></w:r>` rather than a bare `<w:t>` with
        the Unicode char. */
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:body>
<w:p>
<w:r><w:t xml:space="preserve">before</w:t></w:r>
<w:r><w:br/></w:r>
<w:r><w:t xml:space="preserve">soft</w:t></w:r>
<w:r><w:br w:type="page"/></w:r>
<w:r><w:t xml:space="preserve">after</w:t></w:r>
</w:p>
<w:sectPr/>
</w:body>
</w:document>"#;
        let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#;
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut zip = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o644);
            for (name, body) in [
                ("[Content_Types].xml", content_types),
                ("_rels/.rels", DOT_RELS_XML),
                ("word/document.xml", document_xml),
            ] {
                zip.start_file(name, opts).unwrap();
                zip.write_all(body.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        let parsed = read_docx(&buf).expect("read");
        let p = parsed.document.nth_paragraph(0).unwrap();
        /* U+2028 and U+000C land in `para.text` at the break positions. */
        assert!(
            p.text.contains('\u{2028}'),
            "line break char missing: {:?}",
            p.text
        );
        assert!(
            p.text.contains('\u{000C}'),
            "page break char missing: {:?}",
            p.text
        );
        let line_pos = p.text.find('\u{2028}').unwrap();
        let page_pos = p.text.find('\u{000C}').unwrap();
        assert_eq!(line_pos, "before".len());
        assert_eq!(
            page_pos,
            "before".len() + '\u{2028}'.len_utf8() + "soft".len()
        );

        /* Force regenerate + reparse — writer emits structural runs. */
        let mut owned = parsed.document.clone();
        if let Some(engine::Block::Paragraph(p)) = owned.blocks.iter_mut().next() {
            p.dirty = true;
            p.source_xml = None;
        }
        let xml = build_document_xml(&owned, &HashMap::new());
        assert!(
            xml.contains("<w:r><w:br/></w:r>"),
            "line break run missing: {xml}"
        );
        assert!(
            xml.contains("<w:r><w:br w:type=\"page\"/></w:r>"),
            "page break run missing: {xml}"
        );
        /* Reparse — chars come back at the same offsets. */
        let saved = write_docx(&parsed, &owned).expect("write");
        let reparsed = read_docx(&saved).expect("re-read");
        let q = reparsed.document.nth_paragraph(0).unwrap();
        assert_eq!(q.text, p.text);
    }

    #[test]
    fn round_trip_cell_margins_per_cell_and_table_default() {
        /* `<w:tblCellMar>` on the table provides defaults (200 twips
        on every edge); `<w:tcMar>` on the second cell overrides only
        `left` and `right`. Reader fills `TableProperties.cell_margins`
        + the cell's `Option<CellMargins>`; writer round-trips both. */
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:body>
<w:tbl>
<w:tblPr>
<w:tblCellMar>
<w:top w:w="200" w:type="dxa"/>
<w:left w:w="200" w:type="dxa"/>
<w:bottom w:w="200" w:type="dxa"/>
<w:right w:w="200" w:type="dxa"/>
</w:tblCellMar>
</w:tblPr>
<w:tblGrid><w:gridCol w:w="2880"/><w:gridCol w:w="2880"/></w:tblGrid>
<w:tr>
<w:tc><w:p><w:r><w:t xml:space="preserve">A</w:t></w:r></w:p></w:tc>
<w:tc>
<w:tcPr>
<w:tcMar>
<w:left w:w="500" w:type="dxa"/>
<w:right w:w="500" w:type="dxa"/>
</w:tcMar>
</w:tcPr>
<w:p><w:r><w:t xml:space="preserve">B</w:t></w:r></w:p>
</w:tc>
</w:tr>
</w:tbl>
<w:p><w:r><w:t xml:space="preserve">after</w:t></w:r></w:p>
<w:sectPr/>
</w:body>
</w:document>"#;
        let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#;
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut zip = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o644);
            for (name, body) in [
                ("[Content_Types].xml", content_types),
                ("_rels/.rels", DOT_RELS_XML),
                ("word/document.xml", document_xml),
            ] {
                zip.start_file(name, opts).unwrap();
                zip.write_all(body.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        let parsed = read_docx(&buf).expect("read");
        let table = parsed
            .document
            .blocks
            .iter()
            .find_map(|b| b.as_table())
            .expect("table block");
        assert_eq!(table.props.cell_margins.top_twips, Some(200));
        assert_eq!(table.props.cell_margins.left_twips, Some(200));
        assert_eq!(table.props.cell_margins.bottom_twips, Some(200));
        assert_eq!(table.props.cell_margins.right_twips, Some(200));
        let row0 = &table.rows[0];
        /* Cell 0 — no override; `cell_margins` stays None. */
        assert!(row0.cells[0].props.cell_margins.is_none());
        /* Cell 1 — `<w:tcMar>` override on left + right only; top +
        bottom remain None and inherit the table default at resolve. */
        let cm = row0.cells[1]
            .props
            .cell_margins
            .as_ref()
            .expect("cell 1 override");
        assert_eq!(cm.left_twips, Some(500));
        assert_eq!(cm.right_twips, Some(500));
        assert_eq!(cm.top_twips, None);
        assert_eq!(cm.bottom_twips, None);
        /* Resolver — top/bottom inherit from the table default, left/
        right pick the cell override. */
        let resolved = parsed.document.cell_margins_of(table, 0, 1);
        assert_eq!(resolved.left_twips, 500);
        assert_eq!(resolved.right_twips, 500);
        assert_eq!(resolved.top_twips, 200);
        assert_eq!(resolved.bottom_twips, 200);

        /* Force-regenerate the table and check the writer emits both
        margin elements. */
        let mut owned = parsed.document.clone();
        for b in owned.blocks.iter_mut() {
            if let engine::Block::Table(t) = b {
                t.dirty = true;
                t.source_xml = None;
            }
        }
        let xml = build_document_xml(&owned, &HashMap::new());
        assert!(
            xml.contains("<w:tblCellMar>"),
            "tblCellMar missing on regenerate: {xml}"
        );
        assert!(
            xml.contains("<w:tcMar>"),
            "tcMar missing on regenerate: {xml}"
        );
        assert!(
            xml.contains("<w:left w:w=\"500\" w:type=\"dxa\"/>"),
            "cell override left missing: {xml}"
        );
    }

    #[test]
    fn header_part_parses_rich_paragraphs_with_fields() {
        /* Phase 2 audit (gap D.1 follow-up). A `word/header1.xml` part
        carrying a PAGE field must parse into the full `Paragraph`
        model, not the legacy `Vec<String>` text-only shape. Once on
        `doc.headers`, downstream consumers (engine-wasm + paginator)
        see the field overlay and can re-evaluate it per page. */
        let header_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:p>
<w:r><w:t xml:space="preserve">Page </w:t></w:r>
<w:r><w:fldChar w:fldCharType="begin"/></w:r>
<w:r><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r>
<w:r><w:fldChar w:fldCharType="separate"/></w:r>
<w:r><w:t xml:space="preserve">1</w:t></w:r>
<w:r><w:fldChar w:fldCharType="end"/></w:r>
</w:p>
</w:hdr>"#;
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<w:body>
<w:p><w:r><w:t xml:space="preserve">body</w:t></w:r></w:p>
<w:sectPr><w:headerReference w:type="default" r:id="rIdH1"/></w:sectPr>
</w:body>
</w:document>"#;
        let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rIdH1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/>
</Relationships>"#;
        let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
<Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/>
</Types>"#;
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut zip = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o644);
            for (name, body) in [
                ("[Content_Types].xml", content_types),
                ("_rels/.rels", DOT_RELS_XML),
                ("word/_rels/document.xml.rels", doc_rels),
                ("word/document.xml", document_xml),
                ("word/header1.xml", header_xml),
            ] {
                zip.start_file(name, opts).unwrap();
                zip.write_all(body.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        let parsed = read_docx(&buf).expect("read");
        let header_paragraphs = parsed
            .document
            .headers
            .get("rIdH1")
            .expect("rIdH1 header part parsed");
        assert_eq!(header_paragraphs.len(), 1);
        let hp = header_paragraphs[0]
            .as_paragraph()
            .expect("paragraph block");
        /* Header text contains the "Page " prefix + cached "1". */
        assert_eq!(hp.text, "Page 1");
        /* The PAGE field overlay survived the reroute through
        `parse_document_xml` — proves the header reader is now using
        the same full-fidelity pipeline document.xml does. */
        assert_eq!(hp.fields.len(), 1);
        assert_eq!(hp.fields[0].keyword(), "PAGE");
        assert_eq!(hp.fields[0].start, 5);
        assert_eq!(hp.fields[0].end, 6);
    }

    /// Issue #77 — pack `entries` into a minimal `.docx` (content
    /// types + `.rels` + the given parts) and parse it.
    pub(super) fn read_docx_from_parts(entries: &[(&str, &str)]) -> DocxArchive {
        let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#;
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut zip = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o644);
            zip.start_file("[Content_Types].xml", opts).unwrap();
            zip.write_all(content_types.as_bytes()).unwrap();
            zip.start_file("_rels/.rels", opts).unwrap();
            zip.write_all(DOT_RELS_XML.as_bytes()).unwrap();
            for (name, body) in entries {
                zip.start_file(*name, opts).unwrap();
                zip.write_all(body.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        read_docx(&buf).expect("read fixture")
    }

    #[test]
    fn fld_simple_filename_and_author_round_trip_as_complex_fields() {
        /* Issue #77 — the compact `<w:fldSimple>` form of the new kinds
        parses into `Field` overlays with the instruction verbatim; a
        dirty paragraph re-emits them as the canonical complex triple,
        and re-reading that output yields identical overlays. */
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:body>
<w:p>
<w:r><w:t xml:space="preserve">File </w:t></w:r>
<w:fldSimple w:instr=" FILENAME \p "><w:r><w:t xml:space="preserve">draft.docx</w:t></w:r></w:fldSimple>
<w:r><w:t xml:space="preserve"> by </w:t></w:r>
<w:fldSimple w:instr="AUTHOR"><w:r><w:t xml:space="preserve">Ibrahim</w:t></w:r></w:fldSimple>
</w:p>
<w:sectPr/>
</w:body>
</w:document>"#;
        let parsed = read_docx_from_parts(&[("word/document.xml", document_xml)]);
        let p = parsed.document.nth_paragraph(0).unwrap();
        assert_eq!(p.text, "File draft.docx by Ibrahim");
        assert_eq!(p.fields.len(), 2);
        assert_eq!(p.fields[0].instruction, "FILENAME \\p");
        assert_eq!((p.fields[0].start, p.fields[0].end), (5, 15));
        assert_eq!(
            p.fields[0].typed(),
            engine::TypedField::FileName { with_path: true }
        );
        assert_eq!(p.fields[1].instruction, "AUTHOR");
        assert_eq!((p.fields[1].start, p.fields[1].end), (19, 26));
        assert_eq!(p.fields[1].typed(), engine::TypedField::Author);

        /* Author-restamp the paragraph (dirty) and write — the writer
        emits the complex sentinel triple for every field. */
        let mut doc = parsed.document.clone();
        let mut para = doc.nth_paragraph(0).unwrap().clone();
        para = para.with_spliced_range(19, 26, "Zed");
        para.dirty = true;
        para.source_xml = None;
        doc.blocks[0] = Block::Paragraph(para);
        let bytes = write_docx(&parsed, &doc).expect("write");
        let reparsed = read_docx(&bytes).expect("re-read");
        let q = reparsed.document.nth_paragraph(0).unwrap();
        assert_eq!(q.text, "File draft.docx by Zed");
        assert_eq!(q.fields.len(), 2);
        assert_eq!(q.fields[0].instruction, "FILENAME \\p");
        assert_eq!((q.fields[0].start, q.fields[0].end), (5, 15));
        assert_eq!(q.fields[1].instruction, "AUTHOR");
        assert_eq!((q.fields[1].start, q.fields[1].end), (19, 22));
        let xml = String::from_utf8(
            reparsed
                .other_entries
                .iter()
                .find(|(n, _)| n == "[Content_Types].xml")
                .map(|(_, b)| b.clone())
                .unwrap_or_default(),
        )
        .unwrap();
        assert!(xml.contains("<Types"), "siblings pass through");
    }

    #[test]
    fn core_props_creator_feeds_settings_author() {
        /* Issue #77 — `docProps/core.xml` `<dc:creator>` lifts into
        `DocumentSettings.author` (what AUTHOR resolves to) and the
        part itself round-trips byte-identical. */
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:body><w:p><w:r><w:t xml:space="preserve">hi</w:t></w:r></w:p><w:sectPr/></w:body>
</w:document>"#;
        let core_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:creator>Ibrahim Z.</dc:creator></cp:coreProperties>"#;
        let parsed = read_docx_from_parts(&[
            ("word/document.xml", document_xml),
            ("docProps/core.xml", core_xml),
        ]);
        assert_eq!(
            parsed.document.settings.author.as_deref(),
            Some("Ibrahim Z.")
        );
        let bytes = write_docx(&parsed, &parsed.document).expect("write");
        let reparsed = read_docx(&bytes).expect("re-read");
        let core = reparsed
            .other_entries
            .iter()
            .find(|(n, _)| n == "docProps/core.xml")
            .map(|(_, b)| b.clone())
            .expect("core.xml passes through");
        assert_eq!(core, core_xml.as_bytes());
        assert_eq!(
            reparsed.document.settings.author.as_deref(),
            Some("Ibrahim Z.")
        );
        /* A document without the part reports no author. */
        let plain = read_docx_from_parts(&[("word/document.xml", document_xml)]);
        assert_eq!(plain.document.settings.author, None);
    }

    #[test]
    fn complex_field_round_trip_page_number() {
        /* Reader: walk a `PAGE \\* MERGEFORMAT` complex field split
        across the canonical begin / instrText / separate / cached /
        end run sequence. Must produce one `engine::Field` overlay
        anchoring the cached text `"7"` (Word's last-rendered value)
        with the instruction stripped of surrounding whitespace. */
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:body>
<w:p>
<w:r><w:t xml:space="preserve">Page </w:t></w:r>
<w:r><w:fldChar w:fldCharType="begin"/></w:r>
<w:r><w:instrText xml:space="preserve"> PAGE \* MERGEFORMAT </w:instrText></w:r>
<w:r><w:fldChar w:fldCharType="separate"/></w:r>
<w:r><w:t xml:space="preserve">7</w:t></w:r>
<w:r><w:fldChar w:fldCharType="end"/></w:r>
<w:r><w:t xml:space="preserve"> of doc</w:t></w:r>
</w:p>
<w:sectPr/>
</w:body>
</w:document>"#;
        let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#;
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut zip = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o644);
            for (name, body) in [
                ("[Content_Types].xml", content_types),
                ("_rels/.rels", DOT_RELS_XML),
                ("word/document.xml", document_xml),
            ] {
                zip.start_file(name, opts).unwrap();
                zip.write_all(body.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        let parsed = read_docx(&buf).expect("read");
        let p = parsed.document.nth_paragraph(0).unwrap();
        /* Reader: text contains the live "Page " prefix + cached "7" +
        " of doc" suffix; a single Field overlay anchors the "7". */
        assert_eq!(p.text, "Page 7 of doc");
        assert_eq!(p.fields.len(), 1, "one PAGE field expected");
        let f = &p.fields[0];
        assert_eq!(f.start, 5);
        assert_eq!(f.end, 6);
        assert_eq!(f.instruction, "PAGE \\* MERGEFORMAT");
        assert_eq!(f.keyword(), "PAGE");

        /* Force regeneration through the writer and verify the
        wrappers re-emit as the canonical run sequence. Issue #246 — a
        field read from `.docx` keeps its source prologue while its
        instruction is unchanged; drop it to exercise the canonical form. */
        assert!(f.source.is_some(), "source form captured");
        let mut owned_doc = parsed.document.clone();
        if let Some(engine::Block::Paragraph(p)) = owned_doc.blocks.iter_mut().next() {
            p.dirty = true;
            p.source_xml = None;
            p.fields[0].source = None;
        }
        let xml = build_document_xml(&owned_doc, &HashMap::new());
        assert!(
            xml.contains("<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>"),
            "writer must emit begin fldChar: {xml}"
        );
        assert!(
            xml.contains(
                "<w:r><w:instrText xml:space=\"preserve\">PAGE \\* MERGEFORMAT</w:instrText></w:r>"
            ),
            "writer must emit instrText: {xml}"
        );
        assert!(
            xml.contains("<w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>"),
            "writer must emit separate fldChar: {xml}"
        );
        assert!(
            xml.contains("<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>"),
            "writer must emit end fldChar: {xml}"
        );
        /* Re-read after regeneration: field must still parse back. */
        let saved_bytes = write_docx(&parsed, &owned_doc).expect("write");
        let reparsed = read_docx(&saved_bytes).expect("re-read");
        let q = reparsed.document.nth_paragraph(0).unwrap();
        assert_eq!(q.text, "Page 7 of doc");
        assert_eq!(q.fields.len(), 1);
        assert_eq!(q.fields[0].keyword(), "PAGE");
    }

    #[test]
    fn round_trip_underline_variants() {
        /* Each underline variant must regenerate to its OOXML `w:val`
        token and parse back to the same enum on the way home.
        Variants stay fully qualified — a glob import would shadow
        `Option::None` and break the literal `None` fields below. */
        use engine::UnderlineStyle;
        let cases = [
            (UnderlineStyle::Single, "single"),
            (UnderlineStyle::Double, "double"),
            (UnderlineStyle::Dotted, "dotted"),
            (UnderlineStyle::Dashed, "dash"),
            (UnderlineStyle::Wavy, "wave"),
        ];
        for (variant, token) in cases {
            let style = SpanStyle {
                underline: Some(variant),
                ..Default::default()
            };
            let para = Paragraph {
                text: "u".into(),
                spans: vec![StyleRun {
                    start: 0,
                    end: 1,
                    style,
                }],
                props: ParaProperties::default(),
                list_item: None,
                resolved_marker: None,
                resolved_list_indent: None,
                dirty: false,
                source_xml: None,
                inline_objects: Vec::new(),
                hyperlinks: Vec::new(),
                revisions: Vec::new(),
                fields: Vec::new(),
                style_id: None,
                direct_overrides: engine::ParaProperties::default(),
                section_end: None,
                bookmarks: Vec::new(),
                body_xml: None,
                source_markup: None,
                mark_revisions: Vec::new(),
                changed: Vec::new(),
                mark_style: None,
            };
            let doc = DocumentTree::from_rich_paragraphs([para]);
            let bytes = build_minimal_docx(&doc).expect("build");
            let saved_doc_xml = {
                let mut z = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
                let mut f = z.by_name("word/document.xml").unwrap();
                let mut s = String::new();
                std::io::Read::read_to_string(&mut f, &mut s).unwrap();
                s
            };
            assert!(
                saved_doc_xml.contains(&format!("<w:u w:val=\"{token}\"/>")),
                "{variant:?} must emit `w:val=\"{token}\"`; got {saved_doc_xml}"
            );
            let parsed = read_docx(&bytes).expect("read");
            assert_eq!(
                parsed
                    .document
                    .nth_paragraph(0)
                    .unwrap()
                    .style_at(0)
                    .underline,
                Some(variant)
            );
        }
    }

    #[test]
    fn revision_writer_assigns_fallback_id_when_missing() {
        /* A `Revision` synthesised in-engine has `id == None`; the writer
        must assign a fresh sequential id so the emitted XML stays
        well-formed (Word rejects `<w:ins>` without `w:id`). */
        let para = Paragraph {
            text: "x".into(),
            spans: Vec::new(),
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: true,
            source_xml: None,
            inline_objects: Vec::new(),
            hyperlinks: Vec::new(),
            revisions: vec![Revision {
                start: 0,
                end: 1,
                kind: RevisionKind::Insert,
                author: String::new(),
                date: String::new(),
                id: None,
                prev_attrs: None,
                move_name: None,
            }],
            fields: Vec::new(),
            style_id: None,
            direct_overrides: engine::ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        };
        let doc = DocumentTree::from_rich_paragraphs([para]);
        let xml = build_document_xml(&doc, &HashMap::new());
        /* Fallback ids start at 1; a revision that says nothing still gets
        the two attributes the schema requires. */
        assert!(
            xml.contains("<w:ins w:id=\"1\" w:author=\"\">"),
            "fallback id missing: {xml}"
        );
    }

    #[test]
    fn plain_paragraph_emits_no_run_properties() {
        /* A span-free paragraph must serialize without a <w:rPr> so the
        round-trip harness's plain fixtures stay byte-stable. */
        let doc = DocumentTree::from_text("plain text");
        let xml = build_document_xml(&doc, &HashMap::new());
        assert!(!xml.contains("<w:rPr>"));
        assert!(!xml.contains("<w:pPr>"));
        assert!(xml.contains("<w:p><w:r><w:t xml:space=\"preserve\">plain text</w:t></w:r></w:p>"));
    }

    /// Issue #95 — `<w:widowControl>` round-trips on style definitions
    /// (a rebuilt `styles.xml` used to drop it) and is never baked into a
    /// paragraph from its style cascade (the direct element rides the
    /// grab bag).
    #[test]
    fn widow_control_emits_on_styles_not_on_paragraphs() {
        let mut doc = engine::DocumentTree::default();
        doc.styles.insert(
            "Body".into(),
            engine::ParagraphStyle {
                id: "Body".into(),
                name: "Body".into(),
                para: ParaProperties {
                    widow_control: Some(false),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        let xml = String::from_utf8(build_styles_xml(&doc)).expect("utf8");
        assert!(xml.contains(r#"<w:widowControl w:val="0"/>"#), "{xml}");

        let para = Paragraph {
            text: "x".into(),
            props: ParaProperties {
                widow_control: Some(true),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut out = String::new();
        serialize_paragraph(&para, &mut out, &HashMap::new());
        assert!(!out.contains("widowControl"), "{out}");
    }

    /// Issue #277 — a regenerated `styles.xml` keeps `<w:next>` (after
    /// `<w:basedOn>`, CT_Style order) and the reader maps it back.
    #[test]
    fn styles_xml_round_trips_the_next_style() {
        let mut doc = engine::DocumentTree::default();
        doc.styles.insert(
            "Heading1".into(),
            engine::ParagraphStyle {
                id: "Heading1".into(),
                name: "heading 1".into(),
                based_on: Some("Normal".into()),
                next: Some("Normal".into()),
                ..Default::default()
            },
        );
        let xml = String::from_utf8(build_styles_xml(&doc)).expect("utf8");
        assert!(
            xml.contains(r#"<w:basedOn w:val="Normal"/><w:next w:val="Normal"/>"#),
            "{xml}"
        );
        let table = crate::parts::styles::parse_styles_xml(xml.as_bytes()).expect("parse");
        assert_eq!(table.by_id["Heading1"].next.as_deref(), Some("Normal"));
    }

    #[test]
    fn round_trip_para_properties() {
        use engine::{Indent, LineHeight, Spacing, TextDirection};
        let props = ParaProperties {
            alignment: Some(engine::Alignment::Center),
            indent: Indent {
                start_twips: 720,
                first_line_twips: 360,
                ..Default::default()
            },
            spacing: Spacing {
                before_twips: 120,
                after_twips: 240,
            },
            spacing_zero: Default::default(),
            auto_spacing: Default::default(),
            contextual_spacing: None,
            line_height: Some(LineHeight::Auto { twips: 360 }),
            direction: Some(TextDirection::Rtl),
            keep_next: Some(true),
            keep_lines: Some(false),
            page_break_before: Some(false),
            borders: None,
            border_spelling: Default::default(),
            tab_stops: Vec::new(),
            list_item: None,
            shading: Some([0x33, 0x66, 0x99, 0xFF]),
            shading_pattern: None,
            grab_bag: None,
            outline_level: None,
            widow_control: None,
            suppress_auto_hyphens: None,
            suppress_line_numbers: None,
            change: None,
        };
        let para = Paragraph {
            text: "hello world".into(),
            spans: Vec::new(),
            props: props.clone(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: false,
            source_xml: None,
            inline_objects: Vec::new(),
            hyperlinks: Vec::new(),
            revisions: Vec::new(),
            fields: Vec::new(),
            style_id: None,
            direct_overrides: engine::ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        };
        let doc = DocumentTree::from_rich_paragraphs([para]);
        let bytes = build_minimal_docx(&doc).expect("build");
        let parsed = read_docx(&bytes).expect("read");
        assert_eq!(parsed.document.nth_paragraph(0).unwrap().props, props);
    }

    #[test]
    fn round_trip_paragraph_shading() {
        let para = Paragraph {
            text: "shaded".into(),
            spans: Vec::new(),
            props: ParaProperties {
                shading: Some([0xA5, 0xD6, 0xA7, 0xFF]),
                ..Default::default()
            },
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: false,
            source_xml: None,
            inline_objects: Vec::new(),
            hyperlinks: Vec::new(),
            revisions: Vec::new(),
            fields: Vec::new(),
            style_id: None,
            direct_overrides: engine::ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        };
        let doc = DocumentTree::from_rich_paragraphs([para]);
        let xml = build_document_xml(&doc, &HashMap::new());
        assert!(
            xml.contains("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"A5D6A7\"/>"),
            "pPr must carry the shading fill; xml={xml}"
        );
        let bytes = build_minimal_docx(&doc).expect("build");
        let parsed = read_docx(&bytes).expect("read");
        assert_eq!(
            parsed.document.nth_paragraph(0).unwrap().props.shading,
            Some([0xA5, 0xD6, 0xA7, 0xFF])
        );
    }

    #[test]
    fn ppr_child_order_matches_schema() {
        /* Phase 3 (#40) — corrected to the TRUE CT_PPrBase sequence
        (ECMA-376 §17.3.1.26): keepNext, keepLines, pageBreakBefore,
        numPr, shd, bidi, spacing, ind, jc, then sectPr as the final
        CT_PPr content child. The pre-Phase-3 order (numPr trailing,
        shd after spacing, bidi after jc) was off-spec — strict
        validators and Word's repair dialog reject it. */
        use engine::{Indent, ListItem, Spacing, TextDirection};
        let para = Paragraph {
            text: "x".into(),
            spans: Vec::new(),
            props: ParaProperties {
                alignment: Some(engine::Alignment::End),
                indent: Indent {
                    start_twips: 720,
                    ..Default::default()
                },
                spacing: Spacing {
                    before_twips: 120,
                    ..Default::default()
                },
                direction: Some(TextDirection::Rtl),
                keep_next: Some(true),
                keep_lines: Some(true),
                page_break_before: Some(true),
                shading: Some([0xFF, 0xEE, 0xDD, 0xFF]),
                ..Default::default()
            },
            list_item: Some(ListItem { num_id: 1, ilvl: 0 }),
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: false,
            source_xml: None,
            inline_objects: Vec::new(),
            hyperlinks: Vec::new(),
            revisions: Vec::new(),
            fields: Vec::new(),
            style_id: None,
            direct_overrides: engine::ParaProperties::default(),
            section_end: Some(Box::new(engine::SectionProps::default())),
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        };
        let xml = build_document_xml(&DocumentTree::from_rich_paragraphs([para]), &HashMap::new());
        let p = xml.find("<w:pPr>").unwrap();
        let order = [
            "<w:keepNext/>",
            "<w:keepLines/>",
            "<w:pageBreakBefore/>",
            "<w:numPr>",
            "<w:shd",
            "<w:bidi",
            "<w:spacing",
            "<w:ind",
            "<w:jc",
            "<w:sectPr>",
            "</w:pPr>",
        ];
        let mut cursor = p;
        for tag in order {
            let off = xml[cursor..]
                .find(tag)
                .unwrap_or_else(|| panic!("expected {tag} after offset {cursor}; xml={xml}"));
            cursor += off + tag.len();
        }
    }

    #[test]
    fn round_trip_minimal() {
        let doc = DocumentTree::from_text("hello world");
        let bytes = build_minimal_docx(&doc).expect("build");
        let parsed = read_docx(&bytes).expect("read");
        assert_eq!(parsed.document.paragraph_count(), 1);
        assert_eq!(parsed.document.paragraph_text(0), Some("hello world"));
    }

    /* ---- Phase 3: cascade + passthrough ------------------------------ */

    /// A minimal `.docx` whose `word/styles.xml` defines `BaseStyle` (bold)
    /// and `ChildStyle` (italic, basedOn BaseStyle), with `document.xml`
    /// referencing `ChildStyle`. Used by the cascade + passthrough tests.
    fn build_style_cascade_docx() -> Vec<u8> {
        let styles_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:style w:type="paragraph" w:styleId="BaseStyle"><w:name w:val="Base"/><w:rPr><w:b/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="ChildStyle"><w:name w:val="Child"/><w:basedOn w:val="BaseStyle"/><w:rPr><w:i/></w:rPr></w:style>
</w:styles>"#;
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:pStyle w:val="ChildStyle"/></w:pPr><w:r><w:t xml:space="preserve">hello cascade</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#;
        build_docx_with_styles(styles_xml, document_xml)
    }

    /// A minimal `.docx` from a `styles.xml` + `document.xml` pair.
    pub(super) fn build_docx_with_styles(styles_xml: &str, document_xml: &str) -> Vec<u8> {
        let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
</Types>"#;
        let dot_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;
        let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#;

        let mut buf: Vec<u8> = Vec::new();
        {
            let mut zip = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o644);
            for (name, body) in [
                ("[Content_Types].xml", content_types),
                ("_rels/.rels", dot_rels),
                ("word/_rels/document.xml.rels", doc_rels),
                ("word/styles.xml", styles_xml),
                ("word/document.xml", document_xml),
            ] {
                zip.start_file(name, opts).unwrap();
                zip.write_all(body.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        buf
    }

    /* ---- Issue #202: paragraph direction through the style cascade ---- */

    /// `RtlBase` sets `<w:bidi/>`; `RtlBody` inherits it via `basedOn`
    /// without restating it. Paragraphs: (0) RtlBody + Latin-first text,
    /// (1) RtlBody + direct `<w:bidi w:val="0"/>`, (2) no style.
    const BIDI_STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:style w:type="paragraph" w:styleId="RtlBase"><w:name w:val="RTL Base"/><w:pPr><w:bidi/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="RtlBody"><w:name w:val="RTL Body"/><w:basedOn w:val="RtlBase"/><w:rPr><w:rtl/></w:rPr></w:style>
</w:styles>"#;
    const BIDI_DOCUMENT_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:pStyle w:val="RtlBody"/></w:pPr><w:r><w:t xml:space="preserve">Word مرحبا</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="RtlBody"/><w:bidi w:val="0"/></w:pPr><w:r><w:t xml:space="preserve">مرحبا Word</w:t></w:r></w:p><w:p><w:r><w:t xml:space="preserve">plain</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#;

    #[test]
    fn style_bidi_resolves_through_the_based_on_chain() {
        let bytes = build_docx_with_styles(BIDI_STYLES_XML, BIDI_DOCUMENT_XML);
        let doc = read_docx(&bytes).expect("read").document;
        let p0 = doc.nth_paragraph(0).unwrap();
        assert_eq!(p0.props.direction, Some(TextDirection::Rtl), "inherited");
        assert_eq!(p0.direct_overrides.direction, None, "not direct");
        let p1 = doc.nth_paragraph(1).unwrap();
        assert_eq!(
            p1.props.direction,
            Some(TextDirection::Ltr),
            "direct off wins"
        );
        assert_eq!(p1.direct_overrides.direction, Some(TextDirection::Ltr));
        assert_eq!(doc.nth_paragraph(2).unwrap().props.direction, None);
    }

    #[test]
    fn style_bidi_in_doc_defaults_resolves() {
        let styles = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:pPrDefault><w:pPr><w:bidi/></w:pPr></w:pPrDefault></w:docDefaults></w:styles>"#;
        let bytes = build_docx_with_styles(styles, BIDI_DOCUMENT_XML);
        let doc = read_docx(&bytes).expect("read").document;
        assert_eq!(
            doc.nth_paragraph(2).unwrap().props.direction,
            Some(TextDirection::Rtl)
        );
        assert_eq!(
            doc.nth_paragraph(1).unwrap().props.direction,
            Some(TextDirection::Ltr)
        );
    }

    /// An edited paragraph that only INHERITS bidi must not gain a direct
    /// `<w:bidi/>`; untouched paragraphs stay byte-identical; a direct
    /// override is still written; the reread resolves the same way.
    #[test]
    fn inherited_bidi_is_not_written_as_direct_formatting() {
        let bytes = build_docx_with_styles(BIDI_STYLES_XML, BIDI_DOCUMENT_XML);
        let archive = read_docx(&bytes).expect("read");
        let edit = |doc: &engine::DocumentTree, idx: u32| {
            doc.insert_text(
                engine::LogicalPos {
                    path: engine::BlockPath::top(idx),
                    offset: 0,
                },
                "X",
            )
        };
        let edited = edit(&edit(&archive.document, 0), 1);
        let untouched = std::str::from_utf8(
            edited
                .nth_paragraph(2)
                .unwrap()
                .source_xml
                .as_deref()
                .unwrap(),
        )
        .unwrap()
        .to_owned();
        let saved = write_docx(&archive, &edited).expect("write");
        let xml = document_xml_of(&saved);
        let p0 = xml
            .split("</w:p>")
            .find(|p| p.contains("XWord"))
            .expect("edited p0");
        assert!(p0.contains("<w:pStyle w:val=\"RtlBody\"/>"), "{p0}");
        assert!(!p0.contains("<w:bidi"), "inherited bidi leaked: {p0}");
        let p1 = xml.split("</w:p>").nth(1).expect("p1");
        /* Issues #199 / #106 — p1's properties are unchanged by the
        edit, so its verified source `<w:pPr>` is reused: the direct
        override keeps its source spelling. */
        assert!(p1.contains("<w:bidi w:val=\"0\"/>"), "{p1}");
        let reread = read_docx(&saved).expect("reread").document;
        let q0 = reread.nth_paragraph(0).unwrap();
        assert_eq!(q0.props.direction, Some(TextDirection::Rtl));
        assert_eq!(q0.direct_overrides.direction, None);
        assert_eq!(
            reread.nth_paragraph(1).unwrap().props.direction,
            Some(TextDirection::Ltr)
        );
        /* The UI save path (`save_docx`, #134) writes against the source
        package, styles.xml included: no inherited bidi either. */
        let ui = document_xml_of(&save_docx(&edited).expect("ui save"));
        let p0 = ui.split("</w:p>").find(|p| p.contains("XWord")).unwrap();
        assert!(!p0.contains("<w:bidi"), "ui save leaked: {p0}");
        /* An engine-authored minimal package carries no styles.xml: the
        resolved direction stays baked — the only place it could survive
        — so the reread still reads RTL. */
        let minimal = build_minimal_docx(&edited).expect("minimal");
        let reread = read_docx(&minimal).expect("reread minimal").document;
        assert_eq!(
            reread.nth_paragraph(0).unwrap().props.direction,
            Some(TextDirection::Rtl)
        );
        /* ModifyStyle regenerates styles.xml on that path: then the
        inherited direction rides the style table again. */
        let mut restyled = edited.clone();
        restyled.styles_dirty = true;
        let xml = document_xml_of(&build_minimal_docx(&restyled).expect("minimal"));
        let p0 = xml.split("</w:p>").find(|p| p.contains("XWord")).unwrap();
        assert!(!p0.contains("<w:bidi"), "{p0}");
        assert!(
            xml.contains(&untouched),
            "untouched paragraph byte-identical"
        );
    }

    #[test]
    fn cascade_resolves_basedon_chain_into_flat_span() {
        let bytes = build_style_cascade_docx();
        let parsed = read_docx(&bytes).expect("read");
        let p = &parsed.document.nth_paragraph(0).unwrap();
        assert_eq!(p.text, "hello cascade");
        /* Issue #29 — style-derived run props are NOT baked into spans;
        the engine folds them at span-materialize time so ModifyStyle
        can re-cascade. A run with zero direct formatting stores no
        span; the cascade lives on the style table. */
        assert!(p.spans.is_empty(), "no direct formatting → no spans");
        assert_eq!(p.style_id.as_deref(), Some("ChildStyle"));
        let run = parsed
            .document
            .resolve_style_run_cascade(p.style_id.as_deref());
        assert_eq!(run.bold, Some(true), "BaseStyle bold");
        assert_eq!(run.italic, Some(true), "ChildStyle italic");
    }

    #[test]
    fn passthrough_keeps_unedited_paragraph_byte_identical() {
        let bytes = build_style_cascade_docx();
        let archive = read_docx(&bytes).expect("read");
        /* Loaded paragraph must be clean, with captured source bytes. */
        let p = &archive.document.nth_paragraph(0).unwrap();
        assert!(!p.dirty, "loaded paragraph must not be dirty");
        let raw = p.source_xml.as_deref().expect("source_xml captured");
        let raw_str = std::str::from_utf8(raw).unwrap();
        assert!(raw_str.starts_with("<w:p>"));
        assert!(raw_str.ends_with("</w:p>"));
        assert!(raw_str.contains("<w:pStyle w:val=\"ChildStyle\"/>"));

        /* Save unedited → document.xml must be byte-identical inside the
        <w:p>...</w:p> region. */
        let saved = write_docx(&archive, &archive.document).expect("write");
        let saved_doc_xml = {
            let mut z = zip::ZipArchive::new(Cursor::new(&saved)).unwrap();
            let mut f = z.by_name("word/document.xml").unwrap();
            let mut s = String::new();
            std::io::Read::read_to_string(&mut f, &mut s).unwrap();
            s
        };
        assert!(
            saved_doc_xml.contains(raw_str),
            "passthrough must re-emit raw <w:p> bytes verbatim"
        );
    }

    /// Issue #21 — ModifyStyle regenerates `word/styles.xml`; the
    /// mutated definition survives save → reopen and re-cascades.
    #[test]
    fn modify_style_round_trips_through_styles_xml() {
        let bytes = build_style_cascade_docx();
        let archive = read_docx(&bytes).expect("read");
        let doc = archive.document.modify_style(
            "BaseStyle",
            None,
            Some(engine::SpanStyle {
                font_size: Some(20.0),
                ..Default::default()
            }),
            None,
            None,
        );
        assert!(doc.styles_dirty);
        let saved = write_docx(&archive, &doc).expect("write");
        let reparsed = read_docx(&saved).expect("re-read");
        let run = reparsed
            .document
            .resolve_style_run_cascade(Some("ChildStyle"));
        assert_eq!(run.bold, Some(true), "BaseStyle bold survives");
        assert_eq!(run.italic, Some(true), "ChildStyle italic survives");
        assert_eq!(
            run.font_size,
            Some(20.0),
            "the ModifyStyle size edit round-trips through styles.xml"
        );
        assert!(!reparsed.document.styles_dirty, "fresh reads start clean");
    }

    #[test]
    fn edit_falls_back_to_serialized_model() {
        let bytes = build_style_cascade_docx();
        let archive = read_docx(&bytes).expect("read");
        /* Mutate the paragraph — engine flips dirty=true, drops source_xml. */
        let edited = archive.document.insert_text(
            engine::LogicalPos {
                path: engine::BlockPath::top(0),
                offset: 5,
            },
            " EDITED",
        );
        let p = &edited.nth_paragraph(0).unwrap();
        assert!(p.dirty, "edit must flip dirty=true");
        assert!(p.source_xml.is_none(), "edit must drop source_xml");

        /* Save → document.xml regenerates with the `<w:pStyle>` reference
        intact and NO style-derived direct rPr (issue #29: the cascade
        stays on styles.xml, exactly like Word writes it). */
        let saved = write_docx(&archive, &edited).expect("write");
        let saved_doc_xml = {
            let mut z = zip::ZipArchive::new(Cursor::new(&saved)).unwrap();
            let mut f = z.by_name("word/document.xml").unwrap();
            let mut s = String::new();
            std::io::Read::read_to_string(&mut f, &mut s).unwrap();
            s
        };
        assert!(saved_doc_xml.contains("hello EDITED cascade"));
        assert!(
            saved_doc_xml.contains("<w:pStyle w:val=\"ChildStyle\"/>"),
            "regenerated paragraph keeps its style reference"
        );
        /* Re-read: styles.xml rode passthrough, the pStyle ref survived,
        so the cascade still resolves bold+italic via the style table —
        higher fidelity than the pre-#29 bake, which collapsed the
        cascade into direct formatting on save. */
        let reparsed = read_docx(&saved).expect("re-read");
        let q = &reparsed.document.nth_paragraph(0).unwrap();
        assert_eq!(q.text, "hello EDITED cascade");
        assert_eq!(q.style_id.as_deref(), Some("ChildStyle"));
        let run = reparsed
            .document
            .resolve_style_run_cascade(q.style_id.as_deref());
        assert_eq!(run.bold, Some(true));
        assert_eq!(run.italic, Some(true));
    }

    /* ---- Phase 4: numbering + list markers ------------------------- */

    /// Minimal `.docx` with `word/numbering.xml` defining one bullet
    /// abstractNum + one two-level decimal/lowerLetter abstractNum, and
    /// `document.xml` interleaving the two list types. Used by the marker
    /// resolver + list-passthrough tests.
    fn build_list_docx() -> Vec<u8> {
        let numbering_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="*"/></w:lvl></w:abstractNum>
<w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl><w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="%1.%2)"/></w:lvl></w:abstractNum>
<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
<w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>
</w:numbering>"#;
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t xml:space="preserve">bullet alpha</w:t></w:r></w:p><w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr></w:pPr><w:r><w:t xml:space="preserve">first ordered</w:t></w:r></w:p><w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="2"/></w:numPr></w:pPr><w:r><w:t xml:space="preserve">nested item</w:t></w:r></w:p><w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr></w:pPr><w:r><w:t xml:space="preserve">second ordered</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#;
        let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
<Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>
</Types>"#;
        let dot_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;
        let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/>
</Relationships>"#;
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut zip = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o644);
            for (name, body) in [
                ("[Content_Types].xml", content_types),
                ("_rels/.rels", dot_rels),
                ("word/_rels/document.xml.rels", doc_rels),
                ("word/numbering.xml", numbering_xml),
                ("word/document.xml", document_xml),
            ] {
                zip.start_file(name, opts).unwrap();
                zip.write_all(body.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        buf
    }

    #[test]
    fn list_paragraphs_get_resolved_markers() {
        let bytes = build_list_docx();
        let parsed = read_docx(&bytes).expect("read");
        let paras: Vec<_> = parsed
            .document
            .blocks
            .iter()
            .filter_map(engine::Block::as_paragraph)
            .collect();
        assert_eq!(paras.len(), 4);
        /* Bullet — literal lvlText. */
        assert_eq!(paras[0].resolved_marker.as_deref(), Some("*"));
        assert_eq!(
            paras[0].list_item,
            Some(engine::ListItem { num_id: 1, ilvl: 0 })
        );
        /* Decimal level 0 — `%1.` ⇒ "1." */
        assert_eq!(paras[1].resolved_marker.as_deref(), Some("1."));
        /* Nested level 1 — `%1.%2)` ⇒ "1.a)" */
        assert_eq!(paras[2].resolved_marker.as_deref(), Some("1.a)"));
        /* Back to level 0 — counter increments to 2; level-1 counter
        resets on next nested visit. */
        assert_eq!(paras[3].resolved_marker.as_deref(), Some("2."));
    }

    #[test]
    fn list_passthrough_keeps_num_pr_byte_identical() {
        let bytes = build_list_docx();
        let archive = read_docx(&bytes).expect("read");
        /* All loaded paragraphs must be clean with captured source bytes. */
        for (i, p) in archive
            .document
            .blocks
            .iter()
            .filter_map(engine::Block::as_paragraph)
            .enumerate()
        {
            assert!(!p.dirty, "para {i} loaded dirty");
            let raw = p.source_xml.as_deref().expect("source_xml captured");
            assert!(std::str::from_utf8(raw).unwrap().contains("<w:numPr>"));
        }
        /* Save unedited — every paragraph's source bytes ride through
        verbatim, so document.xml inside the bytes is byte-stable. */
        let saved = write_docx(&archive, &archive.document).expect("write");
        let saved_doc_xml = {
            let mut z = zip::ZipArchive::new(Cursor::new(&saved)).unwrap();
            let mut f = z.by_name("word/document.xml").unwrap();
            let mut s = String::new();
            std::io::Read::read_to_string(&mut f, &mut s).unwrap();
            s
        };
        let original_doc_xml = {
            let mut z = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
            let mut f = z.by_name("word/document.xml").unwrap();
            let mut s = String::new();
            std::io::Read::read_to_string(&mut f, &mut s).unwrap();
            s
        };
        assert_eq!(
            saved_doc_xml, original_doc_xml,
            "passthrough must keep list document.xml byte-identical"
        );
    }

    /* ---- Phase 5 PR 1: opaque table parse + passthrough ----------- */

    fn build_table_docx() -> Vec<u8> {
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t xml:space="preserve">before</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t xml:space="preserve">A1</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:r><w:t xml:space="preserve">after</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#;
        let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#;
        let dot_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;
        let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
</Relationships>"#;
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut zip = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o644);
            for (name, body) in [
                ("[Content_Types].xml", content_types),
                ("_rels/.rels", dot_rels),
                ("word/_rels/document.xml.rels", doc_rels),
                ("word/document.xml", document_xml),
            ] {
                zip.start_file(name, opts).unwrap();
                zip.write_all(body.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        buf
    }

    #[test]
    fn table_block_carries_parsed_rows_and_source_bytes() {
        let bytes = build_table_docx();
        let parsed = read_docx(&bytes).expect("read");
        let blocks: Vec<_> = parsed.document.blocks.iter().collect();
        assert_eq!(blocks.len(), 3, "two paragraphs + one table block");
        assert!(matches!(blocks[0], engine::Block::Paragraph(_)));
        match &blocks[1] {
            engine::Block::Table(t) => {
                /* Phase 5 PR 2 — rows are now parsed; PR 1's "opaque
                rows" invariant is gone. Source bytes still rides the
                passthrough writer. */
                assert_eq!(t.rows.len(), 1, "1 row in the build_table_docx fixture");
                assert_eq!(t.rows[0].cells.len(), 1);
                assert!(!t.dirty);
                let raw = t.source_xml.as_deref().expect("source_xml captured");
                let raw_str = std::str::from_utf8(raw).unwrap();
                assert!(raw_str.starts_with("<w:tbl"));
                assert!(raw_str.ends_with("</w:tbl>"));
                assert!(raw_str.contains("A1"));
            }
            other => panic!("expected Table, got {other:?}"),
        }
        assert!(matches!(blocks[2], engine::Block::Paragraph(_)));
        /* Paragraph-flat view skips the table. */
        assert_eq!(parsed.document.paragraph_count(), 2);
        assert_eq!(parsed.document.paragraph_text(0), Some("before"));
        assert_eq!(parsed.document.paragraph_text(1), Some("after"));
    }

    #[test]
    fn table_passthrough_keeps_doc_xml_byte_identical() {
        let bytes = build_table_docx();
        let archive = read_docx(&bytes).expect("read");
        let saved = write_docx(&archive, &archive.document).expect("write");
        let original_doc_xml = {
            let mut z = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
            let mut f = z.by_name("word/document.xml").unwrap();
            let mut s = String::new();
            std::io::Read::read_to_string(&mut f, &mut s).unwrap();
            s
        };
        let saved_doc_xml = {
            let mut z = zip::ZipArchive::new(Cursor::new(&saved)).unwrap();
            let mut f = z.by_name("word/document.xml").unwrap();
            let mut s = String::new();
            std::io::Read::read_to_string(&mut f, &mut s).unwrap();
            s
        };
        assert_eq!(
            saved_doc_xml, original_doc_xml,
            "opaque table passthrough must keep document.xml byte-identical"
        );
    }

    #[test]
    fn regenerated_table_round_trips_through_reader() {
        /* Phase 5 PR 3 — synthesise a table via `insert_table`, write,
        re-read, assert structure. `Table.dirty=true + source_xml=None`
        forces the regenerate path. */
        let doc =
            engine::DocumentTree::from_text("hello").insert_table(engine::BlockPath::top(1), 2, 3);
        /* Apply a shading edit to exercise the cell-properties emitter. */
        let doc = doc.set_cell_shading(
            engine::BlockPath::top(1),
            0,
            0,
            Some([0xFF, 0xEB, 0x78, 0xFF]),
        );
        let bytes = build_minimal_docx(&doc).expect("build");
        let parsed = read_docx(&bytes).expect("re-read");
        /* 3 blocks: leading "hello" paragraph, the synthesised table,
        and the trailing empty paragraph `insert_table` now appends to
        give the caret an escape destination + match the OOXML mandate
        of a `<w:p>` after every `<w:tbl>` boundary. */
        assert_eq!(parsed.document.blocks.len(), 3);
        let t = parsed.document.blocks[1].as_table().expect("table");
        assert!(
            matches!(parsed.document.blocks[2], engine::Block::Paragraph(ref p) if p.text.is_empty()),
            "trailing escape paragraph"
        );
        assert_eq!(t.rows.len(), 2);
        assert_eq!(t.rows[0].cells.len(), 3);
        assert_eq!(t.grid.len(), 3);
        assert_eq!(
            t.rows[0].cells[0].props.shading,
            Some([0xFF, 0xEB, 0x78, 0xFF])
        );
    }

    /// Tables epic — a rectangular merge survives the regenerate path:
    /// the writer emits `<w:gridSpan>`/`<w:vMerge>` in Word's collapsed
    /// shape and the reader reproduces the same model.
    #[test]
    fn regenerated_merged_table_round_trips_spans() {
        let doc =
            engine::DocumentTree::from_text("hello").insert_table(engine::BlockPath::top(1), 3, 3);
        let doc = doc.merge_cells(engine::BlockPath::top(1), 0, 0, 1, 1);
        let bytes = build_minimal_docx(&doc).expect("build");
        let parsed = read_docx(&bytes).expect("re-read");
        let t = parsed.document.blocks[1].as_table().expect("table");
        assert_eq!(t.grid.len(), 3, "grid template survives");
        assert_eq!(t.rows[0].cells.len(), 2, "top row collapsed");
        assert_eq!(t.rows[0].cells[0].props.grid_span, 2);
        assert_eq!(
            t.rows[0].cells[0].props.v_merge,
            engine::VMergeRole::Restart
        );
        assert_eq!(t.rows[1].cells.len(), 2, "continuation row collapsed");
        assert_eq!(t.rows[1].cells[0].props.grid_span, 2);
        assert_eq!(
            t.rows[1].cells[0].props.v_merge,
            engine::VMergeRole::Continue
        );
        assert_eq!(t.rows[2].cells.len(), 3, "row below the merge intact");
    }

    #[test]
    fn round_trip_arabic() {
        let doc = DocumentTree::from_text("السلام عليكم ورحمة الله");
        let bytes = build_minimal_docx(&doc).expect("build");
        let parsed = read_docx(&bytes).expect("read");
        assert_eq!(
            parsed.document.paragraph_text(0),
            Some("السلام عليكم ورحمة الله")
        );
    }

    #[test]
    fn round_trip_xml_escapes() {
        let doc = DocumentTree::from_text("<a> & </a>");
        let bytes = build_minimal_docx(&doc).expect("build");
        let parsed = read_docx(&bytes).expect("read");
        assert_eq!(parsed.document.paragraph_text(0), Some("<a> & </a>"));
    }

    /* ---- Phase 9: image .docx round-trip ----------------------------- */

    /// A paragraph with one inline image survives a save → reload cycle:
    /// the EMU extents stay exact, the rel-id resolves through the
    /// regenerated `word/_rels/document.xml.rels`, and the image blob
    /// lands in `word/media/<rel>.png`.
    #[test]
    fn round_trip_inline_image_drawing_and_media() {
        use engine::{ImageBlob, InlineKind, InlineObject};
        let mut doc = DocumentTree::from_text("\u{FFFC}");
        /* Park a fake PNG blob under the relationship id the paragraph's
        InlineObject references. The bytes don't have to BE a valid PNG
        for this round-trip — the writer just stashes them in
        `word/media/rId7.png` and the reader pulls them back. */
        doc.media.insert(
            "rId7".into(),
            ImageBlob {
                content_type: "image/png".into(),
                data: vec![0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a].into(),
            },
        );
        /* Replace the synth paragraph with one that anchors the image
        at offset 0. */
        let para = Paragraph {
            text: "\u{FFFC}".into(),
            spans: Vec::new(),
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: true,
            source_xml: None,
            inline_objects: vec![InlineObject {
                at: 0,
                kind: InlineKind::Image {
                    rel_id: "rId7".into(),
                    width_emu: 1_905_000,
                    height_emu: 1_524_000,
                    media_key: None,
                    framing: Default::default(),
                },
                anchor: None,
                source_xml: None,
                drawing: None,
                look: None,
            }],
            hyperlinks: Vec::new(),
            revisions: Vec::new(),
            fields: Vec::new(),
            style_id: None,
            direct_overrides: engine::ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        };
        let mut blocks = doc.blocks.clone();
        blocks.set(0, Block::Paragraph(para));
        let doc = DocumentTree { blocks, ..doc };
        let bytes = build_minimal_docx(&doc).expect("build");
        let parsed = read_docx(&bytes).expect("read");
        /* Paragraph survives. */
        let p = parsed.document.nth_paragraph(0).expect("paragraph at 0");
        assert_eq!(p.text, "\u{FFFC}");
        assert_eq!(p.inline_objects.len(), 1, "image anchored");
        let obj = &p.inline_objects[0];
        match &obj.kind {
            InlineKind::Image {
                rel_id,
                width_emu,
                height_emu,
                ..
            } => {
                assert_eq!(rel_id, "rId7");
                assert_eq!(*width_emu, 1_905_000);
                assert_eq!(*height_emu, 1_524_000);
            }
            other => panic!("expected Image kind, got {other:?}"),
        }
        /* The reader keys the blob by the path of its part (issue #188). */
        let media = parsed
            .document
            .media
            .get("word/media/image1.png")
            .expect("media blob round-trips");
        assert_eq!(media.content_type, "image/png");
        assert_eq!(
            media.data,
            vec![0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]
        );
    }

    /* ---------------------------------------------------------------
    Issue #69 — `<wp:anchor>` floating pictures.
    --------------------------------------------------------------- */

    fn floating_paragraph(anchor: engine::FloatAnchor) -> Paragraph {
        Paragraph {
            text: "x\u{FFFC}y".into(),
            dirty: true,
            inline_objects: vec![InlineObject {
                at: 1,
                kind: InlineKind::Image {
                    rel_id: "rId7".into(),
                    width_emu: 914_400,
                    height_emu: 457_200,
                    media_key: None,
                    framing: Default::default(),
                },
                anchor: Some(Box::new(anchor)),
                source_xml: None,
                drawing: None,
                look: None,
            }],
            ..Default::default()
        }
    }

    /// An engine-authored float (no verbatim source fragments) writes a
    /// schema-ordered `<wp:anchor>` that the reader lowers back to the same
    /// typed placement; the synthesized wrap / docPr children come back as
    /// the verbatim fragments a second save re-emits unchanged.
    #[test]
    fn floating_image_round_trips_through_build_minimal_docx() {
        let mut doc = DocumentTree::from_text("seed");
        doc.media.insert(
            "rId7".into(),
            engine::ImageBlob {
                content_type: "image/png".into(),
                data: vec![0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a].into(),
            },
        );
        let anchor = engine::FloatAnchor {
            position_h: engine::HPosition {
                relative_from: engine::HRelativeFrom::Page,
                offset: engine::FloatOffset::Emu(457_200),
            },
            position_v: engine::VPosition {
                relative_from: engine::VRelativeFrom::Margin,
                offset: engine::FloatOffset::Emu(-91_440),
            },
            behind_doc: true,
            relative_height: 5,
            wrap: engine::WrapKind::Square,
            dist_left_emu: 114_300,
            ..engine::FloatAnchor::default()
        };
        let mut blocks = doc.blocks.clone();
        blocks.set(0, Block::Paragraph(floating_paragraph(anchor.clone())));
        let doc = DocumentTree { blocks, ..doc };
        let bytes = build_minimal_docx(&doc).expect("build");
        let parsed = read_docx(&bytes).expect("read");
        let p = parsed.document.nth_paragraph(0).expect("paragraph");
        assert_eq!(p.text, "x\u{FFFC}y");
        let obj = &p.inline_objects[0];
        assert_eq!(obj.at, 1);
        let back = obj
            .anchor
            .as_deref()
            .expect("still floating after the round-trip");
        assert_eq!(back.position_h, anchor.position_h);
        assert_eq!(back.position_v, anchor.position_v);
        assert!(back.behind_doc);
        assert_eq!(back.relative_height, 5);
        assert_eq!(back.dist_left_emu, 114_300);
        assert_eq!(back.wrap, engine::WrapKind::Square);
        assert_eq!(
            back.wrap_xml.as_deref(),
            Some(r#"<wp:wrapSquare wrapText="bothSides"/>"#)
        );
        assert_eq!(
            back.doc_pr_xml.as_deref(),
            Some(r#"<wp:docPr id="1" name="Picture"/>"#)
        );
        assert!(back.layout_in_cell && back.allow_overlap && !back.simple_pos && !back.locked);
        /* Media resolves exactly as for an inline picture. */
        assert!(parsed.document.media.contains_key("word/media/image1.png"));
    }

    /// A float read from a Word file regenerates with its verbatim wrap /
    /// docPr fragments and its positioning intact, in `CT_Anchor` order.
    #[test]
    fn anchored_run_regenerates_source_fragments_verbatim_in_schema_order() {
        let wrap = concat!(
            r#"<wp:wrapTight wrapText="bothSides"><wp:wrapPolygon edited="1">"#,
            r#"<wp:start x="0" y="0"/><wp:lineTo x="0" y="21600"/>"#,
            r#"<wp:lineTo x="21600" y="0"/></wp:wrapPolygon></wp:wrapTight>"#,
        );
        let doc_pr = r#"<wp:docPr id="9" name="Picture 9" descr="alt text"/>"#;
        let anchor = engine::FloatAnchor {
            position_h: engine::HPosition {
                relative_from: engine::HRelativeFrom::Margin,
                offset: engine::FloatOffset::Align(engine::FloatAlign::Right),
            },
            position_v: engine::VPosition {
                relative_from: engine::VRelativeFrom::Paragraph,
                offset: engine::FloatOffset::PercentMilli(12_500),
            },
            wrap: engine::WrapKind::Tight,
            wrap_xml: Some(wrap.into()),
            doc_pr_xml: Some(doc_pr.into()),
            ..engine::FloatAnchor::default()
        };
        let para = floating_paragraph(anchor);
        let mut out = String::new();
        emit_styled_runs_with_objects(&para, &mut out, &HashMap::new());
        let order = [
            r#"<w:t xml:space="preserve">x</w:t>"#,
            "<w:r><w:drawing><wp:anchor distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\" simplePos=\"0\" relativeHeight=\"251658240\" behindDoc=\"0\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\">",
            r#"<wp:simplePos x="0" y="0"/>"#,
            r#"<wp:positionH relativeFrom="margin"><wp:align>right</wp:align></wp:positionH>"#,
            r#"<wp:positionV relativeFrom="paragraph"><wp14:pctPosVOffset>12500</wp14:pctPosVOffset></wp:positionV>"#,
            r#"<wp:extent cx="914400" cy="457200"/>"#,
            r#"<wp:effectExtent l="0" t="0" r="0" b="0"/>"#,
            wrap,
            doc_pr,
            "<wp:cNvGraphicFramePr/><a:graphic>",
            r#"<a:blip r:embed="rId7"/>"#,
            "</a:graphic></wp:anchor></w:drawing></w:r>",
            r#"<w:t xml:space="preserve">y</w:t>"#,
        ];
        let mut cursor = 0;
        for needle in order {
            let at = out[cursor..]
                .find(needle)
                .unwrap_or_else(|| panic!("`{needle}` missing or out of order in:\n{out}"));
            cursor += at + needle.len();
        }
        assert!(
            !out.contains("<wp:inline"),
            "a float must never regenerate as an inline picture"
        );
    }

    /// Sprint 9 — full round-trip of the resolved-comment bit through
    /// `word/commentsExtended.xml`. Hand-build a minimal docx that
    /// already carries a comment-with-paraId in `comments.xml` (so the
    /// reader can map `<w15:commentEx paraId>` back to the right
    /// `CommentDef`), open it, flip `resolved`, save, reopen, and
    /// confirm the bit survived. Also verifies that an *un-resolved*
    /// re-save leaves the original `commentsExtended.xml` byte-
    /// identical (the passthrough invariant).
    #[test]
    fn resolved_comment_round_trips_via_extended_part() {
        let para_id = "DEADBEEF";
        let comments_xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
             <w:comments xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
                         xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\">\
               <w:comment w:id=\"1\" w:author=\"Test\" w:date=\"2026-01-01T00:00:00Z\">\
                 <w:p w14:paraId=\"{para_id}\"><w:r><w:t>body</w:t></w:r></w:p>\
               </w:comment>\
             </w:comments>"
        );
        /* Initial extended part marks the comment NOT resolved. After
        we flip it and re-save the writer should regenerate this part. */
        let extended_xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
             <w15:commentsEx xmlns:w15=\"http://schemas.microsoft.com/office/word/2012/wordml\">\
               <w15:commentEx w15:paraId=\"{para_id}\" w15:done=\"0\"/>\
             </w15:commentsEx>"
        );

        let doc = DocumentTree::from_text("body");
        let mut other = empty_package();
        other.push(("word/comments.xml".into(), comments_xml.into_bytes()));
        other.push((
            "word/commentsExtended.xml".into(),
            extended_xml.clone().into_bytes(),
        ));
        let archive = DocxArchive {
            other_entries: other,
            document: doc.clone(),
            document_root_attrs: Vec::new(),
            warnings: Vec::new(),
            part_names: Default::default(),
        };
        let bytes = write_docx(&archive, &doc).expect("initial write");

        /* Re-open: the reader takes resolved = false from the extended
        part. */
        let opened = read_docx(&bytes).expect("read");
        let cdef = opened.document.comment_defs.get(&1).expect("comment def 1");
        assert!(
            !cdef.resolved,
            "comment starts un-resolved (extended part says done=0)"
        );

        /* Flip resolved -> true, save, reopen -> resolved should
        survive. */
        let mut flipped = opened.document.clone();
        if let Some(c) = flipped.comment_defs.get_mut(&1) {
            c.resolved = true;
        }
        let resaved = write_docx(&opened, &flipped).expect("resave");
        let reopened = read_docx(&resaved).expect("re-read");
        let cdef2 = reopened
            .document
            .comment_defs
            .get(&1)
            .expect("comment def 1");
        assert!(cdef2.resolved, "resolved bit survived the .docx round-trip");

        /* Without any resolved comment, the extended part is passed
        through byte-identical (no regeneration). */
        let unflipped = opened.document.clone();
        let untouched = write_docx(&opened, &unflipped).expect("resave without flip");
        let archive_back = read_docx(&untouched).expect("re-read");
        let raw_back = archive_back
            .other_entries
            .iter()
            .find(|(n, _)| n == "word/commentsExtended.xml")
            .map(|(_, b)| b.as_slice())
            .expect("extended part still present");
        assert_eq!(
            raw_back,
            extended_xml.as_bytes(),
            "no resolved → passthrough byte-identical"
        );
    }

    /// L1.2 (#18) — synthesize a fresh `.docx` that holds an engine-
    /// minted comment, mark it resolved, save, reopen. The writer must mint a `w14:paraId`, emit
    /// `commentsExtended.xml`, and splice the matching `<Override>` +
    /// `<Relationship>` rows into `[Content_Types].xml` and
    /// `word/_rels/document.xml.rels` so the round-trip carries the
    /// resolved bit back.
    #[test]
    fn engine_minted_comment_synthesizes_paraid_and_opc() {
        use engine::{BlockPath, LogicalPos};
        let pos = || LogicalPos {
            path: BlockPath::top(0),
            offset: 0,
        };
        let doc = DocumentTree::from_text("hello");
        let (mut doc, comment_id) = doc.insert_comment(
            pos(),
            pos(),
            "needs review".into(),
            "tester".into(),
            "2026-05-26T12:00:00Z".into(),
        );
        /* Mark it resolved. */
        if let Some(c) = doc.comment_defs.get_mut(&comment_id) {
            c.resolved = true;
        }

        let bytes = build_minimal_docx(&doc).expect("build");

        /* The archive carries comments.xml + commentsExtended.xml. */
        let archive = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).expect("zip");
        let names: Vec<String> = archive.file_names().map(|n| n.to_string()).collect();
        assert!(
            names.contains(&"word/comments.xml".to_string()),
            "synthesized comments.xml: {names:?}"
        );
        assert!(
            names.contains(&"word/commentsExtended.xml".to_string()),
            "synthesized commentsExtended.xml: {names:?}"
        );

        /* [Content_Types].xml carries both Overrides. */
        let mut a = archive;
        let ct_raw = {
            let mut f = a.by_name("[Content_Types].xml").expect("content types");
            let mut s = String::new();
            use std::io::Read;
            f.read_to_string(&mut s).expect("read ct");
            s
        };
        assert!(
            ct_raw.contains("PartName=\"/word/comments.xml\""),
            "Content_Types Override for comments.xml missing: {ct_raw}"
        );
        assert!(
            ct_raw.contains("PartName=\"/word/commentsExtended.xml\""),
            "Content_Types Override for commentsExtended.xml missing: {ct_raw}"
        );

        /* word/_rels/document.xml.rels carries both relationships. */
        let rels_raw = {
            let mut f = a.by_name("word/_rels/document.xml.rels").expect("doc rels");
            let mut s = String::new();
            use std::io::Read;
            f.read_to_string(&mut s).expect("read rels");
            s
        };
        assert!(
            rels_raw.contains("Target=\"comments.xml\""),
            "rels missing comments.xml: {rels_raw}"
        );
        assert!(
            rels_raw.contains("Target=\"commentsExtended.xml\""),
            "rels missing commentsExtended.xml: {rels_raw}"
        );

        /* Reopen — the resolved bit survives. */
        let reopened = read_docx(&bytes).expect("re-read");
        let cdef = reopened
            .document
            .comment_defs
            .get(&comment_id)
            .expect("comment def round-tripped");
        assert!(
            cdef.resolved,
            "resolved bit survived round-trip on engine-minted comment"
        );
    }

    /// Issue #27 — a fresh document holding an engine-minted comment
    /// plus a threaded reply must synthesize `comments.xml` +
    /// `commentsExtended.xml` (even though NO comment is resolved —
    /// the thread alone fires the gate) and carry the parent link
    /// across a save → reopen round-trip via `w15:paraIdParent`.
    #[test]
    fn engine_minted_reply_round_trips_thread() {
        use engine::{BlockPath, LogicalPos};
        let pos = |o: u32| LogicalPos {
            path: BlockPath::top(0),
            offset: o,
        };
        let doc = DocumentTree::from_text("hello world");
        let (doc, parent_id) = doc.insert_comment(
            pos(0),
            pos(5),
            "root comment".into(),
            "Alice".into(),
            "2026-07-01T00:00:00Z".into(),
        );
        let (doc, reply_id) = doc
            .reply_to_comment(
                parent_id,
                "reply body".into(),
                "Bob".into(),
                "2026-07-02T00:00:00Z".into(),
            )
            .expect("parent exists");
        assert_ne!(parent_id, reply_id);

        let bytes = build_minimal_docx(&doc).expect("build");

        /* Both comment parts synthesized despite zero resolved bits. */
        let archive = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).expect("zip");
        let names: Vec<String> = archive.file_names().map(|n| n.to_string()).collect();
        assert!(
            names.contains(&"word/comments.xml".to_string()),
            "thread fires the comments.xml synth gate: {names:?}"
        );
        assert!(
            names.contains(&"word/commentsExtended.xml".to_string()),
            "thread fires the commentsExtended.xml synth gate: {names:?}"
        );

        /* Reopen — the thread survives: same ids, parent link intact,
        reply body + author preserved, paraIds minted for both. */
        let reopened = read_docx(&bytes).expect("re-read");
        let defs = &reopened.document.comment_defs;
        assert_eq!(defs.len(), 2, "both defs round-tripped: {defs:?}");
        let parent = defs.get(&parent_id).expect("parent def");
        let reply = defs.get(&reply_id).expect("reply def");
        assert_eq!(parent.parent_id, None, "root stays top-level");
        assert_eq!(
            reply.parent_id,
            Some(parent_id),
            "parent link survived the round-trip: {reply:?}"
        );
        assert_eq!(reply.paragraphs, vec!["reply body".to_string()]);
        assert_eq!(reply.author, "Bob");
        assert!(!reply.resolved);
    }

    /// L1.2 (#18) — invariant guard: when no comment carries the
    /// resolved bit, an existing archive with `comments.xml` already
    /// present must round-trip byte-identical (no Content_Types /
    /// rels mutation). Protects unrelated Word-authored documents
    /// from accidental rewriting on every save.
    #[test]
    fn untouched_doc_with_comments_stays_byte_identical() {
        let comments_xml = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
            <w:comments xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
                        xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\">\
              <w:comment w:id=\"1\" w:author=\"Alice\" w:date=\"2026-01-01T00:00:00Z\">\
                <w:p w14:paraId=\"AAAA0001\"><w:r><w:t>old</w:t></w:r></w:p>\
              </w:comment>\
            </w:comments>";

        let doc = DocumentTree::from_text("body");
        let (original_ct, original_rels) = (CONTENT_TYPES_XML, EMPTY_RELS_XML);
        let mut other = empty_package();
        other.push(("word/comments.xml".into(), comments_xml.as_bytes().to_vec()));
        let archive = DocxArchive {
            other_entries: other,
            document: doc.clone(),
            document_root_attrs: Vec::new(),
            warnings: Vec::new(),
            part_names: Default::default(),
        };

        let bytes = write_docx(&archive, &doc).expect("resave");
        let archive_back = read_docx(&bytes).expect("re-read");

        let raw_comments = archive_back
            .other_entries
            .iter()
            .find(|(n, _)| n == "word/comments.xml")
            .map(|(_, b)| b.as_slice())
            .expect("comments.xml still present");
        assert_eq!(
            raw_comments,
            comments_xml.as_bytes(),
            "comments.xml passthrough byte-identical"
        );

        let raw_ct = archive_back
            .other_entries
            .iter()
            .find(|(n, _)| n == "[Content_Types].xml")
            .map(|(_, b)| b.clone())
            .expect("content types present");
        assert_eq!(
            String::from_utf8(raw_ct).expect("utf-8"),
            original_ct,
            "Content_Types passthrough byte-identical"
        );

        let raw_rels = archive_back
            .other_entries
            .iter()
            .find(|(n, _)| n == "word/_rels/document.xml.rels")
            .map(|(_, b)| b.clone())
            .expect("rels present");
        assert_eq!(
            String::from_utf8(raw_rels).expect("utf-8"),
            original_rels,
            "rels passthrough byte-identical"
        );
    }

    /// Sprint 12 (#11) — `Paragraph.style_id` survives a full `.docx`
    /// round-trip: writer emits `<w:pStyle w:val="...">` as the first
    /// `<w:pPr>` child; reader recovers it from `<w:pStyle>` back
    /// onto the new `Paragraph.style_id` field.
    #[test]
    fn paragraph_style_id_round_trips_via_p_style() {
        let para = Paragraph {
            text: "styled paragraph".into(),
            spans: Vec::new(),
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: true, // force regenerate (skip source_xml passthrough)
            source_xml: None,
            inline_objects: Vec::new(),
            hyperlinks: Vec::new(),
            revisions: Vec::new(),
            fields: Vec::new(),
            style_id: Some("Heading1".into()),
            direct_overrides: ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        };
        let doc = DocumentTree::from_rich_paragraphs([para]);
        let bytes = build_minimal_docx(&doc).expect("build");
        /* Inspect the regenerated `document.xml` so the assertion is
        wire-shape-aware. */
        let archive = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).expect("zip");
        let raw = {
            let mut a = archive;
            let mut f = a.by_name("word/document.xml").expect("doc.xml");
            let mut s = String::new();
            use std::io::Read;
            f.read_to_string(&mut s).expect("read doc.xml");
            s
        };
        assert!(
            raw.contains("<w:pStyle w:val=\"Heading1\"/>"),
            "writer must emit <w:pStyle>: {raw}"
        );
        let reread = read_docx(&bytes).expect("re-read");
        let p = reread.document.nth_paragraph(0).expect("paragraph 0");
        assert_eq!(p.style_id.as_deref(), Some("Heading1"));
        assert_eq!(p.text, "styled paragraph");
    }

    /* ================================================================
    Issues #70/#72/#74/#43 — Stage 4: settings patcher, fldSimple,
    part-local rels, referenced-only planning, tables in parts.
    ================================================================ */

    #[test]
    fn patch_settings_even_odd_covers_every_variant() {
        /* Issue #354 — the patch is relative to what the SOURCE part
        reads as: `None` = keep the bytes. */
        let even_odd = |on: bool| engine::DocumentSettings {
            even_and_odd_headers: on,
            ..engine::DocumentSettings::default()
        };
        let patch = |xml: &str, on: bool| {
            let none = engine::NoteProps::default();
            settings_patch::patch_settings_xml(xml.as_bytes(), &even_odd(on), [&none; 2], [&[]; 2])
                .map(|b| String::from_utf8(b).unwrap())
        };
        /* Bare element removal. */
        let xml = r#"<w:settings xmlns:w="x"><w:zoom w:percent="130"/><w:evenAndOddHeaders/><w:proofState/></w:settings>"#;
        let off = patch(xml, false).expect("removed");
        assert_eq!(
            off,
            r#"<w:settings xmlns:w="x"><w:zoom w:percent="130"/><w:proofState/></w:settings>"#
        );
        assert_eq!(patch(xml, true), None, "unchanged: bytes kept");

        /* Design review M2 — the `w:val` variants a literal-match
        remove silently missed (reading back as ON). */
        for (variant, reads_on) in [
            (r#"<w:evenAndOddHeaders w:val="1"/>"#, true),
            (r#"<w:evenAndOddHeaders w:val="true"/>"#, true),
            (r#"<w:evenAndOddHeaders w:val="0"/>"#, false),
            (r#"<w:evenAndOddHeaders></w:evenAndOddHeaders>"#, true),
        ] {
            let xml = format!(r#"<w:settings xmlns:w="x">{variant}<w:zoom/></w:settings>"#);
            let flipped = patch(&xml, !reads_on).expect("changed");
            if reads_on {
                assert!(!flipped.contains("evenAndOddHeaders"), "variant {variant}");
            } else {
                /* Enabling an off spelling leaves the bare toggle only. */
                assert_eq!(flipped.matches("evenAndOddHeaders").count(), 1);
                assert!(flipped.contains("<w:evenAndOddHeaders/>"));
            }
            assert!(flipped.contains("w:zoom"));
            assert_eq!(patch(&xml, reads_on), None, "variant {variant} unchanged");
        }

        /* Absent + enabling → inserted at its schema rank (after zoom). */
        let xml = r#"<w:settings xmlns:w="x"><w:zoom/></w:settings>"#;
        let on = patch(xml, true).expect("inserted");
        assert_eq!(
            on,
            r#"<w:settings xmlns:w="x"><w:zoom/><w:evenAndOddHeaders/></w:settings>"#
        );
        /* Absent + disabling → byte-identical no-op. */
        assert_eq!(patch(xml, false), None);
    }

    #[test]
    fn settings_toggle_round_trips_preserving_siblings() {
        let archive = archive_with_imported_header();
        /* Give the archive a settings.xml with an unmodeled sibling. */
        let mut archive = archive;
        archive.other_entries.push((
            "word/settings.xml".into(),
            br#"<?xml version="1.0"?><w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:zoom w:percent="130"/></w:settings>"#.to_vec(),
        ));
        let toggled = archive.document.with_even_odd_headers(true);
        let saved = write_docx(&archive, &toggled).expect("write");
        let reopened = read_docx(&saved).expect("reread");
        assert!(
            reopened.document.settings.even_and_odd_headers,
            "toggle survives the round trip"
        );
        let settings_after = reopened
            .other_entries
            .iter()
            .find(|(n, _)| n == "word/settings.xml")
            .expect("settings part present");
        let text = std::str::from_utf8(&settings_after.1).unwrap();
        assert!(
            text.contains("w:zoom"),
            "unmodeled sibling survives the in-place patch"
        );

        /* And OFF again — element removed, sibling still intact. */
        let toggled_off = reopened.document.with_even_odd_headers(false);
        let saved2 = write_docx(&reopened, &toggled_off).expect("write 2");
        let reopened2 = read_docx(&saved2).expect("reread 2");
        assert!(!reopened2.document.settings.even_and_odd_headers);
        let text2 = std::str::from_utf8(
            &reopened2
                .other_entries
                .iter()
                .find(|(n, _)| n == "word/settings.xml")
                .unwrap()
                .1,
        )
        .unwrap()
        .to_string();
        assert!(!text2.contains("evenAndOddHeaders"));
        assert!(text2.contains("w:zoom"));
    }

    #[test]
    fn settings_synthesized_with_rels_when_absent() {
        /* A fresh engine document has no settings.xml at all; enabling
        even/odd must synthesize part + Override + Relationship
        (design review M2 — without the rel the part is unreachable). */
        let doc = DocumentTree::from_text("body").with_even_odd_headers(true);
        let bytes = build_minimal_docx(&doc).expect("build");
        let reopened = read_docx(&bytes).expect("reread");
        assert!(reopened.document.settings.even_and_odd_headers);
        let rels = reopened
            .other_entries
            .iter()
            .find(|(n, _)| n == "word/_rels/document.xml.rels")
            .expect("rels part");
        let rels_text = std::str::from_utf8(&rels.1).unwrap();
        assert!(
            rels_text.contains("relationships/settings"),
            "settings Relationship row present: {rels_text}"
        );
        let ct = reopened
            .other_entries
            .iter()
            .find(|(n, _)| n == "[Content_Types].xml")
            .expect("content types");
        assert!(
            std::str::from_utf8(&ct.1)
                .unwrap()
                .contains("/word/settings.xml"),
            "settings Override present"
        );
    }

    #[test]
    fn fld_simple_parses_into_a_field_overlay() {
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:body>
<w:p><w:r><w:t xml:space="preserve">Page </w:t></w:r><w:fldSimple w:instr=" PAGE \* MERGEFORMAT "><w:r><w:t>3</w:t></w:r></w:fldSimple></w:p>
<w:sectPr/>
</w:body>
</w:document>"#;
        let style_table = crate::parts::styles::StyleTable::default();
        let resolver = crate::style_resolver::StyleResolver::new(&style_table);
        let tree = crate::parts::document::parse_document_xml(document_xml.as_bytes(), &resolver)
            .expect("parse");
        let p = tree.blocks[0].as_paragraph().expect("paragraph");
        assert_eq!(p.text, "Page 3");
        assert_eq!(p.fields.len(), 1, "fldSimple produced a Field overlay");
        assert_eq!(p.fields[0].keyword(), "PAGE");
        assert_eq!((p.fields[0].start, p.fields[0].end), (5, 6));
    }

    #[test]
    fn header_hyperlink_resolves_via_part_rels_and_survives_an_edit() {
        /* Fixture: header with a hyperlink whose r:id lives in the
        PART's own rels file. */
        let document_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<w:body>
<w:p><w:r><w:t xml:space="preserve">body</w:t></w:r></w:p>
<w:sectPr><w:headerReference w:type="default" r:id="rId7"/></w:sectPr>
</w:body>
</w:document>"#;
        let header_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:p><w:hyperlink r:id="rIdL1"><w:r><w:t xml:space="preserve">visit us</w:t></w:r></w:hyperlink></w:p></w:hdr>"#;
        let header_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rIdL1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com/" TargetMode="External"/>
</Relationships>"#;
        let rels_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId7" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/>
</Relationships>"#;
        let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
<Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/>
</Types>"#;
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut zip = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o644);
            for (name, body) in [
                ("[Content_Types].xml", content_types),
                ("_rels/.rels", DOT_RELS_XML),
                ("word/_rels/document.xml.rels", rels_xml),
                ("word/_rels/header1.xml.rels", header_rels),
                ("word/header1.xml", header_xml),
                ("word/document.xml", document_xml),
            ] {
                zip.start_file(name, opts).unwrap();
                zip.write_all(body.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        let archive = read_docx(&buf).expect("read fixture");
        let hp = archive.document.headers["rId7"][0]
            .as_paragraph()
            .expect("paragraph");
        assert_eq!(hp.hyperlinks.len(), 1, "part-local rel resolved");
        assert_eq!(hp.hyperlinks[0].target, "https://example.com/");

        /* Edit the part (dirty paragraph carrying the hyperlink) —
        the writer must keep the link an `<w:hyperlink r:id>` backed
        by the part's rels file, not degrade it to plain text. */
        let edited_para = Paragraph {
            text: "visit us now".into(),
            hyperlinks: vec![engine::Hyperlink {
                start: 0,
                end: 8,
                target: "https://example.com/".into(),
                ..Default::default()
            }],
            dirty: true,
            ..Default::default()
        };
        let edited = archive
            .document
            .with_updated_header_part("rId7", vec![Block::Paragraph(edited_para)]);
        let saved = write_docx(&archive, &edited).expect("write");
        let reopened = read_docx(&saved).expect("reread");
        let hp2 = reopened.document.headers["rId7"][0]
            .as_paragraph()
            .expect("paragraph");
        assert_eq!(
            hp2.hyperlinks.first().map(|h| h.target.as_str()),
            Some("https://example.com/"),
            "hyperlink survives the part regeneration round trip"
        );
    }

    #[test]
    fn unreferenced_dirty_part_is_not_written() {
        /* Issue #70 — a relinked-away engine part stays in the tree
        (undo safety) but must not become an orphan archive entry. */
        let doc = DocumentTree::from_text("body").with_updated_header_part(
            "ngeHf9",
            vec![Block::Paragraph(Paragraph {
                text: "orphan".into(),
                ..Default::default()
            })],
        );
        /* NO set_section_hf_ref_at — the part is unreferenced. */
        let bytes = build_minimal_docx(&doc).expect("build");
        let reopened = read_docx(&bytes).expect("reread");
        assert!(
            reopened.document.headers.is_empty(),
            "no header part written for an unreferenced rid"
        );
        assert!(
            !reopened
                .other_entries
                .iter()
                .any(|(n, _)| n.starts_with("word/header")),
            "no orphan header entry in the archive"
        );
    }

    #[test]
    fn table_in_header_round_trips() {
        /* Issue #72 — a table inside an engine-authored header part
        survives write → reopen with its cell text. */
        let mut cell = engine::default_table_cell();
        cell.blocks = vec![Block::Paragraph(Paragraph {
            text: "letterhead".into(),
            ..Default::default()
        })];
        let table = engine::Table {
            rows: vec![engine::TableRow {
                cells: vec![cell],
                ..Default::default()
            }]
            .into(),
            dirty: true,
            ..Default::default()
        };
        let doc = DocumentTree::from_text("body")
            .with_updated_header_part("ngeHf1", vec![Block::Table(table)])
            .set_section_hf_default_ref_at(
                engine::LogicalPos::new(engine::BlockPath::top(0), 0),
                true,
                "ngeHf1",
            );
        let bytes = build_minimal_docx(&doc).expect("build");
        let reopened = read_docx(&bytes).expect("reread");
        let part = &reopened.document.headers["ngeHf1"];
        let engine::Block::Table(t) = &part[0] else {
            panic!("expected the table to survive; got a paragraph");
        };
        let cell_text = t.rows[0].cells[0].blocks[0]
            .as_paragraph()
            .map(|p| p.text.as_str());
        assert_eq!(cell_text, Some("letterhead"));
    }

    #[test]
    fn bulleted_list_in_header_round_trips_with_marker() {
        /* Issue #72 acceptance — a bulleted header paragraph survives
        save → reopen WITH its resolved marker (the reader's marker
        pass historically ran before parts were even parsed, so band
        bullets rendered markerless forever). */
        let mut doc = DocumentTree::from_text("body");
        let num_id = doc
            .numbering_mut()
            .start_new_list(engine::numbering::ListSynthesisKind::Bullet);
        let doc = doc
            .with_updated_header_part(
                "ngeHf1",
                vec![Block::Paragraph(Paragraph {
                    text: "first bullet".into(),
                    list_item: Some(engine::ListItem { num_id, ilvl: 0 }),
                    dirty: true,
                    ..Default::default()
                })],
            )
            .set_section_hf_default_ref_at(
                engine::LogicalPos::new(engine::BlockPath::top(0), 0),
                true,
                "ngeHf1",
            );
        let bytes = build_minimal_docx(&doc).expect("build");
        let reopened = read_docx(&bytes).expect("reread");
        let hp = reopened.document.headers["ngeHf1"][0]
            .as_paragraph()
            .expect("paragraph");
        assert_eq!(hp.text, "first bullet");
        assert!(
            hp.list_item.is_some(),
            "numPr round-tripped on the part paragraph"
        );
        assert!(
            hp.resolved_marker.is_some(),
            "the reader's part-marker pass resolved the bullet glyph"
        );
    }

    /* ---------------- Issue #83 — text boxes ---------------- */

    pub(super) const TB_DOC: &str = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" "#,
        r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" "#,
        r#"xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" "#,
        r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" "#,
        r#"xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" "#,
        r#"xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" "#,
        r#"xmlns:v="urn:schemas-microsoft-com:vml" "#,
        r#"xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" mc:Ignorable="w14"><w:body>"#,
        r#"<w:p w14:paraId="0A0A0A0A"><w:r><w:t xml:space="preserve">before </w:t></w:r>"#,
        r#"<w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing>"#,
        r#"<wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="0" relativeHeight="3" "#,
        r#"behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/>"#,
        r#"<wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>"#,
        r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>"#,
        r#"<wp:extent cx="1270000" cy="635000"/><wp:effectExtent l="0" t="0" r="0" b="0"/>"#,
        r#"<wp:wrapSquare wrapText="bothSides"/><wp:docPr id="7" name="Text Box 7"/>"#,
        r#"<wp:cNvGraphicFramePr/><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">"#,
        r#"<wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr>"#,
        r#"<wps:txbx><w:txbxContent><w:p w14:paraId="0B0B0B0B"><w:r><w:t>boxed</w:t></w:r></w:p>"#,
        r#"<w:p w14:paraId="0C0C0C0C"><w:r><w:t>kept</w:t></w:r></w:p></w:txbxContent></wps:txbx>"#,
        r#"<wps:bodyPr rot="0" vert="horz"/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice>"#,
        r#"<mc:Fallback><w:pict><v:shape style="width:100pt;height:50pt"><v:textbox>"#,
        r#"<w:txbxContent><w:p><w:r><w:t>boxed</w:t></w:r></w:p><w:p><w:r><w:t>kept</w:t></w:r></w:p></w:txbxContent>"#,
        r#"</v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent></w:r>"#,
        r#"<w:r><w:t xml:space="preserve"> after</w:t></w:r></w:p>"#,
        r#"<w:p><w:r><w:t>tail</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#,
    );

    pub(super) fn document_xml_of(bytes: &[u8]) -> String {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut f = z.by_name("word/document.xml").unwrap();
        let mut s = String::new();
        std::io::Read::read_to_string(&mut f, &mut s).unwrap();
        s
    }

    fn body_of(xml: &str) -> &str {
        let s = xml.find("<w:body>").expect("body") + "<w:body>".len();
        let e = xml.rfind("</w:body>").expect("body end");
        &xml[s..e]
    }

    fn source_body() -> &'static str {
        body_of(TB_DOC)
    }

    #[test]
    fn untouched_text_box_rides_the_passthrough_byte_identical() {
        let parsed = read_docx_from_parts(&[("word/document.xml", TB_DOC)]);
        let bytes = write_docx(&parsed, &parsed.document).expect("write");
        let xml = document_xml_of(&bytes);
        assert_eq!(body_of(&xml), source_body());
        crate::opc::archive::check_document_xml_well_formed(&bytes).expect("well-formed");
    }

    #[test]
    fn edited_text_box_story_splices_choice_and_fallback_only() {
        let parsed = read_docx_from_parts(&[("word/document.xml", TB_DOC)]);
        let doc = &parsed.document;
        let host = engine::BlockPath::top(0);
        let at = doc
            .paragraph_at_path(&host)
            .and_then(|p| p.inline_objects.first())
            .map(|o| o.at)
            .expect("text box anchor");
        let story = doc.text_box_at(&host, at).expect("story");
        let mut body = story.body.clone();
        if let Some(Block::Paragraph(p)) = body.first_mut() {
            p.text = "boxed!".into();
            p.dirty = true;
            p.source_xml = None;
        }
        let edited = doc.with_updated_text_box(&host, at, body);
        let bytes = write_docx(&parsed, &edited).expect("write");
        crate::opc::archive::check_document_xml_well_formed(&bytes).expect("well-formed");
        let xml = document_xml_of(&bytes);
        let out = body_of(&xml);
        /* The host paragraph stays on its passthrough bytes around the
        container (paraId, the surrounding runs) … */
        assert!(out.starts_with(
            r#"<w:p w14:paraId="0A0A0A0A"><w:r><w:t xml:space="preserve">before </w:t></w:r>"#
        ));
        assert!(out.contains(r#"<w:r><w:t xml:space="preserve"> after</w:t></w:r></w:p><w:p><w:r><w:t>tail</w:t></w:r></w:p>"#));
        /* … the unedited story paragraph keeps ITS bytes, in both the
        choice and the VML fallback … */
        assert_eq!(
            out.matches(r#"<w:p w14:paraId="0C0C0C0C"><w:r><w:t>kept</w:t></w:r></w:p>"#)
                .count(),
            2
        );
        /* … and the edit lands in both copies. */
        assert_eq!(out.matches("boxed!").count(), 2, "{out}");
        /* Bounded drift: the delta is the regenerated edited paragraph
        (twice), nothing else. */
        let delta = out.len() as i64 - source_body().len() as i64;
        assert!(delta.abs() < 400, "delta {delta}: {out}");
        /* Re-read: the edit is in the model. */
        let back = read_docx_from_parts(&[("word/document.xml", xml.as_str())]);
        let story = back
            .document
            .text_box_at(&host, at)
            .expect("story after round-trip");
        let first = story.body[0].as_paragraph().expect("p");
        assert_eq!(first.text, "boxed!");
    }

    #[test]
    fn engine_authored_text_box_round_trips_through_build_minimal_docx() {
        let doc = DocumentTree::from_text("seed text");
        let (doc, host, at) = doc.insert_text_box_at(
            engine::LogicalPos {
                path: engine::BlockPath::top(0),
                offset: 4,
            },
            1_828_800,
            914_400,
        );
        let mut body = doc.text_box_at(&host, at).expect("story").body.clone();
        if let Some(Block::Paragraph(p)) = body.first_mut() {
            p.text = "fresh box".into();
            p.dirty = true;
        }
        let doc = doc.with_updated_text_box(&host, at, body);
        let bytes = build_minimal_docx(&doc).expect("build");
        crate::opc::archive::check_document_xml_well_formed(&bytes).expect("well-formed");
        let xml = document_xml_of(&bytes);
        assert!(xml.contains("xmlns:wps="), "wps bound on the root: {xml}");
        let parsed = read_docx(&bytes).expect("read");
        let p = parsed.document.nth_paragraph(0).expect("paragraph");
        assert_eq!(p.text, "seed\u{FFFC} text");
        let obj = &p.inline_objects[0];
        let a = obj.anchor.as_deref().expect("floating");
        assert_eq!(a.wrap, engine::WrapKind::Square);
        let InlineKind::TextBox {
            width_emu,
            height_emu,
            story,
        } = &obj.kind
        else {
            panic!("expected a text box");
        };
        assert_eq!((*width_emu, *height_emu), (1_828_800, 914_400));
        assert_eq!(
            story.body[0].as_paragraph().map(|p| p.text.as_str()),
            Some("fresh box")
        );
        assert_eq!(story.fill, Some([255, 255, 255, 255]));
        assert_eq!(story.outline.map(|o| o.width_emu), Some(9_525));
    }

    /// Issue #81 — the `document.xml` part of a written package.
    fn written_document_xml(bytes: &[u8]) -> String {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
        let mut f = zip.by_name("word/document.xml").expect("document.xml");
        let mut s = String::new();
        std::io::Read::read_to_string(&mut f, &mut s).expect("utf-8");
        s
    }

    /// Issue #81 — Word's TOC shape: `begin` + instruction + `separate`
    /// in the first entry paragraph, entries wrapped in
    /// `<w:hyperlink w:anchor>` with a nested `PAGEREF` field over the
    /// number, the `end` in a trailing paragraph; `_Toc*` bookmarks on
    /// the headings; right dot-leader tab stops.
    const WORD_TOC_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:body>
<w:p><w:pPr><w:pStyle w:val="TOC1"/><w:tabs><w:tab w:val="right" w:leader="dot" w:pos="9350"/></w:tabs></w:pPr><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> TOC \o "1-3" \h \z \u </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:hyperlink w:anchor="_Toc111" w:history="1"><w:r><w:t>Alpha</w:t></w:r><w:r><w:tab/></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGEREF _Toc111 \h </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:hyperlink></w:p>
<w:p><w:pPr><w:pStyle w:val="TOC2"/><w:tabs><w:tab w:val="right" w:leader="dot" w:pos="9350"/></w:tabs></w:pPr><w:hyperlink w:anchor="_Toc222" w:history="1"><w:r><w:t>Beta</w:t></w:r><w:r><w:tab/></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGEREF _Toc222 \h </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>2</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:hyperlink></w:p>
<w:p><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:bookmarkStart w:id="0" w:name="_Toc111"/><w:r><w:t>Alpha</w:t></w:r><w:bookmarkEnd w:id="0"/></w:p>
<w:p><w:pPr><w:pStyle w:val="Heading2"/><w:outlineLvl w:val="1"/></w:pPr><w:bookmarkStart w:id="1" w:name="_Toc222"/><w:r><w:t>Beta</w:t></w:r><w:bookmarkEnd w:id="1"/></w:p>
<w:sectPr/>
</w:body>
</w:document>"#;

    #[test]
    fn word_toc_reads_as_a_multi_paragraph_field_and_passes_through_untouched() {
        let parsed = read_docx_from_parts(&[("word/document.xml", WORD_TOC_XML)]);
        let doc = &parsed.document;
        let p0 = doc.nth_paragraph(0).unwrap();
        assert_eq!(p0.text, "Alpha\t1");
        let head = p0
            .fields
            .iter()
            .find(|f| f.span == Some(engine::FieldSpan::Head))
            .expect("Head on the first entry");
        assert_eq!(head.instruction, "TOC \\o \"1-3\" \\h \\z \\u");
        assert_eq!(head.start, 0);
        assert!(matches!(head.typed(), engine::TypedField::Toc { .. }));
        /* Nested PAGEREF stays a local field over the number. */
        let pr = p0.fields.iter().find(|f| f.is_local()).unwrap();
        assert_eq!(pr.instruction, "PAGEREF _Toc111 \\h");
        assert_eq!((pr.start, pr.end), (6, 7));
        assert_eq!(p0.hyperlinks[0].target, "#_Toc111");
        assert_eq!(p0.props.tab_stops[0].leader, engine::TabLeader::Dot);
        assert_eq!(p0.props.tab_stops[0].kind, engine::TabKind::Right);
        /* The end fldChar sits alone in the third paragraph. */
        let p2 = doc.nth_paragraph(2).unwrap();
        assert_eq!(p2.text, "");
        assert_eq!(p2.fields.len(), 1);
        assert_eq!(p2.fields[0].span, Some(engine::FieldSpan::Tail));
        let regions = doc.toc_regions();
        assert_eq!(regions.len(), 1);
        assert_eq!((regions[0].first, regions[0].last), (0, 2));
        /* Bookmarks + the direct outline level on the headings. */
        let h2 = doc.nth_paragraph(4).unwrap();
        assert_eq!(
            h2.bookmarks,
            vec![engine::Bookmark {
                name: "_Toc222".into(),
                id: Some(1)
            }]
        );
        assert_eq!(h2.direct_overrides.outline_level, Some(1));
        /* Untouched: byte-identical document body. */
        let bytes = write_docx(&parsed, doc).expect("write");
        let xml = written_document_xml(&bytes);
        for p in WORD_TOC_XML.split("<w:p>").skip(1) {
            let para = format!("<w:p>{}", &p[..p.find("</w:p>").unwrap() + 6]);
            assert!(xml.contains(&para), "passthrough paragraph drifted: {para}");
        }
    }

    #[test]
    fn regenerated_toc_writes_word_shape_and_reads_back_identically() {
        let parsed = read_docx_from_parts(&[("word/document.xml", WORD_TOC_XML)]);
        /* Rename a heading, then regenerate with fresh page numbers. */
        let doc = parsed
            .document
            .insert_text(engine::LogicalPos::new(engine::BlockPath::top(4), 4), "Two");
        let (doc, changed) = doc.regenerate_tocs(&|at| Some((at.paragraph + 3).to_string()));
        assert!(changed);
        let entries: Vec<String> = (0..2)
            .map(|i| doc.nth_paragraph(i).unwrap().text.clone())
            .collect();
        assert_eq!(entries, vec!["Alpha\t3", "BetaTwo\t4"]);
        let bytes = write_docx(&parsed, &doc).expect("write");
        let xml = written_document_xml(&bytes);
        /* Word's shape: begin before the first hyperlink, end after the
        last one's close; internal anchors; leader tabs. */
        let begin = xml.find("w:fldCharType=\"begin\"").unwrap();
        let first_link = xml.find("<w:hyperlink w:anchor=\"_Toc111\"").unwrap();
        assert!(
            begin < first_link,
            "TOC begin precedes the first entry link"
        );
        assert!(xml.contains("<w:tab w:val=\"right\" w:leader=\"dot\""));
        assert!(xml.contains("PAGEREF _Toc222 \\h"));
        let last_link_close = xml.rfind("</w:hyperlink>").unwrap();
        let last_end = xml.rfind("w:fldCharType=\"end\"").unwrap();
        assert!(last_end > last_link_close, "TOC end follows the last link");
        crate::opc::archive::check_document_xml_well_formed(&bytes).expect("well-formed");
        /* Re-read: the same TOC region and entries. Issue #696 — Word's
        closing paragraph (the `end` alone at its start) is not result:
        F9 keeps it, so the region still ends there. */
        let again = read_docx(&bytes).expect("re-read");
        let d2 = &again.document;
        let regions = d2.toc_regions();
        assert_eq!(regions.len(), 1);
        assert_eq!((regions[0].first, regions[0].last), (0, 2));
        assert_eq!(d2.nth_paragraph(2).unwrap().text, "");
        assert!(regions[0].tail_kept);
        assert_eq!(d2.nth_paragraph(0).unwrap().text, "Alpha\t3");
        assert_eq!(d2.nth_paragraph(1).unwrap().text, "BetaTwo\t4");
        assert_eq!(
            d2.nth_paragraph(1).unwrap().hyperlinks[0].target,
            "#_Toc222"
        );
        /* A second regeneration with the same numbers is a no-op. */
        let (_, changed) = d2.regenerate_tocs(&|at| Some((at.paragraph + 3).to_string()));
        assert!(!changed, "a read-back regenerated TOC is already current");
    }

    /// Issue #696 — Word's TOC after the empty closing paragraph was
    /// deleted: the `end` opens the first heading's paragraph. A user
    /// bookmark (`_Ref5`, a REF target) sits inside the old result. F9 +
    /// save keeps the heading paragraph whole (style, bookmark, text), the
    /// bold lead text before the TOC, and the user bookmark; the saved
    /// file reads back as the same live TOC.
    const WORD_TOC_END_ON_HEADING_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:body>
<w:p><w:pPr><w:pStyle w:val="TOC1"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Lead </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> TOC \o "1-3" \h \z \u </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:hyperlink w:anchor="_Toc111" w:history="1"><w:r><w:t>Old</w:t></w:r><w:r><w:tab/></w:r><w:r><w:t>9</w:t></w:r></w:hyperlink></w:p>
<w:p><w:pPr><w:pStyle w:val="TOC2"/></w:pPr><w:bookmarkStart w:id="5" w:name="_Ref5"/><w:r><w:t>Stale</w:t></w:r><w:bookmarkEnd w:id="5"/></w:p>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:fldChar w:fldCharType="end"/></w:r><w:bookmarkStart w:id="0" w:name="_Toc111"/><w:r><w:t>Alpha</w:t></w:r><w:bookmarkEnd w:id="0"/></w:p>
<w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Beta</w:t></w:r></w:p>
<w:sectPr/>
</w:body>
</w:document>"#;

    #[test]
    fn regenerated_toc_keeps_the_heading_holding_the_end_and_inner_bookmarks_issue_696() {
        let parsed = read_docx_from_parts(&[("word/document.xml", WORD_TOC_END_ON_HEADING_XML)]);
        let doc = &parsed.document;
        let r = &doc.toc_regions()[0];
        assert_eq!((r.first, r.last, r.tail_kept), (0, 2, true));
        let (doc, changed) = doc.regenerate_tocs(&|at| Some((at.paragraph + 1).to_string()));
        assert!(changed);
        let texts: Vec<String> = (0..doc.blocks.len() as u32)
            .map(|i| doc.nth_paragraph(i).unwrap().text.clone())
            .collect();
        assert_eq!(texts, vec!["Lead Alpha\t1", "Beta\t2", "Alpha", "Beta"]);
        let bytes = write_docx(&parsed, &doc).expect("write");
        crate::opc::archive::check_document_xml_well_formed(&bytes).expect("well-formed");
        let xml = written_document_xml(&bytes);
        /* The heading paragraph is written whole, as read. */
        assert!(
            xml.contains(r#"<w:pStyle w:val="Heading1"/></w:pPr><w:r><w:fldChar w:fldCharType="end"/></w:r><w:bookmarkStart w:id="0" w:name="_Toc111"/><w:r><w:t>Alpha</w:t></w:r><w:bookmarkEnd w:id="0"/></w:p>"#),
            "{xml}"
        );
        /* The user bookmark from inside the old result survives, both ends. */
        assert!(
            xml.contains(r#"<w:bookmarkStart w:id="5" w:name="_Ref5"/>"#),
            "{xml}"
        );
        assert!(xml.contains(r#"<w:bookmarkEnd w:id="5"/>"#), "{xml}");
        assert!(!xml.contains("Stale"));
        /* The lead text keeps its bold run before the field's begin. */
        let lead = xml
            .find(r#"<w:t xml:space="preserve">Lead </w:t>"#)
            .expect("lead");
        let begin = xml.find(r#"w:fldCharType="begin""#).expect("begin");
        assert!(lead < begin);
        assert!(xml[..lead].rfind("<w:b/>").is_some());
        /* Reads back as the same live TOC, already current. */
        let again = read_docx(&bytes).expect("re-read");
        let d2 = &again.document;
        let r = &d2.toc_regions()[0];
        assert_eq!((r.first, r.last, r.tail_kept), (0, 2, true));
        assert_eq!(
            d2.nth_paragraph(2).unwrap().style_id.as_deref(),
            Some("Heading1")
        );
        let (_, again_changed) = d2.regenerate_tocs(&|at| Some((at.paragraph + 1).to_string()));
        assert!(!again_changed, "the saved TOC is current");
    }

    #[test]
    fn engine_inserted_toc_stamps_bookmarks_and_round_trips() {
        let mut doc = DocumentTree::from_paragraphs(["Intro".to_string(), "Body".to_string()]);
        let mut h = doc.nth_paragraph(0).unwrap().clone();
        h.style_id = Some("Heading1".into());
        doc.blocks[0] = Block::Paragraph(h);
        let (doc, _) = doc
            .insert_toc_at(
                &engine::LogicalPos::new(engine::BlockPath::top(0), 0),
                &engine::TocSwitches::default(),
            )
            .unwrap();
        let (doc, _) = doc.regenerate_tocs(&|_| Some("1".into()));
        let bytes = build_minimal_docx(&doc).expect("build");
        crate::opc::archive::check_document_xml_well_formed(&bytes).expect("well-formed");
        let xml = written_document_xml(&bytes);
        assert!(xml.contains("<w:bookmarkStart"));
        assert!(xml.contains("<w:bookmarkEnd"));
        let back = read_docx(&bytes).expect("re-read");
        let heading = back.document.nth_paragraph(1).unwrap();
        assert_eq!(heading.text, "Intro");
        assert_eq!(heading.bookmarks.len(), 1);
        let entry = back.document.nth_paragraph(0).unwrap();
        assert_eq!(entry.text, "Intro\t1");
        assert_eq!(
            entry.hyperlinks[0].target,
            format!("#{}", heading.bookmarks[0].name)
        );
        assert_eq!(back.document.toc_regions().len(), 1);
    }

    /* ===================================================================
    Issues #119 / #120 / #112 — body-level passthrough, drawing objects,
    the document envelope.
    =================================================================== */

    /// A Word-shaped root: `xmlns:w` is NOT first, foreign prefixes and
    /// `mc:Ignorable` ride along, exactly as Word writes it.
    const WORD_ROOT: &str = concat!(
        r#"<w:document xmlns:wpc="http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas" "#,
        r#"xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" "#,
        r#"xmlns:o="urn:schemas-microsoft-com:office:office" "#,
        r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" "#,
        r#"xmlns:v="urn:schemas-microsoft-com:vml" "#,
        r#"xmlns:wp14="http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing" "#,
        r#"xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" "#,
        r#"xmlns:w10="urn:schemas-microsoft-com:office:word" "#,
        r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" "#,
        r#"xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" "#,
        r#"xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" "#,
        r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" "#,
        r#"xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" "#,
        r#"mc:Ignorable="w14 wp14">"#,
    );

    /// Word's trailing sectPr: rsids, `w:gutter`, `<w:cols w:space>` and
    /// `<w:docGrid>` — none of which the typed model carries.
    const WORD_SECT_PR: &str = concat!(
        r#"<w:sectPr w:rsidR="00B44B3E" w:rsidSect="00E64C2A">"#,
        r#"<w:pgSz w:w="11906" w:h="16838"/>"#,
        r#"<w:pgMar w:top="1417" w:right="1417" w:bottom="1134" w:left="1417" w:header="708" w:footer="708" w:gutter="0"/>"#,
        r#"<w:cols w:space="708"/><w:docGrid w:linePitch="360"/></w:sectPr>"#,
    );

    fn word_document(body: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n{WORD_ROOT}\r\n<w:body>{body}{WORD_SECT_PR}</w:body>\r\n</w:document>\r\n"
        )
    }

    /// Every #120 / #112 construct at once; a zero-edit resave must
    /// reproduce the part byte for byte.
    const BODY_LEVEL_CONSTRUCTS: &str = concat!(
        r#"<w:p w:rsidR="00A1" w14:paraId="1F2E3D4C"><w:r><w:t>intro</w:t></w:r></w:p>"#,
        "\r\n  ",
        r#"<w:bookmarkStart w:id="0" w:name="_GoBack"/>"#,
        r#"<w:sdt><w:sdtPr><w:alias w:val="Block"/><w:id w:val="-2035718510"/>"#,
        r#"<w:rPr><w:b/></w:rPr><w:text w:multiLine="1"/></w:sdtPr><w:sdtEndPr><w:rPr><w:i/></w:rPr></w:sdtEndPr><w:sdtContent>"#,
        r#"<w:p><w:r><w:t xml:space="preserve">first inside</w:t></w:r></w:p>"#,
        r#"<w:sdt><w:sdtPr/><w:sdtContent/></w:sdt>"#,
        r#"<w:p><w:r><w:t xml:space="preserve">second inside</w:t></w:r></w:p>"#,
        r#"<w:sdt><w:sdtPr><w:tag w:val="nested"/></w:sdtPr><w:sdtContent>"#,
        r#"<w:p><w:r><w:t xml:space="preserve">nested inside</w:t></w:r></w:p>"#,
        r#"</w:sdtContent></w:sdt>"#,
        r#"</w:sdtContent></w:sdt>"#,
        r#"<w:bookmarkEnd w:id="0"/>"#,
        r#"<w:p w:rsidR="009B100C" w:rsidRDefault="009B100C" w:rsidP="00A54197"/>"#,
        r#"<w:proofErr w:type="spellStart"/>"#,
        r#"<w:sdt><w:sdtPr><w:tag w:val="table"/></w:sdtPr><w:sdtContent>"#,
        r#"<w:tbl><w:tblGrid><w:gridCol w:w="2400"/></w:tblGrid><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl>"#,
        r#"</w:sdtContent></w:sdt>"#,
        r#"<w:p><w:r><w:t>after</w:t></w:r></w:p>"#,
        r#"<w:commentRangeEnd w:id="3"/>"#,
        "\r\n  ",
    );

    fn document_xml_bytes(docx: &[u8]) -> Vec<u8> {
        let mut zip = zip::ZipArchive::new(Cursor::new(docx)).expect("zip");
        let mut part = zip.by_name(DOC_XML).expect("document.xml");
        let mut out = Vec::new();
        std::io::Read::read_to_end(&mut part, &mut out).expect("read");
        out
    }

    #[test]
    fn zero_edit_resave_is_byte_identical_for_body_level_constructs() {
        let xml = word_document(BODY_LEVEL_CONSTRUCTS);
        let parsed = read_docx(&zip_minimal_docx(&xml, None)).expect("read");
        let texts: Vec<&str> = parsed
            .document
            .blocks
            .iter()
            .filter_map(Block::as_paragraph)
            .map(|p| p.text.as_str())
            .collect();
        assert_eq!(
            texts,
            [
                "intro",
                "first inside",
                "second inside",
                "nested inside",
                "",
                "after"
            ],
            "the sdt content is body content; the self-closing <w:p/> is a block"
        );
        assert!(parsed.document.document_envelope.is_captured());
        let resaved = write_docx(&parsed, &parsed.document).expect("write");
        crate::check_document_xml_well_formed(&resaved).expect("well-formed");
        assert_eq!(
            String::from_utf8(document_xml_bytes(&resaved)).unwrap(),
            xml,
            "zero-edit resave must be byte-identical"
        );
        /* And it survives a second read → write. */
        let again = read_docx(&resaved).expect("re-read");
        let twice = write_docx(&again, &again.document).expect("write again");
        assert_eq!(document_xml_bytes(&twice), xml.as_bytes());
    }

    /// Editing a paragraph INSIDE the content control regenerates that
    /// paragraph only: the envelope, the markers, the prolog / root / tail
    /// and every other block are the source bytes.
    #[test]
    fn edit_inside_a_content_control_keeps_its_envelope() {
        let xml = word_document(BODY_LEVEL_CONSTRUCTS);
        let parsed = read_docx(&zip_minimal_docx(&xml, None)).expect("read");
        let pos = engine::LogicalPos {
            path: engine::BlockPath::top(1),
            offset: "first".len() as u32,
        };
        let edited = parsed.document.insert_text(pos, "+X");
        let bytes = write_docx(&parsed, &edited).expect("write");
        crate::check_document_xml_well_formed(&bytes).expect("well-formed");
        let out = String::from_utf8(document_xml_bytes(&bytes)).unwrap();
        let expected = xml.replacen("first inside", "first+X inside", 1);
        assert_eq!(out, expected, "only the edited paragraph's text changes");
        let back = read_docx(&bytes).expect("re-read");
        assert_eq!(
            back.document.paragraph_text(1),
            Some("first+X inside"),
            "the edit persisted inside the control"
        );
    }

    /// Splitting / merging / deleting the control's inner paragraphs
    /// never breaks the envelope's well-formedness, and the envelope
    /// keeps wrapping the surviving content.
    #[test]
    fn content_control_envelope_survives_split_merge_and_delete() {
        let xml = word_document(BODY_LEVEL_CONSTRUCTS);
        let parsed = read_docx(&zip_minimal_docx(&xml, None)).expect("read");
        let doc = &parsed.document;
        let p1 = doc.nth_paragraph(1).unwrap().clone();
        let p2 = doc.nth_paragraph(2).unwrap().clone();

        /* Split the first inner paragraph: opener stays on the left half. */
        let (l, r) = p1.split_at(5);
        let mut split = doc.clone();
        split.blocks.set(1, Block::Paragraph(l));
        split.blocks.insert(2, Block::Paragraph(r));
        let bytes = write_docx(&parsed, &split).expect("write split");
        crate::check_document_xml_well_formed(&bytes).expect("split well-formed");
        let out = String::from_utf8(document_xml_bytes(&bytes)).unwrap();
        let open_at = out.find("<w:sdt><w:sdtPr><w:alias").expect("opener");
        let first_at = out.find("first").expect("first half");
        let close_at = out
            .rfind("</w:sdtContent></w:sdt><w:bookmarkEnd")
            .expect("closer");
        assert!(open_at < first_at && first_at < close_at);
        assert_eq!(out.matches("<w:sdtContent>").count(), 3);
        assert_eq!(out.matches("</w:sdtContent>").count(), 3);
        let back = read_docx(&bytes).expect("re-read split");
        assert_eq!(back.document.paragraph_text(1), Some("first"));
        assert_eq!(back.document.paragraph_text(2), Some(" inside"));

        /* Merge the first two inner paragraphs: head's opener + tail's
        (empty) closer, the nested control's closer unaffected. */
        let mut merged = doc.clone();
        merged.blocks.set(1, Block::Paragraph(p1.concat(&p2)));
        merged.blocks.remove(2);
        let bytes = write_docx(&parsed, &merged).expect("write merged");
        crate::check_document_xml_well_formed(&bytes).expect("merge well-formed");
        let out = String::from_utf8(document_xml_bytes(&bytes)).unwrap();
        /* Issues #199 / #106 — each half keeps its source run, so the
        merged text spans two `<w:r>`; the reread joins it. */
        assert_eq!(
            read_docx(&bytes)
                .expect("re-read merged")
                .document
                .paragraph_text(1),
            Some("first insidesecond inside")
        );
        assert_eq!(out.matches("<w:sdt>").count(), 4, "{out}");
        assert_eq!(out.matches("</w:sdt>").count(), 4);

        /* Delete the FIRST inner paragraph outright: the opener is gone,
        so the orphaned closer is skipped and the file stays well-formed
        (the control degrades, the content does not). */
        let mut deleted = doc.clone();
        deleted.blocks.remove(1);
        let bytes = write_docx(&parsed, &deleted).expect("write deleted");
        crate::check_document_xml_well_formed(&bytes).expect("delete well-formed");
        let out = String::from_utf8(document_xml_bytes(&bytes)).unwrap();
        assert!(
            !out.contains("<w:alias"),
            "the outer control's opener went with its paragraph"
        );
        assert_eq!(
            out.matches("<w:sdt>").count(),
            out.matches("</w:sdt>").count()
        );
        assert!(out.contains("second inside") && out.contains("nested inside"));
    }

    /// Issue #119 — a text box (`mc:AlternateContent`), a VML horizontal
    /// rule (`w:pict`) and an OLE object (`w:object`) in an EDITED
    /// paragraph are re-emitted byte-for-byte; the paragraph regenerates
    /// around them.
    #[test]
    fn drawing_objects_survive_an_edit_in_their_paragraph() {
        let text_box = concat!(
            r#"<mc:AlternateContent><mc:Choice Requires="wps"><w:drawing>"#,
            r#"<wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="1828800" cy="914400"/>"#,
            r#"<wp:effectExtent l="0" t="0" r="0" b="0"/><wp:docPr id="1" name="Text Box 1"/>"#,
            r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">"#,
            r#"<wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1828800" cy="914400"/></a:xfrm>"#,
            r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr>"#,
            r#"<wps:txbx><w:txbxContent><w:p><w:r><w:t>in the box</w:t></w:r></w:p></w:txbxContent></wps:txbx>"#,
            r#"<wps:bodyPr rot="0"/></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></mc:Choice>"#,
            r##"<mc:Fallback><w:pict><v:shape id="Text Box 1" o:spid="_x0000_s1026" type="#_x0000_t202" style="width:144pt;height:1in">"##,
            r#"<v:textbox><w:txbxContent><w:p><w:r><w:t>in the box</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback>"#,
            r#"</mc:AlternateContent>"#,
        );
        let rule = r##"<w:pict><v:rect id="_x0000_i1025" style="width:0;height:1.5pt" o:hralign="center" o:hrstd="t" o:hr="t" fillcolor="#a0a0a0" stroked="f"/></w:pict>"##;
        let ole = r##"<w:object w:dxaOrig="1440" w:dyaOrig="720"><v:shape id="_x0000_i1027" type="#_x0000_t75" style="width:72pt;height:36pt" o:ole=""><v:imagedata r:id="rId9" o:title=""/></v:shape><o:OLEObject Type="Embed" ProgID="Package" ShapeID="_x0000_i1027" DrawAspect="Content" ObjectID="_1234" r:id="rId10"/></w:object>"##;
        let body = format!(
            concat!(
                r#"<w:p><w:r><w:t xml:space="preserve">a </w:t></w:r><w:r>{text_box}</w:r>"#,
                r#"<w:r><w:rPr><w:noProof/></w:rPr>{rule}</w:r><w:r>{ole}</w:r>"#,
                r#"<w:r><w:t xml:space="preserve"> z</w:t></w:r></w:p>"#,
            ),
            text_box = text_box,
            rule = rule,
            ole = ole
        );
        let xml = word_document(&body);
        let parsed = read_docx(&zip_minimal_docx(&xml, None)).expect("read");
        let p = parsed.document.nth_paragraph(0).unwrap();
        assert_eq!(p.text, "a \u{FFFC}\u{FFFC}\u{FFFC} z");
        assert_eq!(p.inline_objects.len(), 3);
        let kinds: Vec<(String, i64, i64)> = p
            .inline_objects
            .iter()
            .map(|o| match &o.kind {
                InlineKind::Image {
                    rel_id,
                    width_emu,
                    height_emu,
                    ..
                } => (rel_id.clone(), *width_emu, *height_emu),
                /* Issue #83 — the text box is a story; its container
                rides the story, not the object. */
                InlineKind::TextBox {
                    width_emu,
                    height_emu,
                    story,
                } => {
                    assert!(
                        story
                            .source_xml
                            .as_deref()
                            .is_some_and(|s| s.starts_with("<mc:AlternateContent"))
                    );
                    ("<textbox>".into(), *width_emu, *height_emu)
                }
                /* Issue #860 — as wide as its text line. */
                InlineKind::HorizontalLine(l) => {
                    assert_eq!(l.width, engine::horizontal_line::HorizontalLineWidth::Full);
                    ("<line>".into(), 0, l.height_emu)
                }
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            kinds,
            [
                ("<textbox>".into(), 1_828_800, 914_400),
                ("<line>".into(), 0, 19_050),
                ("rId9".into(), 914_400, 457_200)
            ]
        );
        assert!(p.inline_objects[1..].iter().all(|o| o.source_xml.is_some()));

        /* Zero-edit: byte-identical (passthrough). */
        let resaved = write_docx(&parsed, &parsed.document).expect("write");
        assert_eq!(document_xml_bytes(&resaved), xml.as_bytes());

        /* Edit the paragraph: regenerated around the three preserved
        objects, byte-exact — the run rPr (`<w:noProof/>`) included. */
        let pos = engine::LogicalPos {
            path: engine::BlockPath::top(0),
            offset: 1,
        };
        let edited = parsed.document.insert_text(pos, "bc");
        let bytes = write_docx(&parsed, &edited).expect("write edited");
        crate::check_document_xml_well_formed(&bytes).expect("well-formed");
        let out = String::from_utf8(document_xml_bytes(&bytes)).unwrap();
        assert_eq!(out, xml.replacen("a </w:t>", "abc </w:t>", 1));
        let back = read_docx(&bytes).expect("re-read");
        assert_eq!(
            back.document.nth_paragraph(0).unwrap().inline_objects.len(),
            3
        );
    }

    /// Issue #119 — a picture's source element is verbatim (docPr name /
    /// descr, `<a:extLst>` kept). Issue #191 — a resize changes only the
    /// extents in those bytes (it used to regenerate the picture from the
    /// typed fields, dropping its alternative text); a picture whose
    /// element cannot be patched still regenerates, around its own
    /// `<wp:docPr>` (issue #896).
    #[test]
    fn a_resized_picture_keeps_its_source_but_the_extents() {
        let drawing = concat!(
            r#"<w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0" wp14:anchorId="1A2B3C4D">"#,
            r#"<wp:extent cx="914400" cy="457200"/><wp:effectExtent l="0" t="0" r="0" b="0"/>"#,
            r#"<wp:docPr id="3" name="Picture 3" descr="alt text that must survive"/>"#,
            r#"<wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect="1"/></wp:cNvGraphicFramePr>"#,
            r#"<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic>"#,
            r#"<pic:nvPicPr><pic:cNvPr id="3" name="photo.png"/><pic:cNvPicPr/></pic:nvPicPr>"#,
            r#"<pic:blipFill><a:blip r:embed="rId5"><a:extLst><a:ext uri="{28A0092B-C50C-407E-A947-70E740481C1C}"/></a:extLst></a:blip>"#,
            r#"<a:stretch><a:fillRect/></a:stretch></pic:blipFill>"#,
            r#"<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="457200"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr>"#,
            r#"</pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing>"#,
        );
        let body = format!(
            r#"<w:p><w:r><w:t xml:space="preserve">pic </w:t></w:r><w:r><w:rPr><w:noProof/></w:rPr>{drawing}</w:r><w:r><w:t xml:space="preserve"> end</w:t></w:r></w:p>"#
        );
        let xml = word_document(&body);
        let parsed = read_docx(&zip_minimal_docx(&xml, None)).expect("read");
        let pos = engine::LogicalPos {
            path: engine::BlockPath::top(0),
            offset: 0,
        };
        let edited = parsed.document.insert_text(pos, "A ");
        let bytes = write_docx(&parsed, &edited).expect("write edited");
        crate::check_document_xml_well_formed(&bytes).expect("well-formed");
        let out = String::from_utf8(document_xml_bytes(&bytes)).unwrap();
        assert_eq!(out, xml.replacen("pic </w:t>", "A pic </w:t>", 1));

        /* Resize → the same bytes with the new extent. */
        let mut resized = parsed.document.clone();
        let mut p = resized.nth_paragraph(0).unwrap().clone();
        if let InlineKind::Image { width_emu, .. } = &mut p.inline_objects[0].kind {
            *width_emu = 1_828_800;
        }
        p.dirty = true;
        p.source_xml = None;
        resized.blocks.set(0, Block::Paragraph(p));
        let bytes = write_docx(&parsed, &resized).expect("write resized");
        crate::check_document_xml_well_formed(&bytes).expect("well-formed");
        let out = String::from_utf8(document_xml_bytes(&bytes)).unwrap();
        assert_eq!(
            out,
            xml.replace(r#"cx="914400" cy="457200""#, r#"cx="1828800" cy="457200""#)
        );
        /* Issue #853 — a turn is patched like a size (`drawing_patch_tests`).
        A washout no byte of the source spells has nothing to patch:
        regenerated, typed fields. */
        let mut turned = resized.clone();
        let mut p = turned.nth_paragraph(0).unwrap().clone();
        if let InlineKind::Image { framing, .. } = &mut p.inline_objects[0].kind {
            (framing.rotation, framing.washout) = (5_400_000, true);
        }
        turned.blocks.set(0, Block::Paragraph(p));
        let bytes = write_docx(&parsed, &turned).expect("write turned");
        crate::check_document_xml_well_formed(&bytes).expect("well-formed");
        let out = String::from_utf8(document_xml_bytes(&bytes)).unwrap();
        assert!(
            out.contains(r#"<w:r><w:rPr><w:noProof/></w:rPr><w:drawing>"#)
                && out.contains(r#"<wp:extent cx="1828800" cy="457200"/>"#)
                && out.contains(r#"<wp:effectExtent l="0" t="0" r="0" b="0"/>"#)
                && out.contains(r#"<a:xfrm rot="5400000">"#),
            "{out}"
        );
        /* Issue #896 — also then it says what it said about itself. */
        assert!(
            out.contains(
                r#"<wp:docPr id="3" name="Picture 3" descr="alt text that must survive"/>"#
            ),
            "{out}"
        );
        assert!(!out.contains("28A0092B"), "{out}");
    }

    /// Issue #112 — the trailing `<w:sectPr>` is the source's bytes; issue
    /// #102 — a page setup change writes what changed into them.
    #[test]
    fn section_source_is_verbatim_but_for_what_page_setup_changes() {
        let xml = word_document(r#"<w:p><w:r><w:t>x</w:t></w:r></w:p>"#);
        let parsed = read_docx(&zip_minimal_docx(&xml, None)).expect("read");
        assert_eq!(
            parsed.document.body_section.source_xml.as_deref(),
            Some(WORD_SECT_PR.as_bytes())
        );
        let mut landscape = parsed.document.clone();
        landscape.body_section.geometry.width = 842.0;
        landscape.body_section.geometry.height = 595.0;
        let bytes = write_docx(&parsed, &landscape).expect("write");
        crate::check_document_xml_well_formed(&bytes).expect("well-formed");
        let out = String::from_utf8(document_xml_bytes(&bytes)).unwrap();
        assert!(
            out.contains(r#"<w:pgSz w:w="16840" w:h="11900" w:orient="landscape"/>"#),
            "{out}"
        );
        assert!(out.contains("<w:docGrid"), "the line grid stays: {out}");
        assert!(out.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<w:document xmlns:wpc="));
        assert!(out.ends_with("</w:sectPr></w:body>\r\n</w:document>\r\n"));
    }

    /// Issue #825 — a page setup change writes the section anew with the
    /// page number format it had, whichever it was (one the reader had no
    /// variant for read as decimal, and the save dropped it).
    #[test]
    fn a_regenerated_section_keeps_its_page_number_format() {
        let first = || engine::LogicalPos::new(engine::BlockPath::top(0), 0);
        for format in engine::PageNumFormat::ALL {
            let token = format.token();
            let body = format!(
                r#"<w:p><w:pPr><w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgNumType w:fmt="{token}" w:start="3"/></w:sectPr></w:pPr><w:r><w:t>x</w:t></w:r></w:p><w:p/>"#
            );
            let bytes = crate::test_fixtures::docx_with_body(&body);
            let parsed = read_docx(&bytes).expect("read");
            let read = parsed.document.section_for_block(0).page_num;
            assert_eq!((read.format, read.start), (*format, Some(3)));
            let turned = parsed.document.set_section_orientation_at(first(), true);
            let saved = write_docx(&parsed, &turned).expect("write");
            let section = read_docx(&saved)
                .expect("re-read")
                .document
                .section_for_block(0);
            assert!(section.geometry.width > section.geometry.height);
            assert_eq!(section.page_num, read, "{token}");
        }
    }

    /// Issue #120 — a cell-level `<w:sdt>` and a self-closing cell `<w:p/>`
    /// survive a table regeneration.
    #[test]
    fn cell_level_envelope_and_self_closing_paragraph_survive_a_cell_edit() {
        let body = concat!(
            r#"<w:tbl><w:tblGrid><w:gridCol w:w="2400"/><w:gridCol w:w="2400"/></w:tblGrid><w:tr>"#,
            r#"<w:tc><w:sdt><w:sdtPr><w:tag w:val="cell"/></w:sdtPr><w:sdtContent>"#,
            r#"<w:p><w:r><w:t xml:space="preserve">cell</w:t></w:r></w:p></w:sdtContent></w:sdt></w:tc>"#,
            r#"<w:tc><w:p w:rsidR="00AA"/></w:tc>"#,
            r#"</w:tr></w:tbl><w:p><w:r><w:t>tail</w:t></w:r></w:p>"#,
        );
        let xml = word_document(body);
        let parsed = read_docx(&zip_minimal_docx(&xml, None)).expect("read");
        let t = parsed.document.blocks[0].as_table().unwrap();
        assert_eq!(t.rows[0].cells[0].blocks.len(), 1);
        assert_eq!(
            t.rows[0].cells[1].blocks.len(),
            1,
            "the <w:p/> cell has its paragraph"
        );
        let resaved = write_docx(&parsed, &parsed.document).expect("write");
        assert_eq!(document_xml_bytes(&resaved), xml.as_bytes());

        let pos = engine::LogicalPos {
            path: engine::BlockPath::top(0)
                .push(engine::PathStep::Cell { row: 0, col: 0 })
                .push(engine::PathStep::Block(0)),
            offset: 4,
        };
        let edited = parsed.document.insert_text(pos, "!");
        let bytes = write_docx(&parsed, &edited).expect("write edited");
        crate::check_document_xml_well_formed(&bytes).expect("well-formed");
        let out = String::from_utf8(document_xml_bytes(&bytes)).unwrap();
        assert!(
            out.contains(r#"<w:tc><w:sdt><w:sdtPr><w:tag w:val="cell"/></w:sdtPr><w:sdtContent><w:p><w:r><w:t xml:space="preserve">cell!</w:t></w:r></w:p></w:sdtContent></w:sdt></w:tc>"#),
            "{out}"
        );
        assert!(
            out.contains(r#"<w:tc><w:p w:rsidR="00AA"/></w:tc>"#),
            "{out}"
        );
        let back = read_docx(&bytes).expect("re-read");
        let t = back.document.blocks[0].as_table().unwrap();
        assert_eq!(
            t.rows[0].cells[0].blocks[0].as_paragraph().unwrap().text,
            "cell!"
        );
    }

    /// Issue #112 — the live editor's save path (`build_minimal_docx`, no
    /// archive) re-emits the envelope too.
    #[test]
    fn ui_save_path_keeps_the_document_envelope() {
        let xml = word_document(BODY_LEVEL_CONSTRUCTS);
        let parsed = read_docx(&zip_minimal_docx(&xml, None)).expect("read");
        let bytes = build_minimal_docx(&parsed.document).expect("UI save");
        crate::check_document_xml_well_formed(&bytes).expect("well-formed");
        assert_eq!(document_xml_bytes(&bytes), xml.as_bytes());
        /* A fresh document still gets the stock synthesized header. */
        let fresh = build_minimal_docx(&DocumentTree::from_text("x")).expect("fresh");
        let out = String::from_utf8(document_xml_bytes(&fresh)).unwrap();
        assert!(out.starts_with(DOC_XML_HEADER));
        assert!(out.ends_with(&format!("{A4_SECT_PR}</w:body></w:document>")));
    }

    /// A root that never declared the DrawingML prefixes gets them added
    /// when a picture is pasted in — never an unbound prefix.
    #[test]
    fn missing_root_bindings_are_patched_in_for_regenerated_content() {
        let xml = concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
            r#"<w:body><w:p><w:r><w:t>plain</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#,
        );
        let parsed = read_docx(&zip_minimal_docx(xml, None)).expect("read");
        let doc = parsed.document.insert_inline_image_at(
            engine::LogicalPos {
                path: engine::BlockPath::top(0),
                offset: 5,
            },
            engine::ImageBlob {
                content_type: "image/png".into(),
                data: vec![0x89, b'P', b'N', b'G'].into(),
            },
            914_400,
            457_200,
        );
        let bytes = write_docx(&parsed, &doc).expect("write");
        crate::check_document_xml_well_formed(&bytes)
            .expect("patched root binds the picture prefixes");
        let out = String::from_utf8(document_xml_bytes(&bytes)).unwrap();
        assert!(
            out.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<w:document xmlns:w=")
        );
        assert!(
            out.contains(" xmlns:wp=\"") && out.contains(" xmlns:pic=\""),
            "{out}"
        );
    }

    /* ========================== issues #199 / #106 — source markup ==== */

    /// docDefaults carry spacing, so a writer that baked resolved
    /// properties would add a direct `<w:spacing>` to every regenerated
    /// paragraph.
    const MARKUP_STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:pPrDefault><w:pPr><w:spacing w:after="200" w:line="276" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults></w:styles>"#;

    /// A Word-shaped paragraph: `w14:paraId` / rsids on `<w:p>`, run
    /// rsids on runs whose formatting is equal (they coalesce into one
    /// span on read), bare `<w:t>`, `<w:proofErr>` around a word, an
    /// underline carrying an unread `w:color`, a tab inside a text run, a
    /// trailing `_GoBack` bookmark; then a self-closing paragraph and a
    /// run led by `<w:lastRenderedPageBreak/>`.
    const MARKUP_P0: &str = r#"<w:p w14:paraId="1A2B3C4D" w14:textId="77777777" w:rsidR="00A1B2C3" w:rsidRDefault="00A1B2C3" w:rsidP="00D4E5F6"><w:pPr><w:ind w:left="720"/></w:pPr><w:r w:rsidRPr="00112233"><w:t xml:space="preserve">Hello </w:t></w:r><w:proofErr w:type="spellStart"/><w:r w:rsidR="00445566"><w:t>wrold</w:t></w:r><w:proofErr w:type="spellEnd"/><w:r w:rsidR="00445566"><w:rPr><w:u w:val="single" w:color="FF0000"/></w:rPr><w:t xml:space="preserve"> underlined</w:t></w:r><w:r w:rsidR="00778899"><w:tab/><w:t>tabbed</w:t></w:r><w:bookmarkStart w:id="0" w:name="_GoBack"/><w:bookmarkEnd w:id="0"/></w:p>"#;
    const MARKUP_P1: &str = r#"<w:p w:rsidR="00A1B2C3" w:rsidRDefault="00A1B2C3"/>"#;
    const MARKUP_P2: &str = r#"<w:p w:rsidR="00A1B2C3" w:rsidRDefault="00A1B2C3"><w:r><w:lastRenderedPageBreak/><w:t>Second page</w:t></w:r></w:p>"#;

    fn markup_document() -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="w14"><w:body>{MARKUP_P0}{MARKUP_P1}{MARKUP_P2}<w:sectPr/></w:body></w:document>"#
        )
    }

    fn markup_archive() -> (String, DocxArchive) {
        let xml = markup_document();
        let archive =
            read_docx(&build_docx_with_styles(MARKUP_STYLES_XML, &xml)).expect("read markup");
        (xml, archive)
    }

    fn at(block: u32, offset: usize) -> engine::LogicalPos {
        engine::LogicalPos {
            path: engine::BlockPath::top(block),
            offset: offset as u32,
        }
    }

    /// Issue #199 — an insertion inside a Word-authored paragraph
    /// regenerates it as exactly source + the inserted bytes: paragraph
    /// and run attributes, bare `<w:t>`, `<w:proofErr>`, the run split
    /// that formatting alone cannot see, the tab inside its run, the
    /// trailing bookmark and the verified `<w:pPr>` all survive.
    #[test]
    fn edited_word_paragraph_is_source_plus_insert() {
        let (xml, archive) = markup_archive();
        let p0 = archive.document.nth_paragraph(0).unwrap();
        let m = p0.source_markup.as_deref().expect("markup captured");
        assert_eq!(m.attrs.len(), 5, "{:?}", m.attrs);
        assert_eq!(m.runs.len(), 4);
        assert_eq!(m.markers.len(), 4, "2 proofErr + 2 bookmark");
        let zero = write_docx(&archive, &archive.document).expect("zero-edit");
        assert_eq!(document_xml_of(&zero), xml, "zero-edit byte-identical");

        let edited = archive.document.insert_text(at(0, "Hello wr".len()), "INS");
        let out = document_xml_of(&write_docx(&archive, &edited).expect("write"));
        assert_eq!(out, xml.replacen("wrold", "wrINSold", 1));

        /* Appending to a run continues that run: no new `<w:r>`. */
        let len = p0.text.len();
        let edited = archive.document.insert_text(at(0, len), "X");
        let out = document_xml_of(&write_docx(&archive, &edited).expect("write"));
        assert_eq!(out, xml.replacen("tabbed", "tabbedX", 1));

        /* A run led by `<w:lastRenderedPageBreak/>` keeps it. */
        let edited = archive.document.insert_text(at(2, 0), "Y");
        let out = document_xml_of(&write_docx(&archive, &edited).expect("write"));
        assert_eq!(out, xml.replacen(">Second page", ">YSecond page", 1));
        crate::check_document_xml_well_formed(&write_docx(&archive, &edited).unwrap())
            .expect("well-formed");
    }

    /// Issue #106 — bolding a run whose `<w:u>` carries an unread
    /// `w:color` regenerates its rPr but keeps the underline element's
    /// source spelling (the modeled value is unchanged), and the run keeps
    /// its rsid.
    #[test]
    fn restyled_run_keeps_unread_attributes_of_unchanged_children() {
        let (_, archive) = markup_archive();
        let start = "Hello wrold".len();
        let end = start + " underlined".len();
        let patch = SpanStyle {
            bold: Some(true),
            ..SpanStyle::default()
        };
        let edited = archive
            .document
            .apply_style(at(0, start), at(0, end), patch);
        let out = document_xml_of(&write_docx(&archive, &edited).expect("write"));
        let run = out
            .split("<w:r ")
            .find(|r| r.contains(" underlined"))
            .expect("restyled run");
        assert!(run.starts_with(r#"w:rsidR="00445566">"#), "{run}");
        assert!(run.contains("<w:b/>"), "{run}");
        assert!(
            run.contains(r#"<w:u w:val="single" w:color="FF0000"/>"#),
            "unread w:color lost: {run}"
        );
        /* The untouched paragraph-level markup is still there. */
        assert!(out.contains(r#"<w:proofErr w:type="spellStart"/>"#));
        assert!(out.contains(r#"w14:paraId="1A2B3C4D""#));
    }

    /// Issues #199 / #106 — a split keeps the paragraph identity on the
    /// left half only (a duplicated `w14:paraId` is a corrupt part); both
    /// halves keep their runs' rsids and the verified `<w:pPr>`.
    #[test]
    fn split_paragraph_keeps_identity_left_and_rsids_on_both_halves() {
        let (_, archive) = markup_archive();
        let edited = archive.document.split_paragraph(at(0, "Hello wr".len()));
        let out = document_xml_of(&write_docx(&archive, &edited).expect("write"));
        assert_eq!(out.matches("w14:paraId=\"1A2B3C4D\"").count(), 1, "{out}");
        assert_eq!(
            out.matches(r#"<w:r w:rsidR="00445566"><w:t>wr</w:t>"#)
                .count(),
            1
        );
        assert_eq!(
            out.matches(r#"<w:r w:rsidR="00445566"><w:t>old</w:t>"#)
                .count(),
            1
        );
        assert!(!out.contains("<w:spacing"), "docDefaults baked: {out}");
        crate::check_document_xml_well_formed(&write_docx(&archive, &edited).unwrap())
            .expect("well-formed");
        let back = read_docx(&write_docx(&archive, &edited).unwrap()).expect("re-read");
        assert_eq!(back.document.paragraph_text(0), Some("Hello wr"));
    }

    /// Issue #276 — typing at the END of a formatted run (the underlined
    /// one) continues it: the typed text inherits the run's formatting, so
    /// the save is exactly source + the inserted bytes inside that run —
    /// same rsid, same verbatim `<w:rPr>` — instead of a fresh plain
    /// `<w:r>` after it.
    #[test]
    fn typing_after_a_formatted_run_continues_it() {
        let (xml, archive) = markup_archive();
        let end = "Hello wrold underlined".len();
        let edited = archive.document.insert_text(at(0, end), "ZZ");
        let p = edited.nth_paragraph(0).unwrap();
        assert!(p.style_at(end as u32 + 1).underline.is_some());
        let out = document_xml_of(&write_docx(&archive, &edited).expect("write"));
        assert_eq!(out, xml.replacen(" underlined<", " underlinedZZ<", 1));
    }

    /// Issues #199 / #106 — a minimal package does not have the source's
    /// style part, so the recorded pPr / rPr bytes are not reused there.
    #[test]
    fn minimal_package_regenerates_instead_of_reusing_source_ppr() {
        let (_, archive) = markup_archive();
        let edited = archive.document.insert_text(at(0, 0), "Z");
        let bytes = build_minimal_docx(&edited).expect("minimal");
        let out = document_xml_of(&bytes);
        /* Issue #932 — the package says the document's defaults itself:
        nothing of them is baked onto the paragraph. */
        assert!(!out.contains("<w:spacing"), "{out}");
        let back = read_docx(&bytes).expect("re-read").document;
        assert_eq!(back.style_defaults, edited.style_defaults);
        assert_eq!(
            back.nth_paragraph(0).unwrap().props.spacing.after_twips,
            200
        );
        /* The attributes still ride (no styles involved). */
        assert!(out.contains(r#"w:rsidR="00A1B2C3""#), "{out}");
    }

    /// Issue #242 — three external links (two sharing one URL, as Word
    /// writes a re-pasted link) plus an internal anchor, every one with
    /// source attributes the model does not read.
    const LINK_RELS: &str = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        r#"<Relationship Id="rId6" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="http://b.example/" TargetMode="External"/>"#,
        r#"<Relationship Id="rId5" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="http://a.example/" TargetMode="External"/>"#,
        r#"<Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="http://a.example/" TargetMode="External"/>"#,
        r#"</Relationships>"#,
    );
    const LINK_P: &str = concat!(
        r#"<w:p w:rsidR="00A1B2C3"><w:r><w:t xml:space="preserve">See </w:t></w:r>"#,
        r#"<w:hyperlink r:id="rId4" w:tooltip="First &amp; best" w:history="1"><w:r><w:rPr><w:rStyle w:val="Hyperlink"/></w:rPr><w:t>one</w:t></w:r></w:hyperlink>"#,
        r#"<w:r><w:t xml:space="preserve"> </w:t></w:r>"#,
        r#"<w:hyperlink r:id="rId5" w:history="1"><w:r><w:rPr><w:rStyle w:val="Hyperlink"/></w:rPr><w:t>two</w:t></w:r></w:hyperlink>"#,
        r#"<w:r><w:t xml:space="preserve"> </w:t></w:r>"#,
        r#"<w:hyperlink r:id="rId6" w:anchor="part2" w:tgtFrame="_blank" w:history="1"><w:r><w:t>three</w:t></w:r></w:hyperlink>"#,
        r#"<w:r><w:t xml:space="preserve"> and </w:t></w:r>"#,
        r#"<w:hyperlink w:anchor="_Toc1" w:docLocation="x" w:history="1"><w:r><w:t>four</w:t></w:r></w:hyperlink>"#,
        r#"</w:p>"#,
    );

    fn link_archive() -> (String, DocxArchive) {
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body>{LINK_P}<w:sectPr/></w:body></w:document>"#
        );
        let archive = read_docx(&zip_minimal_docx(&xml, Some(LINK_RELS))).expect("read links");
        (xml, archive)
    }

    fn rels_of(bytes: &[u8]) -> String {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut f = z.by_name(RELS_XML).unwrap();
        let mut s = String::new();
        std::io::Read::read_to_string(&mut f, &mut s).unwrap();
        s
    }

    /// Issue #242 — editing a paragraph with several links keeps every
    /// link's own `r:id` (two links to one URL no longer collapse onto one
    /// row) and every source attribute: the regenerated part is the source
    /// plus the inserted bytes, the rels part is untouched.
    #[test]
    fn edited_paragraph_keeps_each_hyperlink_rid_and_attributes() {
        let (xml, archive) = link_archive();
        let p = archive.document.nth_paragraph(0).unwrap();
        assert_eq!(p.hyperlinks.len(), 4, "{:?}", p.hyperlinks);
        assert_eq!(p.hyperlinks[0].target, "http://a.example/");
        assert_eq!(p.hyperlinks[1].target, "http://a.example/");
        assert_eq!(p.hyperlinks[2].target, "http://b.example/");
        assert_eq!(p.hyperlinks[3].target, "#_Toc1");
        let zero = write_docx(&archive, &archive.document).expect("zero-edit");
        assert_eq!(document_xml_of(&zero), xml);

        let edited = archive.document.insert_text(at(0, 2), "X");
        let bytes = write_docx(&archive, &edited).expect("write");
        assert_eq!(document_xml_of(&bytes), xml.replacen("See ", "SeXe ", 1));
        assert_eq!(rels_of(&bytes), LINK_RELS, "no rel minted or rewritten");
        crate::check_document_xml_well_formed(&bytes).expect("well-formed");

        let back = read_docx(&bytes).expect("re-read");
        let targets: Vec<&str> = back
            .document
            .nth_paragraph(0)
            .unwrap()
            .hyperlinks
            .iter()
            .map(|h| h.target.as_str())
            .collect();
        assert_eq!(
            targets,
            [
                "http://a.example/",
                "http://a.example/",
                "http://b.example/",
                "#_Toc1"
            ]
        );
    }

    /// Issue #242 — a link whose target changed no longer matches its
    /// source row: it gets a fresh relationship but keeps its other
    /// attributes; an internal link re-derives `w:anchor` in place.
    #[test]
    fn retargeted_hyperlink_mints_a_row_and_keeps_its_attributes() {
        let (_, archive) = link_archive();
        let mut doc = archive.document.clone();
        if let Some(Block::Paragraph(p)) = doc.blocks.get_mut(0) {
            p.hyperlinks[1].target = "http://c.example/".into();
            p.hyperlinks[3].target = "#_Toc2".into();
            p.dirty = true;
        }
        let bytes = write_docx(&archive, &doc).expect("write");
        let out = document_xml_of(&bytes);
        assert!(
            out.contains(r#"<w:hyperlink r:id="rId7" w:history="1">"#),
            "{out}"
        );
        assert!(
            out.contains(r#"<w:hyperlink w:anchor="_Toc2" w:docLocation="x" w:history="1">"#),
            "{out}"
        );
        let rels = rels_of(&bytes);
        assert!(rels.contains(r#"Id="rId7""#), "{rels}");
        assert!(rels.contains(r#"Target="http://c.example/""#), "{rels}");
        /* The untouched links keep their own rows. */
        assert!(out.contains(r#"r:id="rId4" w:tooltip="First &amp; best""#));
        assert!(out.contains(r#"r:id="rId6" w:anchor="part2" w:tgtFrame="_blank""#));
    }

    /// Issue #243 — a Word-shaped commented paragraph (range around
    /// "comment ", reference run behind it with its own rsid and rPr) and
    /// a paragraph holding only the reference of a second comment.
    const COMMENT_P0: &str = concat!(
        r#"<w:p w:rsidR="00B561CA"><w:r><w:t xml:space="preserve">this is a </w:t></w:r>"#,
        r#"<w:commentRangeStart w:id="0"/><w:r><w:t xml:space="preserve">comment </w:t></w:r>"#,
        r#"<w:commentRangeEnd w:id="0"/><w:r w:rsidR="002903BF"><w:rPr><w:rStyle w:val="a5"/></w:rPr><w:commentReference w:id="0"/></w:r>"#,
        r#"<w:r><w:t>paragraph!</w:t></w:r></w:p>"#,
    );
    const COMMENT_P1: &str =
        r#"<w:p><w:r><w:rPr></w:rPr><w:commentReference w:id="1"/></w:r></w:p>"#;
    const COMMENTS_PART: &str = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<w:comments xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
        r#"<w:comment w:id="0" w:author="A" w:date="2026-01-01T00:00:00Z"><w:p><w:r><w:t>first</w:t></w:r></w:p></w:comment>"#,
        r#"<w:comment w:id="1" w:author="B" w:date="2026-01-01T00:00:00Z"><w:p><w:r><w:t>second</w:t></w:r></w:p></w:comment>"#,
        r#"</w:comments>"#,
    );

    fn comment_archive() -> (String, DocxArchive) {
        comment_archive_with(&format!("{COMMENT_P0}{COMMENT_P1}"))
    }

    fn comment_archive_with(body: &str) -> (String, DocxArchive) {
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body>{body}<w:sectPr/></w:body></w:document>"#
        );
        let rels = concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
            r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="comments.xml"/>"#,
            r#"</Relationships>"#,
        );
        let content_types = concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
            r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
            r#"<Default Extension="xml" ContentType="application/xml"/>"#,
            r#"<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>"#,
            r#"<Override PartName="/word/comments.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"/>"#,
            r#"</Types>"#,
        );
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut zip = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o644);
            for (name, body) in [
                ("[Content_Types].xml", content_types),
                ("_rels/.rels", DOT_RELS_XML),
                ("word/_rels/document.xml.rels", rels),
                ("word/comments.xml", COMMENTS_PART),
                ("word/document.xml", xml.as_str()),
            ] {
                zip.start_file(name, opts).unwrap();
                zip.write_all(body.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        let archive = read_docx(&buf).expect("read comments");
        (xml, archive)
    }

    /// Issue #243 — an edit before, inside and after a commented range
    /// keeps `<w:commentRangeStart/>`, `<w:commentRangeEnd/>` and the
    /// reference run (verbatim, own rsid + rPr) at the right offsets: the
    /// saved part is exactly source + the inserted bytes.
    #[test]
    fn edited_paragraph_keeps_comment_anchors() {
        let (xml, archive) = comment_archive();
        /* The second comment is on the place of its reference (#264). */
        assert_eq!(archive.document.comment_ranges.len(), 2);
        assert_eq!(archive.document.comment_defs.len(), 2);
        let zero = write_docx(&archive, &archive.document).expect("zero-edit");
        assert_eq!(document_xml_of(&zero), xml);

        for (offset, from, to) in [
            (2, "this is", "thXis is"),
            ("this is a co".len(), "comment ", "coXmment "),
            (
                "this is a comment paragraph!".len(),
                "paragraph!",
                "paragraph!X",
            ),
        ] {
            let edited = archive.document.insert_text(at(0, offset), "X");
            let bytes = write_docx(&archive, &edited).expect("write");
            assert_eq!(
                document_xml_of(&bytes),
                xml.replacen(from, to, 1),
                "insert at {offset}"
            );
            crate::check_document_xml_well_formed(&bytes).expect("well-formed");
            let back = read_docx(&bytes).expect("re-read");
            let r = &back.document.comment_ranges[0];
            let p = back.document.nth_paragraph(0).unwrap();
            assert_eq!(
                &p.text[r.start.offset as usize..r.end.offset as usize],
                if offset == "this is a co".len() {
                    "coXmment "
                } else {
                    "comment "
                }
            );
        }
    }

    /// Issue #243 — a paragraph whose only content is a comment reference
    /// keeps it when it regenerates (it used to save as `<w:p/>`).
    #[test]
    fn reference_only_paragraph_keeps_its_reference() {
        let (xml, archive) = comment_archive();
        let edited = archive.document.insert_text(at(1, 0), "X");
        let out = document_xml_of(&write_docx(&archive, &edited).expect("write"));
        assert!(
            out.contains(concat!(
                r#"<w:p><w:r><w:t xml:space="preserve">X</w:t></w:r>"#,
                r#"<w:r><w:rPr></w:rPr><w:commentReference w:id="1"/></w:r></w:p>"#
            )),
            "{out}"
        );
        /* Dirty without a text change: exactly the source. */
        let mut doc = archive.document.clone();
        if let Some(Block::Paragraph(p)) = doc.blocks.get_mut(1) {
            p.dirty = true;
        }
        assert_eq!(
            document_xml_of(&write_docx(&archive, &doc).expect("write")),
            xml
        );
    }

    /// Issue #243 — a deleted comment's anchors are never resurrected from
    /// the recorded source bytes.
    #[test]
    fn deleted_comment_anchors_are_dropped() {
        let (_, archive) = comment_archive();
        let edited = archive
            .document
            .delete_comment(0)
            .insert_text(at(0, 0), "X");
        let out = document_xml_of(&write_docx(&archive, &edited).expect("write"));
        assert!(!out.contains(r#"w:id="0""#), "{out}");
        assert!(out.contains(r#"<w:commentReference w:id="1"/>"#), "{out}");
    }

    /// Issue #243 — with no usable source bytes (engine-minted comment, or
    /// markup gone stale) the anchors are synthesized from the tree,
    /// including a `CommentReference`-styled reference run.
    #[test]
    fn tree_comment_anchors_are_synthesized_without_source_markup() {
        let (_, archive) = comment_archive();
        let mut doc = archive.document.insert_text(at(0, 0), "X");
        if let Some(Block::Paragraph(p)) = doc.blocks.get_mut(0) {
            p.source_markup = None;
        }
        let bytes = write_docx(&archive, &doc).expect("write");
        let out = document_xml_of(&bytes);
        assert!(
            out.contains(concat!(
                r#"<w:commentRangeStart w:id="0"/><w:r><w:t xml:space="preserve">comment </w:t></w:r>"#,
                r#"<w:commentRangeEnd w:id="0"/><w:r><w:commentReference w:id="0"/></w:r>"#
            )),
            "{out}"
        );
        crate::check_document_xml_well_formed(&bytes).expect("well-formed");

        /* An engine-minted comment on a regenerated paragraph. */
        let (minted, id) = archive.document.insert_comment(
            at(0, 0),
            at(0, 4),
            "note".into(),
            "C".into(),
            String::new(),
        );
        let minted = minted.insert_text(at(0, 2), "Y");
        let out = document_xml_of(&write_docx(&archive, &minted).expect("write"));
        let start = format!(r#"<w:commentRangeStart w:id="{id}"/>"#);
        let end = format!(r#"<w:commentRangeEnd w:id="{id}"/>"#);
        let reference = format!(r#"<w:commentReference w:id="{id}"/>"#);
        assert_eq!(out.matches(&start).count(), 1, "{out}");
        assert_eq!(out.matches(&end).count(), 1, "{out}");
        assert_eq!(out.matches(&reference).count(), 1, "{out}");
        assert!(out.find(&start) < out.find("thY") && out.find(&end) > out.find("thY"));
    }

    /// Issues #243 × #244 / #245 — comment anchors and hyperlinks compose
    /// with the inline verbatim spans: a comment start captured inside a
    /// legacy form field's `begin … end` runs rides the field's
    /// bytes (never duplicated by synthesis), and a hyperlink inside a
    /// run-level content control keeps its own `r:id` and attributes. The
    /// edited save is exactly source + the inserted bytes.
    #[test]
    fn comment_anchors_and_hyperlinks_compose_with_inline_spans() {
        let body = concat!(
            r#"<w:p><w:r><w:t xml:space="preserve">a </w:t></w:r>"#,
            r#"<w:r><w:fldChar w:fldCharType="begin"><w:ffData><w:name w:val="C1"/><w:checkBox><w:default w:val="0"/></w:checkBox></w:ffData></w:fldChar></w:r>"#,
            r#"<w:r><w:instrText xml:space="preserve"> FORMCHECKBOX </w:instrText></w:r>"#,
            r#"<w:commentRangeStart w:id="0"/>"#,
            r#"<w:r><w:fldChar w:fldCharType="end"/></w:r>"#,
            r#"<w:r><w:t>box</w:t></w:r><w:commentRangeEnd w:id="0"/>"#,
            r#"<w:r><w:rPr><w:rStyle w:val="CommentReference"/></w:rPr><w:commentReference w:id="0"/></w:r>"#,
            r#"<w:sdt><w:sdtPr><w:tag w:val="t"/></w:sdtPr><w:sdtContent>"#,
            r#"<w:hyperlink r:id="rId7" w:history="1"><w:r><w:t>link</w:t></w:r></w:hyperlink>"#,
            r#"</w:sdtContent></w:sdt></w:p>"#,
        );
        let (xml, archive) = comment_archive_with(body);
        let mut archive = archive;
        for (name, bytes) in archive.other_entries.iter_mut() {
            if name == RELS_XML {
                let rels = String::from_utf8(bytes.clone()).unwrap().replace(
                    "</Relationships>",
                    r#"<Relationship Id="rId7" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="http://x.example/" TargetMode="External"/></Relationships>"#,
                );
                *bytes = rels.into_bytes();
            }
        }
        let archive =
            read_docx(&write_docx(&archive, &archive.document).expect("repack")).expect("re-read");
        assert_eq!(archive.document.comment_ranges.len(), 1);
        let p = archive.document.nth_paragraph(0).unwrap();
        assert_eq!(p.hyperlinks.len(), 1);
        let m = p.source_markup.as_deref().expect("markup");
        assert!(
            p.inline_objects
                .iter()
                .any(|o| matches!(o.kind, InlineKind::FormField { .. })
                    && o.source_xml.as_deref().is_some_and(
                        |x| String::from_utf8_lossy(x).contains("<w:commentRangeStart")
                    )),
            "the comment start rides the form field's bytes"
        );
        assert!(
            m.markers
                .iter()
                .any(|mk| matches!(mk.role, engine::MarkerRole::Open { .. }))
        );
        let edited = archive.document.insert_text(at(0, 1), "X");
        let bytes = write_docx(&archive, &edited).expect("write");
        let out = document_xml_of(&bytes);
        assert_eq!(out, xml.replacen(">a <", ">aX <", 1));
        crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    }
}

/// Issues #244 / #245 / #246 — positioned verbatim spans.
#[cfg(test)]
#[path = "writer_inline_span_tests.rs"]
mod inline_span_tests;

/// Issue #273 — controls among links, tracked changes and fields.
#[cfg(test)]
#[path = "writer_nesting_tests.rs"]
mod nesting_tests;

/* Issue #871 — the breaks of a run. */
#[cfg(test)]
#[path = "writer_break_tests.rs"]
mod break_tests;

/// Issue #866 — bookmarks added, edited around and deleted.
#[cfg(test)]
#[path = "writer_bookmark_tests.rs"]
mod bookmark_tests;

/// Issue #248 — table source markup.
#[cfg(test)]
#[path = "writer_table_markup_tests.rs"]
mod table_markup_tests;

/// Issues #292 / #293 / #297 — paragraph formatting through edits and
/// saves (merges, the paragraph mark's run properties, style names).
#[cfg(test)]
#[path = "writer_paragraph_format_tests.rs"]
mod paragraph_format_tests;

/// Issue #295 — package-unique tracked-change annotation ids.
#[cfg(test)]
#[path = "writer_revision_id_tests.rs"]
mod revision_id_tests;

/// Issue #282 — comments on paragraphs written from their source bytes.
#[cfg(test)]
#[path = "writer_comment_patch_tests.rs"]
mod comment_patch_tests;

/// Issue #162 — text boxes in the cells of a table.
#[cfg(test)]
#[path = "writer_cell_box_tests.rs"]
mod cell_box_tests;

/// Issues #1181 / #386 / #1141 / #385 — the parts beside `comments.xml`.
#[cfg(test)]
#[path = "writer_comment_sides_tests.rs"]
mod comment_sides_tests;

/// Issue #1180 — the text of a comment changed here.
#[cfg(test)]
#[path = "writer_comment_edit_tests.rs"]
mod comment_edit_tests;

/// Issue #264 — comments of a file in its headers, footers, notes and text
/// boxes.
#[cfg(test)]
#[path = "writer_comment_story_tests.rs"]
mod comment_story_tests;

/// Issues #857 / #855 — hidden text, character spacing / scale / position.
#[cfg(test)]
#[path = "writer_char_effects_tests.rs"]
mod char_effects_tests;

/// Issue #1235 — `<w:rFonts w:hint="eastAsia"/>`.
#[cfg(test)]
#[path = "writer_font_hint_tests.rs"]
mod font_hint_tests;

/// Issues #1208 / #1342 / #912 — lines, boxes, marks and effects at letters.
#[cfg(test)]
#[path = "writer_letter_look_tests.rs"]
mod letter_look_tests;

/// Issues #359 / #104 / #249 — complex-script run properties.
#[cfg(test)]
#[path = "writer_complex_script_tests.rs"]
mod complex_script_tests;

/// Issue #355 — `<w:rFonts>` theme bindings.
#[cfg(test)]
#[path = "writer_theme_tests.rs"]
mod theme_tests;

/// Issue #415 — `<w:rFonts>` slot by slot.
#[cfg(test)]
#[path = "writer_font_slots_tests.rs"]
mod font_slots_tests;

/// Issue #460 — uneven `<w:cols>`, `w:sep` and the section's `<w:bidi/>`.
#[cfg(test)]
#[path = "writer_columns_tests.rs"]
mod columns_tests;

/// Issue #102 — an edited `<w:sectPr>` keeps what the model does not hold.
#[cfg(test)]
#[path = "writer_section_splice_tests.rs"]
mod section_splice_tests;

#[cfg(test)]
#[path = "page_valign_tests.rs"]
mod page_valign_tests;

/// Issue #929 — `<w15:footnoteColumns>`.
#[cfg(test)]
#[path = "footnote_columns_tests.rs"]
mod footnote_columns_tests;

#[cfg(test)]
#[path = "note_numbering_tests.rs"]
mod note_numbering_tests;

/// Issue #865 — `<w:sectPrChange>`: what a section was, not what it is.
#[cfg(test)]
#[path = "writer_section_change_tests.rs"]
mod section_change_tests;

/// Issue #610 — `<w:pgMar w:gutter>`, `<w:rtlGutter/>`, `<w:gutterAtTop/>`.
#[cfg(test)]
#[path = "writer_gutter_tests.rs"]
mod gutter_tests;

/// Issue #365 — tracked table-row revisions.
#[cfg(test)]
#[path = "writer_row_revision_tests.rs"]
mod row_revision_tests;

/// Issue #660 — how a table, a row and a cell were set.
#[cfg(test)]
#[path = "writer_table_change_tests.rs"]
mod table_change_tests;

/// How a table looks (`.claude/rules/tables.md`).
#[cfg(test)]
#[path = "writer_table_look_tests.rs"]
mod table_look_tests;

/// Issues #735 / #736 — `<w:cantSplit>` / `<w:tblHeader>` on-off values and
/// escaping of regenerated table property attributes.
#[cfg(test)]
#[path = "writer_table_toggle_tests.rs"]
mod table_toggle_tests;

/// Issue #384 — every paragraph regenerates byte-identically.
#[cfg(test)]
#[path = "writer_regen_tests.rs"]
mod regen_tests;

#[cfg(test)]
#[path = "writer_toc_tests.rs"]
mod toc_tests;

#[cfg(test)]
#[path = "writer_lock_tests.rs"]
mod lock_tests;

/// Issue #419 — per-child verified reuse inside a regenerated `<w:pPr>`.
#[cfg(test)]
#[path = "writer_ppr_splice_tests.rs"]
mod ppr_splice_tests;

/// Issues #840 / #841 — a paragraph's own `<w:widowControl>`; a style edit
/// is no change of the paragraph.
#[cfg(test)]
#[path = "writer_style_edit_tests.rs"]
mod style_edit_tests;

/// Issue #371 — `styles.xml` patched, not regenerated.
#[cfg(test)]
#[path = "writer_styles_patch_tests.rs"]
mod styles_patch_tests;

/// Issues #335 / #357 — run-content elements with no text of their own.
#[cfg(test)]
#[path = "writer_run_content_tests.rs"]
mod run_content_tests;

/// Issue #467 — forbidden characters are written as U+FFFD, with a note.
#[cfg(test)]
#[path = "writer_forbidden_chars_tests.rs"]
mod forbidden_chars_tests;

/// Issue #599 — U+00A0 NO-BREAK SPACE round-trips as the literal character.
#[cfg(test)]
#[path = "writer_nbsp_tests.rs"]
mod nbsp_tests;

/// Issue #556 — the default paragraph style: read into every unstyled
/// paragraph, never written back as direct formatting.
#[cfg(test)]
#[path = "writer_default_style_tests.rs"]
mod default_style_tests;

/// Issue #558 — the default character style: mirrored into the engine,
/// applied at span-materialize time, never written as direct formatting.
#[cfg(test)]
#[path = "writer_default_char_style_tests.rs"]
mod default_char_style_tests;

/// Issues #801 / #627 — character styles: a run holds the name, `styles.xml`
/// the definition, a package made from the model defines every one it names.
#[cfg(test)]
#[path = "writer_char_style_tests.rs"]
mod char_style_tests;

/// Issue #560 — engine-minted paragraphs carry their cascade; the writer
/// leaves everything inherited out of their regenerated `<w:pPr>`.
#[cfg(test)]
#[path = "writer_minted_paragraph_tests.rs"]
mod minted_paragraph_tests;

/// Issue #356 — table styles: read and resolved, never written back as
/// direct formatting.
#[cfg(test)]
#[path = "writer_table_style_tests.rs"]
mod table_style_tests;

/// Issue #381 — engine-made tracked formatting changes as `<w:rPrChange>`.
#[cfg(test)]
#[path = "writer_format_change_tests.rs"]
mod format_change_tests;

/// Issue #382 — tracked paragraph-property changes (`<w:pPrChange>`).
#[cfg(test)]
#[path = "writer_ppr_change_tests.rs"]
mod ppr_change_tests;

/// Issues #630 / #451 / #432 — lists a style binds, a style's and a
/// paragraph's `<w:numPr>`, borders set by the border command.
#[cfg(test)]
#[path = "writer_list_style_tests.rs"]
mod list_style_tests;

/// Issue #636 — the rows a save adds to the content types and the rels.
#[cfg(test)]
#[path = "writer_opc_rows_tests.rs"]
mod opc_rows_tests;

/// Issue #623 — an explicit zero paragraph spacing is read and written.
#[cfg(test)]
#[path = "writer_spacing_zero_tests.rs"]
mod spacing_zero_tests;

/// Issue #858 — formulas are written from their own bytes.
#[cfg(test)]
#[path = "writer_formula_tests.rs"]
mod formula_tests;

/// Issue #1027 — the size and colour of a formula.
#[cfg(test)]
#[path = "writer_formula_look_tests.rs"]
mod formula_look_tests;

/// Issue #899 — a formula put in or deleted in review mode.
#[cfg(test)]
#[path = "writer_formula_change_tests.rs"]
mod formula_change_tests;

/// Issues #285 / #164 — links and the relationships of the part they are in.
#[cfg(test)]
#[path = "writer_link_tests.rs"]
mod link_tests;

/// Issue #1452 — the paragraph behind a table that ends a story or a cell.
#[cfg(test)]
#[path = "writer_behind_table_tests.rs"]
mod behind_table_tests;

/// Issues #1115 / #1117 — footnotes and endnotes.
#[cfg(test)]
#[path = "writer_note_tests.rs"]
mod note_tests;
/// Issue #1103 — a paragraph's own values that no source bytes say.
#[cfg(test)]
#[path = "writer_own_values_tests.rs"]
mod own_values_tests;
/// Issues #1263 / #1269 — the separators over the notes.
#[cfg(test)]
#[path = "separator_name_tests.rs"]
mod separator_name_tests;
