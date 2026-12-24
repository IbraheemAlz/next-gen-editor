//! Document lifecycle commands: issue #338 (`CloseDocument` resets to the
//! seeded empty document instead of answering a `phase3_stub` error) and
//! issue #339 (`OpenDocument` with `PlainText` / `Html`).

use super::*;
use bridge::{DefaultPageSize as WirePageSize, HeaderFooterArea};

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
    e.undo = UndoStack::new(doc, UNDO_CAP);
    e.selection = Some(SelectionState {
        anchor: bpos_top(0, 0),
        caret: bpos_top(0, 0),
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
    e.review_date = "2026-01-01T00:00:00Z".into();
    e
}

fn range(p: u32, a: u32, b: u32) -> BridgeLogicalRange {
    BridgeLogicalRange {
        start: bpos_top(p, a),
        end: bpos_top(p, b),
    }
}

/// Issue #338 — typing, a comment, a name and track-changes all go; the
/// answer is a real `SelectionChanged` over the seeded empty document
/// with nothing to undo, at a moved document revision.
#[test]
fn close_document_resets_to_the_seeded_empty_document() {
    let mut e = engine_with(DocumentTree::from_text("hello world"));
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "abc".into(),
        },
    );
    let commented = apply(
        &mut e,
        Command::InsertComment {
            range: Some(range(0, 0, 3)),
            text: "note".into(),
            author: "Tester".into(),
        },
    );
    assert!(!matches!(commented, Event::Error { .. }), "{commented:?}");
    assert!(!e.undo.current().comment_defs.is_empty());
    assert!(e.undo.can_undo());
    e.document_name = Some("letter.docx".into());
    e.tracking_changes = true;
    let before = e.mutation_seq;

    let Event::SelectionChanged {
        range: sel,
        can_undo,
        can_redo,
        undo_depth,
        is_tracking_changes,
        editing_story,
        document_revision,
        ..
    } = apply(&mut e, Command::CloseDocument { defaults: None })
    else {
        panic!("CloseDocument answers SelectionChanged");
    };
    assert!(!can_undo && !can_redo, "undo history cleared");
    assert_eq!(undo_depth, e.undo.depth());
    assert!(!is_tracking_changes, "a new document records nothing");
    assert!(editing_story.is_none());
    assert_eq!(sel.start, bpos_top(0, 0));
    assert_eq!(sel.end, bpos_top(0, 0));
    assert!(e.mutation_seq > before, "the close is a document mutation");
    assert_eq!(document_revision, e.mutation_seq);

    let doc = e.undo.current();
    assert_eq!(doc.paragraph_count(), 1);
    assert_eq!(doc.to_plain_text(), "");
    assert!(doc.comment_defs.is_empty() && doc.comment_ranges.is_empty());
    assert!(doc.media.is_empty());
    assert!(doc.source_package.is_none());
    assert!(e.document_name.is_none());
    /* The session survives: fonts + layout config (zoom, direction). */
    assert!(e.layout_cfg.is_some());
    assert!(e.fonts.contains_key("test-latin"));
    /* And the engine keeps working on the fresh document. */
    let typed = apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "new".into(),
        },
    );
    assert!(matches!(typed, Event::SelectionChanged { .. }), "{typed:?}");
    assert_eq!(e.undo.current().to_plain_text(), "new");
}

/// Issue #338 — an opened `.docx`'s retained source package (#134) is
/// dropped: the next save goes through the minimal-package writer.
#[test]
fn close_document_drops_the_retained_source_package() {
    let mut e = engine_with(DocumentTree::from_text(""));
    let bytes = format_docx::build_minimal_docx(&DocumentTree::from_text("from a file"))
        .expect("build a .docx");
    let loaded = apply(&mut e, Command::LoadDocx { bytes });
    assert!(matches!(loaded, Event::DocumentLoaded { .. }), "{loaded:?}");
    assert!(e.undo.current().source_package.is_some());

    apply(&mut e, Command::CloseDocument { defaults: None });
    assert!(e.undo.current().source_package.is_none());
    assert!(e.detached_package.borrow().is_none());
    let saved = apply(&mut e, Command::SaveDocx);
    assert!(matches!(saved, Event::DocumentSaved { .. }), "{saved:?}");
}

/// Issue #338 — `StoryPolicy::ExitsStory`: closing from inside a header
/// leaves the story first instead of being rejected by the story gate.
#[test]
fn close_document_exits_an_active_story() {
    let mut e = engine_with(DocumentTree::from_text("body text"));
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    assert!(e.story_active());
    let closed = apply(&mut e, Command::CloseDocument { defaults: None });
    let Event::SelectionChanged { editing_story, .. } = closed else {
        panic!("CloseDocument answers SelectionChanged, got {closed:?}");
    };
    assert!(editing_story.is_none());
    assert!(!e.story_active());
    assert_eq!(e.undo.current().to_plain_text(), "");
}

/// Issue #399 — File > New is a blank page of the HOST's page setup (the
/// shape `OpenDocument.defaults` takes); a host that says nothing gets A4
/// and Word's widow control, as before.
#[test]
fn a_new_document_takes_the_hosts_page_setup() {
    let mut e = engine_with(DocumentTree::from_text("old"));
    apply(
        &mut e,
        Command::CloseDocument {
            defaults: Some(DocumentDefaults {
                page_size: Some(WirePageSize::Letter),
                widow_control: Some(false),
            }),
        },
    );
    let doc = e.undo.current();
    assert_eq!(doc.to_plain_text(), "");
    assert_eq!(doc.body_section.geometry, engine::PageGeometry::letter());
    assert_eq!(
        doc.settings.default_page_size,
        engine::DefaultPageSize::Letter
    );
    assert!(!doc.settings.widow_control_default);

    apply(&mut e, Command::CloseDocument { defaults: None });
    let doc = e.undo.current();
    assert_eq!(doc.body_section.geometry, engine::PageGeometry::a4());
    assert!(doc.settings.widow_control_default);
}

/// Issue #932 — the program starts with this command, before the layout
/// config is there. It takes effect and says so: an error showed every user
/// "The editor is still getting ready" at the start.
#[test]
fn a_new_document_before_anything_can_be_painted_is_no_error() {
    let mut e = assemble_engine(None, None);
    let answer = apply(&mut e, Command::CloseDocument { defaults: None });
    assert!(matches!(answer, Event::Pong), "{answer:?}");
    assert_eq!(e.undo.current().to_plain_text(), "");
    assert_eq!(
        e.undo.current().body_section.geometry,
        engine::PageGeometry::a4()
    );
}

/// Issue #399 — a new document has no past: Undo and Redo change nothing,
/// whatever the previous document's history held.
#[test]
fn undo_in_a_new_document_does_not_bring_the_old_one_back() {
    let mut e = engine_with(DocumentTree::from_text("hello world"));
    for text in ["one ", "two "] {
        apply(
            &mut e,
            Command::InsertText {
                at: None,
                text: text.into(),
            },
        );
        apply(&mut e, Command::SplitParagraph { at: None });
    }
    apply(&mut e, Command::Undo);
    assert!(e.undo.can_undo() && e.undo.can_redo());
    apply(&mut e, Command::CloseDocument { defaults: None });
    let seq = e.mutation_seq;
    for _ in 0..3 {
        apply(&mut e, Command::Undo);
        assert_eq!(e.undo.current().to_plain_text(), "");
    }
    apply(&mut e, Command::Redo);
    assert_eq!(e.undo.current().to_plain_text(), "");
    assert_eq!(e.mutation_seq, seq, "nothing to save: it stays unedited");
}

/// A `.docx` whose package carries one part of its own (`marker`).
fn docx_with_part(text: &str, marker: &str) -> Vec<u8> {
    format_docx::test_fixtures::package_with_document_xml(
        &format_docx::test_fixtures::document_xml_with_body(&format!(
            "<w:p><w:r><w:t>{text}</w:t></w:r></w:p>"
        )),
        &[("customXml/item1.xml", marker.as_bytes())],
    )
}

/// The bytes of `name` in the package an engine would save now.
fn saved_part(e: &mut Engine, name: &str) -> Option<Vec<u8>> {
    let Event::DocumentSaved { bytes, .. } = apply(e, Command::SaveDocx) else {
        panic!("the save must succeed");
    };
    let mut fresh = engine_with(DocumentTree::from_text(""));
    let loaded = open(&mut fresh, &bytes, DocFormat::Docx, "saved.docx");
    assert!(matches!(loaded, Event::DocumentLoaded { .. }), "{loaded:?}");
    let package = fresh.undo.current().source_package.clone()?;
    package
        .entries
        .iter()
        .find(|p| p.name == name)
        .map(|p| p.data.to_vec())
}

/// Issue #399 — the second document of a session starts clean, whichever
/// load brings it in: change tracking is what ITS settings say (off here),
/// it saves with its own package, and nothing keeps the first document's
/// package (megabytes, with embedded fonts) or name alive.
#[test]
fn a_second_open_after_a_tracked_session_starts_clean() {
    for by_load_docx in [false, true] {
        let mut e = engine_with(DocumentTree::from_text(""));
        open(
            &mut e,
            &docx_with_part("first", "<first/>"),
            DocFormat::Docx,
            "first.docx",
        );
        apply(&mut e, Command::ToggleTrackChanges { enabled: true });
        apply(
            &mut e,
            Command::InsertText {
                at: None,
                text: "tracked ".into(),
            },
        );
        apply(
            &mut e,
            Command::SetSelection {
                range: range(0, 0, 3),
                caret: bpos_top(0, 3),
            },
        );
        assert!(e.tracking_changes);
        /* The worker's checkpoint: the package is stored beside the
        snapshot and its key cached. */
        let snapshot = apply(
            &mut e,
            Command::Snapshot {
                seq: Some(1),
                detach_package: Some(true),
                known_package_hash: None,
                detach_parts: None,
            },
        );
        assert!(
            matches!(
                snapshot,
                Event::Snapshot {
                    package: Some(_),
                    ..
                }
            ),
            "{snapshot:?}"
        );
        let first_package = Arc::downgrade(
            e.undo
                .current()
                .source_package
                .as_ref()
                .expect("retained package"),
        );

        let second = docx_with_part("second", "<second/>");
        let loaded = if by_load_docx {
            apply(&mut e, Command::LoadDocx { bytes: second })
        } else {
            open(&mut e, &second, DocFormat::Docx, "second.docx")
        };
        assert!(matches!(loaded, Event::DocumentLoaded { .. }), "{loaded:?}");
        assert!(!e.tracking_changes, "the second document tracks nothing");
        assert!(
            first_package.upgrade().is_none(),
            "the first document's package is released"
        );
        assert_eq!(
            e.document_name.as_deref(),
            (!by_load_docx).then_some("second.docx"),
            "never the first document's name"
        );
        assert_eq!(
            saved_part(&mut e, "customXml/item1.xml").as_deref(),
            Some(b"<second/>".as_slice()),
            "saved with its own package"
        );
        /* Typing is a plain edit again. */
        apply(
            &mut e,
            Command::InsertText {
                at: None,
                text: "x".into(),
            },
        );
        let doc = e.undo.current();
        assert_eq!(doc.to_plain_text(), "xsecond");
        let p = doc.blocks[0].as_paragraph().expect("one paragraph");
        assert!(p.revisions.is_empty(), "{:?}", p.revisions);
    }
}

/// Issue #399 — a document whose own settings say it is tracked opens
/// tracked (#354): the reset takes the NEW document's word, it is no
/// blanket "off".
#[test]
fn a_tracked_document_still_opens_tracked_after_an_untracked_one() {
    let mut e = engine_with(DocumentTree::from_text("plain"));
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
        panic!("the save must succeed");
    };
    open(
        &mut e,
        &docx_with_part("plain", "<a/>"),
        DocFormat::Docx,
        "plain.docx",
    );
    assert!(!e.tracking_changes);
    open(&mut e, &bytes, DocFormat::Docx, "tracked.docx");
    assert!(e.tracking_changes);
    apply(&mut e, Command::CloseDocument { defaults: None });
    assert!(!e.tracking_changes, "a new document tracks nothing");
}

fn open(e: &mut Engine, bytes: &[u8], format: DocFormat, name: &str) -> Event {
    apply(
        e,
        Command::OpenDocument {
            bytes: bytes.to_vec(),
            format,
            name: Some(name.into()),
            defaults: None,
            limits: None,
            password: None,
        },
    )
}

fn paragraphs(e: &Engine) -> Vec<(String, Option<engine::TextDirection>)> {
    e.undo
        .current()
        .blocks
        .iter()
        .filter_map(|b| b.as_paragraph())
        .map(|p| (p.text.clone(), p.props.direction))
        .collect()
}

/// Issue #339 — a `.txt` opens one paragraph per line (any line-break
/// convention, BOM dropped, one trailing break absorbed), each with its
/// auto direction: Arabic lines RTL, Latin lines LTR, neutral lines
/// following the paragraph before them.
#[test]
fn open_plain_text_splits_lines_and_auto_directs_them() {
    use engine::TextDirection::{Ltr, Rtl};
    let mut e = engine_with(DocumentTree::from_text("old"));
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice("Hello\r\nمرحبا بالعالم\n\n123\rEnd\n".as_bytes());
    let loaded = open(&mut e, &bytes, DocFormat::PlainText, "dir/notes.txt");
    assert!(
        matches!(
            loaded,
            Event::DocumentLoaded {
                paragraph_count: 5,
                ..
            }
        ),
        "{loaded:?}"
    );
    assert_eq!(
        paragraphs(&e),
        vec![
            ("Hello".to_string(), Some(Ltr)),
            ("مرحبا بالعالم".to_string(), Some(Rtl)),
            (String::new(), Some(Rtl)),
            ("123".to_string(), Some(Rtl)),
            ("End".to_string(), Some(Ltr)),
        ]
    );
    let doc = e.undo.current();
    let arabic = doc.blocks[1].as_paragraph().unwrap();
    assert_eq!(
        arabic.direct_overrides.direction,
        Some(Rtl),
        "direct, so the .docx writer and ApplyStyle keep it"
    );
    assert!(doc.source_package.is_none(), "nothing to preserve");
    assert_eq!(e.document_name.as_deref(), Some("notes.txt"));
    assert!(!e.undo.can_undo(), "a fresh document");
    let saved = apply(&mut e, Command::SaveDocx);
    assert!(matches!(saved, Event::DocumentSaved { .. }), "{saved:?}");
}

/// Issue #339 — UTF-16 (either BOM) decodes; issue #398 — so do the Windows
/// code pages, and a page in one of them; an empty file is one empty
/// paragraph.
#[test]
fn open_plain_text_decodes_utf16_and_windows_code_pages() {
    let mut e = engine_with(DocumentTree::from_text(""));
    let mut le = vec![0xFF, 0xFE];
    for u in "سلام\nhi".encode_utf16() {
        le.extend_from_slice(&u.to_le_bytes());
    }
    open(&mut e, &le, DocFormat::PlainText, "le.txt");
    let texts: Vec<String> = paragraphs(&e).into_iter().map(|(t, _)| t).collect();
    assert_eq!(texts, ["سلام", "hi"]);

    let mut be = vec![0xFE, 0xFF];
    for u in "ok".encode_utf16() {
        be.extend_from_slice(&u.to_be_bytes());
    }
    open(&mut e, &be, DocFormat::PlainText, "be.txt");
    assert_eq!(paragraphs(&e)[0].0, "ok");

    open(
        &mut e,
        b"caf\xE9 au lait",
        DocFormat::PlainText,
        "cp1252.txt",
    );
    assert_eq!(paragraphs(&e)[0].0, "café au lait");

    /* "مرحبا بالعالم", "Hello" */
    let arabic = b"\xE3\xD1\xCD\xC8\xC7 \xC8\xC7\xE1\xDA\xC7\xE1\xE3";
    let text = [&arabic[..], b"\r\nHello\r\n"].concat();
    open(&mut e, &text, DocFormat::PlainText, "cp1256.txt");
    let rtl = engine::TextDirection::Rtl;
    let ltr = engine::TextDirection::Ltr;
    let read = vec![
        ("مرحبا بالعالم".to_owned(), Some(rtl)),
        ("Hello".to_owned(), Some(ltr)),
    ];
    assert_eq!(paragraphs(&e), read);
    let Event::DocumentSaved { bytes, .. } = apply(
        &mut e,
        Command::SaveDocument {
            format: DocFormat::PlainText,
        },
    ) else {
        panic!("saved");
    };
    assert_eq!(bytes, "مرحبا بالعالم\nHello".as_bytes(), "saved as UTF-8");

    let head = b"<html><head><meta http-equiv=Content-Type content=\"text/html; \
        charset=windows-1256\"></head><body>";
    let page = [&head[..], b"<p>", arabic, b"</p><p>Hello</p></body></html>"].concat();
    open(&mut e, &page, DocFormat::Html, "cp1256.html");
    assert_eq!(paragraphs(&e), read);

    let loaded = open(&mut e, b"", DocFormat::PlainText, "empty.txt");
    assert!(
        matches!(
            loaded,
            Event::DocumentLoaded {
                paragraph_count: 1,
                ..
            }
        ),
        "{loaded:?}"
    );
}

/// Issue #339 — a `.html` opens through the paste parser: head metadata
/// skipped, `dir` honoured, tables kept, undeclared paragraphs auto-directed;
/// the host's page-size default applies.
#[test]
fn open_html_keeps_tables_and_directions() {
    use engine::TextDirection::{Ltr, Rtl};
    let mut e = engine_with(DocumentTree::from_text(""));
    let html = "<!DOCTYPE html><html><head><title>Ignored</title></head><body>\
                <p dir=\"rtl\">Hello مرحبا</p>\
                <table><tr><td>a</td><td>b</td></tr><tr><td>c</td><td>d</td></tr></table>\
                <p>بعد الجدول</p><p>After</p></body></html>";
    let loaded = apply(
        &mut e,
        Command::OpenDocument {
            bytes: html.as_bytes().to_vec(),
            format: DocFormat::Html,
            name: Some("page.html".into()),
            defaults: Some(DocumentDefaults {
                page_size: Some(WirePageSize::Letter),
                widow_control: None,
            }),
            limits: None,
            password: None,
        },
    );
    assert!(matches!(loaded, Event::DocumentLoaded { .. }), "{loaded:?}");
    let doc = e.undo.current();
    assert_eq!(
        doc.blocks.len(),
        4,
        "paragraph, table, paragraph, paragraph"
    );
    let engine::Block::Table(t) = &doc.blocks[1] else {
        panic!("the table survives");
    };
    assert_eq!((t.rows.len(), t.rows[0].cells.len()), (2, 2));
    assert_eq!(
        paragraphs(&e),
        vec![
            ("Hello مرحبا".to_string(), Some(Rtl)),
            ("بعد الجدول".to_string(), Some(Rtl)),
            ("After".to_string(), Some(Ltr)),
        ],
        "explicit dir wins over first-strong; the rest auto-direct"
    );
    assert!(!doc.to_plain_text().contains("Ignored"));
    assert_eq!(doc.body_section.geometry, engine::PageGeometry::letter());
    assert_eq!(
        doc.settings.default_page_size,
        engine::DefaultPageSize::Letter
    );
    assert!(doc.source_package.is_none());
}

/// Issue #339 — PDF is an export format: an honest, specific error, and
/// the current document is untouched.
#[test]
fn open_pdf_is_an_honest_error() {
    let mut e = engine_with(DocumentTree::from_text("keep me"));
    let evt = open(&mut e, b"%PDF-1.7", DocFormat::Pdf, "x.pdf");
    let Event::Error { message, .. } = evt else {
        panic!("PDF import answers Error, got {evt:?}");
    };
    assert!(message.contains("export format"), "{message}");
    assert_eq!(e.undo.current().to_plain_text(), "keep me");
}

/// Issues #339 / #348 — the host's `OpenDocument.limits` bound a `.txt` /
/// `.html` file like one package part: an oversized file is refused before
/// decoding, typed `PackageTooLarge`, and the open document is untouched.
#[test]
fn open_text_honours_the_host_package_limits() {
    let mut e = engine_with(DocumentTree::from_text("keep me"));
    for format in [DocFormat::PlainText, DocFormat::Html] {
        let evt = apply(
            &mut e,
            Command::OpenDocument {
                bytes: b"0123456789".to_vec(),
                format,
                name: Some("big".into()),
                defaults: None,
                limits: Some(bridge::PackageLimitsOverride {
                    max_part_bytes: Some(4),
                    ..Default::default()
                }),
                password: None,
            },
        );
        let Event::Error { message, kind, .. } = evt else {
            panic!("an oversized file answers Error, got {evt:?}");
        };
        assert_eq!(kind, Some(bridge::ErrorKind::PackageTooLarge), "{message}");
        assert_eq!(e.undo.current().to_plain_text(), "keep me");
    }
    /* Under the bound it opens. */
    let evt = apply(
        &mut e,
        Command::OpenDocument {
            bytes: b"0123".to_vec(),
            format: DocFormat::PlainText,
            name: None,
            defaults: None,
            limits: Some(bridge::PackageLimitsOverride {
                max_part_bytes: Some(4),
                ..Default::default()
            }),
            password: None,
        },
    );
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
}

/// Issue #653 — a text file of more lines, or tags, than the engine has room
/// for is refused in words, before the open document goes.
#[test]
fn a_text_file_of_too_many_lines_leaves_the_document_open() {
    let mut e = engine_with(DocumentTree::from_text("keep me"));
    for (format, piece) in [(DocFormat::PlainText, "\n"), (DocFormat::Html, "<br>")] {
        let evt = open(&mut e, piece.repeat(500_000).as_bytes(), format, "long");
        let Event::Error { message, kind, .. } = evt else {
            panic!("{piece:?} was opened");
        };
        assert_eq!(kind, Some(bridge::ErrorKind::PackageTooLarge), "{message}");
        assert_eq!(e.undo.current().to_plain_text(), "keep me");
    }
}

/// Issue #406 — the reader's warning report reaches the open reply: a
/// clamped page margin and an unusable one ride `DocumentLoaded.warnings`
/// (typed kinds, the attribute + raw value as detail), and a clean open
/// carries none.
#[test]
fn open_docx_reports_the_reader_warnings_on_the_reply() {
    let mut e = engine_with(DocumentTree::from_text("old"));
    let document = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
        <w:body><w:p><w:r><w:t>margins</w:t></w:r></w:p>\
        <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
        <w:pgMar w:top=\"99999\" w:right=\"NaN\" w:bottom=\"1440\" w:left=\"1440\" \
        w:header=\"720\" w:footer=\"720\"/></w:sectPr></w:body></w:document>";
    let bytes = format_docx::test_fixtures::package_with_document_xml(document, &[]);
    let loaded = open(&mut e, &bytes, DocFormat::Docx, "margins.docx");
    let Event::DocumentLoaded { warnings, .. } = loaded else {
        panic!("expected DocumentLoaded, got {loaded:?}");
    };
    let clamped = warnings
        .iter()
        .find(|w| w.kind == bridge::ReadWarningKind::MeasureClamped)
        .expect("the 99999-twip top margin is clamped");
    assert_eq!(clamped.detail, "w:pgMar/@w:top = \"99999\" → 31680 twips");
    assert_eq!(clamped.count, 1);
    let invalid = warnings
        .iter()
        .find(|w| w.kind == bridge::ReadWarningKind::InvalidMeasure)
        .expect("the NaN right margin is ignored");
    assert_eq!(invalid.detail, "w:pgMar/@w:right = \"NaN\"");

    let clean =
        format_docx::test_fixtures::docx_with_body("<w:p><w:r><w:t>clean</w:t></w:r></w:p>");
    let loaded = open(&mut e, &clean, DocFormat::Docx, "clean.docx");
    assert!(
        matches!(&loaded, Event::DocumentLoaded { warnings, .. } if warnings.is_empty()),
        "{loaded:?}"
    );
}
