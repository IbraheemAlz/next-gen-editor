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
//!
//! Issue #662 — a paragraph-property change made in the editor
//! (`ParaProperties::change` with no `<w:pPrChange>` riding the pPr grab
//! bag) is written the same way, as the `<w:pPrChange>` of the paragraph's
//! `<w:pPr>` ([`with_props_change`]): a FRESH id token, `w:author`,
//! `w:date` and the recorded `<w:pPr>` (CT_PPrBase: style, list binding,
//! the recorded direct properties and their unmodeled children, through
//! the same `ppr_children` as a live `<w:pPr>`). It is handed over as one
//! more fragment of the bag, so every pPr path — a regenerated one, the
//! #419 splice of a source `<w:pPr>` — writes it at its rank (the last
//! child) as a pure insertion, and the reader reads it back into the same
//! model.
//!
//! Issue #967 — a section's is the `<w:sectPrChange>` of its `<w:sectPr>`
//! ([`sect_change_xml`]).
//!
//! Issue #660 — a table's, a row's and a cell's are the last child of their
//! properties ([`push_table_change`]), the widths a table's columns had the
//! last one of its grid ([`grid_change_xml`]).

use engine::{
    ParaProperties, ParaPropsChange, Paragraph, PropsChange, Revision, RevisionKind, SectionChange,
    SpanStyle, TrackedProps,
};

use super::change_tags::ChangeTags;
use super::{
    PrChildren, fragment_qname, ppr_children, push_escaped_attr, revision_ids, rpr_children,
    signature_of,
};

/// Issue #660 — the record of `props` into `children`, the ones of its
/// element, unless the bag brought the one a file had: what they were,
/// written by the element's own writer `emit`, unchanged children in the
/// spelling of `source`.
pub(super) fn push_table_change<T: TrackedProps>(
    children: &mut PrChildren,
    props: &T,
    rank_of: fn(&[u8]) -> u16,
    source: Option<&[u8]>,
    emit: fn(&T, Option<&[u8]>, &mut String),
) {
    let record = T::RECORD.as_bytes();
    let Some(change) = props.change() else {
        return;
    };
    let is_record = |(_, xml): &(u16, String)| fragment_qname(xml.as_bytes()) == record;
    if children.items.iter().any(is_record) {
        return;
    }
    children.push(rank_of(record), table_change_xml(change, source, emit));
}

fn table_change_xml<T: TrackedProps>(
    change: &PropsChange<T>,
    source: Option<&[u8]>,
    emit: fn(&T, Option<&[u8]>, &mut String),
) -> String {
    let mut recorded = String::new();
    emit(&change.before, source, &mut recorded);
    if recorded.is_empty() {
        recorded = format!("<{}/>", T::ELEMENT);
    }
    let open = open_record(T::RECORD, &change.revision);
    format!("{open}{recorded}</{}>", T::RECORD)
}

/// Issue #660 — the `<w:tblGridChange>` that says how wide the columns were:
/// it names nobody (`CT_Markup`), the `<w:tblPrChange>` beside it does.
pub(super) fn grid_change_xml(columns: &[i32]) -> String {
    let id = revision_ids::token(None);
    let columns: String = columns
        .iter()
        .map(|w| format!("<w:gridCol w:w=\"{w}\"/>"))
        .collect();
    format!("<w:tblGridChange w:id=\"{id}\"><w:tblGrid>{columns}</w:tblGrid></w:tblGridChange>")
}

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
    let made_here = ChangeTags::default().start(rev);
    style
        .grab_bag
        .get_or_insert_with(Default::default)
        .fragments
        .push(rpr_change_xml(rev, &made_here).into_bytes());
    style
}

/// The start tag of the record `name` (CT_TrackChange) of `rev`: a #295 id
/// token, FRESH for one made here.
fn open_record(name: &str, rev: &Revision) -> String {
    let mut xml = format!("<{name} w:id=\"{}", revision_ids::token(rev.id));
    let (author, date) = signature_of(rev);
    /* `w:author` is required by CT_TrackChange; `w:date` is optional. */
    xml.push_str("\" w:author=\"");
    push_escaped_attr(author, &mut xml);
    xml.push('"');
    if !date.is_empty() {
        xml.push_str(" w:date=\"");
        push_escaped_attr(date, &mut xml);
        xml.push('"');
    }
    xml.push('>');
    xml
}

/// Issue #967 — the `<w:sectPrChange>` of `change`: the section it was,
/// without references to headers and footers (CT_SectPrBase has none, and the
/// record holds none).
pub(super) fn sect_change_xml(change: &SectionChange) -> String {
    let mut xml = open_record("w:sectPrChange", &change.revision);
    super::emit_sect_pr(&change.before, &mut xml);
    xml.push_str("</w:sectPrChange>");
    xml
}

/// The `<w:rPrChange>` element of the `FormatChange` revision `rev`: its
/// start tag without the end ([`ChangeTags::start`]) and the recorded run
/// properties. Issue #372 — also a paragraph MARK's
/// (`writer::with_mark_revisions`, the mark `<w:rPr>`'s last child).
pub(super) fn rpr_change_xml(rev: &Revision, start: &str) -> String {
    let mut xml = format!("{start}>");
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

/// Issue #662 — `props` (what the paragraph's `<w:pPr>` is written from)
/// with the `<w:pPrChange>` of an engine-made paragraph-property change
/// added to its grab bag; `None` when the paragraph has no change or its
/// bag already carries the element (a change read from `.docx` writes its
/// own bytes).
pub(super) fn with_props_change(
    props: &ParaProperties,
    para: &Paragraph,
) -> Option<ParaProperties> {
    let change = para.props_change()?;
    let carries_one = engine::GrabBag::fragments_of(&props.grab_bag)
        .iter()
        .any(|f| fragment_qname(f) == b"w:pPrChange");
    if carries_one {
        return None;
    }
    let mut out = props.clone();
    out.grab_bag
        .get_or_insert_with(Default::default)
        .fragments
        .push(ppr_change_xml(change).into_bytes());
    Some(out)
}

/// The `<w:pPrChange>` element of `change` (CT_PPrChange): a #295 id token
/// (FRESH for an engine-made record), `w:author`, `w:date` and the
/// recorded paragraph properties. An empty record is `<w:pPr/>`: the
/// element is required.
fn ppr_change_xml(change: &ParaPropsChange) -> String {
    let mut xml = open_record("w:pPrChange", &change.revision);
    /* CT_PPrBase: a recorded `<w:pPr>` holds no change record, no mark
    `<w:rPr>` and no `<w:sectPr>`. */
    let mut recorded = change.props.clone();
    recorded.change = None;
    if let Some(bag) = recorded.grab_bag.as_deref_mut() {
        bag.fragments
            .retain(|f| !matches!(fragment_qname(f), b"w:pPrChange" | b"w:rPr" | b"w:sectPr"));
    }
    let children = ppr_children(
        &recorded,
        change.style_id.as_deref(),
        recorded.list_item,
        None,
    );
    if children.is_empty() {
        xml.push_str("<w:pPr/>");
    } else {
        children.finish("w:pPr", &mut xml);
    }
    xml.push_str("</w:pPrChange>");
    xml
}
