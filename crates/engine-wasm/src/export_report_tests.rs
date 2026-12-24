//! Issue #190 - `EXPORT_PDF` says what it left out: the reply's `notes`
//! through the real dispatcher, for the profile File > Print asks for
//! (`Plain`, issue #849) and for an archival one.

use super::*;
use bridge::{ExportNote, ExportNoteKind};
use format_pdf::test_images;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

/// The export through the dispatcher: `(pdf, pages, notes)`.
fn export(e: &mut Engine, conformance: PdfConformance) -> (Vec<u8>, u32, Vec<ExportNote>) {
    match block_on(e.apply(Command::ExportPdf {
        conformance,
        page_background: None,
    })) {
        Event::PdfExported {
            bytes,
            pages,
            notes,
        } => (bytes, pages, notes),
        other => panic!("ExportPdf {conformance:?} answered {other:?}"),
    }
}

fn blob(content_type: &str, data: Vec<u8>) -> engine::ImageBlob {
    engine::ImageBlob {
        content_type: content_type.to_string(),
        data: data.into(),
    }
}

/// The smallest bytes `format_pdf` recognises as an Enhanced Metafile.
fn emf() -> Vec<u8> {
    let mut data = vec![1u8, 0, 0, 0];
    data.resize(40, 0);
    data.extend_from_slice(b" EMF");
    data.resize(120, 0);
    data
}

/// `text` with one picture per blob in front of it, each 1 in square.
fn doc_with(text: &str, pictures: Vec<engine::ImageBlob>) -> DocumentTree {
    let mut doc = DocumentTree::from_text(text);
    for picture in pictures.into_iter().rev() {
        doc = doc.insert_inline_image_at(
            engine::LogicalPos {
                path: EngineBlockPath::top(0),
                offset: 0,
            },
            picture,
            914_400,
            914_400,
        );
    }
    doc
}

fn note(kind: ExportNoteKind, count: u32, formats: &[&str]) -> ExportNote {
    ExportNote {
        kind,
        count,
        formats: formats.iter().map(|f| (*f).to_string()).collect(),
        characters: vec![],
        fonts: vec![],
    }
}

/// A complete export says nothing.
#[test]
fn a_complete_export_carries_no_notes() {
    let png = test_images::png_rgba(1, 1, &[10, 20, 30, 255]);
    let mut e = tests::test_engine_with_doc(doc_with("all here", vec![blob("image/png", png)]));
    for conformance in [
        PdfConformance::Plain,
        PdfConformance::A1b,
        PdfConformance::A2u,
        PdfConformance::X3,
    ] {
        let (bytes, pages, notes) = export(&mut e, conformance);
        assert!(bytes.starts_with(b"%PDF"), "{conformance:?}");
        assert_eq!(pages, 1);
        assert_eq!(notes, vec![], "{conformance:?}");
    }
}

/// A metafile (nothing converts it), a damaged picture and a character no
/// loaded face draws each leave a blank place; each is one line for the
/// user, with how many and, for characters, which.
#[test]
fn blank_places_are_counted_per_kind() {
    let mut truncated = test_images::png_rgba(4, 4, &[7; 64]);
    truncated.truncate(truncated.len() / 2);
    let mut e = tests::test_engine_with_doc(doc_with(
        "caf\u{e9} \u{1F600}\u{1F601}",
        vec![
            blob("image/x-emf", emf()),
            blob("image/png", truncated),
            blob("image/x-emf", {
                let mut other = emf();
                other.push(1);
                other
            }),
        ],
    ));
    let (bytes, pages, notes) = export(&mut e, PdfConformance::A2u);
    assert!(bytes.starts_with(b"%PDF"), "the export itself succeeds");
    assert_eq!(pages, 1);
    assert_eq!(
        notes,
        vec![
            note(ExportNoteKind::PictureFormatUnsupported, 2, &["EMF"]),
            note(ExportNoteKind::PictureDamaged, 1, &[]),
            ExportNote {
                characters: vec!["\u{1F600}".into(), "\u{1F601}".into()],
                fonts: vec![],
                ..note(ExportNoteKind::TextNotDrawable, 2, &[])
            },
        ]
    );
}

/// Issue #849 - what is printed is an ordinary PDF: no output intent, so a
/// CMYK picture reaches the paper. The archival profile leaves it out and
/// says so.
#[test]
fn a_cmyk_picture_is_printed_and_noted_by_a_conforming_export() {
    let cmyk = test_images::jpeg(16, 8, 4);
    let mut e = tests::test_engine_with_doc(doc_with("x", vec![blob("image/jpeg", cmyk.clone())]));
    let holds = |pdf: &[u8]| pdf.windows(cmyk.len()).any(|w| w == cmyk);

    let (printed, _, notes) = export(&mut e, PdfConformance::Plain);
    assert_eq!(notes, vec![], "nothing is missing from the paper");
    assert!(holds(&printed), "the picture is in the printed PDF");

    let (archived, _, notes) = export(&mut e, PdfConformance::A1b);
    assert_eq!(
        notes,
        vec![note(ExportNoteKind::PictureEncodingUnsupported, 1, &[])]
    );
    assert!(!holds(&archived));
}

/// The accessible export's own warning: a picture without alternative
/// text.
#[test]
fn an_accessible_export_counts_pictures_without_alternative_text() {
    let png = |v: u8| blob("image/png", test_images::png_rgba(1, 1, &[v, v, v, 255]));
    let mut e = tests::test_engine_with_doc(doc_with("x", vec![png(1), png(2)]));
    let (_, _, notes) = export(&mut e, PdfConformance::Ua1);
    assert_eq!(
        notes,
        vec![note(ExportNoteKind::PictureWithoutAltText, 2, &[])]
    );
}
