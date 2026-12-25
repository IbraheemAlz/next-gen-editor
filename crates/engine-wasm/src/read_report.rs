//! Issue #406 — the reader's warning report on the wire.
//!
//! `format_docx::read_docx_with_limits` collects every non-fatal
//! diagnostic of an open on `DocxArchive::warnings` (#111 table nesting,
//! #349 / #407 measures, #350 fields, #325 / #394 namespaces, #353 part
//! discovery). Before #406 the engine dropped them after the load, so a
//! document that opened with a clamped page margin or a regenerate-only
//! part looked exactly like a clean open. [`bridge_read_warnings`] lowers
//! them onto `Event::DocumentLoaded::warnings`: one bridge
//! [`ReadWarningKind`] per reader warning class (exhaustive — a new
//! `DocxWarning` variant does not compile until it is classified here),
//! identical warnings coalesced into one entry with a `count`, first
//! occurrence order kept.

use bridge::{ReadWarning, ReadWarningKind};
use engine::DocumentTree;
use engine::html::PictureSkip;
use format_docx::{DamagedPart, DocxWarning};

/// The bridge class of one reader warning.
fn kind_of(w: &DocxWarning) -> ReadWarningKind {
    match w {
        DocxWarning::TableNestingTooDeep { .. } => ReadWarningKind::TableNestingTooDeep,
        DocxWarning::InvalidMeasure { .. } => ReadWarningKind::InvalidMeasure,
        /* Issue #407 — an EMU coordinate clamped is the same class as a
        twips measure clamped; the detail names the unit. */
        DocxWarning::MeasureClamped { .. }
        | DocxWarning::EmuClamped { .. }
        /* Issue #191 — and so is a crop edge. */
        | DocxWarning::CropClamped { .. } => ReadWarningKind::MeasureClamped,
        DocxWarning::UnclosedField { .. } => ReadWarningKind::UnclosedField,
        DocxWarning::StrayFieldChar { .. } => ReadWarningKind::StrayFieldChar,
        DocxWarning::FieldNestingTooDeep { .. } => ReadWarningKind::FieldNestingTooDeep,
        DocxWarning::NonCanonicalNamespaces { .. } => ReadWarningKind::NonCanonicalNamespaces,
        DocxWarning::NotWordprocessingMl => ReadWarningKind::NotWordprocessingMl,
        DocxWarning::MainPartFallback { .. } => ReadWarningKind::MainPartFallback,
        DocxWarning::UnsafeRelationshipTarget { .. } => ReadWarningKind::UnsafeRelationshipTarget,
        /* Issues #439 / #434 / #435 — repaired (regenerate-only) or beyond
        repair; the detail says which. */
        DocxWarning::MalformedPart { .. } => ReadWarningKind::MalformedPart,
        DocxWarning::DigitallySigned => ReadWarningKind::DigitallySigned,
        DocxWarning::MacrosNotRun => ReadWarningKind::MacrosNotRun,
        /* Issue #496 — the user asked to open a damaged file. */
        DocxWarning::Damaged { what, .. } => match what {
            DamagedPart::Text => ReadWarningKind::DamagedText,
            DamagedPart::Story => ReadWarningKind::DamagedStory,
            DamagedPart::Picture => ReadWarningKind::DamagedPicture,
            DamagedPart::Look => ReadWarningKind::DamagedLook,
            DamagedPart::Other => ReadWarningKind::DamagedPart,
        },
    }
}

/// Lower an open's reader warnings onto the wire, coalescing identical
/// ones (same kind, part and detail) into one entry with a `count`.
pub(crate) fn bridge_read_warnings(warnings: &[DocxWarning]) -> Vec<ReadWarning> {
    let mut out: Vec<ReadWarning> = Vec::new();
    for w in warnings {
        let kind = kind_of(w);
        let part = w.part().map(str::to_owned);
        let detail = w.detail();
        match out
            .iter_mut()
            .find(|r| r.kind == kind && r.part == part && r.detail == detail)
        {
            Some(r) => r.count = r.count.saturating_add(1),
            None => out.push(ReadWarning {
                kind,
                part,
                detail,
                count: 1,
            }),
        }
    }
    out
}

/// Issue #567 — a `.doc` import's report on the wire: one
/// `LegacyContentNotImported` entry per class `format-doc` did not model
/// (its `describe()` line as the detail, never document text; the
/// occurrence count as `count`), in the importer's order. No part is
/// named: a binary document has no package parts.
pub(crate) fn legacy_not_imported_warnings(report: &[format_doc::NotImported]) -> Vec<ReadWarning> {
    report
        .iter()
        .map(|n| ReadWarning {
            kind: ReadWarningKind::LegacyContentNotImported,
            part: None,
            detail: n.content.describe().to_string(),
            count: n.count.max(1),
        })
        .collect()
}

/// Issue #805 — what a `.html` file shows and the document does not: an entry
/// per reason.
pub(crate) fn pictures_not_loaded_warnings(skipped: &[(PictureSkip, u32)]) -> Vec<ReadWarning> {
    let warning = |&(why, count): &(PictureSkip, u32)| ReadWarning {
        kind: ReadWarningKind::PictureNotLoaded,
        part: None,
        detail: match why {
            PictureSkip::TooLarge => "larger than 16 MiB",
            PictureSkip::UnsupportedFormat => "in a format other than PNG, JPEG, GIF and WebP",
            PictureSkip::WebAddress => "only linked to a web address",
            PictureSkip::LinkedFile => "only linked to another file",
            PictureSkip::NoData => "without picture data",
            PictureSkip::Drawing | PictureSkip::TextBox => "a drawing that is not in the file",
            PictureSkip::NoRoom => "too much for one document",
        }
        .to_string(),
        count,
    };
    skipped.iter().map(warning).collect()
}

/// Issues #1406 / #1408 — the drawings and charts of `doc` of which the page
/// shows only a part, because there is more in them than is drawn of one: an
/// entry for each kind.
pub(crate) fn cut_short_warnings(doc: &DocumentTree) -> Vec<ReadWarning> {
    let drawings = doc.media.values();
    let drawings = drawings.filter(|blob| crate::foreign_pictures::is_cut_short(blob));
    let charts = doc.charts.iter().flat_map(|charts| charts.values());
    let charts = charts.filter(|chart| chart.cut_short);
    let of = |(detail, count): (&str, usize)| ReadWarning {
        kind: ReadWarningKind::CutShort,
        part: None,
        detail: detail.to_string(),
        count: count as u32,
    };
    let all = [("a drawing", drawings.count()), ("a chart", charts.count())];
    all.into_iter().filter(|(_, n)| *n > 0).map(of).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_doc_import_report_becomes_one_warning_per_class() {
        use format_doc::{LegacyContent, NotImported};
        let out = legacy_not_imported_warnings(&[
            NotImported {
                content: LegacyContent::Tables,
                count: 4,
            },
            NotImported {
                content: LegacyContent::HeadersFooters,
                count: 1,
            },
        ]);
        assert_eq!(out.len(), 2);
        assert!(
            out.iter()
                .all(|w| w.kind == ReadWarningKind::LegacyContentNotImported && w.part.is_none())
        );
        assert_eq!(out[0].count, 4);
        assert!(out[0].detail.starts_with("tables"), "{}", out[0].detail);
        assert_eq!(out[1].detail, "headers and footers, which are damaged");
    }

    #[test]
    fn identical_warnings_coalesce_in_first_occurrence_order() {
        let clamp = DocxWarning::MeasureClamped {
            attr: "w:pgMar/@w:top".into(),
            value: "99999".into(),
            twips: 31_680,
        };
        let out = bridge_read_warnings(&[
            clamp.clone(),
            DocxWarning::NonCanonicalNamespaces {
                part: "word/styles.xml".into(),
                detail: "WordprocessingML bound to `x:`".into(),
                normalized: true,
            },
            clamp,
            DocxWarning::InvalidMeasure {
                attr: "w:tab/@w:pos".into(),
                value: "NaN".into(),
            },
        ]);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].kind, ReadWarningKind::MeasureClamped);
        assert_eq!(out[0].count, 2);
        assert_eq!(out[0].part, None);
        assert_eq!(out[0].detail, "w:pgMar/@w:top = \"99999\" → 31680 twips");
        assert_eq!(out[1].kind, ReadWarningKind::NonCanonicalNamespaces);
        assert_eq!(out[1].part.as_deref(), Some("word/styles.xml"));
        assert_eq!(out[2].kind, ReadWarningKind::InvalidMeasure);
        assert_eq!(out[2].detail, "w:tab/@w:pos = \"NaN\"");
    }

    /// Issues #439 / #434 / #435 — a malformed part is its own class, names
    /// its part, and says whether it was repaired.
    #[test]
    fn malformed_parts_are_classified_with_their_part() {
        let out = bridge_read_warnings(&[
            DocxWarning::MalformedPart {
                part: "word/document.xml".into(),
                detail: "1 unescaped `&` / `<` / `]]>`".into(),
                repaired: true,
            },
            DocxWarning::MalformedPart {
                part: "word/styles.xml".into(),
                detail: "no root element".into(),
                repaired: false,
            },
        ]);
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|w| w.kind == ReadWarningKind::MalformedPart));
        assert_eq!(out[0].part.as_deref(), Some("word/document.xml"));
        assert!(out[0].detail.ends_with("(repaired; rewritten on save)"));
        assert!(out[1].detail.ends_with("(beyond repair; read as-is)"));
    }

    #[test]
    fn a_clean_open_has_no_warnings() {
        assert!(bridge_read_warnings(&[]).is_empty());
    }
}
