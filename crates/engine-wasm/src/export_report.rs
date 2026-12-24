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
        let (kind, count, names) = classify(w);
        let at = match out.iter().position(|n| n.kind == kind) {
            Some(at) => at,
            None => {
                out.push(ExportNote {
                    kind,
                    count: 0,
                    formats: Vec::new(),
                    characters: Vec::new(),
                    fonts: Vec::new(),
                });
                out.len() - 1
            }
        };
        let note = &mut out[at];
        note.count = note.count.saturating_add(count);
        match names {
            Names::None => {}
            Names::Format(format) => add_once(&mut note.formats, format),
            Names::Characters(all) => {
                for c in all {
                    add_once(&mut note.characters, c);
                }
            }
        }
    }
    out
}

fn add_once(names: &mut Vec<String>, name: &str) {
    if !names.iter().any(|n| n == name) {
        names.push(name.to_string());
    }
}

/// What a warning names, where the exporter knows it.
enum Names<'a> {
    None,
    /// The format of a picture.
    Format(&'static str),
    Characters(&'a [String]),
}

/// One warning's kind, how many pictures / characters it stands for, and
/// what it names.
fn classify(w: &PdfWarning) -> (ExportNoteKind, u32, Names<'_>) {
    match w {
        PdfWarning::ImageSkipped { reason, .. } => {
            let (kind, format) = classify_skip(reason);
            (kind, 1, format.map_or(Names::None, Names::Format))
        }
        PdfWarning::FontMissing { glyphs, .. } => {
            (ExportNoteKind::TextFontMissing, clamp(*glyphs), Names::None)
        }
        PdfWarning::MissingGlyphs { count, characters } => (
            ExportNoteKind::TextNotDrawable,
            clamp(*count),
            Names::Characters(characters),
        ),
        PdfWarning::NonFiniteGeometry { count } => {
            (ExportNoteKind::TextNotPlaceable, clamp(*count), Names::None)
        }
        PdfWarning::TransparencyFlattened { count } => (
            ExportNoteKind::TransparencyFlattened,
            clamp(*count),
            Names::None,
        ),
        PdfWarning::FigureWithoutAlt { .. } => {
            (ExportNoteKind::PictureWithoutAltText, 1, Names::None)
        }
        PdfWarning::ObjectStreamsSkipped { .. } => {
            (ExportNoteKind::WrittenUnpacked, 1, Names::None)
        }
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
            characters: Vec::new(),
            fonts: Vec::new(),
        }
    }

    fn undrawn(count: usize, characters: &[&str]) -> PdfWarning {
        PdfWarning::MissingGlyphs {
            count,
            characters: characters.iter().map(|c| (*c).to_string()).collect(),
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
            undrawn(4, &["\u{2714}", "\u{1F600}"]),
            skipped("r2", ImageSkipReason::UnsupportedFormat { format: "SVG" }),
            skipped("r3", ImageSkipReason::UnsupportedFormat { format: "EMF" }),
            skipped(
                "r4",
                ImageSkipReason::UnsupportedFormat { format: "unknown" },
            ),
            undrawn(3, &["\u{2714}"]),
        ]);
        assert_eq!(
            out,
            vec![
                ExportNote {
                    kind: ExportNoteKind::PictureFormatUnsupported,
                    count: 4,
                    formats: vec!["EMF".into(), "SVG".into()],
                    characters: vec![],
                    fonts: vec![],
                },
                ExportNote {
                    characters: vec!["\u{2714}".into(), "\u{1F600}".into()],
                    fonts: vec![],
                    ..note(ExportNoteKind::TextNotDrawable, 7)
                },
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
                    detail: "12-bit samples".into(),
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
        let out = bridge_export_notes(&[undrawn(usize::MAX, &[]), undrawn(9, &[])]);
        assert_eq!(out, vec![note(ExportNoteKind::TextNotDrawable, u32::MAX)]);
    }
}
