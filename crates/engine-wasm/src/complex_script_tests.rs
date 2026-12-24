//! Issues #359 / #104 / #249 / #852 — complex-script run properties. Word
//! formats every character of a `<w:rtl/>` / `<w:cs/>` run with the
//! complex-script twins of the run properties: `<w:szCs>` instead of
//! `<w:sz>`, `<w:bCs>` / `<w:iCs>` instead of `<w:b>` / `<w:i>`,
//! `<w:rFonts w:cs>` instead of `w:ascii` / `w:hAnsi`; and every character of
//! any other run, Arabic ones too, with the plain ones. The engine keeps the
//! twins apart from read to layout to write.

use super::*;
use bridge::{FontSlot, FormattingToggle};
use format_docx::test_fixtures::{
    CS_SIZE_CASCADE_TEXT, CS_SIZE_MIXED_TEXT, CS_SIZE_RTL_TEXT, complex_script_size_docx,
    docx_with_body,
};

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

/// `doc` in an engine with a Latin AND an Arabic face loaded (the Arabic
/// face covers U+0628, so the stack routes Arabic script runs to it).
fn engine_with(doc: DocumentTree) -> Engine {
    let mut e = tests::test_engine_with_doc(doc);
    let bytes = include_bytes!("../../../ts/fonts/NotoNaskhArabic-Regular.ttf").to_vec();
    let font = LoadedFont::parse("test-arabic".to_string(), bytes).expect("arabic font");
    e.fonts.insert("test-arabic".to_string(), Arc::new(font));
    e
}

fn fixture_engine() -> Engine {
    let archive = format_docx::read_docx(&complex_script_size_docx()).expect("fixture");
    engine_with(archive.document)
}

fn select(e: &mut Engine, para: u32, start: u32, end: u32) {
    apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: bpos_top(para, start),
                end: bpos_top(para, end),
            },
            caret: bpos_top(para, end),
        },
    );
}

fn patch(font_size: f32, font_slot: Option<FontSlot>) -> TextAttrsPatch {
    TextAttrsPatch {
        bold: None,
        italic: None,
        underline: None,
        strike: None,
        font_family: None,
        font_size: Some(font_size),
        color: None,
        bg_color: None,
        script: None,
        language: None,
        caps: None,
        small_caps: None,
        font_slot,
        effects: None,
    }
}

/// Every shaped run of top-level paragraph `para` (all pages), as
/// (source text, px size).
fn runs_of(pages: &[PageBox], doc: &DocumentTree, para: u32) -> Vec<(String, f32)> {
    let text = doc.nth_paragraph(para).expect("paragraph").text.clone();
    pages
        .iter()
        .flat_map(|p| p.blocks.iter())
        .filter_map(|b| b.as_paragraph())
        .filter(|p| p.source_paragraph_id == para)
        .flat_map(|p| p.lines.iter())
        .flat_map(|l| l.runs.iter())
        .map(|r| {
            let s = r.source_range.start as usize;
            let e = r.source_range.end as usize;
            (text[s..e].to_string(), r.attrs.px_size)
        })
        .collect()
}

fn is_arabic(s: &str) -> bool {
    s.chars().any(text_pipeline::is_complex_script)
}

/// Acceptance (#359, corrected by #852 after what Word prints): the mark of
/// a run decides, never the script of its letters. A `<w:rtl/>` run with
/// `w:sz="22" w:szCs="28"` puts EVERY character (digits, the Latin word) at
/// 14 pt, an unmarked one every character, Arabic words too, at 11 pt.
/// Geometry pinned.
#[test]
fn a_run_is_laid_out_in_the_size_its_mark_names() {
    let engine = fixture_engine();
    let doc = engine.undo.current().clone();
    assert_eq!(doc.nth_paragraph(0).unwrap().text, CS_SIZE_MIXED_TEXT);
    assert_eq!(doc.nth_paragraph(1).unwrap().text, CS_SIZE_RTL_TEXT);
    assert_eq!(doc.nth_paragraph(2).unwrap().text, CS_SIZE_CASCADE_TEXT);
    let (pages, _, _, info) = engine.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);

    let mixed = runs_of(&pages, &doc, 0);
    assert!(mixed.iter().any(|(t, _)| is_arabic(t)));
    assert!(mixed.iter().any(|(t, _)| !is_arabic(t)));
    for (t, px) in &mixed {
        assert_eq!(*px, 11.0, "{t:?}");
    }
    let lines_mixed = pages[0].blocks[0].as_paragraph().unwrap().lines.len();
    assert!(lines_mixed >= 2, "the mixed paragraph wraps");

    for (t, px) in runs_of(&pages, &doc, 1) {
        assert_eq!(px, 14.0, "<w:rtl/> run: {t:?} takes w:szCs");
    }

    for (t, px) in runs_of(&pages, &doc, 2) {
        assert_eq!(px, 11.0, "{t:?}");
    }

    assert_eq!(
        layout::geometry_fingerprint(&pages),
        PINNED_CS_SIZE,
        "complex-script size fixture geometry changed"
    );

    /* The same text marked as Word marks what is typed: the Arabic words
    take their own size, 16 pt where only the defaults name one. */
    let marked = engine_with(run_marks::as_typed(doc.clone()));
    let (pages, _, _, _) = marked.build_pages(1.0, false, None).expect("layout");
    for (para, arabic) in [(0, 14.0), (2, 16.0)] {
        for (t, px) in runs_of(&pages, &doc, para) {
            let want = if is_arabic(&t) { arabic } else { 11.0 };
            assert_eq!(px, want, "{t:?}");
        }
    }
}

/// Recorded on this change via `--nocapture` (issue #359). Issue #329 —
/// moved by Word's font-derived line pitch for a document read from a
/// Word package; was `0x77225ebeb9c6b3ba`. Issue #463 — the `<w:rtl/>`
/// paragraph's last line now holds its mark (docDefaults `szCs` 16 pt over
/// the run's 14 pt, 23.84 -> 27.25 px), as Word sizes it; was
/// `0x64507e83ea6684d6`. Issue #702 — a word that fits only without its
/// trailing space no longer wraps (the space hangs past the margin); was
/// `0x8a3f12e0281b9b45`. Issue #852 — the unmarked runs are 11 pt all through,
/// their Arabic was 14 and 16 pt; was `0xbddff9adca74e1af`.
const PINNED_CS_SIZE: u64 = 0x549e3279a98eea10;

/// The old single slot let `w:szCs` win: the same paragraph with BOTH
/// sizes at 14 pt needs more room — the twin split is what moves the
/// line breaks.
#[test]
fn folding_szcs_into_sz_would_lay_the_latin_out_larger() {
    let engine = fixture_engine();
    let (split, _, _, _) = engine.build_pages(1.0, false, None).expect("layout");
    let mut folded = engine.undo.current().clone();
    if let Some(engine::Block::Paragraph(p)) = folded.blocks.get_mut(0) {
        for run in &mut p.spans {
            run.style.font_size = run.style.font_size_cs;
        }
    }
    let folded_engine = engine_with(folded);
    let (folded, _, _, _) = folded_engine.build_pages(1.0, false, None).expect("layout");
    let width = |pages: &[PageBox]| {
        pages[0].blocks[0]
            .as_paragraph()
            .unwrap()
            .lines
            .iter()
            .map(|l| l.width)
            .sum::<f32>()
    };
    assert!(
        width(&split) < width(&folded) - 10.0,
        "11 pt Latin is narrower than 14 pt Latin ({} vs {})",
        width(&split),
        width(&folded)
    );
}

/// `ApplyFormatting { font_size }` sets both slots by default (Word's
/// ribbon); `font_slot: Latin` / `ComplexScript` (the `cs_only` flag) set
/// one and leave the other alone — and the relayout sees a twin-only
/// change (the paragraph layout key hashes the twins).
#[test]
fn apply_formatting_routes_the_size_by_font_slot() {
    let mut e = fixture_engine();
    let len = CS_SIZE_RTL_TEXT.len() as u32;
    let style = |e: &Engine| e.undo.current().nth_paragraph(1).unwrap().style_at(0);

    select(&mut e, 1, 0, len);
    apply(
        &mut e,
        Command::ApplyFormatting {
            range: None,
            attrs: patch(20.0, Some(FontSlot::ComplexScript)),
        },
    );
    assert_eq!(style(&e).font_size, Some(11.0), "Latin slot untouched");
    assert_eq!(style(&e).font_size_cs, Some(20.0));
    let doc = e.undo.current().clone();
    let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
    for (t, px) in runs_of(&pages, &doc, 1) {
        assert_eq!(px, 20.0, "cs-only relayout: {t:?}");
    }

    apply(
        &mut e,
        Command::ApplyFormatting {
            range: None,
            attrs: patch(9.0, Some(FontSlot::Latin)),
        },
    );
    assert_eq!(style(&e).font_size, Some(9.0));
    assert_eq!(style(&e).font_size_cs, Some(20.0), "complex slot untouched");

    apply(
        &mut e,
        Command::ApplyFormatting {
            range: None,
            attrs: patch(12.0, None),
        },
    );
    assert_eq!(style(&e).font_size, Some(12.0));
    assert_eq!(style(&e).font_size_cs, Some(12.0), "no slot = both");
}

/// The toolbar read-back reports the size the caret's text is laid out
/// with: 14 pt anywhere in the `<w:rtl/>` run, 11 pt anywhere in the
/// unmarked one.
#[test]
fn attrs_at_caret_report_the_size_the_mark_names() {
    let mut e = fixture_engine();
    let arabic_at = CS_SIZE_MIXED_TEXT.find('ا').unwrap() as u32 + 2;
    let latin_at = 3;
    assert_eq!(e.attrs_at(bpos_top(0, arabic_at), true).font_size, 11.0);
    assert_eq!(e.attrs_at(bpos_top(0, latin_at), true).font_size, 11.0);
    for needle in ["2026", "Engine", "باسم"] {
        let at = CS_SIZE_RTL_TEXT.find(needle).unwrap() as u32;
        assert_eq!(
            e.attrs_at(bpos_top(1, at + 2), true).font_size,
            14.0,
            "a <w:rtl/> run reports its complex-script size everywhere"
        );
        /* A range reads its first character. */
        assert_eq!(e.attrs_at(bpos_top(1, at), false).font_size, 14.0);
    }
    let cascade_arabic = CS_SIZE_CASCADE_TEXT.find('ا').unwrap() as u32 + 2;
    assert_eq!(
        e.attrs_at(bpos_top(2, cascade_arabic), true).font_size,
        11.0
    );
    /* Typed Arabic is marked: its unset szCs reads the cascade's. */
    let end = CS_SIZE_CASCADE_TEXT.len() as u32;
    select(&mut e, 2, 0, end);
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "x نص".into(),
        },
    );
    let typed = e.undo.current().nth_paragraph(2).unwrap();
    let at = typed.text.rfind('ن').unwrap() as u32;
    assert_eq!(typed.style_at(at).rtl, Some(true));
    assert_eq!(e.attrs_at(bpos_top(2, at + 2), true).font_size, 16.0);
}

/// The UI save path keeps the slots apart: a size the user set on part of
/// the run comes back on BOTH slots, the rest keeps its source pair (the
/// byte-level checks live in `tools/roundtrip`'s complex-script step).
#[test]
fn ui_save_keeps_each_slot() {
    let mut e = fixture_engine();
    select(&mut e, 0, 0, 5);
    apply(
        &mut e,
        Command::ApplyFormatting {
            range: None,
            attrs: patch(18.0, None),
        },
    );
    let saved = format_docx::save_docx(e.undo.current()).expect("save");
    let back = format_docx::read_docx(&saved).expect("reread").document;
    let p = back.nth_paragraph(0).unwrap();
    assert_eq!(p.style_at(0).font_size, Some(18.0));
    assert_eq!(p.style_at(0).font_size_cs, Some(18.0));
    assert_eq!(p.style_at(10).font_size, Some(11.0));
    assert_eq!(p.style_at(10).font_size_cs, Some(14.0));
    let cascade = back.nth_paragraph(2).unwrap().style_at(0);
    assert_eq!(cascade.font_size, Some(11.0));
    assert_eq!(cascade.font_size_cs, None, "no szCs synthesized");
}

/* ================================================================
Issue #104 — `<w:bCs>` / `<w:iCs>`.
================================================================ */

/// "Latin " then two Arabic words.
const BCS_TEXT: &str = "Latin \u{0646}\u{0635} \u{0639}\u{0631}\u{0628}\u{064A}";

/// A one-paragraph document as Word writes [`BCS_TEXT`]: both runs carry
/// `rpr`, the Arabic one is marked right-to-left.
fn engine_for_run(rpr: &str) -> Engine {
    let (latin, arabic) = BCS_TEXT.split_at(BCS_TEXT.find('\u{0646}').unwrap());
    let body = format!(
        r#"<w:p><w:r><w:rPr>{rpr}</w:rPr><w:t xml:space="preserve">{latin}</w:t></w:r><w:r><w:rPr>{rpr}<w:rtl/></w:rPr><w:t>{arabic}</w:t></w:r></w:p>"#
    );
    let archive = format_docx::read_docx(&docx_with_body(&body)).expect("fixture");
    engine_with(archive.document)
}

fn toggle_bold(e: &mut Engine) {
    apply(
        e,
        Command::ToggleFormatting {
            attr: FormattingToggle::Bold,
            underline_style: None,
        },
    );
}

/// Every shaped run of paragraph 0 as (is complex script, faux bold,
/// faux italic). No bold / italic face is loaded, so weight and slant
/// show up as synthesis flags.
fn faces(e: &Engine) -> Vec<(bool, bool, bool)> {
    let doc = e.undo.current().clone();
    let text = doc.nth_paragraph(0).unwrap().text.clone();
    let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
    pages[0].blocks[0]
        .as_paragraph()
        .unwrap()
        .lines
        .iter()
        .flat_map(|l| l.runs.iter())
        .map(|r| {
            let piece = &text[r.source_range.start as usize..r.source_range.end as usize];
            (is_arabic(piece), r.attrs.faux_bold, r.attrs.faux_italic)
        })
        .collect()
}

/// Word bolds right-to-left text by `<w:bCs>` and other text by `<w:b>`: with
/// only `<w:bCs/>` (rtl.docx's shape) the Arabic is bold and the Latin
/// regular; with only `<w:b/>` the opposite. Same for `<w:iCs>`.
#[test]
fn bcs_and_ics_style_only_the_complex_script_text() {
    for (rpr, latin, arabic) in [
        ("<w:bCs/>", (false, false), (true, false)),
        ("<w:b/>", (true, false), (false, false)),
        ("<w:b/><w:bCs/><w:iCs/>", (true, false), (true, true)),
        ("<w:i/>", (false, true), (false, false)),
    ] {
        let runs = faces(&engine_for_run(rpr));
        assert!(
            runs.iter().any(|r| r.0) && runs.iter().any(|r| !r.0),
            "{rpr}"
        );
        for (cs, b, i) in runs {
            let want = if cs { arabic } else { latin };
            assert_eq!((b, i), want, "{rpr}: complex={cs}");
        }
    }
}

/// Issue #104 — Ctrl+B on Arabic text reads the weight Word shows there
/// (`bCs`) and writes BOTH slots: un-bolding a `<w:bCs/>` Arabic run turns
/// `bCs` off (it used to go stale in the grab bag and stay bold in Word).
#[test]
fn toggle_bold_on_arabic_text_reads_and_writes_both_twins() {
    let mut e = engine_for_run("<w:bCs/>");
    let arabic_start = BCS_TEXT.find('\u{0646}').unwrap() as u32;
    let len = BCS_TEXT.len() as u32;
    assert!(
        e.attrs_at(bpos_top(0, arabic_start + 2), true).bold,
        "Arabic reads bCs"
    );
    assert!(!e.attrs_at(bpos_top(0, 2), true).bold, "Latin reads b");

    select(&mut e, 0, arabic_start, len);
    toggle_bold(&mut e);
    let s = e
        .undo
        .current()
        .nth_paragraph(0)
        .unwrap()
        .style_at(arabic_start);
    assert_eq!(
        (s.bold, s.bold_cs),
        (Some(false), Some(false)),
        "bold Arabic turns off"
    );
    assert!(faces(&e).iter().all(|f| !f.1), "nothing bold any more");

    toggle_bold(&mut e);
    let s = e
        .undo
        .current()
        .nth_paragraph(0)
        .unwrap()
        .style_at(arabic_start);
    assert_eq!((s.bold, s.bold_cs), (Some(true), Some(true)));

    /* Saved: Word sees both. */
    let saved = format_docx::save_docx(e.undo.current()).expect("save");
    let back = format_docx::read_docx(&saved).expect("reread").document;
    let s = back.nth_paragraph(0).unwrap().style_at(arabic_start);
    assert_eq!((s.bold, s.bold_cs), (Some(true), Some(true)));
}

/// A range whose Latin part is regular and whose Arabic part is bold by
/// `bCs` is MIXED for bold (the toolbar shows the indeterminate state and
/// Ctrl+B turns everything on, Word's rule).
#[test]
fn mixed_detection_reads_each_script_class_with_its_twin() {
    let mut e = engine_for_run("<w:bCs/>");
    let len = BCS_TEXT.len() as u32;
    let range = (bpos_top(0, 0), bpos_top(0, len));
    let mixed = e.attrs_mixed_over(&range.0, &range.1, "Arab").shown;
    assert!(mixed.bold, "regular Latin + bCs Arabic is mixed");
    assert!(!mixed.italic);
    select(&mut e, 0, 0, len);
    toggle_bold(&mut e);
    assert!(
        faces(&e).iter().all(|f| f.1),
        "mixed turns ON for both classes"
    );
}

/* ================================================================
Issue #249 — the `<w:rFonts w:cs>` slot.
================================================================ */

/// An engine with the three seed faces loaded under their `FontFamily`
/// ids (`liberation`, `amiri`, `noto-naskh`), so a document naming them in
/// `<w:rFonts>` resolves to real faces.
fn seed_font_engine(rpr: &str) -> Engine {
    let mut e = engine_for_run(rpr);
    e.fonts.clear();
    for (id, bytes) in [
        (
            "liberation",
            &include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf")[..],
        ),
        (
            "amiri",
            &include_bytes!("../../../ts/fonts/Amiri-Regular.ttf")[..],
        ),
        (
            "noto-naskh",
            &include_bytes!("../../../ts/fonts/NotoNaskhArabic-Regular.ttf")[..],
        ),
    ] {
        let font = LoadedFont::parse(id.to_string(), bytes.to_vec()).expect("font");
        e.fonts.insert(id.to_string(), Arc::new(font));
    }
    if let Some(cfg) = e.layout_cfg.as_mut() {
        cfg.font_id = "liberation".into();
    }
    e
}

/// Every shaped run of paragraph 0 as (is complex script, font id, any
/// `.notdef` glyph).
fn run_fonts(e: &Engine) -> Vec<(bool, String, bool)> {
    let doc = e.undo.current().clone();
    let text = doc.nth_paragraph(0).unwrap().text.clone();
    let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
    pages[0].blocks[0]
        .as_paragraph()
        .unwrap()
        .lines
        .iter()
        .flat_map(|l| l.runs.iter())
        .map(|r| {
            let piece = &text[r.source_range.start as usize..r.source_range.end as usize];
            let notdef = r.glyphs.iter().any(|g| g.id == 0 && !g.synthetic);
            (is_arabic(piece), r.font.clone(), notdef)
        })
        .collect()
}

/// Acceptance (#249): a run naming a Latin face in `w:ascii` / `w:hAnsi`
/// and an Arabic face in `w:cs` shapes each script with its own face —
/// the old single slot shaped the Arabic with Liberation Sans (no Arabic
/// glyphs: `.notdef` boxes).
#[test]
fn rfonts_cs_slot_picks_the_arabic_face() {
    for (cs, want) in [("Amiri", "amiri"), ("Noto Naskh Arabic", "noto-naskh")] {
        let e = seed_font_engine(&format!(
            r#"<w:rFonts w:ascii="Liberation Sans" w:hAnsi="Liberation Sans" w:cs="{cs}"/>"#
        ));
        let runs = run_fonts(&e);
        assert!(runs.iter().any(|r| r.0) && runs.iter().any(|r| !r.0));
        for (arabic, font, notdef) in runs {
            assert_eq!(font, if arabic { want } else { "liberation" }, "{cs}");
            assert!(!notdef, "{cs}: every glyph has a face");
        }
        let arabic_at = BCS_TEXT.find('\u{0646}').unwrap() as u32 + 2;
        assert_eq!(e.attrs_at(bpos_top(0, arabic_at), true).font_family, want);
        assert_eq!(e.attrs_at(bpos_top(0, 2), true).font_family, "liberation");
    }
}

/// `ApplyFormatting { font_family }` sets both slots unless `font_slot`
/// says otherwise; the complex-script-only change relayouts (the layout
/// key hashes the slot).
#[test]
fn apply_formatting_routes_the_family_by_font_slot() {
    let mut e = seed_font_engine(
        r#"<w:rFonts w:ascii="Liberation Sans" w:hAnsi="Liberation Sans" w:cs="Amiri"/>"#,
    );
    let len = BCS_TEXT.len() as u32;
    select(&mut e, 0, 0, len);
    let family = |id: &str, slot: Option<FontSlot>| TextAttrsPatch {
        font_family: Some(id.into()),
        font_size: None,
        ..patch(0.0, slot)
    };
    apply(
        &mut e,
        Command::ApplyFormatting {
            range: None,
            attrs: family("noto-naskh", Some(FontSlot::ComplexScript)),
        },
    );
    for (arabic, font, _) in run_fonts(&e) {
        assert_eq!(font, if arabic { "noto-naskh" } else { "liberation" });
    }
    let s = e.undo.current().nth_paragraph(0).unwrap().style_at(0);
    assert_eq!(s.font_family, Some(engine::FontFamily::LiberationSans));
    assert_eq!(s.font_family_cs, Some(engine::FontFamily::NotoNaskhArabic));
    apply(
        &mut e,
        Command::ApplyFormatting {
            range: None,
            attrs: family("amiri", None),
        },
    );
    let s = e.undo.current().nth_paragraph(0).unwrap().style_at(0);
    assert_eq!(s.font_family, Some(engine::FontFamily::Amiri));
    assert_eq!(s.font_family_cs, Some(engine::FontFamily::Amiri));
}

/* ================================================================
Issue #424 — a family the font registry lacks claims exactly the slot
the pick targeted.
================================================================ */

/// Paragraph 0's run style after a UI save and a reread: `(w:ascii, w:cs)`
/// as the reader models them (`font_family` / `font_family_cs`) — the
/// byte-level spelling is pinned by `tools/roundtrip`'s step 47.
fn saved_slots(e: &Engine) -> (Option<String>, Option<String>) {
    let saved = format_docx::save_docx(e.undo.current()).expect("save");
    let back = format_docx::read_docx(&saved).expect("reread").document;
    let s = back.nth_paragraph(0).unwrap().style_at(0);
    let name = |f: Option<engine::FontFamily>| f.map(|f| f.display_name().to_string());
    (name(s.font_family), name(s.font_family_cs))
}

/// Acceptance (#424): `ApplyFormatting { font_family: "Sakkal Majalla",
/// font_slot: ComplexScript }` on mixed Latin + Arabic text — a face no
/// registry ships — writes `w:cs="Sakkal Majalla"` and leaves the Latin
/// slot's `w:ascii` / `w:hAnsi` alone; layout shapes the Arabic with
/// Sakkal Majalla's substitute (issue #329: Noto Naskh Arabic — before
/// the substitution table, the stack's Arabic fallback, Amiri; never
/// `.notdef`), the Latin with its own face. The Latin-slot pick is the
/// mirror image: the table has no Latin row for an Arabic face, so the
/// Latin text takes the stack's fallback.
#[test]
fn an_unregistered_family_claims_only_the_targeted_slot() {
    let rpr = r#"<w:rFonts w:ascii="Liberation Sans" w:hAnsi="Liberation Sans" w:cs="Noto Naskh Arabic"/>"#;
    let len = BCS_TEXT.len() as u32;
    let family = |slot: FontSlot| TextAttrsPatch {
        font_family: Some("Sakkal Majalla".into()),
        font_size: None,
        ..patch(0.0, Some(slot))
    };

    let mut e = seed_font_engine(rpr);
    select(&mut e, 0, 0, len);
    apply(
        &mut e,
        Command::ApplyFormatting {
            range: None,
            attrs: family(FontSlot::ComplexScript),
        },
    );
    let s = e.undo.current().nth_paragraph(0).unwrap().style_at(0);
    assert_eq!(s.font_family, Some(engine::FontFamily::LiberationSans));
    assert_eq!(
        s.font_family_cs.as_ref().map(|f| f.display_name()),
        Some("Sakkal Majalla")
    );
    for (arabic, font, notdef) in run_fonts(&e) {
        assert_eq!(font, if arabic { "noto-naskh" } else { "liberation" });
        assert!(!notdef, "every glyph has a face");
    }
    assert_eq!(
        saved_slots(&e),
        (
            Some("Liberation Sans".to_string()),
            Some("Sakkal Majalla".to_string())
        )
    );

    let mut e = seed_font_engine(rpr);
    select(&mut e, 0, 0, len);
    apply(
        &mut e,
        Command::ApplyFormatting {
            range: None,
            attrs: family(FontSlot::Latin),
        },
    );
    assert_eq!(
        saved_slots(&e),
        (
            Some("Sakkal Majalla".to_string()),
            Some("Noto Naskh Arabic".to_string())
        )
    );
    for (arabic, font, notdef) in run_fonts(&e) {
        assert_eq!(font, if arabic { "noto-naskh" } else { "amiri" });
        assert!(!notdef);
    }
}

/// Issue #420 — `setBold` / `setItalic` with a slot (and the Font dialog's
/// per-section Apply) route weight and slant like size and family: a
/// complex-script-only bold + italic shows on the Arabic alone, a Latin
/// one on the Latin alone; the toolbar's slot-less patch still sets both.
#[test]
fn apply_formatting_routes_bold_and_italic_by_font_slot() {
    let len = BCS_TEXT.len() as u32;
    let styled = |slot: Option<FontSlot>| TextAttrsPatch {
        bold: Some(true),
        italic: Some(true),
        font_size: None,
        ..patch(0.0, slot)
    };
    for (slot, latin, arabic) in [
        (Some(FontSlot::ComplexScript), (false, false), (true, true)),
        (Some(FontSlot::Latin), (true, true), (false, false)),
        (None, (true, true), (true, true)),
    ] {
        let mut e = engine_for_run("");
        select(&mut e, 0, 0, len);
        apply(
            &mut e,
            Command::ApplyFormatting {
                range: None,
                attrs: styled(slot),
            },
        );
        let runs = faces(&e);
        assert!(runs.iter().any(|r| r.0) && runs.iter().any(|r| !r.0));
        for (cs, b, i) in runs {
            let want = if cs { arabic } else { latin };
            assert_eq!((b, i), want, "{slot:?}: complex={cs}");
        }
    }
}
