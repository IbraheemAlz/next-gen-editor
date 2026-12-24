//! Issue #906 — a document opened while the shell is still loading its
//! fonts.
//!
//! The engine installs the document, but until the shell sends a layout
//! config nothing lays out or paints. The boot used to end with
//! `RenderPage`, which brings a config AND the start page: the opened
//! document was gone, and with it whatever was typed into it.
//! `SetLayoutConfig` brings the config alone, and `Event::Recovered`
//! says when a recovered session holds a document but no config.
//!
//! The shell's half (which of the two it sends) is
//! `ts/e2e/early-open.spec.ts` and `engine-client-lifecycle.test.ts`.

use super::story_tab_tests::apply;
use super::*;

/// The engine right after `INIT`: no layout config, no font, no caret.
fn cold_engine() -> Engine {
    let e = assemble_engine(None, None);
    assert!(e.layout_cfg.is_none() && e.selection.is_none());
    e
}

fn load_font(e: &mut Engine) {
    let bytes = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
    let evt = apply(
        e,
        Command::LoadFont {
            id: "test-latin".into(),
            bytes,
        },
    );
    assert!(matches!(evt, Event::FontLoaded { .. }), "{evt:?}");
}

fn open(bytes: &[u8], format: DocFormat) -> Command {
    Command::OpenDocument {
        bytes: bytes.to_vec(),
        format,
        name: Some("early.txt".into()),
        defaults: None,
        limits: None,
        password: None,
    }
}

fn open_text(text: &str) -> Command {
    open(text.as_bytes(), DocFormat::PlainText)
}

/// What the shell sends, at a `devicePixelRatio` of 1.
fn layout_config(ratio: f32) -> Command {
    Command::SetLayoutConfig {
        font_id: "test-latin".into(),
        base_direction: "LTR".into(),
        px_size: 24.0,
        line_height: 36.0,
        align: "START".into(),
        device_pixel_ratio: Some(ratio),
    }
}

const RATIO: f32 = 4.0 / 3.0;

fn text(e: &Engine) -> String {
    e.undo.current().to_plain_text()
}

/// The painted width of page 1 in device px (an A4 page is 595.3 pt wide).
fn page_width(e: &Engine) -> f32 {
    *e.last_paint_dims.page_widths.first().unwrap_or(&0.0)
}

fn recover(snapshot: Vec<u8>, tail: Vec<Command>) -> (Engine, Event) {
    let mut e = cold_engine();
    let evt = apply(
        &mut e,
        Command::Recover {
            snapshot,
            log_tail: tail,
            renderer_downgrade: None,
            package: None,
        },
    );
    (e, evt)
}

/// `(document_restored, device_scale)` of an `Event::Recovered`.
fn restored(evt: &Event) -> (bool, Option<f32>) {
    match evt {
        Event::Recovered {
            document_restored,
            device_scale,
            ..
        } => (*document_restored, *device_scale),
        other => panic!("expected Recovered, got {other:?}"),
    }
}

/// The boot order of the issue: open, then the fonts, then the config.
#[test]
fn the_config_lands_on_the_document_that_is_already_open() {
    let mut e = cold_engine();
    let opened = apply(&mut e, open_text("opened early\nsecond line"));
    assert!(
        matches!(opened, Event::DocumentLoaded { .. }),
        "an open needs no layout: {opened:?}"
    );
    assert_eq!(e.last_paint_dims.page_count, 0, "nothing can paint yet");

    load_font(&mut e);
    let evt = apply(&mut e, layout_config(RATIO));
    let Event::SelectionChanged { can_undo, zoom, .. } = &evt else {
        panic!("the shell needs the caret back, got {evt:?}");
    };
    assert!(!can_undo, "the config is no edit");
    assert_eq!(*zoom, 1.0);
    assert_eq!(text(&e), "opened early\nsecond line");
    assert_eq!(e.last_paint_dims.page_count, 1);
    assert!(
        (page_width(&e) - 595.3 * RATIO).abs() < 1.0,
        "painted at the device scale: {}",
        page_width(&e)
    );

    /* And the document takes edits. */
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "X".into(),
        },
    );
    assert_eq!(text(&e), "Xopened early\nsecond line");
}

/// What the boot sent instead: the start page replaces the document. It is
/// the reason the shell asks which of the two to send.
#[test]
fn render_page_in_its_place_would_replace_the_document() {
    let mut e = cold_engine();
    apply(&mut e, open_text("opened early"));
    load_font(&mut e);
    apply(
        &mut e,
        Command::RenderPage {
            text: "Hello world".into(),
            font_id: "test-latin".into(),
            base_direction: "LTR".into(),
            px_size: 24.0,
            line_height: 36.0,
            align: "START".into(),
            device_pixel_ratio: Some(RATIO),
        },
    );
    assert_eq!(text(&e), "Hello world");
}

/// Issue #239 — a zoom or a device scale the shell set before there was a
/// config is folded in, exactly as `RenderPage` does it.
#[test]
fn a_queued_zoom_and_device_scale_reach_the_config() {
    let mut e = cold_engine();
    apply(&mut e, open_text("opened early"));
    load_font(&mut e);
    for cmd in [
        Command::SetZoom { scale: 1.5 },
        Command::SetDeviceScale { scale: 2.0 },
    ] {
        let evt = apply(&mut e, cmd);
        assert!(matches!(evt, Event::ZoomPending { .. }), "{evt:?}");
    }
    apply(&mut e, layout_config(RATIO));
    let cfg = e.layout_cfg.as_ref().expect("installed");
    assert_eq!((cfg.zoom, cfg.base_scale, cfg.scale), (1.5, 2.0, 3.0));
    assert_eq!((e.pending_zoom, e.pending_base_scale), (None, None));
}

/// A second config (a boot overtaken by a recovery sends one) changes how
/// the document is laid out and nothing else: not the text, the undo
/// history, the caret or the user's zoom.
#[test]
fn a_config_over_a_config_keeps_the_session_and_the_zoom() {
    let mut e = cold_engine();
    apply(&mut e, open_text("opened early"));
    load_font(&mut e);
    apply(&mut e, layout_config(RATIO));
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "abc".into(),
        },
    );
    apply(&mut e, Command::SetZoom { scale: 1.5 });
    let session = |e: &Engine| {
        (
            text(e),
            e.selection.clone(),
            e.undo.depth(),
            e.mutation_seq,
            e.user_zoom(),
        )
    };
    let before = session(&e);
    let evt = apply(&mut e, layout_config(2.0));
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    assert!(session(&e) == before, "{:?}", text(&e));
    let cfg = e.layout_cfg.as_ref().expect("installed");
    assert_eq!((cfg.base_scale, cfg.scale), (2.0, 3.0));
}

/// An engine nothing was opened in has no caret to report.
#[test]
fn a_config_before_any_document_answers_pong() {
    let mut e = cold_engine();
    load_font(&mut e);
    let evt = apply(&mut e, layout_config(RATIO));
    assert!(matches!(evt, Event::Pong), "{evt:?}");
    assert!(e.layout_cfg.is_some());
    /* A document opened later lays out under it. */
    apply(&mut e, open_text("opened later"));
    assert_eq!(e.last_paint_dims.page_count, 1);
}

/// A crash while the fonts were loading: the journal holds the open and no
/// config. The reply says so, and the config then lands on the recovered
/// document.
#[test]
fn a_session_recovered_without_a_config_says_it_holds_a_document() {
    let (mut e, evt) = recover(Vec::new(), vec![open_text("opened early")]);
    assert_eq!(restored(&evt), (true, None));
    load_font(&mut e);
    apply(&mut e, layout_config(RATIO));
    assert_eq!(text(&e), "opened early");
    assert_eq!(e.last_paint_dims.page_count, 1);

    /* The same from a snapshot taken before the config. */
    let mut live = cold_engine();
    apply(&mut live, open_text("opened early"));
    let (e, evt) = recover(live.snapshot_bytes().expect("snapshot"), Vec::new());
    assert_eq!(restored(&evt), (true, None));
    assert_eq!(text(&e), "opened early");
}

/// An open the engine refused restores no document: the shell then shows
/// its start page. So does an empty journal.
#[test]
fn a_refused_open_or_an_empty_journal_restores_no_document() {
    let damaged = open(b"PK\x03\x04 not a package", DocFormat::Docx);
    let mut live = cold_engine();
    let evt = apply(&mut live, damaged.clone());
    assert!(matches!(evt, Event::Error { .. }), "{evt:?}");
    for tail in [vec![damaged], Vec::new()] {
        let (_, evt) = recover(Vec::new(), tail);
        assert_eq!(restored(&evt), (false, None));
    }
}

/// Once the config is in the journal, a recovery brings the layout back
/// with the document, with the zoom the config found in the engine.
#[test]
fn a_replayed_config_restores_the_layout_and_keeps_the_zoom() {
    let journal = vec![
        open_text("opened early"),
        layout_config(RATIO),
        Command::InsertText {
            at: None,
            text: "abc".into(),
        },
        Command::SetZoom { scale: 1.5 },
    ];
    let (e, evt) = recover(Vec::new(), journal);
    assert_eq!(restored(&evt), (true, Some(RATIO)));
    assert_eq!(text(&e), "abcopened early");
    assert_eq!(e.user_zoom(), 1.5);

    let mut zoomed = cold_engine();
    apply(&mut zoomed, open_text("opened early"));
    load_font(&mut zoomed);
    apply(&mut zoomed, layout_config(RATIO));
    apply(&mut zoomed, Command::SetZoom { scale: 2.0 });
    let snapshot = zoomed.snapshot_bytes().expect("snapshot");
    let (e, evt) = recover(snapshot, vec![layout_config(2.0)]);
    assert_eq!(restored(&evt), (true, Some(2.0)));
    assert_eq!(e.user_zoom(), 2.0, "as the live engine kept it");
}
