//! Issue #190 - what a PDF export left out, on the wire.
//!
//! `format_pdf::export_pdf_document` never fails over a picture it cannot
//! embed or a character no font draws: it leaves the place blank and says so
//! in its report ([`PdfWarning`]). The engine used to `console.warn` that
//! report, so a PDF (or a print, which is a PDF export too, issue #849) with
//! a blank rectangle looked exactly like a complete one.
//! [`bridge_export_notes`] lowers the report onto
//! `Event::PdfExported::notes`: one [`ExportNote`] per kind, repeats
//! summed, first-occurrence order kept - the shape of the save report
//! (`save_report.rs`). Exhaustive on both enums: a new warning or skip
//! reason does not compile until it is classified here.

use bridge::{ExportNote, ExportNoteKind};
use format_pdf::{ImageSkipReason, PdfWarning};

/// Lower an export's warnings onto the wire, one entry per kind.
pub(crate) fn bridge_export_notes(warnings: &[PdfWarning]) -> Vec<ExportNote> {
    let mut out: Vec<ExportNote> = Vec::new();
    for w in warnings {
        let (kind, count, format) = classify(w);
        let at = match out.iter().position(|n| n.kind == kind) {
            Some(at) => at,
            None => {
                out.push(ExportNote {
                    kind,
                    count: 0,
                    formats: Vec::new(),
                });
                out.len() - 1
            }
        };
        let note = &mut out[at];
        note.count = note.count.saturating_add(count);
        if let Some(format) = format
            && !note.formats.iter().any(|f| f == format)
        {
            note.formats.push(format.to_string());
        }
    }
    out
}

/// One warning's kind, how many pictures / characters it stands for, and
/// the name of the format it is about (when the exporter recognised one).
fn classify(w: &PdfWarning) -> (ExportNoteKind, u32, Option<&'static str>) {
    match w {
        PdfWarning::ImageSkipped { reason, .. } => {
            let (kind, format) = classify_skip(reason);
            (kind, 1, format)
        }
        PdfWarning::FontMissing { glyphs, .. } => {
            (ExportNoteKind::TextFontMissing, clamp(*glyphs), None)
        }
        PdfWarning::MissingGlyphs { count } => {
            (ExportNoteKind::TextNotDrawable, clamp(*count), None)
        }
        PdfWarning::NonFiniteGeometry { count } => {
            (ExportNoteKind::TextNotPlaceable, clamp(*count), None)
        }
        PdfWarning::TransparencyFlattened { count } => {
            (ExportNoteKind::TransparencyFlattened, clamp(*count), None)
        }
        PdfWarning::FigureWithoutAlt { .. } => (ExportNoteKind::PictureWithoutAltText, 1, None),
        PdfWarning::ObjectStreamsSkipped { .. } => (ExportNoteKind::WrittenUnpacked, 1, None),
    }
}

fn classify_skip(reason: &ImageSkipReason) -> (ExportNoteKind, Option<&'static str>) {
    match reason {
        ImageSkipReason::MissingMedia => (ExportNoteKind::PictureDataMissing, None),
        ImageSkipReason::UnsupportedFormat { format } => (
            ExportNoteKind::PictureFormatUnsupported,
            /* `sniff`'s name for bytes it does not recognise. */
            (*format != "unknown").then_some(*format),
        ),
        ImageSkipReason::UnsupportedEncoding { .. } => {
            (ExportNoteKind::PictureEncodingUnsupported, None)
        }
        ImageSkipReason::Malformed { .. } => (ExportNoteKind::PictureDamaged, None),
        ImageSkipReason::TooLarge { .. } => (ExportNoteKind::PictureTooLarge, None),
        ImageSkipReason::ExportBudgetExhausted { .. } => (ExportNoteKind::PictureBudgetSpent, None),
    }
}

fn clamp(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use format_pdf::ExportImageBudget;

    fn skipped(rel_id: &str, reason: ImageSkipReason) -> PdfWarning {
        PdfWarning::ImageSkipped {
            rel_id: rel_id.to_string(),
            reason,
        }
    }

    fn note(kind: ExportNoteKind, count: u32) -> ExportNote {
        ExportNote {
            kind,
            count,
            formats: Vec::new(),
        }
    }

    #[test]
    fn a_complete_export_has_no_notes() {
        assert!(bridge_export_notes(&[]).is_empty());
    }

    #[test]
    fn repeats_of_a_kind_sum_into_one_entry_in_first_occurrence_order() {
        let out = bridge_export_notes(&[
            skipped("r1", ImageSkipReason::UnsupportedFormat { format: "EMF" }),
            PdfWarning::MissingGlyphs { count: 4 },
            skipped("r2", ImageSkipReason::UnsupportedFormat { format: "SVG" }),
            skipped("r3", ImageSkipReason::UnsupportedFormat { format: "EMF" }),
            skipped(
                "r4",
                ImageSkipReason::UnsupportedFormat { format: "unknown" },
            ),
            PdfWarning::MissingGlyphs { count: 3 },
        ]);
        assert_eq!(
            out,
            vec![
                ExportNote {
                    kind: ExportNoteKind::PictureFormatUnsupported,
                    count: 4,
                    formats: vec!["EMF".into(), "SVG".into()],
                },
                note(ExportNoteKind::TextNotDrawable, 7),
            ]
        );
    }

    #[test]
    fn every_skip_reason_is_a_kind_of_its_own() {
        let out = bridge_export_notes(&[
            skipped("a", ImageSkipReason::MissingMedia),
            skipped(
                "b",
                ImageSkipReason::UnsupportedEncoding {
                    detail: "CMYK".into(),
                },
            ),
            skipped(
                "c",
                ImageSkipReason::Malformed {
                    detail: "truncated".into(),
                },
            ),
            skipped(
                "d",
                ImageSkipReason::TooLarge {
                    width: 1,
                    height: 1,
                },
            ),
            skipped(
                "e",
                ImageSkipReason::ExportBudgetExhausted {
                    budget: ExportImageBudget::DecodedPixels,
                },
            ),
            PdfWarning::FontMissing {
                font: "x".into(),
                glyphs: 2,
            },
            PdfWarning::NonFiniteGeometry { count: 1 },
            PdfWarning::FigureWithoutAlt { rel_id: "f".into() },
            PdfWarning::ObjectStreamsSkipped {
                reason: "layout".into(),
            },
        ]);
        assert_eq!(
            out,
            vec![
                note(ExportNoteKind::PictureDataMissing, 1),
                note(ExportNoteKind::PictureEncodingUnsupported, 1),
                note(ExportNoteKind::PictureDamaged, 1),
                note(ExportNoteKind::PictureTooLarge, 1),
                note(ExportNoteKind::PictureBudgetSpent, 1),
                note(ExportNoteKind::TextFontMissing, 2),
                note(ExportNoteKind::TextNotPlaceable, 1),
                note(ExportNoteKind::PictureWithoutAltText, 1),
                note(ExportNoteKind::WrittenUnpacked, 1),
            ]
        );
    }

    #[test]
    fn a_count_past_the_wire_type_saturates() {
        let out = bridge_export_notes(&[
            PdfWarning::MissingGlyphs { count: usize::MAX },
            PdfWarning::MissingGlyphs { count: 9 },
        ]);
        assert_eq!(out, vec![note(ExportNoteKind::TextNotDrawable, u32::MAX)]);
    }
}
