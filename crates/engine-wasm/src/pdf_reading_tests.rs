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
