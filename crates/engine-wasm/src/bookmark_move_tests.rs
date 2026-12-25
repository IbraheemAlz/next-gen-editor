//! Issue #1035 — bookmarks and the clipboard, through the commands of the
//! shell: a reference to text that is cut finds it where it is pasted, a copy
//! leaves the bookmark with the original.

use super::story_tab_tests::engine_with;
use super::*;
use engine::{Block, Field, Paragraph, StoryRef};

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = e.apply_sync(cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    e.check_invariants_for_fuzzing().expect("invariants");
    evt
}

fn place(block: u32, offset: u32) -> EnginePos {
    EnginePos::new(EngineBlockPath::top(block), offset)
}

fn select(e: &mut Engine, from: (u32, u32), to: (u32, u32)) {
    let range = BridgeLogicalRange {
        start: bpos_top(from.0, from.1),
        end: bpos_top(to.0, to.1),
    };
    let caret = range.end.clone();
    ok(e, Command::SetSelection { range, caret });
}

/// What the clipboard has for this editor.
fn copied(e: &mut Engine) -> String {
    let copy = Command::GetSelectionAsClipboard {
        include_docx: Some(false),
    };
    match ok(e, copy) {
        Event::ClipboardPayload { html, own_html, .. } => own_html.unwrap_or(html),
        other => panic!("{other:?}"),
    }
}

fn cut(e: &mut Engine, from: (u32, u32), to: (u32, u32)) -> String {
    select(e, from, to);
    let html = copied(e);
    let backspace = Command::DeleteAtCaret {
        forward: false,
        by_word: false,
    };
    ok(e, backspace);
    html
}

/// Paste into a new last paragraph.
fn paste_behind(e: &mut Engine, html: &str) {
    let last = e.undo.current().blocks.len() as u32 - 1;
    let len = texts(e)[last as usize].len() as u32;
    select(e, (last, len), (last, len));
    ok(e, Command::SplitParagraph { at: None });
    let html = html.to_owned();
    ok(
        e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
}

fn texts(e: &Engine) -> Vec<String> {
    let blocks = e.undo.current().blocks.iter();
    let text = |b: &Block| {
        b.as_paragraph()
            .map_or("[table]".into(), |p| p.text.clone())
    };
    blocks.map(text).collect()
}

/// Each bookmark and the text it marks, `|` between two paragraphs.
fn marked(doc: &DocumentTree) -> Vec<(String, String)> {
    let of = |(story, b): (StoryRef, engine::BookmarkRange)| {
        let story = doc.story_tree(&story).unwrap_or_else(|| doc.clone());
        let covered = story.range_targets(&b.start, &b.end);
        let text = |t: &engine::RangeTarget| {
            let p = story.paragraph_at_path(&t.path).expect("a paragraph");
            p.text[t.lo as usize..t.hi as usize].to_owned()
        };
        let texts: Vec<String> = covered.iter().map(text).collect();
        (b.name, texts.join("|"))
    };
    doc.all_bookmarks().into_iter().map(of).collect()
}

fn one(name: &str, text: &str) -> Vec<(String, String)> {
    vec![(name.to_owned(), text.to_owned())]
}

fn saved(e: &mut Engine) -> DocumentTree {
    let Event::DocumentSaved { bytes, .. } = ok(e, Command::SaveDocx) else {
        panic!("not saved");
    };
    format_docx::read_docx(&bytes).expect("a document").document
}

fn update(e: &mut Engine) {
    ok(e, Command::SelectAll);
    ok(e, Command::UpdateFields);
}

/// "See x here." with a reference to `Quote`, which marks "the words".
fn referred() -> Engine {
    let texts = ["See x here.", "Take the words along.", "Stay.", "end"];
    let doc = DocumentTree::from_paragraphs(texts.map(String::from));
    let doc = doc.with_bookmark(&StoryRef::body(), "Quote", &place(1, 5), &place(1, 14));
    let mut doc = doc.expect("a bookmark");
    let Some(Block::Paragraph(p)) = doc.blocks.get_mut(0) else {
        panic!("a paragraph");
    };
    p.fields.push(Field {
        start: 4,
        end: 5,
        instruction: "REF Quote \\h".into(),
        span: None,
        source: None,
    });
    engine_with(doc)
}

#[test]
fn a_reference_finds_text_that_was_cut_and_pasted() {
    let mut e = referred();
    update(&mut e);
    assert_eq!(texts(&e)[0], "See the words here.");
    let before = marked(e.undo.current());
    let html = cut(&mut e, (1, 0), (2, 0));
    assert_eq!(marked(e.undo.current()), []);
    paste_behind(&mut e, &html);
    assert_eq!(marked(e.undo.current()), one("Quote", "the words"));
    let moved = texts(&e);
    assert_eq!(moved[3], "Take the words along.");
    update(&mut e);
    assert_eq!(texts(&e), moved, "the reference finds its text");
    assert_eq!(marked(&saved(&mut e)), one("Quote", "the words"));
    /* The paste and what is around it are one step each. */
    while e.undo.can_undo() {
        ok(&mut e, Command::Undo);
    }
    assert_eq!(marked(e.undo.current()), before);
}

#[test]
fn a_copy_leaves_the_bookmark_with_the_original() {
    let mut e = referred();
    select(&mut e, (1, 0), (2, 0));
    let html = copied(&mut e);
    paste_behind(&mut e, &html);
    assert_eq!(marked(e.undo.current()), one("Quote", "the words"));
    let (_, there) = &e.undo.current().all_bookmarks()[0];
    assert_eq!(there.start, place(1, 5));
    /* Pasted twice after the original is gone: the first one has it. */
    let html = cut(&mut e, (1, 0), (2, 0));
    paste_behind(&mut e, &html);
    paste_behind(&mut e, &html);
    assert_eq!(marked(e.undo.current()), one("Quote", "the words"));
    assert_eq!(marked(&saved(&mut e)), one("Quote", "the words"));
}

#[test]
fn another_document_gets_it_when_the_name_is_free() {
    let mut e = referred();
    select(&mut e, (1, 0), (2, 0));
    let html = copied(&mut e);
    for (name, all) in [("quote", 1), ("Other", 2)] {
        let doc = DocumentTree::from_paragraphs(["mine".to_owned()]);
        let own = doc.with_bookmark(&StoryRef::body(), name, &place(0, 0), &place(0, 4));
        let mut other = engine_with(own.expect("a bookmark"));
        paste_behind(&mut other, &html);
        let there = marked(&saved(&mut other));
        assert_eq!(there.len(), all, "{there:?}");
        assert_eq!(there[0], (name.to_owned(), "mine".to_owned()));
        if let Some(pasted) = there.get(1) {
            assert_eq!(pasted, &one("Quote", "the words")[0]);
        }
    }
}

#[test]
fn pasted_over_itself_it_stays() {
    let mut e = referred();
    select(&mut e, (1, 0), (2, 0));
    let html = copied(&mut e);
    ok(
        &mut e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    assert_eq!(marked(e.undo.current()), one("Quote", "the words"));
}

/// Of a bookmark that is cut in two each half would be another text.
#[test]
fn a_bookmark_goes_along_only_whole() {
    let mut e = referred();
    let html = cut(&mut e, (1, 0), (1, 9));
    assert_eq!(marked(e.undo.current()), one("Quote", "words"));
    paste_behind(&mut e, &html);
    assert_eq!(marked(e.undo.current()), one("Quote", "words"));
    /* Exactly what it marks is all of it. */
    let mut e = referred();
    let html = cut(&mut e, (1, 5), (1, 14));
    paste_behind(&mut e, &html);
    assert_eq!(marked(e.undo.current()), one("Quote", "the words"));
}

/// Issue #1402 — a caption or a heading is cut by itself, and the bookmark a
/// cross-reference makes begins with its line.
#[test]
fn a_line_that_is_cut_by_itself_keeps_the_bookmark_it_begins_with() {
    for (to, text) in [(4, "Take"), (21, "Take the words along.")] {
        for from in [(1, 0), (0, 11)] {
            let mut e = referred();
            let doc = e.undo.current();
            let doc = doc.with_bookmark(&StoryRef::body(), "Quote", &place(1, 0), &place(1, to));
            e = engine_with(doc.expect("a bookmark"));
            update(&mut e);
            assert_eq!(texts(&e)[0], format!("See {text} here."));
            let from = (
                from.0,
                if from.0 == 0 {
                    texts(&e)[0].len() as u32
                } else {
                    0
                },
            );
            let html = cut(&mut e, from, (1, 21));
            assert_eq!(marked(e.undo.current()), []);
            paste_behind(&mut e, &html);
            assert_eq!(marked(e.undo.current()), one("Quote", text), "{html}");
            let moved = texts(&e);
            update(&mut e);
            assert_eq!(texts(&e), moved, "the reference finds its text");
            assert_eq!(marked(&saved(&mut e)), one("Quote", text));
        }
    }
}

#[test]
fn a_bookmark_over_paragraphs_goes_along() {
    let texts = ["one", "two words", "three", "four"].map(String::from);
    let doc = DocumentTree::from_paragraphs(texts);
    for (end, text) in [(place(2, 2), "words|th"), (place(3, 0), "words|three|")] {
        let doc = doc.with_bookmark(&StoryRef::body(), "Long", &place(1, 4), &end);
        let mut e = engine_with(doc.expect("a bookmark"));
        assert_eq!(marked(e.undo.current()), one("Long", text));
        let html = cut(&mut e, (1, 0), (3, 0));
        assert_eq!(marked(e.undo.current()), []);
        paste_behind(&mut e, &html);
        let there = marked(e.undo.current());
        let text = text.trim_end_matches('|');
        assert_eq!(there, one("Long", text), "{html}");
        assert_eq!(marked(&saved(&mut e)), there);
    }
}

/// The contents go on leading to a heading that was moved.
#[test]
fn a_heading_keeps_what_the_contents_lead_to() {
    let mut heading = Paragraph {
        text: "Alpha".into(),
        ..Paragraph::default()
    };
    heading.bookmarks.push(engine::Bookmark {
        name: "_Toc7".into(),
        id: None,
    });
    let plain = |text: &str| Paragraph {
        text: text.into(),
        ..Paragraph::default()
    };
    let blocks = [plain("first"), heading, plain("last")].map(Block::Paragraph);
    let mut e = engine_with(DocumentTree::from_blocks(blocks));
    let html = cut(&mut e, (1, 0), (2, 0));
    paste_behind(&mut e, &html);
    let p = |e: &Engine, i: usize| {
        let block = e.undo.current().blocks.get(i).cloned();
        block.and_then(|b| b.as_paragraph().cloned()).expect("one")
    };
    assert_eq!(p(&e, 2).text, "Alpha");
    assert_eq!(p(&e, 2).bookmarks[0].name, "_Toc7");
    /* A line behind the empty one the first paste left. */
    paste_behind(&mut e, &html);
    assert_eq!(p(&e, 4).text, "Alpha");
    assert!(p(&e, 4).bookmarks.is_empty());
}

#[test]
fn what_is_hidden_stays_behind_and_shifts_nothing() {
    let mut e = referred();
    let mut doc = e.undo.current().clone();
    let Some(Block::Paragraph(p)) = doc.blocks.get_mut(1) else {
        panic!("a paragraph");
    };
    p.spans.push(engine::StyleRun {
        start: 0,
        end: 5,
        style: engine::SpanStyle {
            vanish: Some(true),
            ..Default::default()
        },
    });
    e = engine_with(doc);
    select(&mut e, (1, 5), (2, 0));
    let copy = Command::GetSelectionAsClipboard {
        include_docx: Some(true),
    };
    let Event::ClipboardPayload { html, .. } = ok(&mut e, copy) else {
        panic!("a copy");
    };
    let mut other = engine_with(DocumentTree::from_paragraphs(["mine".to_owned()]));
    paste_behind(&mut other, &html);
    assert_eq!(marked(other.undo.current()), one("Quote", "the words"));
    let html = cut(&mut e, (1, 0), (2, 0));
    paste_behind(&mut e, &html);
    assert_eq!(marked(e.undo.current()), one("Quote", "the words"));
}

/// The struck text keeps the name until the change is accepted.
#[test]
fn in_review_mode_the_name_stays_with_the_struck_text() {
    let mut e = referred();
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    let html = cut(&mut e, (1, 0), (2, 0));
    paste_behind(&mut e, &html);
    let there = e.undo.current().all_bookmarks();
    assert_eq!(there.len(), 1);
    assert_eq!(there[0].1.start, place(1, 5));
}

#[test]
fn from_the_body_into_the_header() {
    let mut e = referred();
    let html = cut(&mut e, (1, 0), (2, 0));
    let enter = Command::EnterHeaderFooter {
        page: 0,
        area: bridge::HeaderFooterArea::Header,
        slot: None,
    };
    ok(&mut e, enter);
    ok(
        &mut e,
        Command::PasteHtml {
            html: html.clone(),
            media: Vec::new(),
        },
    );
    let there = e.undo.current().all_bookmarks();
    assert_eq!(there.len(), 1);
    assert_ne!(there[0].0, StoryRef::body());
    assert_eq!(marked(e.undo.current()), one("Quote", "the words"));
    /* The body knows that the header has it. */
    ok(&mut e, Command::ExitHeaderFooter);
    paste_behind(&mut e, &html);
    assert_eq!(e.undo.current().all_bookmarks(), there);
}

/// What another page writes in our name makes no bookmark of its own.
#[test]
fn markup_that_only_looks_like_ours() {
    let mark = |v: &str| format!("<span data-nge-bookmark=\"{v}\"></span>");
    let long = format!("1 {}", "x".repeat(41));
    for (start, end) in [
        ("1 two words", "1"),
        (long.as_str(), "1"),
        ("1 ", "1"),
        ("one Name", "one"),
        ("1 Name", "2"),
        ("99999999999 Name", "99999999999"),
        ("1", "1 Name"),
    ] {
        let mut e = engine_with(DocumentTree::from_paragraphs(["mine".to_owned()]));
        let html = format!("<p>a {}b{} c</p>", mark(start), mark(end));
        paste_behind(&mut e, &html);
        assert_eq!(texts(&e)[1], "a b c");
        assert_eq!(marked(&saved(&mut e)), [], "{start} … {end}");
    }
    let mut e = engine_with(DocumentTree::from_paragraphs(["mine".to_owned()]));
    let many: String = (0..20_000).map(|i| mark(&format!("{i} N{i}"))).collect();
    paste_behind(&mut e, &format!("<p>a{many}b</p>"));
    assert_eq!(marked(&saved(&mut e)), []);
}
