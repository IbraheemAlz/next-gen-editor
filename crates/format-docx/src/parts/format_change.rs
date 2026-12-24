//! Issue #295 — a run's tracked formatting change (`<w:rPrChange>`) read
//! as a [`engine::RevisionKind::FormatChange`] revision over the run's
//! text, so review lists it and accept / reject resolve it.
//!
//! The element itself keeps riding the run's grab bag verbatim (issue
//! #84): the bag is what the writer re-emits, and its `w:id` is made
//! package-unique at save time (`writer::revision_ids`) — a run split in
//! two writes it once with its own id and once with a fresh one. The
//! revision carries what accept / reject need: the change's `w:id` /
//! `w:author` / `w:date`, and in `prev_attrs` the formatting it recorded
//! (the nested `<w:rPr>`), resolved like a live run's. Accepting drops the
//! bag element (`SpanStyle::for_typing`); rejecting restores
//! `prev_attrs`.
//!
//! Issue #382 — a paragraph's tracked property change (`<w:pPrChange>`)
//! likewise: the element rides the `<w:pPr>` grab bag, and
//! [`para_props_change`] models it as `engine::ParaPropsChange` on the
//! paragraph's direct properties (`ParaProperties::change`).
//!
//! Issue #967 — so is a section's (`<w:sectPrChange>`): [`section_change`],
//! in `engine::SectionProps::change`; its element rides the section's source
//! bytes.
//!
//! Issue #372 — a paragraph MARK's `<w:rPrChange>` (inside `<w:pPr><w:rPr>`)
//! is lifted out of the mark's rPr fragment like its `<w:ins/>` /
//! `<w:del/>` (`parts::document::split_mark_revisions`) and modeled by
//! [`mark_format_change`] as a `FormatChange` in `Paragraph::mark_revisions`.

use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

use crate::schema::ct_rpr::{
    apply_rpr, attr_val, mark_rpr_style, rpr_child_is_modeled, rpr_child_is_read,
    unmodeled_rpr_children,
};
use crate::schema::grab_bag::{NamespaceScope, slice_fragment, stash};
use crate::style_resolver::StyleResolver;
use engine::SpanStyle;

/// The revision template (`start` / `end` are the caller's: the run's
/// text range) for the `<w:rPrChange>` start tag `e` whose whole element
/// is `frag` (self-closing or not). The recorded formatting reads like the
/// live run's span: its direct rPr and the id of the character style it
/// names (issue #801), so a rejected change writes `<w:rStyle>` back
/// (issue #104) and never the style's properties.
pub(crate) fn format_change_revision(
    e: &BytesStart<'_>,
    frag: &[u8],
    ns: &NamespaceScope,
) -> engine::Revision {
    let (direct, r_style) = recorded_rpr(frag, ns);
    let mut prev = SpanStyle::default().merged_with(direct);
    prev.char_style = r_style;
    record_of(e, Some(prev))
}

/// Who made the change the start tag `e` records, when, and its `w:id`;
/// `prev_attrs` is the run formatting it was, for a change of that.
fn record_of(e: &BytesStart<'_>, prev_attrs: Option<SpanStyle>) -> engine::Revision {
    engine::Revision {
        start: 0,
        end: 0,
        kind: engine::RevisionKind::FormatChange,
        author: attr_val(e, b"w:author").unwrap_or_default(),
        date: attr_val(e, b"w:date").unwrap_or_default(),
        id: attr_val(e, b"w:id").and_then(|v| v.trim().parse().ok()),
        prev_attrs,
        move_name: None,
    }
}

/// The run formatting `<w:rPrChange>`'s nested `<w:rPr>` records: its
/// modeled children folded like a live `<w:rPr>`, the unmodeled ones
/// verbatim in the grab bag, and its `<w:rStyle>`.
fn recorded_rpr(frag: &[u8], ns: &NamespaceScope) -> (SpanStyle, Option<String>) {
    let mut style = SpanStyle::default();
    let mut r_style = None;
    let mut reader = Reader::from_reader(frag);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    /* 1 inside `<w:rPrChange>`, 2 inside its `<w:rPr>`. */
    let mut depth = 0u32;
    loop {
        let start = reader.buffer_position() as usize;
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(c)) if depth == 2 => {
                let name = c.name().as_ref().to_vec();
                let modeled = rpr_child_is_modeled(&name);
                if modeled || rpr_child_is_read(&name) {
                    apply_rpr(&name, &c, &mut style);
                }
                let end = c.to_end().into_owned();
                let mut skip = Vec::new();
                if reader.read_to_end_into(end.name(), &mut skip).is_err() {
                    break;
                }
                if !modeled
                    && let Some(bytes) =
                        slice_fragment(frag, start, reader.buffer_position() as usize)
                {
                    stash(&mut style.grab_bag, bytes, ns);
                }
            }
            Ok(Event::Start(_)) => depth += 1,
            Ok(Event::Empty(c)) if depth == 2 => {
                let name = c.name();
                if name.as_ref() == b"w:rStyle" {
                    r_style = attr_val(&c, b"w:val");
                } else if rpr_child_is_modeled(name.as_ref()) {
                    apply_rpr(name.as_ref(), &c, &mut style);
                } else if let Some(bytes) =
                    slice_fragment(frag, start, reader.buffer_position() as usize)
                {
                    if rpr_child_is_read(name.as_ref()) {
                        apply_rpr(name.as_ref(), &c, &mut style);
                    }
                    stash(&mut style.grab_bag, bytes, ns);
                }
            }
            Ok(Event::End(_)) => depth = depth.saturating_sub(1),
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    (style, r_style)
}

thread_local! {
    /// Issue #382 — set while a `<w:pPrChange>`'s recorded `<w:pPr>` is
    /// being read: a recorded `<w:pPr>` holds no change record, so one
    /// nested inside it (hostile input) is left in the bag, never read —
    /// the nested parse cannot recurse.
    static READING_RECORDED_PPR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Issue #382 — the `<w:pPrChange>` start tag `e` whose whole element is
/// `frag`, as the paragraph-property change it records: author / date /
/// `w:id`, and the recorded `<w:pPr>` read like a live paragraph's
/// (through the body parser itself — `pStyle`, `numPr`, borders, tabs and
/// every other child exactly as a live `<w:pPr>` reads; unmodeled children
/// in the grab bag). `None` for an element with no recorded `<w:pPr>`, or
/// one met while a recorded `<w:pPr>` is being read.
pub(crate) fn para_props_change(
    e: &BytesStart<'_>,
    frag: &[u8],
    ns: &NamespaceScope,
    resolver: &StyleResolver<'_>,
) -> Option<engine::ParaPropsChange> {
    if READING_RECORDED_PPR.get() {
        return None;
    }
    let recorded = recorded_element(frag, b"w:pPr")?;
    let mut paragraph = Vec::with_capacity(recorded.len() + 16);
    paragraph.extend_from_slice(b"<w:p>");
    paragraph.extend_from_slice(&recorded);
    paragraph.extend_from_slice(b"</w:p>");
    let wrapped = crate::parts::table::reroot_in_body(&paragraph, ns);
    READING_RECORDED_PPR.set(true);
    let parsed = crate::parts::document::parse_document_xml_with_events(
        &wrapped,
        resolver,
        &mut Vec::new(),
        engine::PageGeometry::default(),
    );
    READING_RECORDED_PPR.set(false);
    let tree = parsed.ok()?.0;
    let p = tree.blocks.front()?.as_paragraph()?;
    let mut props = p.direct_overrides.clone();
    props.change = None;
    Some(engine::ParaPropsChange {
        revision: record_of(e, None),
        style_id: p.style_id.clone(),
        props,
        list_item: p.list_item,
    })
}

/// Issue #967 — the `<w:sectPrChange>` start tag `e` whose whole element is
/// `frag`, as the change of the section it stands in: author / date / `w:id`
/// and the section its `<w:sectPr>` describes, which keeps these bytes. One
/// that holds none records a section nothing was said about.
pub(crate) fn section_change(
    e: &BytesStart<'_>,
    frag: &[u8],
    default_geometry: engine::PageGeometry,
) -> Box<engine::SectionChange> {
    let recorded = recorded_element(frag, b"w:sectPr");
    let read = crate::parts::document::parse_recorded_sect_pr(
        recorded.as_deref().unwrap_or_default(),
        default_geometry,
    );
    Box::new(engine::SectionChange {
        revision: record_of(e, None),
        before: engine::SectionProps {
            header_refs: engine::HeaderFooterRefs::default(),
            footer_refs: engine::HeaderFooterRefs::default(),
            source_xml: recorded,
            ..read
        },
    })
}

/// The `qname` child (`<w:pPr>` / `<w:rPr>` / `<w:sectPr>`, self-closing or
/// not) of the change element `frag`, as bytes.
fn recorded_element(frag: &[u8], qname: &[u8]) -> Option<Vec<u8>> {
    let mut reader = Reader::from_reader(frag);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut depth = 0u32;
    loop {
        let start = reader.buffer_position() as usize;
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(c)) if depth == 1 && c.name().as_ref() == qname => {
                let end = c.to_end().into_owned();
                let mut skip = Vec::new();
                reader.read_to_end_into(end.name(), &mut skip).ok()?;
                return slice_fragment(frag, start, reader.buffer_position() as usize);
            }
            Ok(Event::Empty(c)) if depth == 1 && c.name().as_ref() == qname => {
                return slice_fragment(frag, start, reader.buffer_position() as usize);
            }
            Ok(Event::Start(_)) => depth += 1,
            Ok(Event::End(_)) => depth = depth.saturating_sub(1),
            Ok(Event::Eof) | Err(_) => return None,
            _ => {}
        }
        buf.clear();
    }
}

/// Issue #372 — a paragraph MARK's `<w:rPrChange>` (start tag `e`, whole
/// element `frag`) as the mark's `FormatChange` revision: `w:author` /
/// `w:date` / `w:id`, and in `prev_attrs` the recorded `<w:rPr>` read like
/// a live mark rPr ([`mark_rpr_style`], the modeled children — what
/// `Paragraph::mark_style` takes back on reject), its unmodeled children
/// (`<w:rtl>`, `<w:lang>`, …) verbatim in the grab bag so a
/// regenerated record still spells them. No recorded `<w:rPr>`: an empty
/// record.
pub(crate) fn mark_format_change(e: &BytesStart<'_>, frag: &[u8]) -> engine::Revision {
    let prev = recorded_element(frag, b"w:rPr")
        .map(|rpr| {
            let kept = unmodeled_rpr_children(&rpr);
            SpanStyle {
                grab_bag: (!kept.is_empty()).then(|| Box::new(engine::GrabBag { fragments: kept })),
                ..mark_rpr_style(&rpr)
            }
        })
        .unwrap_or_default();
    record_of(e, Some(prev))
}
