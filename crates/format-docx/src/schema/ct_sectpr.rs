//! `CT_SectPr` (section properties): where each child sits in the schema
//! sequence. Reading them is `parts::document`'s section accumulator,
//! writing them `writer::sect_pr_children`.

use crate::schema::ct_rpr::schema_rank;

/// Rank in the `CT_SectPr` sequence (ECMA-376 §17.6.17) + the
/// `sectPrChange` tail.
pub(crate) fn sect_pr_child_rank(name: &[u8]) -> u16 {
    const ORDER: &[&[u8]] = &[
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
        /* [MS-DOCX], behind the columns as Word writes it. */
        b"w15:footnoteColumns",
        b"w:formProt",
        b"w:vAlign",
        b"w:noEndnote",
        b"w:titlePg",
        b"w:textDirection",
        b"w:bidi",
        b"w:rtlGutter",
        b"w:docGrid",
        b"w:printerSettings",
    ];
    schema_rank(ORDER, name, b"w:sectPrChange")
}
