//! Issue #194 — the engine's own "the document changed" signal. The worker
//! used to decide when to rebroadcast the accessibility tree from a
//! hand-kept allowlist of command types that drifted from the bridge; it
//! now compares `Engine::document_mutation_seq` across a command. This
//! table pins the contract per command CLASS: every document mutation
//! bumps the counter, every query / view / selection command leaves it
//! alone — so the worker needs no per-command bookkeeping.

use super::*;
use bridge::{
    BlockPath as WirePath, FieldKind, FormattingToggle, HeaderFooterArea, ImageFit, InsertSide,
    ListKind, TocSwitches,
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
    block_on(e.apply(cmd))
}

fn engine_with(doc: DocumentTree) -> Engine {
    let mut e = assemble_engine(None, None);
    let bytes = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
    let font = LoadedFont::parse("test-latin".to_string(), bytes).expect("parse test font");
    e.fonts.insert("test-latin".to_string(), Arc::new(font));
    e.layout_cfg = Some(RenderConfig {
        font_id: "test-latin".to_string(),
        base_direction: ShapingDirection::Ltr,
        px_size: 16.0,
        line_height: 26.0,
        alignment: Alignment::Start,
        scale: 1.0,
        base_scale: 1.0,
        zoom: 1.0,
    });
    e.undo = UndoStack::new(doc, 100);
    e.selection = Some(SelectionState {
        anchor: bpos_top(0, 0),
        caret: bpos_top(0, 0),
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
    e.review_date = "2026-01-01T00:00:00Z".into();
    e
}

/// `"hello world"` / `"second"` — two paragraphs, caret at the start.
fn text_doc() -> DocumentTree {
    DocumentTree::from_text("hello worldsecond").split_paragraph(engine::LogicalPos {
        path: EngineBlockPath::top(0),
        offset: 11,
    })
}

/// [`text_doc`] with the bookmark `Mark` over its first word.
fn go_to_mark() -> Command {
    Command::GoToPlace {
        place: bridge::DocumentPlace::Bookmark {
            name: "Mark".into(),
        },
        select: true,
    }
}

fn bookmark_doc() -> DocumentTree {
    let at = |offset| engine::LogicalPos::new(EngineBlockPath::top(0), offset);
    text_doc()
        .with_bookmark(&engine::StoryRef::body(), "Mark", &at(0), &at(5))
        .expect("a new bookmark")
}

/// `[Table 2×2, Paragraph "tail"]`.
fn table_doc() -> DocumentTree {
    DocumentTree::from_text("tail").insert_table(EngineBlockPath::top(0), 2, 2)
}

fn range(p: u32, a: u32, b: u32) -> BridgeLogicalRange {
    BridgeLogicalRange {
        start: bpos_top(p, a),
        end: bpos_top(p, b),
    }
}

pub(crate) fn no_attrs() -> TextAttrsPatch {
    TextAttrsPatch {
        bold: None,
        italic: None,
        underline: None,
        strike: None,
        font_family: None,
        font_size: None,
        color: None,
        bg_color: None,
        script: None,
        language: None,
        caps: None,
        small_caps: None,
        font_slot: None,
        effects: None,
    }
}

fn insert(text: &str) -> Command {
    Command::InsertText {
        at: None,
        text: text.into(),
    }
}

fn image() -> BridgeImageBlob {
    BridgeImageBlob {
        bytes: vec![0x89, b'P', b'N', b'G'],
        mime: "image/png".into(),
        width: 10,
        height: 10,
    }
}

fn red() -> Color {
    Color {
        r: 255,
        g: 0,
        b: 0,
        a: 255,
    }
}

fn viewport() -> BridgeRect {
    BridgeRect {
        x: 0.0,
        y: 0.0,
        w: 600.0,
        h: 800.0,
    }
}

fn docx_fixture() -> Vec<u8> {
    include_bytes!("../../format-docx/tests/fixtures/simple_text.docx").to_vec()
}

struct Case {
    label: &'static str,
    doc: fn() -> DocumentTree,
    setup: Vec<Command>,
    cmd: Command,
}

fn case(label: &'static str, doc: fn() -> DocumentTree, setup: Vec<Command>, cmd: Command) -> Case {
    Case {
        label,
        doc,
        setup,
        cmd,
    }
}

fn find_query(text: &str) -> bridge::FindQuery {
    bridge::FindQuery {
        text: text.into(),
        ..Default::default()
    }
}

/// Commands that change the document — one per mutation class the old
/// worker allowlist tracked, plus every class it missed (#194).
fn mutating_cases() -> Vec<Case> {
    let t = WirePath::top(0);
    vec![
        case("text: insert", text_doc, vec![], insert("x")),
        case(
            "bookmarks: add",
            text_doc,
            vec![],
            Command::AddBookmark {
                name: "Mark".into(),
            },
        ),
        case(
            "captions: insert",
            text_doc,
            vec![],
            Command::InsertCaption {
                label: "Figure".into(),
                text: "x".into(),
                number: bridge::CaptionNumber::Arabic,
                above: false,
                without_label: false,
                picture: None,
                chapter: None,
            },
        ),
        case(
            "references: insert",
            text_doc,
            vec![],
            Command::InsertReference {
                bookmark: None,
                at: Some(bpos_top(1, 0)),
                content: bridge::ReferenceContent::Text,
                link: true,
            },
        ),
        case(
            "captions: table of figures",
            text_doc,
            vec![],
            Command::InsertTableOfFigures {
                label: "Figure".into(),
                with_number: true,
            },
        ),
        case(
            "bookmarks: delete",
            bookmark_doc,
            vec![],
            Command::DeleteBookmark {
                name: "Mark".into(),
            },
        ),
        case(
            "text: replace the found word",
            text_doc,
            vec![Command::GoToMatch {
                query: find_query("world"),
                to: bridge::MatchTarget::Next,
            }],
            Command::ReplaceMatch {
                query: find_query("world"),
                replacement: "x".into(),
            },
        ),
        case(
            "text: replace every found word",
            text_doc,
            vec![],
            Command::ReplaceAllMatches {
                query: find_query("world"),
                replacement: "x".into(),
            },
        ),
        case(
            "text: delete range",
            text_doc,
            vec![],
            Command::DeleteRange {
                range: range(0, 0, 5),
            },
        ),
        case(
            "text: replace range",
            text_doc,
            vec![],
            Command::ReplaceRange {
                range: range(0, 0, 5),
                text: "howdy".into(),
            },
        ),
        case(
            "text: delete at caret (merge)",
            text_doc,
            vec![Command::SetSelection {
                range: range(1, 0, 0),
                caret: bpos_top(1, 0),
            }],
            Command::DeleteAtCaret {
                forward: false,
                by_word: false,
            },
        ),
        case(
            "text: split",
            text_doc,
            vec![],
            Command::SplitParagraph {
                at: Some(bpos_top(0, 5)),
            },
        ),
        case(
            "text: paste plain",
            text_doc,
            vec![],
            Command::PastePlain { text: "p".into() },
        ),
        case(
            "text: paste html",
            text_doc,
            vec![],
            Command::PasteHtml {
                html: "<p>h</p>".into(),
                media: Vec::new(),
            },
        ),
        case(
            "ime: commit",
            text_doc,
            vec![
                Command::BeginComposition {
                    at: Some(bpos_top(0, 0)),
                },
                Command::UpdateComposition {
                    text: "ع".into(),
                    target_range: None,
                },
            ],
            Command::EndComposition { commit: true },
        ),
        case(
            "format: run attrs",
            text_doc,
            vec![],
            Command::ApplyFormatting {
                range: Some(range(0, 0, 5)),
                attrs: TextAttrsPatch {
                    bold: Some(true),
                    ..no_attrs()
                },
            },
        ),
        case(
            "paragraph: align",
            text_doc,
            vec![],
            Command::SetParagraphAlign {
                range: Some(range(0, 0, 0)),
                align: BridgeAlignment::Center,
            },
        ),
        case(
            "paragraph: direction",
            text_doc,
            vec![],
            Command::SetParagraphDirection {
                range: Some(range(0, 0, 0)),
                direction: Direction::Rtl,
            },
        ),
        case(
            "paragraph: indent",
            text_doc,
            vec![],
            Command::SetParagraphIndent {
                range: Some(range(0, 0, 0)),
                start_pt: Some(18.0),
                end_pt: Some(0.0),
                first_line_pt: Some(0.0),
            },
        ),
        case(
            "paragraph: line spacing",
            text_doc,
            vec![],
            Command::SetLineSpacing {
                range: Some(range(0, 0, 0)),
                multiplier: 2.0,
            },
        ),
        case(
            "paragraph: space before / after",
            text_doc,
            vec![],
            Command::SetParagraphSpacing {
                range: Some(range(0, 0, 0)),
                before_pt: Some(12.0),
                after_pt: None,
            },
        ),
        case(
            "paragraph: shading",
            text_doc,
            vec![],
            Command::SetParagraphShading {
                range: Some(range(0, 0, 0)),
                color: Some(red()),
            },
        ),
        case(
            "style: apply",
            text_doc,
            vec![],
            Command::ApplyStyle {
                range: Some(range(0, 0, 0)),
                style_id: Some("Heading1".into()),
            },
        ),
        case(
            "list: toggle",
            text_doc,
            vec![],
            Command::ToggleList {
                range: Some(range(0, 0, 0)),
                kind: ListKind::Bullet,
            },
        ),
        case(
            "list: level",
            text_doc,
            vec![Command::ToggleList {
                range: Some(range(0, 0, 0)),
                kind: ListKind::Number,
            }],
            Command::ChangeListLevel {
                range: Some(range(0, 0, 0)),
                delta: 1,
            },
        ),
        case(
            "section: page break",
            text_doc,
            vec![],
            Command::InsertPageBreak {
                at: Some(bpos_top(0, 5)),
            },
        ),
        case(
            "section: section break",
            text_doc,
            vec![],
            Command::InsertSectionBreak {
                at: Some(bpos_top(0, 5)),
                kind: bridge::SectionBreakKind::NextPage,
            },
        ),
        case(
            "section: orientation",
            text_doc,
            vec![],
            Command::SetPageOrientation {
                at: Some(bpos_top(0, 0)),
                orientation: BridgePageOrientation::Landscape,
            },
        ),
        case(
            "section: margins",
            text_doc,
            vec![],
            Command::SetPageMargins {
                at: Some(bpos_top(0, 0)),
                top_pt: 36.0,
                right_pt: 36.0,
                bottom_pt: 36.0,
                left_pt: 36.0,
            },
        ),
        case(
            "field: insert",
            text_doc,
            vec![],
            Command::InsertField {
                at: Some(bpos_top(0, 0)),
                kind: FieldKind::Page,
            },
        ),
        case(
            "field: toc",
            text_doc,
            vec![],
            Command::InsertToc {
                at: Some(bpos_top(0, 0)),
                switches: TocSwitches::default(),
            },
        ),
        case(
            "note: footnote",
            text_doc,
            vec![],
            Command::InsertFootnote {
                at: Some(bpos_top(0, 5)),
            },
        ),
        case(
            "note: endnote",
            text_doc,
            vec![],
            Command::InsertEndnote {
                at: Some(bpos_top(0, 5)),
            },
        ),
        case(
            "story: text box",
            text_doc,
            vec![],
            Command::InsertTextBox {
                at: Some(bpos_top(0, 5)),
                width_emu: 914_400,
                height_emu: 457_200,
            },
        ),
        case(
            "story: header edit",
            text_doc,
            vec![Command::EnterHeaderFooter {
                page: 0,
                area: HeaderFooterArea::Header,
                slot: None,
            }],
            insert("head"),
        ),
        case(
            "image: insert",
            text_doc,
            vec![],
            Command::InsertImage {
                at: Some(bpos_top(0, 5)),
                image: image(),
                fit: ImageFit::Original,
                more: Vec::new(),
                pasted: false,
            },
        ),
        case(
            "table: insert",
            text_doc,
            vec![],
            Command::InsertTable {
                at: WirePath::top(1),
                rows: 2,
                cols: 2,
            },
        ),
        case(
            "table: delete",
            table_doc,
            vec![],
            Command::DeleteTable { path: t.clone() },
        ),
        case(
            "table: row",
            table_doc,
            vec![],
            Command::InsertRow {
                table_path: t.clone(),
                row: 0,
                side: InsertSide::After,
            },
        ),
        case(
            "table: column",
            table_doc,
            vec![],
            Command::DeleteColumn {
                table_path: t.clone(),
                col: 1,
            },
        ),
        case(
            "table: merge",
            table_doc,
            vec![],
            Command::MergeCells {
                table_path: t.clone(),
                from_row: 0,
                from_col: 0,
                to_row: 0,
                to_col: 1,
            },
        ),
        case(
            "table: shading",
            table_doc,
            vec![],
            Command::SetCellShading {
                table_path: t,
                row: 0,
                col: 0,
                color: Some(red()),
            },
        ),
        case(
            "review: comment",
            text_doc,
            vec![],
            Command::InsertComment {
                range: Some(range(0, 0, 5)),
                text: "note".into(),
                author: "A".into(),
            },
        ),
        /* Issue #742 — the review switch is saved (`<w:trackRevisions/>`)
        but sits outside history, so the flip bumps the counter itself. */
        case(
            "review: toggle tracking on",
            text_doc,
            vec![],
            Command::ToggleTrackChanges { enabled: true },
        ),
        case("history: undo", text_doc, vec![insert("x")], Command::Undo),
        case(
            "history: redo",
            text_doc,
            vec![insert("x"), Command::Undo],
            Command::Redo,
        ),
        case(
            "load: docx",
            text_doc,
            vec![],
            Command::LoadDocx {
                bytes: docx_fixture(),
            },
        ),
        case(
            "load: render page reset",
            text_doc,
            vec![],
            Command::RenderPage {
                text: "fresh".into(),
                font_id: "test-latin".into(),
                base_direction: "LTR".into(),
                px_size: 16.0,
                line_height: 26.0,
                align: "START".into(),
                device_pixel_ratio: None,
            },
        ),
    ]
}

/// Commands that never change the document.
fn query_cases() -> Vec<Case> {
    vec![
        case("ping", text_doc, vec![], Command::Ping),
        case("stats", text_doc, vec![], Command::RequestStats),
        case(
            "hit test",
            text_doc,
            vec![],
            Command::HitTest {
                at: BridgePoint { x: 10.0, y: 10.0 },
            },
        ),
        case(
            "selection: set",
            text_doc,
            vec![],
            Command::SetSelection {
                range: range(0, 0, 5),
                caret: bpos_top(0, 5),
            },
        ),
        case(
            "selection: move caret",
            text_doc,
            vec![],
            Command::MoveCaret {
                direction: MoveDirection::Right,
                extend: false,
            },
        ),
        case("selection: all", text_doc, vec![], Command::SelectAll),
        case(
            "clipboard: copy",
            text_doc,
            vec![Command::SelectAll],
            Command::GetSelectionAsClipboard { include_docx: None },
        ),
        case(
            "a11y: delta",
            text_doc,
            vec![],
            Command::RequestAccessibilityDelta,
        ),
        case(
            "view: paint",
            text_doc,
            vec![],
            Command::RequestPaint {
                viewport: viewport(),
                dirty: None,
            },
        ),
        case(
            "view: viewport",
            text_doc,
            vec![],
            Command::SetViewport { rect: viewport() },
        ),
        case(
            "view: zoom",
            text_doc,
            vec![],
            Command::SetZoom { scale: 1.5 },
        ),
        case(
            "view: field codes",
            text_doc,
            vec![],
            Command::SetFieldCodeView { enabled: true },
        ),
        case(
            "view: formatting marks",
            text_doc,
            vec![],
            Command::SetFormattingMarks {
                enabled: true,
                names: Default::default(),
                hidden_text: false,
            },
        ),
        case("save: docx", text_doc, vec![], Command::SaveDocx),
        case(
            "snapshot",
            text_doc,
            vec![],
            Command::Snapshot {
                seq: None,
                detach_package: None,
                known_package_hash: None,
                detach_parts: None,
            },
        ),
        case("images: rects", text_doc, vec![], Command::GetImageRects),
        case("links: context", text_doc, vec![], Command::GetLinkContext),
        case(
            "links: under the pointer",
            text_doc,
            vec![],
            Command::ResolveLinkAtPoint {
                page: 0,
                at: BridgePoint { x: 100.0, y: 100.0 },
            },
        ),
        case(
            "links: go to the top",
            text_doc,
            vec![],
            Command::GoToPlace {
                place: bridge::DocumentPlace::Bookmark {
                    name: "_top".into(),
                },
                select: false,
            },
        ),
        case(
            "links: none to remove",
            text_doc,
            vec![],
            Command::RemoveLink,
        ),
        case(
            "styles: gallery",
            text_doc,
            vec![],
            Command::GetStyleGallery,
        ),
        case("theme: colours", text_doc, vec![], Command::GetThemeColors),
        case(
            "table: properties",
            text_doc,
            vec![],
            Command::GetTableProperties,
        ),
        case(
            "paragraph: properties",
            text_doc,
            vec![],
            Command::GetParagraphProperties,
        ),
        case(
            "paragraph: the dialog with nothing touched",
            text_doc,
            vec![],
            Command::SetParagraphProperties {
                range: None,
                patch: bridge::ParagraphPropertiesPatch::default(),
            },
        ),
        case(
            "hyphenation: it is off already",
            text_doc,
            vec![],
            Command::SetAutoHyphenation { on: false },
        ),
        case(
            "table: style gallery",
            text_doc,
            vec![],
            Command::GetTableStyleGallery { accent: Some(1) },
        ),
        case(
            "formatting: copy",
            text_doc,
            vec![],
            Command::CopyFormatting,
        ),
        case(
            "formatting: plain text has nothing to clear",
            text_doc,
            vec![],
            Command::ClearFormatting {
                scope: bridge::ClearFormattingScope::All,
            },
        ),
        case(
            "captions: what one would caption",
            text_doc,
            vec![],
            Command::GetCaptionContext {
                picture: None,
                chapter: Some(1),
            },
        ),
        case(
            "references: what to refer to",
            text_doc,
            vec![],
            Command::GetReferenceTargets,
        ),
        case("bookmarks: go to", bookmark_doc, vec![], go_to_mark()),
        case(
            "bookmarks: add where it is",
            bookmark_doc,
            vec![go_to_mark()],
            Command::AddBookmark {
                name: "Mark".into(),
            },
        ),
        case("outline", text_doc, vec![], Command::GetDocumentOutline),
        /* Issue #845 — looking for text, and replacing none. */
        case("find: seed", text_doc, vec![], Command::GetFindSeed),
        case(
            "find: list",
            text_doc,
            vec![],
            Command::Find {
                query: find_query("e"),
                first_row: 0,
                rows: 10,
            },
        ),
        case(
            "find: highlights",
            text_doc,
            vec![],
            Command::GetFindHighlights {
                query: find_query("e"),
                first_page: 0,
                last_page: 0,
            },
        ),
        case(
            "find: next",
            text_doc,
            vec![],
            Command::GoToMatch {
                query: find_query("e"),
                to: bridge::MatchTarget::Next,
            },
        ),
        case(
            "replace: no match is selected",
            text_doc,
            vec![],
            Command::ReplaceMatch {
                query: find_query("e"),
                replacement: "x".into(),
            },
        ),
        case(
            "replace all: nothing found",
            text_doc,
            vec![],
            Command::ReplaceAllMatches {
                query: find_query("no such text"),
                replacement: "x".into(),
            },
        ),
        /* Issue #742 — selecting the review mode the engine is already in
        changes nothing a save would write. (A real flip is a mutation:
        see `mutating_cases` and `track_changes_flip_is_a_saved_change`.) */
        case(
            "review: toggle tracking to its current mode",
            text_doc,
            vec![],
            Command::ToggleTrackChanges { enabled: false },
        ),
        case(
            "ime: preview only",
            text_doc,
            vec![Command::BeginComposition {
                at: Some(bpos_top(0, 0)),
            }],
            Command::UpdateComposition {
                text: "ع".into(),
                target_range: None,
            },
        ),
    ]
}

fn run(c: Case) -> (u64, u64, Event) {
    let mut e = engine_with((c.doc)());
    for s in c.setup {
        let evt = apply(&mut e, s);
        assert!(
            !matches!(evt, Event::Error { .. }),
            "{}: setup failed: {evt:?}",
            c.label
        );
    }
    let before = e.mutation_seq;
    let evt = apply(&mut e, c.cmd);
    (before, e.mutation_seq, evt)
}

#[test]
fn every_mutating_command_class_bumps_the_mutation_seq() {
    for c in mutating_cases() {
        let label = c.label;
        let (before, after, evt) = run(c);
        assert!(!matches!(evt, Event::Error { .. }), "{label}: {evt:?}");
        assert!(after > before, "{label}: mutation_seq {before} -> {after}");
    }
}

#[test]
fn queries_leave_the_mutation_seq_alone() {
    for c in query_cases() {
        let label = c.label;
        let (before, after, evt) = run(c);
        assert!(!matches!(evt, Event::Error { .. }), "{label}: {evt:?}");
        assert_eq!(before, after, "{label}: a query bumped mutation_seq");
    }
}

/// A no-op attempt at a mutation (nothing to undo) is not a mutation.
#[test]
fn a_no_op_undo_is_not_a_mutation() {
    let mut e = engine_with(text_doc());
    let before = e.mutation_seq;
    apply(&mut e, Command::Undo);
    assert_eq!(e.mutation_seq, before);
}

/// The counter is monotonic across stack swaps: a reload restarts the undo
/// revision at 0, and the seq must not follow it down (nor collide with a
/// value the worker already broadcast for).
#[test]
fn mutation_seq_is_monotonic_across_a_document_reload() {
    let mut e = engine_with(text_doc());
    apply(&mut e, insert("a"));
    apply(&mut e, insert("b"));
    let before = e.mutation_seq;
    apply(
        &mut e,
        Command::LoadDocx {
            bytes: docx_fixture(),
        },
    );
    let after_load = e.mutation_seq;
    assert!(after_load > before);
    apply(&mut e, insert("c"));
    assert!(e.mutation_seq > after_load);
}

/// `Event::Painted` carries the counter (the explicit paint and the
/// `SetViewport` synthetic alike), so a consumer that only sees paints can
/// tell a content change from a scroll.
#[test]
fn painted_carries_the_mutation_seq() {
    let mut e = engine_with(text_doc());
    apply(&mut e, insert("a"));
    let seq = e.mutation_seq;
    assert!(seq > 0);
    let Event::Painted { mutation_seq, .. } = apply(
        &mut e,
        Command::RequestPaint {
            viewport: viewport(),
            dirty: None,
        },
    ) else {
        panic!("RequestPaint answers Painted");
    };
    assert_eq!(mutation_seq, seq);
    let Event::Painted { mutation_seq, .. } =
        apply(&mut e, Command::SetViewport { rect: viewport() })
    else {
        panic!("SetViewport answers Painted");
    };
    assert_eq!(mutation_seq, seq);
}

/// End to end on the engine side: the delta the worker requests after a
/// class the old allowlist missed (a field insert) is a real
/// single-paragraph `Update`, never a full-tree replace.
#[test]
fn a_missed_class_now_yields_a_fine_grained_a11y_update() {
    let mut e = engine_with(text_doc());
    let _ = e.build_a11y_delta();
    let before = e.mutation_seq;
    apply(
        &mut e,
        Command::InsertField {
            at: Some(bpos_top(0, 0)),
            kind: FieldKind::Page,
        },
    );
    assert!(e.mutation_seq > before);
    let patches = e.build_a11y_delta();
    assert!(
        matches!(patches.as_slice(), [A11yPatch::Update { index: 0, .. }]),
        "{patches:?}"
    );
}

/// Issue #260 — `SelectionChanged.document_revision` is the revision the
/// command LEFT the document at: an edit's own reply already carries the
/// bumped value (the handler builds the event before `apply` bumps, so
/// `apply` re-stamps it), and a pure selection move keeps it unchanged —
/// which is what lets the shell's clipboard cache key on it.
#[test]
fn selection_changed_carries_the_post_command_document_revision() {
    let mut e = engine_with(text_doc());
    let before = e.mutation_seq;
    let Event::SelectionChanged {
        document_revision, ..
    } = apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "x".into(),
        },
    )
    else {
        panic!("an interactive insert answers SelectionChanged");
    };
    assert!(e.mutation_seq > before, "the insert mutated");
    assert_eq!(
        document_revision, e.mutation_seq,
        "reply carries the post-edit revision"
    );

    let edited = e.mutation_seq;
    let Event::SelectionChanged {
        document_revision, ..
    } = apply(
        &mut e,
        Command::SetSelection {
            range: range(1, 0, 3),
            caret: bpos_top(1, 3),
        },
    )
    else {
        panic!("SetSelection answers SelectionChanged");
    };
    assert_eq!(
        document_revision, edited,
        "a selection move keeps the revision"
    );
}

/* ---- Issue #742: the signal the shell's unsaved-changes fold reads ------ */

/// The shell marks the document unsaved only when this counter moved across
/// an accepted command, so every command the UI can send that the engine
/// answers WITHOUT editing anything must leave it alone: a caret that is
/// only armed with a pending style, a history step that does not exist, a
/// Backspace / Delete that has nothing to remove, a Track Changes switch
/// set to the mode it is already in.
#[test]
fn accepted_commands_that_change_nothing_leave_the_revision_alone() {
    /* Bold on a collapsed caret arms the NEXT typed text; the document
    is untouched. */
    let mut e = engine_with(text_doc());
    let before = e.mutation_seq;
    let evt = apply(
        &mut e,
        Command::ToggleFormatting {
            attr: FormattingToggle::Bold,
            underline_style: None,
        },
    );
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    assert!(
        e.pending_format.is_some(),
        "the toggle armed a pending style"
    );
    assert_eq!(e.mutation_seq, before, "bold on a collapsed caret");

    /* The same through an explicit `ApplyFormatting` of a collapsed range. */
    let evt = apply(
        &mut e,
        Command::ApplyFormatting {
            range: None,
            attrs: TextAttrsPatch {
                italic: Some(true),
                ..no_attrs()
            },
        },
    );
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    assert_eq!(e.mutation_seq, before, "italic on a collapsed caret");

    /* Undo / Redo with an empty history. */
    let mut e = engine_with(text_doc());
    let before = e.mutation_seq;
    for cmd in [Command::Undo, Command::Redo] {
        let evt = apply(&mut e, cmd);
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    }
    assert_eq!(
        e.mutation_seq, before,
        "undo / redo with nothing to step to"
    );

    /* Backspace / Delete at the very start / end of the document remove
    nothing (`collapsed_delete_plan` -> `Nothing`). */
    let mut e = engine_with(text_doc());
    let before = e.mutation_seq;
    let evt = apply(
        &mut e,
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
    );
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    assert_eq!(
        e.mutation_seq, before,
        "Backspace at the start of the document"
    );
}

/// The counterpart: the SAME commands do move it once they have something
/// to do, so a typed character after a no-op still marks the document.
#[test]
fn the_same_commands_move_the_revision_when_they_have_something_to_do() {
    let mut e = engine_with(text_doc());
    let before = e.mutation_seq;
    apply(&mut e, insert("x"));
    assert!(e.mutation_seq > before, "typing");

    let typed = e.mutation_seq;
    apply(&mut e, Command::Undo);
    assert!(e.mutation_seq > typed, "undo of a real step moves it too");
    let undone = e.mutation_seq;
    apply(&mut e, Command::Redo);
    assert!(e.mutation_seq > undone, "redo of a real step moves it too");

    /* Bold over a real range edits the text. */
    let mut e = engine_with(text_doc());
    let before = e.mutation_seq;
    apply(
        &mut e,
        Command::ApplyFormatting {
            range: Some(range(0, 0, 5)),
            attrs: TextAttrsPatch {
                bold: Some(true),
                ..no_attrs()
            },
        },
    );
    assert!(e.mutation_seq > before, "bold over a range");
}

/// The Track Changes switch is written by a save (`<w:trackRevisions/>`,
/// issue #354) but is engine state, not a history step. Flipping it must
/// move the counter exactly when the saved bytes change - otherwise the
/// shell's fold (which no longer looks at the command's class) would let a
/// toggled-and-forgotten setting vanish without a prompt.
#[test]
fn track_changes_flip_is_a_saved_change() {
    let mut e = engine_with(text_doc());
    apply(
        &mut e,
        Command::LoadDocx {
            bytes: docx_fixture(),
        },
    );
    let save = |e: &mut Engine| -> Vec<u8> {
        match apply(e, Command::SaveDocx) {
            Event::DocumentSaved { bytes, .. } => bytes,
            other => panic!("save answered {other:?}"),
        }
    };
    let off = save(&mut e);

    let seq = e.mutation_seq;
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    assert!(e.mutation_seq > seq, "flipping the switch on");
    let on = save(&mut e);
    assert_ne!(off, on, "the saved file carries the switch");

    /* Setting the mode it is already in changes neither. */
    let seq = e.mutation_seq;
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    assert_eq!(e.mutation_seq, seq, "no flip, no change");
    assert_eq!(save(&mut e), on, "and the file is the same");

    let seq = e.mutation_seq;
    apply(&mut e, Command::ToggleTrackChanges { enabled: false });
    assert!(e.mutation_seq > seq, "flipping it back off");
    assert_eq!(save(&mut e), off, "back to the original bytes");
}

/* ---- Issue #783: formatting that sets what is already there is no edit ---- */

/// Across both paragraphs of [`text_doc`] (`"hello world"` / `"second"`).
fn both_paragraphs() -> BridgeLogicalRange {
    BridgeLogicalRange {
        start: bpos_top(0, 0),
        end: bpos_top(1, 6),
    }
}

fn single_border() -> BridgeCellBorders {
    let stroke = || {
        Some(bridge::BridgeBorderStroke {
            size_eighth_pt: 4,
            ..Default::default()
        })
    };
    BridgeCellBorders {
        top: stroke(),
        bottom: stroke(),
        ..Default::default()
    }
}

/// One command per formatting family the toolbar / dialogs send: every
/// paragraph-level range command and character formatting. Each one
/// CHANGES [`text_doc`] the first time and finds everything already set
/// the second time.
fn formatting_families(r: BridgeLogicalRange) -> Vec<(&'static str, Command)> {
    vec![
        (
            "paragraph: align",
            Command::SetParagraphAlign {
                range: Some(r.clone()),
                align: BridgeAlignment::Center,
            },
        ),
        (
            "paragraph: direction",
            Command::SetParagraphDirection {
                range: Some(r.clone()),
                direction: Direction::Rtl,
            },
        ),
        (
            "paragraph: indent",
            Command::SetParagraphIndent {
                range: Some(r.clone()),
                start_pt: Some(18.0),
                end_pt: Some(0.0),
                first_line_pt: Some(-9.0),
            },
        ),
        (
            "paragraph: tab stops",
            Command::SetTabStops {
                range: Some(r.clone()),
                stops: vec![bridge::BridgeTabStop {
                    position_pt: 72.0,
                    kind: bridge::BridgeTabKind::Center,
                    leader: None,
                }],
            },
        ),
        (
            "paragraph: line spacing",
            Command::SetLineSpacing {
                range: Some(r.clone()),
                multiplier: 2.0,
            },
        ),
        (
            "paragraph: shading",
            Command::SetParagraphShading {
                range: Some(r.clone()),
                color: Some(red()),
            },
        ),
        (
            "paragraph: borders",
            Command::SetParagraphBorders {
                range: Some(r.clone()),
                borders: single_border(),
                edges: None,
            },
        ),
        (
            "style: apply",
            Command::ApplyStyle {
                range: Some(r.clone()),
                style_id: Some("Heading1".into()),
            },
        ),
        (
            "characters: bold",
            Command::ApplyFormatting {
                range: Some(r.clone()),
                attrs: TextAttrsPatch {
                    bold: Some(true),
                    ..no_attrs()
                },
            },
        ),
        (
            "characters: size + colour",
            Command::ApplyFormatting {
                range: Some(r),
                attrs: TextAttrsPatch {
                    font_size: Some(14.0),
                    color: Some(red()),
                    ..no_attrs()
                },
            },
        ),
    ]
}

/// The state a no-op must leave alone.
#[derive(Debug, PartialEq)]
struct History {
    seq: u64,
    depth: u32,
    can_redo: bool,
    revision: u64,
}

fn history(e: &Engine) -> History {
    History {
        seq: e.mutation_seq,
        depth: e.undo.depth(),
        can_redo: e.undo.can_redo(),
        revision: e.undo.revision(),
    }
}

/// Apply `cmd` (it must change the document), then give the history a redo
/// branch, then apply `cmd` AGAIN: the second one must answer the selection
/// without an undo step — same `mutation_seq` (so the shell does not mark
/// the document unsaved), same depth, the redo branch kept. `Some(why)`
/// when it did not (collected, so a failure names every family at once).
fn repeat_violation(e: &mut Engine, label: &str, cmd: Command) -> Option<String> {
    let before = e.mutation_seq;
    let evt = apply(e, cmd.clone());
    assert!(!matches!(evt, Event::Error { .. }), "{label}: {evt:?}");
    assert!(e.mutation_seq > before, "{label}: the first one is an edit");
    /* A redo branch to keep: an edit, undone. */
    apply(e, insert("z"));
    apply(e, Command::Undo);
    assert!(e.undo.can_redo(), "{label}: setup leaves a redo step");
    let kept = history(e);
    let evt = apply(e, cmd);
    let Event::SelectionChanged {
        document_revision, ..
    } = evt
    else {
        return Some(format!("{label}: answered {evt:?}"));
    };
    let now = history(e);
    if now != kept || document_revision != kept.seq {
        return Some(format!(
            "{label}: the repeat pushed a step: {kept:?} -> {now:?} (reply revision {document_revision})"
        ));
    }
    None
}

fn assert_no_violations(violations: Vec<String>) {
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

#[test]
fn a_formatting_command_that_sets_what_is_there_is_not_an_edit() {
    let mut violations = Vec::new();
    for (scope, r) in [
        ("one paragraph", range(0, 0, 5)),
        ("two paragraphs", both_paragraphs()),
    ] {
        for (label, cmd) in formatting_families(r) {
            let mut e = engine_with(text_doc());
            violations.extend(repeat_violation(&mut e, &format!("{scope} / {label}"), cmd));
        }
    }
    assert_no_violations(violations);
}

/// Inside a header the same commands go through the story path
/// (`story_mutate_changed`, `story_apply_formatting`).
#[test]
fn a_formatting_no_op_in_a_header_is_not_an_edit() {
    let mut violations = Vec::new();
    for (label, cmd) in formatting_families(range(0, 0, 4)) {
        let mut e = engine_with(text_doc());
        apply(
            &mut e,
            Command::EnterHeaderFooter {
                page: 0,
                area: HeaderFooterArea::Header,
                slot: None,
            },
        );
        apply(&mut e, insert("head"));
        assert!(e.story_active(), "{label}: editing the header");
        violations.extend(repeat_violation(&mut e, label, cmd));
    }
    assert_no_violations(violations);
}

/// Review mode: a format change that changes nothing records nothing and
/// pushes nothing; the first (real) change keeps its one record.
#[test]
fn a_tracked_formatting_no_op_records_nothing() {
    let mut e = engine_with(text_doc());
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    let bold = Command::ApplyFormatting {
        range: Some(range(0, 0, 5)),
        attrs: TextAttrsPatch {
            bold: Some(true),
            ..no_attrs()
        },
    };
    let records = |e: &Engine| {
        e.undo
            .current()
            .paragraph_at_path(&EngineBlockPath::top(0))
            .unwrap()
            .revisions
            .len()
    };
    assert_no_violations(
        repeat_violation(&mut e, "tracked bold", bold.clone())
            .into_iter()
            .collect(),
    );
    assert_eq!(records(&e), 1, "the real change recorded once");
    apply(&mut e, bold);
    assert_eq!(records(&e), 1, "the repeat recorded nothing");
}

/// A range that is PARTLY set changes only what is not: the paragraph that
/// already had the alignment is not dirtied (it keeps its source bytes),
/// and a repeat over a paragraph read from `.docx` with that alignment
/// leaves the saved file byte-identical.
#[test]
fn a_formatting_no_op_keeps_the_source_bytes() {
    /* A package whose first paragraph is centred, read back so both
    paragraphs are clean source paragraphs. */
    let source = text_doc().set_alignment(
        engine::LogicalPos {
            path: EngineBlockPath::top(0),
            offset: 0,
        },
        engine::LogicalPos {
            path: EngineBlockPath::top(0),
            offset: 0,
        },
        engine::Alignment::Center,
    );
    let bytes = format_docx::build_minimal_docx(&source).expect("build the package");
    let mut e = engine_with(text_doc());
    let evt = apply(&mut e, Command::LoadDocx { bytes });
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    let save = |e: &mut Engine| -> Vec<u8> {
        match apply(e, Command::SaveDocx) {
            Event::DocumentSaved { bytes, .. } => bytes,
            other => panic!("save answered {other:?}"),
        }
    };
    let dirty = |e: &Engine, i: u32| {
        e.undo
            .current()
            .paragraph_at_path(&EngineBlockPath::top(i))
            .expect("a paragraph")
            .dirty
    };
    assert!(!dirty(&e, 0) && !dirty(&e, 1), "read back clean");
    let zero_edit = save(&mut e);

    let kept = history(&e);
    apply(
        &mut e,
        Command::SetParagraphAlign {
            range: Some(range(0, 0, 3)),
            align: BridgeAlignment::Center,
        },
    );
    assert_eq!(history(&e), kept, "centring a centred paragraph");
    assert!(!dirty(&e, 0), "and it keeps its source bytes");
    assert_eq!(save(&mut e), zero_edit, "the saved file is unchanged");

    /* Both paragraphs: only the second one changes. */
    apply(
        &mut e,
        Command::SetParagraphAlign {
            range: Some(both_paragraphs()),
            align: BridgeAlignment::Center,
        },
    );
    assert!(e.mutation_seq > kept.seq, "the second paragraph is centred");
    assert!(!dirty(&e, 0), "the first, already centred, stays clean");
    assert!(dirty(&e, 1), "the second is regenerated");
}

/* ---- Issue #812: page setup that sets what is already there is no edit ---- */

/// One command per page-setup / section family (plus the style definition,
/// which has the same shape). Each one CHANGES a stock document the first
/// time and finds everything already set the second time.
fn page_setup_families() -> Vec<(&'static str, Command)> {
    let at = || bpos_top(0, 0);
    vec![
        (
            "section: margins",
            Command::SetPageMargins {
                at: Some(at()),
                top_pt: 36.0,
                right_pt: 54.0,
                bottom_pt: 36.0,
                left_pt: 54.0,
            },
        ),
        (
            "section: orientation",
            Command::SetPageOrientation {
                at: Some(at()),
                orientation: BridgePageOrientation::Landscape,
            },
        ),
        (
            "section: columns",
            Command::SetColumns {
                at: Some(at()),
                count: 2,
                gutter_pt: 24.0,
                cols: Vec::new(),
                separator: None,
            },
        ),
        (
            "section: columns of their own widths, a line between",
            Command::SetColumns {
                at: Some(at()),
                count: 2,
                gutter_pt: 36.0,
                cols: vec![
                    BridgeColumn {
                        width_pt: 120.0,
                        space_pt: 36.0,
                    },
                    BridgeColumn {
                        width_pt: 295.3,
                        space_pt: 0.0,
                    },
                ],
                separator: Some(true),
            },
        ),
        (
            "section: direction",
            Command::SetSectionDirection {
                at: Some(at()),
                direction: Direction::Rtl,
            },
        ),
        (
            "section: page borders",
            Command::SetPageBorders {
                at: Some(at()),
                borders: bridge::PageBordersPatch::default(),
                pages: bridge::PageBorderPages::FirstPage,
            },
        ),
        (
            "section: line numbers",
            Command::SetLineNumbering {
                at: Some(at()),
                numbering: Some(bridge::LineNumberingPatch {
                    distance_pt: Some(12.5),
                    ..Default::default()
                }),
            },
        ),
        (
            "section: a paragraph without line numbers",
            Command::SuppressLineNumbers {
                range: Some(BridgeLogicalRange {
                    start: at(),
                    end: at(),
                }),
                suppress: true,
            },
        ),
        (
            "section: a drop cap",
            Command::SetDropCap {
                at: Some(at()),
                drop_cap: bridge::BridgeDropCap {
                    kind: bridge::DropCapKind::InMargin,
                    lines: 2,
                    distance_pt: 7.2,
                    font_family: Some("amiri".to_owned()),
                },
                measured: None,
            },
        ),
        (
            "section: different first page",
            Command::SetTitlePage {
                enabled: true,
                slot: None,
            },
        ),
        (
            "document: different odd and even pages",
            Command::SetEvenOddHeaders {
                enabled: true,
                slot: None,
            },
        ),
    ]
}

/// The page-setup half of a style: the definition is what the command
/// touches, so a patch equal to it is no edit.
fn modify_heading() -> Command {
    Command::ModifyStyle {
        style_id: "Heading1".into(),
        properties: BridgeStyleProperties {
            run_props: Some(bridge::BridgeSpanStylePatch {
                bold: Some(true),
                font_size: Some(21.0),
                ..Default::default()
            }),
            para_props: Some(bridge::BridgeParaPropertiesPatch {
                alignment: Some(BridgeAlignment::Center),
                ..Default::default()
            }),
            ..Default::default()
        },
    }
}

#[test]
fn a_page_setup_command_that_sets_what_is_there_is_not_an_edit() {
    let mut violations = Vec::new();
    for (label, cmd) in page_setup_families() {
        let mut e = engine_with(text_doc());
        violations.extend(repeat_violation(
            &mut e,
            &format!("last section / {label}"),
            cmd,
        ));
    }
    /* The same on a section a paragraph mark closes: its properties live on
    that paragraph, which a no-op must not touch either. */
    for (label, cmd) in page_setup_families() {
        let mut e = engine_with(text_doc());
        apply(
            &mut e,
            Command::InsertSectionBreak {
                at: Some(bpos_top(0, 5)),
                kind: bridge::SectionBreakKind::NextPage,
            },
        );
        apply(
            &mut e,
            Command::SetSelection {
                range: range(0, 0, 0),
                caret: bpos_top(0, 0),
            },
        );
        violations.extend(repeat_violation(
            &mut e,
            &format!("inner section / {label}"),
            cmd,
        ));
    }
    /* A style definition. */
    let mut e = engine_with(text_doc());
    apply(
        &mut e,
        Command::ApplyStyle {
            range: Some(range(0, 0, 0)),
            style_id: Some("Heading1".into()),
        },
    );
    violations.extend(repeat_violation(
        &mut e,
        "style: definition",
        modify_heading(),
    ));
    assert_no_violations(violations);
}

/// Page setup set to what the FILE already says: the section keeps its
/// source bytes and the saved package is the one that was opened.
#[test]
fn a_page_setup_no_op_keeps_the_source_bytes() {
    let mut e = engine_with(text_doc());
    let bytes = format_docx::test_fixtures::uneven_columns_docx();
    let evt = apply(&mut e, Command::LoadDocx { bytes });
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    let save = |e: &mut Engine| -> Vec<u8> {
        match apply(e, Command::SaveDocx) {
            Event::DocumentSaved { bytes, .. } => bytes,
            other => panic!("save answered {other:?}"),
        }
    };
    let zero_edit = save(&mut e);
    let kept = history(&e);
    /* Section 1 is closed by paragraph 5, section 2 by the body. */
    for block in [0u32, 8] {
        let at = || bpos_top(block, 0);
        for cmd in [
            Command::SetPageMargins {
                at: Some(at()),
                top_pt: 72.0,
                right_pt: 72.0,
                bottom_pt: 72.0,
                left_pt: 72.0,
            },
            Command::SetPageOrientation {
                at: Some(at()),
                orientation: BridgePageOrientation::Portrait,
            },
            Command::SetTitlePage {
                enabled: false,
                slot: None,
            },
            Command::SetEvenOddHeaders {
                enabled: false,
                slot: None,
            },
        ] {
            let evt = apply(&mut e, cmd.clone());
            assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
            assert_eq!(history(&e), kept, "block {block}: {cmd:?}");
        }
    }
    let marker = e.undo.current().blocks[5].as_paragraph().expect("marker");
    assert!(!marker.dirty, "the section-closing paragraph stays clean");
    assert_eq!(save(&mut e), zero_edit, "the saved file is unchanged");
}

/// In a header the two header switches re-anchor the story; setting them to
/// what they are must neither push a step nor leave the header.
#[test]
fn a_header_switch_no_op_in_a_header_keeps_the_story() {
    for (label, cmd) in [
        (
            "different first page",
            Command::SetTitlePage {
                enabled: true,
                slot: None,
            },
        ),
        (
            "different odd and even pages",
            Command::SetEvenOddHeaders {
                enabled: true,
                slot: None,
            },
        ),
    ] {
        let mut e = engine_with(text_doc());
        apply(
            &mut e,
            Command::EnterHeaderFooter {
                page: 0,
                area: HeaderFooterArea::Header,
                slot: None,
            },
        );
        apply(&mut e, insert("head"));
        apply(&mut e, cmd.clone());
        assert!(e.story_active(), "{label}: still in the band");
        let kept = history(&e);
        let evt = apply(&mut e, cmd);
        assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
        assert!(e.story_active(), "{label}: the repeat keeps the band open");
        assert_eq!(history(&e), kept, "{label}: the repeat pushed a step");
    }
}

/// `"a\u{FFFC}b"` with a floating picture (0.5 in, 0.25 in into its frames,
/// square wrap) anchored at byte 1.
fn floating_picture_doc() -> DocumentTree {
    let mut doc = DocumentTree::from_text("a\u{FFFC}b");
    if let Some(p) = doc.blocks[0].as_paragraph_mut() {
        p.inline_objects.push(engine::InlineObject {
            at: 1,
            kind: engine::InlineKind::Image {
                rel_id: "nge_float_1".to_string(),
                width_emu: 914_400,
                height_emu: 457_200,
                media_key: None,
                framing: Default::default(),
            },
            anchor: Some(Box::new(engine::FloatAnchor::default())),
            source_xml: None,
            drawing: None,
            look: None,
        });
    }
    doc
}

/// A picture dropped where it was, resized to its own size or given the
/// wrap mode it has.
#[test]
fn a_picture_command_that_sets_what_is_there_is_not_an_edit() {
    let path = || WirePath::top(0);
    let mut violations = Vec::new();
    for (label, cmd) in [
        (
            "picture: size",
            Command::ResizeImage {
                path: path(),
                at: 1,
                width_emu: 1_828_800,
                height_emu: 914_400,
                story: Vec::new(),
            },
        ),
        (
            "picture: position",
            Command::MoveImage {
                path: path(),
                at: 1,
                offset_h_emu: 457_200,
                offset_v_emu: 228_600,
                story: Vec::new(),
            },
        ),
        (
            "picture: wrap",
            Command::SetImageWrap {
                path: path(),
                at: 1,
                wrap: bridge::ImageWrapMode::TopAndBottom,
                story: Vec::new(),
                place: None,
            },
        ),
        (
            "picture: framing",
            Command::SetImageFraming {
                path: path(),
                at: 1,
                framing: bridge::PictureFraming {
                    crop_left: 25_000,
                    rotation: 90 * 60_000,
                    flip_h: true,
                    ..Default::default()
                },
                size: Some(bridge::PictureSize {
                    width_emu: 685_800,
                    height_emu: 914_400,
                }),
                offset: Some(bridge::PictureOffset {
                    h_emu: Some(457_200),
                    v_emu: Some(228_600),
                }),
                story: Vec::new(),
            },
        ),
        (
            "picture: alternative text",
            Command::SetImageAltText {
                path: path(),
                at: 1,
                text: "A red square".into(),
                decorative: false,
                story: Vec::new(),
            },
        ),
    ] {
        let mut e = engine_with(floating_picture_doc());
        /* The redo branch of `repeat_violation` types at the caret: keep it
        after the picture so the picture's address holds. */
        apply(
            &mut e,
            Command::SetSelection {
                range: range(0, 4, 4),
                caret: bpos_top(0, 4),
            },
        );
        violations.extend(repeat_violation(&mut e, label, cmd));
    }
    assert_no_violations(violations);
}

/// "Link to Previous" set to the state the band is already in.
#[test]
fn a_header_link_no_op_is_not_an_edit() {
    let mut e = engine_with(text_doc());
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    apply(&mut e, insert("one"));
    apply(&mut e, Command::ExitHeaderFooter);
    apply(
        &mut e,
        Command::InsertSectionBreak {
            at: Some(bpos_top(0, 5)),
            kind: bridge::SectionBreakKind::NextPage,
        },
    );
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 1,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    assert!(e.story_active(), "editing section 2's header");
    /* A fresh section is born linked: linking it again changes nothing. */
    let kept = history(&e);
    let evt = apply(&mut e, Command::SetHeaderFooterLink { linked: true });
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    assert_eq!(history(&e), kept, "linking a linked header");
    assert!(e.story_active(), "and the header stays open");
    /* Unlink is an edit once, then nothing. */
    apply(&mut e, Command::SetHeaderFooterLink { linked: false });
    assert!(e.mutation_seq > kept.seq, "unlinking forks the part");
    let forked = history(&e);
    apply(&mut e, Command::SetHeaderFooterLink { linked: false });
    assert_eq!(history(&e), forked, "unlinking an unlinked header");
}
