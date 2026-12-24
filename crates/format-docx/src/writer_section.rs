//! A section's `<w:sectPr>` (ECMA-376 §17.6.17), written from what the file
//! said about it.
//!
//! A section that is as it was read is its source bytes (issue #112). In one
//! that changed, only what changed is written anew (issue #102): what the
//! writer would emit for the section as it was read and as it is now is
//! compared child by child ([`super::ppr_splice`]), and a child that says the
//! same keeps its bytes. What the model does not know (`<w:docGrid>`,
//! `<w:vAlign>`, `<w:paperSrc>`, …) says the same to both and stays. The
//! references to headers and footers and the record of a tracked change
//! (issue #967) are children like the others.

use std::borrow::Cow;

use engine::{ColumnSpec, LineNumbering, PageGeometry, SectionChange, SectionProps};

use super::format_change::sect_change_xml;
use super::ppr_splice::{
    SrcChild, carry_attrs, generated_children, parse_element, rewrap, splice_children,
};
use super::{
    WRITE_DEFAULT_GEOMETRY, emit_cols, emit_hf_references, emit_ln_num_type, emit_note_pr,
    emit_pg_borders, emit_pg_num_type, emit_sect_type,
};
use crate::parts::document::parse_sect_pr_fragment;
use crate::schema::ct_rpr::attr_val;

/// Emit one complete `<w:sectPr>…</w:sectPr>` for `props` (module docs).
pub(super) fn emit_sect_pr(props: &SectionProps, out: &mut String) {
    match from_source(props) {
        Some(source) => out.push_str(&source),
        None => out.push_str(&generated(props)),
    }
}

/// The section's source bytes with what changed since in them; `None` when it
/// has none, or they cannot be taken apart.
fn from_source(props: &SectionProps) -> Option<Cow<'_, str>> {
    /* The re-parse fills a `<w:sectPr>` that omits `<w:pgSz>` / `<w:pgMar>`
    with the same fallback the reader used (issue #109's default page
    size, stamped on the tree and published by `build_document_xml_with_root`
    for this write), so an untouched section compares equal and an edited
    one does not. */
    let default_geometry = WRITE_DEFAULT_GEOMETRY.with(|g| g.get());
    let read = |xml: &str| parse_sect_pr_fragment(xml.as_bytes(), default_geometry);
    let src = std::str::from_utf8(props.source_xml.as_deref()?).ok()?;
    let said = read(src);
    if same_section_props(&said, props) {
        return Some(Cow::Borrowed(src));
    }
    let spliced = splice(src, &said, props)?;
    same_section_props(&read(&spliced), props).then_some(Cow::Owned(spliced))
}

/// `src`, which says `said`, made to say `props`.
fn splice(src: &str, said: &SectionProps, props: &SectionProps) -> Option<String> {
    let children = |xml: &str| generated_children(xml, by_name_and_type, rank);
    let el = parse_element(src, by_name_and_type)?;
    let (mut was, now) = (children(&generated(said))?, children(&generated(props))?);
    if geometry_bits(&said.geometry) != geometry_bits(&props.geometry) {
        /* Whoever changes the page states all of it: what the source leaves
        out is a page of Word's own default size, not of the one shown. */
        was.retain(|g| {
            let page = matches!(g.key.as_slice(), b"w:pgSz" | b"w:pgMar");
            !page || el.children.iter().any(|c| c.key == g.key)
        });
    }
    let mut spliced = String::new();
    splice_children(&mut spliced, &el.children, &was, &now, &rank, &|c, r, l| {
        carry_attrs(c, r, &l.xml).unwrap_or_else(|| l.xml.clone())
    });
    let mut out = String::new();
    rewrap(&el, &spliced, &mut out);
    Some(out)
}

/// A `<w:sectPr>` that says all of `props`, its children in the order of
/// CT_SectPr. `pgSz` / `pgMar` always emit (Word stamps them in every sectPr
/// it writes — dropping them makes Word fall back to Letter on reopen); the
/// remaining children skip their defaults. `w:orient="landscape"` rides pgSz
/// when width exceeds height.
fn generated(props: &SectionProps) -> String {
    let mut out = String::from("<w:sectPr>");
    emit_hf_references("w:headerReference", &props.header_refs, &mut out);
    emit_hf_references("w:footerReference", &props.footer_refs, &mut out);
    /* Issue #80 — footnotePr, endnotePr precede type. */
    emit_note_pr("w:footnotePr", &props.footnote_props, &mut out);
    emit_note_pr("w:endnotePr", &props.endnote_props, &mut out);
    emit_sect_type(props.section_type, &mut out);
    let g = &props.geometry;
    let tw = |pt: f32| (pt * 20.0).round() as i64;
    out.push_str(&format!(
        "<w:pgSz w:w=\"{}\" w:h=\"{}\"",
        tw(g.width),
        tw(g.height)
    ));
    if g.width > g.height {
        out.push_str(" w:orient=\"landscape\"");
    }
    out.push_str("/>");
    out.push_str(&format!(
        "<w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"{}\" w:footer=\"{}\"",
        tw(g.margin_top),
        tw(g.margin_right),
        tw(g.margin_bottom),
        tw(g.margin_left),
        tw(g.header_offset),
        tw(g.footer_offset)
    ));
    /* Issue #610 — the binding gutter, only when there is one (absent
    reads as 0). */
    if tw(g.gutter) != 0 {
        out.push_str(&format!(" w:gutter=\"{}\"", tw(g.gutter)));
    }
    out.push_str("/>");
    /* Issue #328 — pgMar, paperSrc, pgBorders, lnNumType, pgNumType. */
    if let Some(b) = &props.page_borders {
        emit_pg_borders(b, &mut out);
    }
    if let Some(n) = &props.line_numbering {
        emit_ln_num_type(n, &mut out);
    }
    emit_pg_num_type(props.page_num, &mut out);
    /* Issue #705 — one column that keeps a "Line between" or a space of
    its own says so: both come back with the second column, as in Word. */
    if !props.columns.is_implicit() {
        emit_cols(&props.columns, &mut out);
    }
    if props.title_pg {
        out.push_str("<w:titlePg/>");
    }
    /* Issue #460 — titlePg, textDirection, bidi, rtlGutter (#610). */
    if props.bidi {
        out.push_str("<w:bidi/>");
    }
    if g.rtl_gutter {
        out.push_str("<w:rtlGutter/>");
    }
    if let Some(change) = props.change.as_deref() {
        out.push_str(&sect_change_xml(change));
    }
    out.push_str("</w:sectPr>");
    out
}

/// A `<w:sectPr>` has up to three references to headers, one per type (the
/// type it does not name is `default`); of everything else, one.
fn by_name_and_type(qname: &[u8], e: &quick_xml::events::BytesStart) -> Vec<u8> {
    let mut key = qname.to_vec();
    if matches!(qname, b"w:headerReference" | b"w:footerReference") {
        let role = attr_val(e, b"w:type");
        key.push(b'@');
        key.extend_from_slice(role.as_deref().unwrap_or("default").trim().as_bytes());
    }
    key
}

/// Where a child stands in CT_SectPr. One the schema does not know (Word's
/// `<w15:footnoteColumns>`) stays in front of the change record, the last.
fn rank(c: &SrcChild<'_>) -> i64 {
    const ORDER: [&[u8]; 22] = [
        b"w:headerReference",
        b"w:footerReference",
        b"w:footnotePr",
        b"w:endnotePr",
        b"w:type",
        b"w:pgSz",
        b"w:pgMar",
        b"w:paperSrc",
        b"w:pgBorders",
        b"w:lnNumType",
        b"w:pgNumType",
        b"w:cols",
        b"w:formProt",
        b"w:vAlign",
        b"w:noEndnote",
        b"w:titlePg",
        b"w:textDirection",
        b"w:bidi",
        b"w:rtlGutter",
        b"w:docGrid",
        b"w:printerSettings",
        b"w:sectPrChange",
    ];
    let at = ORDER.iter().position(|name| *name == c.qname);
    at.unwrap_or(ORDER.len() - 2) as i64
}

/// Issue #349 — verified-reuse equality of two sections' properties
/// (`source_xml` ignored). Floats compare by their bits, never with `==`:
/// a re-parse of the same bytes yields the same bits, and a `NaN` (which
/// `==` never equals — it regenerated the section on every save) or a
/// `-0.0` can neither defeat nor fool the check. Destructured so a new
/// field cannot be silently left out.
fn same_section_props(a: &SectionProps, b: &SectionProps) -> bool {
    let SectionProps {
        geometry,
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
        change,
        source_xml: _,
    } = a;
    let same = |x: f32, y: f32| x.to_bits() == y.to_bits();
    let ColumnSpec {
        count,
        gutter_pt,
        equal_width,
        cols,
        separator,
    } = columns;
    geometry_bits(geometry) == geometry_bits(&b.geometry)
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
        && same_change(change.as_deref(), b.change.as_deref())
}

/// Whether two records say the same. The `w:id` is not asked: what is being
/// written has a token for it ([`super::revision_ids`]).
fn same_change(a: Option<&SectionChange>, b: Option<&SectionChange>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.revision.author == b.revision.author
                && a.revision.date == b.revision.date
                && same_section_props(&a.before, &b.before)
        }
        _ => false,
    }
}

fn geometry_bits(g: &PageGeometry) -> ([u32; 9], bool) {
    let PageGeometry {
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
    ];
    (measures.map(f32::to_bits), rtl_gutter)
}

/// Issue #328 — `<w:lnNumType>` equality with the distance compared by
/// bits (the #349 rule: verified reuse never uses float `==`).
fn same_line_numbering(a: &Option<LineNumbering>, b: &Option<LineNumbering>) -> bool {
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

#[cfg(test)]
#[path = "writer_section_tests.rs"]
mod tests;
