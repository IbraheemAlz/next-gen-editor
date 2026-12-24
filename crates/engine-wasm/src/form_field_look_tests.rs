//! Issue #1014 — how an old form field looks: formatting given to it is in
//! the file, a drawn box is text in a PDF, and a list's entry of two scripts
//! is set like any text and stays one object for the caret.

use super::*;
use crate::review_record_tests::check;
use bridge::FormattingToggle;
use format_docx::test_fixtures::{docx_with_body, form_fields_docx};
use format_pdf::PdfProfile;

/// Where the fields stand in the fixture: the box, the list.
const BOX: (usize, usize) = (1, 7);
const LIST: (usize, usize) = (3, 8);
const PROFILES: [PdfProfile; 5] = [
    PdfProfile::Plain,
    PdfProfile::A1b,
    PdfProfile::A2u,
    PdfProfile::X3,
    PdfProfile::Ua1,
];

fn select_field(e: &mut Engine, (line, at): (usize, usize)) -> Event {
    select(e, line, at, at + 3)
}

fn toggle(e: &mut Engine, attr: FormattingToggle) -> Event {
    let underline_style = None;
    let evt = apply(
        e,
        Command::ToggleFormatting {
            attr,
            underline_style,
        },
    );
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn bold_here(evt: &Event) -> bool {
    match evt {
        Event::SelectionChanged { attrs_at_caret, .. } => attrs_at_caret.bold,
        other => panic!("{other:?}"),
    }
}

fn package(e: &mut Engine) -> Vec<u8> {
    match apply(e, Command::SaveDocx) {
        Event::DocumentSaved { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    }
}

/// What the runs of the field that starts behind `label` say about
/// themselves, one entry per run.
fn looks(xml: &str, name: &str) -> Vec<bool> {
    let at = xml.find(&format!("<w:name w:val=\"{name}\"/>")).unwrap();
    let from = xml[..at].rfind("<w:r>").unwrap();
    let end = at + xml[at..].find("w:fldCharType=\"end\"").unwrap();
    let field = &xml[from..end];
    field
        .split("<w:r>")
        .skip(1)
        .map(|run| run.starts_with("<w:rPr>") && run.contains("<w:b/>"))
        .collect()
}

#[test]
fn formatting_given_to_a_field_is_in_the_file() {
    for (place, name) in [(BOX, "Agree"), (LIST, "Region")] {
        let mut e = open_docx(form_fields_docx(""));
        let before = saved(&mut e);
        assert_eq!(looks(&before, name), [false; 3]);
        assert!(!bold_here(&select_field(&mut e, place)));
        assert!(bold_here(&toggle(&mut e, FormattingToggle::Bold)));
        let xml = saved(&mut e);
        assert_eq!(looks(&xml, name), [true; 3], "{xml}");
        /* The text around it stays as it is. */
        assert_eq!(xml.matches("<w:b/>").count(), 3);

        let file = package(&mut e);
        let mut again = open_docx(file);
        assert_eq!(saved(&mut again), xml);
        assert!(bold_here(&select_field(&mut again, place)));
        assert!(!bold_here(&toggle(&mut again, FormattingToggle::Bold)));
        assert_eq!(looks(&saved(&mut again), name), [false; 3]);
        apply(&mut e, Command::Undo);
        assert_eq!(saved(&mut e), before);
    }
}

/// Review mode records it, before and after the file was closed.
#[test]
fn formatting_of_a_field_is_reviewed() {
    for place in [BOX, LIST] {
        for attr in [FormattingToggle::Bold, FormattingToggle::Underline] {
            check(&form_fields_docx(""), &|e| {
                select_field(e, place);
                toggle(e, attr);
            });
        }
    }
}

fn pdf_text(e: &Engine, profile: PdfProfile) -> String {
    let Event::PdfExported { bytes, .. } = e.do_export_pdf(profile) else {
        panic!("the export");
    };
    format_pdf::test_support::extracted_text(&bytes).concat()
}

#[test]
fn a_drawn_box_is_text_in_a_pdf() {
    let old = open_docx(form_fields_docx(""));
    let mut new = open("");
    for profile in PROFILES {
        let text = pdf_text(&old, profile);
        assert!(text.contains("Agree: \u{2610} yes"), "{profile:?}: {text}");
        assert!(text.contains("Big: \u{2612} on"), "{profile:?}: {text}");
        let text = pdf_text(&new, profile);
        assert!(text.contains("Agree: \u{2610} yes"), "{profile:?}: {text}");
    }
    place(&mut new, line::CHECK, "Agree: ".len());
    let ticked = ControlValue::Check {
        checked: Some(true),
    };
    set(&mut new, line::CHECK, "Agree: ".len(), ticked);
    let text = pdf_text(&new, PdfProfile::Ua1);
    assert!(text.contains("Agree: \u{2612} yes"), "{text}");
}

/// The lines of `pdf` that are strokes of a box, a cross's among them.
fn strokes(e: &Engine) -> usize {
    let Event::PdfExported { bytes, .. } = e.do_export_pdf(PdfProfile::Plain) else {
        panic!("the export");
    };
    let line = |l: &&[u8]| l.ends_with(b" l");
    let streams = format_pdf::test_support::content_streams(&bytes);
    let lines = |c: &Vec<u8>| c.split(|b| *b == b'\n').filter(line).count();
    streams.iter().map(lines).sum()
}

/// A bullet that is a box is on the page and in the PDF like one in the text.
#[test]
fn a_box_as_a_bullet_is_in_the_pdf() {
    let mut e = open_docx(form_fields_docx(""));
    let boxes = |e: &Engine| pdf_text(e, PdfProfile::Ua1).matches('\u{2610}').count();
    let before = (strokes(&e), boxes(&e));
    place(&mut e, 0, 0);
    let bullet = Command::ToggleList {
        range: None,
        kind: bridge::ListKind::Bullet,
    };
    apply(&mut e, bullet);
    let mut doc = e.undo.current().clone();
    let Some(engine::Block::Paragraph(item)) = doc.blocks.get_mut(0) else {
        panic!("a paragraph");
    };
    assert!(item.resolved_marker.is_some());
    item.resolved_marker = Some("\u{2610}".into());
    e.undo.push(doc);
    assert_eq!((strokes(&e), boxes(&e)), (before.0 + 4, before.1 + 1));
}

/// A list whose entries hold both scripts, in a paragraph of each direction.
fn mixed_list(rtl: bool) -> Engine {
    let (ppr, rpr) = if rtl {
        ("<w:pPr><w:bidi/></w:pPr>", "<w:rPr><w:rtl/></w:rPr>")
    } else {
        ("", "")
    };
    let body = format!(
        "<w:p>{ppr}<w:r>{rpr}<w:fldChar w:fldCharType=\"begin\"><w:ffData>\
         <w:name w:val=\"City\"/><w:enabled/><w:calcOnExit w:val=\"0\"/><w:ddList>\
         <w:listEntry w:val=\"الرياض Riyadh\"/><w:listEntry w:val=\"جدة\"/></w:ddList>\
         </w:ffData></w:fldChar></w:r>\
         <w:r>{rpr}<w:instrText xml:space=\"preserve\"> FORMDROPDOWN </w:instrText></w:r>\
         <w:r>{rpr}<w:fldChar w:fldCharType=\"end\"/></w:r></w:p>"
    );
    let mut e = open_docx(docx_with_body(&body));
    let naskh = Command::LoadFont {
        id: "naskh".into(),
        bytes: include_bytes!("../../../ts/fonts/NotoNaskhArabic-Regular.ttf").to_vec(),
    };
    assert!(matches!(apply(&mut e, naskh), Event::FontLoaded { .. }));
    e
}

#[test]
fn an_entry_of_two_scripts_is_one_object_with_a_stop_on_each_side() {
    for rtl in [false, true] {
        let e = mixed_list(rtl);
        let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
        let para = pages[0].blocks[0].as_paragraph().expect("a paragraph");
        let line = &para.lines[0];
        let faces: Vec<&str> = line.runs.iter().map(|r| r.font.as_str()).collect();
        assert!(faces.contains(&"naskh") && faces.contains(&"test-latin"));
        let geom = build_line_run_geom(line, 0.0, &e.fonts);
        let [object] = geom.as_slice() else {
            panic!("one object, not {}", geom.len());
        };
        assert_eq!((object.src_start, object.src_end), (0, 3));
        let mut stops: Vec<(f32, u32)> = object.slots.iter().map(|s| (s.x, s.byte)).collect();
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        let order = if rtl { [3, 0] } else { [0, 3] };
        assert_eq!([stops[0].1, stops[1].1], order);
        assert_eq!(stops.len(), 2);
        assert!(stops[0].0.abs() < 0.01 && (stops[1].0 - line.width).abs() < 0.01);
        /* A reader takes its text out of the PDF part by part. */
        for profile in PROFILES {
            let Event::PdfExported { bytes, .. } = e.do_export_pdf(profile) else {
                panic!("the export");
            };
            let pieces = format_pdf::test_support::extracted_pieces(&bytes).concat();
            let text = pieces.concat();
            assert!(text.contains("Riyadh"), "{profile:?}: {pieces:?}");
            assert!(text.contains("الرياض"), "{profile:?}: {pieces:?}");
        }
    }
}
