//! Issue #381 — an engine-made tracked formatting change written as the
//! run's `<w:rPrChange>` (ECMA-376 §17.13.5.31):
//!
//! ```xml
//! <w:rPr><w:b/><w:rPrChange w:id="…" w:author="…" w:date="…"><w:rPr/></w:rPrChange></w:rPr>
//! ```
//!
//! The record is the `FormatChange` revision's `prev_attrs` — the run
//! properties before the change, serialized by the same `<w:rPr>` writer
//! as a live run's (character style first, the grab bag's unmodeled
//! children at their rank). It is handed to the run writers as one more
//! grab-bag fragment of the segment's style, so every run path (a source
//! run's regenerated `<w:rPr>` adopting its spelling, an engine-authored
//! run, a tab / symbol leaf, a picture run) carries it at its schema rank
//! — the last child — and a source run whose formatting did not change
//! keeps its bytes; the new element is a pure insertion.
//!
//! A run that already carries a `<w:rPrChange>` in its grab bag (read from
//! `.docx`; the reader models it as a `FormatChange` too) writes that one:
//! Word keeps ONE record per run, the formatting before the first tracked
//! change. The id is a #295 token — FRESH for an engine-made revision — so
//! every record of a save gets a package-unique id.

use engine::{Paragraph, Revision, RevisionKind, SpanStyle};

use super::{fragment_qname, push_escaped_attr, revision_ids, rpr_children};

/// `style` (the formatting of the run segment at byte `off`) with the
/// `<w:rPrChange>` of the first `FormatChange` covering `off`, unless the
/// style already carries one.
pub(super) fn with_format_change(mut style: SpanStyle, para: &Paragraph, off: usize) -> SpanStyle {
    let Some(rev) = para.revisions.iter().find(|r| {
        r.kind == RevisionKind::FormatChange && (r.start as usize) <= off && off < r.end as usize
    }) else {
        return style;
    };
    let carries_one = engine::GrabBag::fragments_of(&style.grab_bag)
        .iter()
        .any(|f| fragment_qname(f) == b"w:rPrChange");
    if carries_one {
        return style;
    }
    style
        .grab_bag
        .get_or_insert_with(Default::default)
        .fragments
        .push(rpr_change_xml(rev).into_bytes());
    style
}

/// The `<w:rPrChange>` element of the `FormatChange` revision `rev`: a
/// #295 id token (FRESH for an engine-made record), `w:author`, `w:date`
/// and the recorded run properties. Issue #372 — also a paragraph MARK's
/// (`writer::with_mark_revisions`, the mark `<w:rPr>`'s last child).
pub(super) fn rpr_change_xml(rev: &Revision) -> String {
    let mut xml = String::from("<w:rPrChange w:id=\"");
    xml.push_str(&revision_ids::token(rev.id));
    /* `w:author` is required by CT_TrackChange; `w:date` is optional. */
    xml.push_str("\" w:author=\"");
    push_escaped_attr(&rev.author, &mut xml);
    xml.push('"');
    if !rev.date.is_empty() {
        xml.push_str(" w:date=\"");
        push_escaped_attr(&rev.date, &mut xml);
        xml.push('"');
    }
    xml.push('>');
    push_original_rpr(rev.prev_attrs.as_ref(), &mut xml);
    xml.push_str("</w:rPrChange>");
    xml
}

/// The recorded run properties (CT_RPrOriginal: CT_RPr's children without
/// a change record — a recorded `<w:rPrChange>` never nests). An empty
/// record is `<w:rPr/>`: the element is required.
fn push_original_rpr(prev: Option<&SpanStyle>, out: &mut String) {
    let prev = prev.map_or_else(SpanStyle::default, SpanStyle::for_typing);
    let children = rpr_children(&prev);
    if children.is_empty() {
        out.push_str("<w:rPr/>");
    } else {
        children.finish("w:rPr", out);
    }
}
