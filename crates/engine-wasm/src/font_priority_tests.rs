//! Issue #472 — `Command::SetFontPriority`: the shell-declared per-script
//! default faces reach layout, the read-backs and the substitution report.

use super::*;
use crate::font_substitution_tests::engine_with_editor_faces;
use bridge::FontPriority;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn set_priority(e: &mut Engine, entries: &[(bridge::Script, &[&str])]) -> Event {
    let priorities = entries
        .iter()
        .map(|(script, ids)| FontPriority {
            script: *script,
            ids: ids.iter().map(|s| (*s).to_string()).collect(),
        })
        .collect();
    let evt = block_on(e.apply(Command::SetFontPriority { priorities }));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

/// What the interactive editor booted with before #472: the seed face
/// (`defaults[0]`) is Amiri, so the stack's root and — by id order — its
/// Latin default were both Amiri.
fn editor_engine(text: &str) -> Engine {
    let mut e = engine_with_editor_faces(DocumentTree::from_text(text));
    e.layout_cfg.as_mut().expect("cfg").font_id = "amiri".to_string();
    e
}

/// The face laid out for the first run of page 1's first paragraph.
fn first_run_font(e: &Engine) -> String {
    let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
    let para = pages[0].blocks[0].as_paragraph().expect("paragraph");
    para.lines
        .iter()
        .flat_map(|l| &l.runs)
        .next()
        .expect("a run")
        .font
        .clone()
}

fn default_face(e: &Engine, script: text_pipeline::Script) -> String {
    e.default_face_for(&std::cell::OnceCell::new(), script, false, false)
}

#[test]
fn without_a_priority_latin_falls_to_the_first_covering_id() {
    /* The bug: `amiri` sorts before `liberation` and covers Latin. */
    let e = editor_engine("Hello world");
    assert_eq!(first_run_font(&e), "amiri");
    assert_eq!(default_face(&e, text_pipeline::Script::Latin), "amiri");
}

#[test]
fn a_declared_latin_default_reaches_layout_and_the_read_back() {
    let mut e = editor_engine("Hello world");
    let evt = set_priority(
        &mut e,
        &[
            (bridge::Script::Latin, &["liberation"]),
            (bridge::Script::Arabic, &["amiri", "noto-naskh"]),
        ],
    );
    let Event::FontPriorityApplied { priorities } = evt else {
        panic!("expected FontPriorityApplied, got {evt:?}");
    };
    let got: Vec<(String, Vec<String>)> = priorities
        .into_iter()
        .map(|p| (format!("{:?}", p.script), p.ids))
        .collect();
    assert_eq!(
        got,
        [
            ("Latin".to_string(), vec!["liberation".to_string()]),
            (
                "Arabic".to_string(),
                vec!["amiri".to_string(), "noto-naskh".to_string()]
            ),
        ]
    );
    assert_eq!(first_run_font(&e), "liberation");
    assert_eq!(default_face(&e, text_pipeline::Script::Latin), "liberation");
    assert_eq!(default_face(&e, text_pipeline::Script::Arabic), "amiri");
}

#[test]
fn arabic_text_keeps_amiri_when_it_is_the_declared_default() {
    let mut e = editor_engine("\u{645}\u{631}\u{62d}\u{628}\u{627}");
    let before = first_run_font(&e);
    set_priority(
        &mut e,
        &[
            (bridge::Script::Latin, &["liberation"]),
            (bridge::Script::Arabic, &["amiri", "noto-naskh"]),
        ],
    );
    assert_eq!(before, "amiri");
    assert_eq!(
        first_run_font(&e),
        before,
        "the Arabic default does not move"
    );
}

#[test]
fn the_effective_reply_drops_unloaded_and_non_covering_ids() {
    let mut e = editor_engine("x");
    let evt = set_priority(
        &mut e,
        &[
            (bridge::Script::Latin, &["not-loaded", "liberation"]),
            /* Liberation Sans has no Arabic: nothing effective. */
            (bridge::Script::Arabic, &["liberation"]),
        ],
    );
    let Event::FontPriorityApplied { priorities } = evt else {
        panic!("expected FontPriorityApplied, got {evt:?}");
    };
    assert_eq!(priorities.len(), 1);
    assert_eq!(priorities[0].ids, ["liberation"]);
}

#[test]
fn each_call_replaces_the_table_and_recovery_clears_it() {
    let mut e = editor_engine("Hello");
    set_priority(&mut e, &[(bridge::Script::Latin, &["liberation"])]);
    assert_eq!(first_run_font(&e), "liberation");
    set_priority(&mut e, &[]);
    assert_eq!(
        first_run_font(&e),
        "amiri",
        "an empty table declares nothing"
    );
    set_priority(&mut e, &[(bridge::Script::Latin, &["liberation"])]);
    e.reset_session_state();
    assert!(e.font_priority.is_empty(), "recovery wipes the font setup");
}

#[test]
fn the_priority_is_not_document_state() {
    /* Font setup like `LoadFont`: no undo step, no document change, no
    selection move (the worker's clean-state fold reads `mutates_doc`). */
    let mut e = editor_engine("Hello");
    let depth = e.undo.depth();
    set_priority(&mut e, &[(bridge::Script::Latin, &["liberation"])]);
    assert_eq!(e.undo.depth(), depth);
    let meta = bridge::CommandKind::SetFontPriority.meta();
    assert!(!meta.mutates_doc && !meta.moves_selection);
}

/* ====================================================================
Issue #707 — a bold / italic run that names no family stays in the
script's declared default FAMILY: a loaded bold face of another family
(a JIT Cairo Bold) is never taken for being bold, and the family's own
bold file is. The variants are made here
(`text_pipeline::test_fonts::restyled`); the shipped ones: `style_faces_tests`.
==================================================================== */

/// The editor engine declared like the shell, plus a Cairo Bold (another
/// family, Arabic + Latin) and — with `family_bold` — Liberation Sans Bold.
fn engine_with_bold_faces(text: &str, family_bold: bool) -> Engine {
    use text_pipeline::test_fonts::restyled;
    let mut e = editor_engine(text);
    let mut add = |id: &str, bytes: Vec<u8>| {
        let face = LoadedFont::parse(id.to_string(), bytes).expect("parse face");
        e.fonts.insert(id.to_string(), Arc::new(face));
    };
    add(
        "cairo-bold",
        restyled(
            include_bytes!("../../../ts/public/fonts/Cairo-Regular.ttf"),
            700,
            false,
        ),
    );
    if family_bold {
        add(
            "liberation-bold",
            restyled(
                include_bytes!("../../../ts/public/fonts/LiberationSans-Regular.ttf"),
                700,
                false,
            ),
        );
    }
    set_priority(
        &mut e,
        &[
            (bridge::Script::Latin, &["liberation"]),
            (bridge::Script::Arabic, &["amiri", "noto-naskh"]),
            (bridge::Script::Common, &["liberation"]),
        ],
    );
    e
}

/// Select the whole document and toggle `attr` on it.
fn toggle_all(e: &mut Engine, attr: bridge::FormattingToggle) {
    for cmd in [
        Command::SelectAll,
        Command::ToggleFormatting {
            attr,
            underline_style: None,
        },
    ] {
        let evt = block_on(e.apply(cmd));
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    }
}

/// `(font id, faux bold, faux italic)` of every laid-out run of page 1's
/// first paragraph.
fn laid_out_runs(e: &Engine) -> Vec<(String, bool, bool)> {
    let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
    let para = pages[0].blocks[0].as_paragraph().expect("paragraph");
    para.lines
        .iter()
        .flat_map(|l| &l.runs)
        .map(|r| (r.font.clone(), r.attrs.faux_bold, r.attrs.faux_italic))
        .collect()
}

#[test]
fn bold_arabic_with_no_family_keeps_the_arabic_default_face() {
    let mut e = engine_with_bold_faces("\u{645}\u{631}\u{62d}\u{628}\u{627}", true);
    toggle_all(&mut e, bridge::FormattingToggle::Bold);
    let runs = laid_out_runs(&e);
    assert!(!runs.is_empty());
    for run in &runs {
        assert_eq!(run, &("amiri".to_string(), true, false), "{runs:?}");
    }
    /* The toolbar / Font dialog read-back resolves the same face. */
    let stack = std::cell::OnceCell::new();
    assert_eq!(
        e.default_face_for(&stack, text_pipeline::Script::Arabic, true, false),
        "amiri"
    );
}

#[test]
fn bold_and_italic_latin_with_no_family_stay_in_liberation_sans() {
    /* No Liberation Sans Bold loaded: the declared face, synthesized. */
    let mut e = engine_with_bold_faces("Hello world", false);
    toggle_all(&mut e, bridge::FormattingToggle::Bold);
    toggle_all(&mut e, bridge::FormattingToggle::Italic);
    for run in laid_out_runs(&e) {
        assert_eq!(run, ("liberation".to_string(), true, true));
    }
    /* With the family's own bold file loaded, bold text takes it (and
    only the slant is synthesized). */
    let mut e = engine_with_bold_faces("Hello world", true);
    toggle_all(&mut e, bridge::FormattingToggle::Bold);
    for run in laid_out_runs(&e) {
        assert_eq!(run, ("liberation-bold".to_string(), false, false));
    }
    toggle_all(&mut e, bridge::FormattingToggle::Italic);
    for run in laid_out_runs(&e) {
        assert_eq!(run, ("liberation-bold".to_string(), false, true));
    }
    /* Issue #474 — what the pickers know is the family, not the file. */
    let stack = std::cell::OnceCell::new();
    assert_eq!(
        e.default_face_for(&stack, text_pipeline::Script::Latin, true, false),
        "liberation"
    );
}
