//! Issue #797 — what a reader of the PDF finds, copies and follows: Arabic
//! text above all.

use super::*;

/// The faces the shell loads at boot, in its order (`ts/public/fonts.json`).
fn shell_engine() -> Engine {
    let mut e = assemble_engine(None, None);
    let faces = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ts/public/fonts");
    for (id, file) in [
        ("liberation", "LiberationSans-Regular.ttf"),
        ("amiri", "Amiri-Regular.ttf"),
        ("noto-naskh", "NotoNaskhArabic-Regular.ttf"),
        ("carlito", "Carlito-Regular.ttf"),
        ("caladea", "Caladea-Regular.ttf"),
        ("liberation-serif", "LiberationSerif-Regular.ttf"),
    ] {
        let bytes = std::fs::read(faces.join(file)).expect("a shipped face");
        let face = LoadedFont::parse(id.to_string(), bytes).expect("parses");
        e.fonts.insert(id.to_string(), Arc::new(face));
    }
    for (script, ids) in [
        (text_pipeline::Script::Latin, &["liberation"][..]),
        (text_pipeline::Script::Arabic, &["amiri", "noto-naskh"][..]),
        (
            text_pipeline::Script::Common,
            &["liberation", "carlito"][..],
        ),
    ] {
        let ids = ids.iter().map(|id| id.to_string()).collect();
        e.font_priority.insert(script, ids);
    }
    e.layout_cfg = Some(RenderConfig {
        font_id: "liberation".to_string(),
        base_direction: ShapingDirection::Ltr,
        px_size: 16.0,
        line_height: 26.0,
        alignment: Alignment::Start,
        scale: 1.0,
        base_scale: 1.0,
        zoom: 1.0,
    });
    e
}

fn exported(engine: &Engine, profile: format_pdf::PdfProfile) -> Vec<u8> {
    match engine.do_export_pdf(profile) {
        Event::PdfExported { bytes, .. } => bytes,
        other => panic!("{profile:?}: export failed: {other:?}"),
    }
}

fn family_named(name: &str) -> engine::FontFamily {
    engine::FontFamily::Custom {
        id: name.into(),
        display: name.into(),
    }
}

const PROFILES: [format_pdf::PdfProfile; 5] = [
    format_pdf::PdfProfile::Plain,
    format_pdf::PdfProfile::A1b,
    format_pdf::PdfProfile::A2u,
    format_pdf::PdfProfile::X3,
    format_pdf::PdfProfile::Ua1,
];

/// A right-to-left line in every face the editor ships is read back as it was
/// written, whatever a reader makes of the order: from the right, letter by
/// letter. Noto Naskh draws the three last letters of the word الله with one
/// glyph, which a reader used to turn round.
#[test]
fn an_arabic_line_reads_as_it_was_typed() {
    let text = "قال الله: لا يجوز لله وللأعمال";
    for family in ["Noto Naskh Arabic", "Amiri", "Arial"] {
        let mut doc = DocumentTree::from_text(text);
        let mut p = doc.blocks[0].as_paragraph().expect("a paragraph").clone();
        p.props.direction = Some(engine::TextDirection::Rtl);
        p.spans = vec![engine::StyleRun {
            start: 0,
            end: text.len() as u32,
            style: engine::SpanStyle {
                font_family_cs: Some(family_named(family)),
                rtl: Some(true),
                ..Default::default()
            },
        }];
        doc.blocks.set(0, engine::Block::Paragraph(p));
        let mut engine = shell_engine();
        engine.undo = UndoStack::new(doc, 100);
        for profile in PROFILES {
            let pdf = exported(&engine, profile);
            let line = format_pdf::test_support::extracted_text(&pdf).concat();
            let read: String = line.trim_end().chars().rev().collect();
            assert_eq!(read, text, "{family}, {profile:?}");
        }
    }
}

/// What does not fit into a text box is not in the file: a search would find
/// it, a screen reader read it, and its link lie over the text below the box.
#[test]
fn text_below_its_box_is_not_in_the_pdf() {
    let mut doc = super::pdf_link_tests::letter();
    let at = |doc: &DocumentTree| match &doc.blocks[0] {
        engine::Block::Paragraph(p) => p.clone(),
        engine::Block::Table(_) => unreachable!("a paragraph"),
    };
    let mut host = at(&doc);
    let story = host
        .inline_objects
        .iter_mut()
        .find_map(|o| match &mut o.kind {
            engine::InlineKind::TextBox { story, .. } => Some(story),
            _ => None,
        })
        .expect("the text box");
    let linked = story.body[0].clone();
    let line =
        |n: usize| DocumentTree::from_text(&format!("line {n} of the box")).blocks[0].clone();
    story.body = (1..=12).map(line).chain([linked]).collect();
    doc.blocks.set(0, engine::Block::Paragraph(host));

    let engine = super::pdf_semantics_tests::engine_with(doc);
    for profile in PROFILES {
        let pdf = exported(&engine, profile);
        let text = format_pdf::test_support::extracted_text(&pdf).concat();
        assert!(text.contains("line 1 of the box"), "{profile:?}: {text}");
        assert!(!text.contains("line 12 of the box"), "{profile:?}: {text}");
        assert!(!text.contains("In a box"), "{profile:?}: {text}");
        let pdf = super::pdf_semantics_tests::pdf_text(&pdf);
        assert!(!pdf.contains("box.example"), "{profile:?}");
        assert!(text.contains("Second page"), "{profile:?}: {text}");
    }
}

/// Local probe: every `$PDF_IN/*.docx` in every profile into
/// `$PDF_OUT/<name>.<profile>.pdf`, to be read with real PDF readers.
#[test]
#[ignore]
fn write_probe_exports() {
    let (Ok(from), Ok(to)) = (std::env::var("PDF_IN"), std::env::var("PDF_OUT")) else {
        eprintln!("PDF_IN / PDF_OUT unset: nothing written");
        return;
    };
    let mut names: Vec<_> = std::fs::read_dir(from)
        .expect("PDF_IN")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "docx"))
        .collect();
    names.sort();
    for path in names {
        let stem = path.file_stem().unwrap().to_string_lossy().to_string();
        let mut engine = shell_engine();
        let bytes = std::fs::read(&path).expect("read docx");
        let evt = engine.load_docx_bytes(&bytes, "LoadDocx", None);
        assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
        for (label, profile) in [
            ("plain", format_pdf::PdfProfile::Plain),
            ("1b", format_pdf::PdfProfile::A1b),
            ("2u", format_pdf::PdfProfile::A2u),
            ("x3", format_pdf::PdfProfile::X3),
            ("ua1", format_pdf::PdfProfile::Ua1),
        ] {
            let started = std::time::Instant::now();
            let pdf = exported(&engine, profile);
            eprintln!(
                "{stem}.{label}: {} bytes, {:?}",
                pdf.len(),
                started.elapsed()
            );
            let out = std::path::Path::new(&to).join(format!("{stem}.{label}.pdf"));
            std::fs::write(out, &pdf).expect("write pdf");
        }
    }
}
