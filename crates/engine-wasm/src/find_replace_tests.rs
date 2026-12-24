//! Issue #845 — find and replace through `Engine::apply`. What matches and
//! what a replacement does to one paragraph is tested in the engine crate
//! (`find_tests.rs`, `replace_tests.rs`); the real-UI twin is
//! `ts/e2e/find-replace.spec.ts`.

use crate::story_tab_tests::{apply, engine_with};
use crate::*;
use bridge::HeaderFooterArea as Area;
use bridge::{FindQuery, FindRow, MatchTarget, ReplaceReport};
use engine::{Block, NoteKind, Paragraph, StoryRef, StoryRoot, Table, TableCell, TableRow};

fn q(text: &str) -> FindQuery {
    FindQuery {
        text: text.into(),
        ..Default::default()
    }
}

fn p(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.into(),
        ..Default::default()
    })
}

fn table(cells: Vec<Vec<Block>>) -> Block {
    Block::Table(Table {
        grid: vec![2000; cells.len()],
        rows: vec![TableRow {
            cells: cells
                .into_iter()
                .map(|blocks| TableCell {
                    blocks,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }],
        ..Default::default()
    })
}

fn body(texts: &[&str]) -> Engine {
    engine_with(DocumentTree::from_blocks(
        texts.iter().map(|t| p(t)).collect::<Vec<_>>(),
    ))
}

fn text(e: &Engine, story: &StoryRef, path: &EngineBlockPath) -> String {
    let tree = e.undo.current().story_tree(story).expect("the story");
    tree.paragraph_at_path(path)
        .expect("a paragraph")
        .text
        .clone()
}

fn body_text(e: &Engine, block: u32) -> String {
    text(e, &StoryRef::body(), &EngineBlockPath::top(block))
}

/// "cat" once in every kind of place: two body paragraphs, a table inside a
/// table, a text box, a note of each kind, the header and the footer.
fn everywhere() -> Engine {
    let doc = DocumentTree::from_blocks(vec![
        p("the cat sat"),
        table(vec![vec![
            p("cell"),
            table(vec![vec![p("a nested cat")]]),
            p("end"),
        ]]),
        p("one more cat here"),
    ]);
    let (doc, host, at) = doc.insert_text_box_at(
        engine::LogicalPos::new(EngineBlockPath::top(2), 3),
        1_371_600,
        685_800,
    );
    let doc = doc.with_updated_text_box(&host, at, vec![p("boxed cat")]);
    let at_top = || engine::LogicalPos::new(EngineBlockPath::top(0), 3);
    let (doc, end) = doc.insert_note_at(at_top(), NoteKind::Endnote);
    let (mut doc, foot) = doc.insert_note_at(at_top(), NoteKind::Footnote);
    doc.footnote_stories
        .get_mut(&(foot as i32))
        .expect("the footnote")
        .body = vec![p("cat at the foot")];
    doc.endnote_stories
        .get_mut(&(end as i32))
        .expect("the endnote")
        .body = vec![p("cat at the end")];
    doc.headers.insert("h1".into(), vec![p("Header cat")]);
    doc.footers.insert("f1".into(), vec![p("Footer cat")]);
    doc.body_section.header_refs.default = Some("h1".into());
    doc.body_section.footer_refs.default = Some("f1".into());
    engine_with(doc)
}

struct Found {
    count: u32,
    current: Option<u32>,
    rows: Vec<FindRow>,
}

fn find_from(e: &mut Engine, query: FindQuery, first_row: u32, rows: u32) -> Found {
    let evt = apply(
        e,
        Command::Find {
            query,
            first_row,
            rows,
        },
    );
    let Event::FindResults {
        count,
        current,
        rows,
        document_revision,
        ..
    } = evt
    else {
        panic!("{evt:?}");
    };
    assert_eq!(document_revision, e.mutation_seq);
    Found {
        count,
        current,
        rows,
    }
}

fn find(e: &mut Engine, text: &str) -> Found {
    find_from(e, q(text), 0, 100)
}

fn go(e: &mut Engine, text: &str, to: MatchTarget) -> Event {
    let evt = apply(e, Command::GoToMatch { query: q(text), to });
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    evt
}

/// What the selection covers, with the story it is in.
fn selected(e: &Engine) -> (Option<Area>, String) {
    let sel = e.selection.as_ref().expect("a selection");
    let (a, b) = ordered(sel.anchor.clone(), sel.caret.clone());
    assert_eq!(a.path, b.path);
    let story = e.active_story.part().unwrap_or_else(StoryRef::body);
    let text = text(e, &story, &bridge_to_engine_path(a.path));
    let area = match (&story.root, story.boxes.is_empty()) {
        (_, false) => Some(Area::TextBox),
        (StoryRoot::Body, _) => None,
        (StoryRoot::Header(_), _) => Some(Area::Header),
        (StoryRoot::Footer(_), _) => Some(Area::Footer),
        (StoryRoot::Note(NoteKind::Footnote, _), _) => Some(Area::Footnote),
        (StoryRoot::Note(NoteKind::Endnote, _), _) => Some(Area::Endnote),
    };
    (area, text[a.offset as usize..b.offset as usize].to_string())
}

fn caret_at(e: &mut Engine, block: u32, offset: u32) {
    select(e, (block, offset), (block, offset));
}

fn select(e: &mut Engine, from: (u32, u32), to: (u32, u32)) {
    let (start, end) = (bpos_top(from.0, from.1), bpos_top(to.0, to.1));
    let evt = apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start,
                end: end.clone(),
            },
            caret: end,
        },
    );
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
}

fn replace(e: &mut Engine, text: &str, with: &str) -> ReplaceReport {
    report(apply(
        e,
        Command::ReplaceMatch {
            query: q(text),
            replacement: with.into(),
        },
    ))
}

fn replace_all(e: &mut Engine, text: &str, with: &str) -> ReplaceReport {
    report(apply(
        e,
        Command::ReplaceAllMatches {
            query: q(text),
            replacement: with.into(),
        },
    ))
}

fn report(evt: Event) -> ReplaceReport {
    match evt {
        Event::SelectionChanged {
            replaced: Some(r), ..
        } => r,
        other => panic!("no report: {other:?}"),
    }
}

/* ---- the list ---- */

#[test]
fn every_story_is_listed_in_document_order() {
    let mut e = everywhere();
    let all = find(&mut e, "CAT");
    assert_eq!((all.count, all.current), (8, None));
    let rows: Vec<(String, Option<Area>)> = all
        .rows
        .iter()
        .map(|r| {
            assert!(r.reachable);
            assert_eq!(r.direction, Direction::Ltr);
            (format!("{}[{}]{}", r.before, r.found, r.after), r.area)
        })
        .collect();
    let want = [
        ("the [cat] sat", None),
        ("a nested [cat]", None),
        ("boxed [cat]", Some(Area::TextBox)),
        ("one more [cat] here", None),
        ("Header [cat]", Some(Area::Header)),
        ("Footer [cat]", Some(Area::Footer)),
        ("[cat] at the foot", Some(Area::Footnote)),
        ("[cat] at the end", Some(Area::Endnote)),
    ];
    assert_eq!(rows, want.map(|(t, a)| (t.to_string(), a)));
    /* A slice of it. */
    let some = find_from(&mut e, q("cat"), 6, 100);
    assert_eq!((some.count, some.rows.len()), (8, 2));
    assert_eq!(some.rows[1].after, " at the end");
    assert_eq!(find_from(&mut e, q("cat"), 99, 5).rows.len(), 0);
    /* Nothing to look for. */
    assert_eq!(find(&mut e, "").count, 0);
    assert_eq!(find(&mut e, "dog").count, 0);
}

#[test]
fn the_list_follows_the_document() {
    let mut e = body(&["cat", "dog"]);
    assert_eq!(find(&mut e, "cat").count, 1);
    caret_at(&mut e, 1, 3);
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: " cat".into(),
        },
    );
    assert_eq!(find(&mut e, "cat").count, 2);
    apply(&mut e, Command::Undo);
    assert_eq!(find(&mut e, "cat").count, 1);
    apply(&mut e, Command::Redo);
    assert_eq!(find(&mut e, "cat").count, 2);
    /* Searching is neither an edit nor a move. */
    let (depth, seq, sel) = (e.undo.depth(), e.mutation_seq, e.selection.clone());
    find(&mut e, "dog");
    assert_eq!((depth, seq), (e.undo.depth(), e.mutation_seq));
    assert!(sel == e.selection);
}

#[test]
fn a_right_to_left_row_says_so() {
    let mut e = body(&["قطة"]);
    let evt = apply(
        &mut e,
        Command::SetParagraphDirection {
            range: BridgeLogicalRange {
                start: bpos_top(0, 0),
                end: bpos_top(0, 0),
            },
            direction: Direction::Rtl,
        },
    );
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    let found = find(&mut e, "قطة");
    assert_eq!(found.count, 1);
    assert_eq!(found.rows[0].direction, Direction::Rtl);
}

#[test]
fn the_box_starts_with_the_selected_words() {
    let mut e = body(&["the cat sat", "on"]);
    let seed = |e: &mut Engine| match apply(e, Command::GetFindSeed) {
        Event::FindSeed { text } => text,
        other => panic!("{other:?}"),
    };
    assert_eq!(seed(&mut e), None, "a caret");
    select(&mut e, (0, 4), (0, 7));
    assert_eq!(seed(&mut e).as_deref(), Some("cat"));
    select(&mut e, (0, 4), (1, 1));
    assert_eq!(seed(&mut e), None, "more than a paragraph");
    let mut e = body(&["x".repeat(300).as_str()]);
    select(&mut e, (0, 0), (0, 255));
    assert_eq!(seed(&mut e).map(|t| t.len()), Some(255));
    select(&mut e, (0, 0), (0, 256));
    assert_eq!(seed(&mut e), None, "longer than a phrase");
}

/* ---- going to a match ---- */

#[test]
fn next_and_previous_walk_the_matches_and_wrap() {
    let mut e = body(&["cat cat", "no", "cat"]);
    let mut at = |to| {
        go(&mut e, "cat", to);
        assert_eq!(selected(&e).1, "cat");
        find(&mut e, "cat").current
    };
    assert_eq!(at(MatchTarget::FromSelection), Some(0));
    assert_eq!(at(MatchTarget::FromSelection), Some(0), "stays");
    assert_eq!(at(MatchTarget::Next), Some(1));
    assert_eq!(at(MatchTarget::Next), Some(2));
    assert_eq!(at(MatchTarget::Next), Some(0), "wraps");
    assert_eq!(at(MatchTarget::Previous), Some(2), "wraps back");
    assert_eq!(at(MatchTarget::Previous), Some(1));
    assert_eq!(at(MatchTarget::Index { index: 2 }), Some(2));
    /* From where the user clicked, not from the match before the click. */
    caret_at(&mut e, 1, 1);
    assert_eq!(find(&mut e, "cat").current, None);
    go(&mut e, "cat", MatchTarget::Previous);
    assert_eq!(find(&mut e, "cat").current, Some(1));
    caret_at(&mut e, 1, 1);
    go(&mut e, "cat", MatchTarget::Next);
    assert_eq!(find(&mut e, "cat").current, Some(2));
    /* Nothing found: nothing moves, and it is no error. */
    let before = e.selection.clone();
    go(&mut e, "dog", MatchTarget::Next);
    go(&mut e, "cat", MatchTarget::Index { index: 9 });
    assert!(e.selection == before);
    assert_eq!(e.undo.depth(), 1);
}

#[test]
fn a_longer_word_keeps_the_match_it_grew_from() {
    let mut e = body(&["car cat", "cats"]);
    go(&mut e, "ca", MatchTarget::FromSelection);
    assert_eq!(find(&mut e, "ca").current, Some(0));
    go(&mut e, "cat", MatchTarget::FromSelection);
    assert_eq!(selected(&e).1, "cat");
    assert_eq!(e.selection.as_ref().unwrap().caret, bpos_top(0, 7));
    go(&mut e, "cats", MatchTarget::FromSelection);
    assert_eq!(e.selection.as_ref().unwrap().caret, bpos_top(1, 4));
}

#[test]
fn a_match_is_entered_in_the_story_it_is_in() {
    let mut e = everywhere();
    let want = [
        None,
        None,
        Some(Area::TextBox),
        None,
        Some(Area::Header),
        Some(Area::Footer),
        Some(Area::Footnote),
        Some(Area::Endnote),
        None,
    ];
    for (i, area) in want.iter().enumerate() {
        let to = if i == 0 {
            MatchTarget::FromSelection
        } else {
            MatchTarget::Next
        };
        let evt = go(&mut e, "cat", to);
        assert_eq!(selected(&e), (*area, "cat".to_string()), "match {i}");
        assert_eq!(find(&mut e, "cat").current, Some(i as u32 % 8));
        let Event::SelectionChanged {
            rects,
            reveal_caret,
            ..
        } = evt
        else {
            unreachable!();
        };
        assert!(!rects.is_empty(), "match {i} is painted");
        assert!(reveal_caret, "match {i} is brought into view");
    }
    for i in (0..8).rev() {
        go(&mut e, "cat", MatchTarget::Previous);
        assert_eq!(selected(&e), (want[i], "cat".to_string()), "back to {i}");
    }
    assert_eq!(e.undo.depth(), 1, "nothing was edited");
    /* Leaving a story by a match in the body forgets it. */
    go(&mut e, "cat", MatchTarget::Index { index: 4 });
    go(&mut e, "cat", MatchTarget::Index { index: 3 });
    assert!(matches!(e.active_story, StoryTarget::Body));
    assert!(e.stashed_body_selection.is_none());
}

#[test]
fn a_header_is_entered_on_the_page_the_user_is_on() {
    let mut e = everywhere();
    let mut doc = e.undo.current().clone();
    for i in 0..120 {
        doc.blocks.push_back(p(&format!("filler paragraph {i}")));
    }
    e.undo = UndoStack::new(doc, 100);
    e.invalidate_layout_snapshot();
    caret_at(&mut e, 100, 0);
    let page = e.selection_page_hint() as u32;
    assert!(page > 0);
    go(&mut e, "Header cat", MatchTarget::FromSelection);
    assert!(
        matches!(e.active_story, StoryTarget::Header { page: k, .. } if k == page),
        "on page {page}"
    );
}

#[test]
fn a_text_box_that_cannot_be_entered_is_listed_and_passed_over() {
    let mut e = everywhere();
    let mut doc = e.undo.current().clone();
    /* The body's text box, moved into the header. */
    let boxed = doc.blocks[2].clone();
    doc.headers.insert("h1".into(), vec![boxed]);
    doc.blocks.remove(2);
    e.undo = UndoStack::new(doc, 100);
    e.invalidate_layout_snapshot();
    let found = find(&mut e, "cat");
    let odd: Vec<(u32, Option<Area>)> = (0u32..)
        .zip(&found.rows)
        .filter(|(_, r)| !r.reachable)
        .map(|(i, r)| (i, r.area))
        .collect();
    assert_eq!(odd, [(2, Some(Area::TextBox))]);
    let before = e.selection.clone();
    let evt = apply(
        &mut e,
        Command::GoToMatch {
            query: q("cat"),
            to: MatchTarget::Index { index: 2 },
        },
    );
    assert!(
        matches!(
            evt,
            Event::Error {
                kind: Some(bridge::ErrorKind::UnsupportedHere),
                ..
            }
        ),
        "{evt:?}"
    );
    assert!(e.selection == before);
    go(&mut e, "cat", MatchTarget::Index { index: 1 });
    go(&mut e, "cat", MatchTarget::Next);
    assert_eq!(find(&mut e, "cat").current, Some(3));
    go(&mut e, "cat", MatchTarget::Previous);
    assert_eq!(find(&mut e, "cat").current, Some(1));
}

#[test]
fn a_part_no_page_shows_is_passed_over() {
    let mut e = everywhere();
    let mut doc = e.undo.current().clone();
    /* A one-page document has no even page. */
    doc.settings.even_and_odd_headers = true;
    doc.headers.insert("h2".into(), vec![p("even cat")]);
    doc.body_section.header_refs.even = Some("h2".into());
    e.undo = UndoStack::new(doc, 100);
    e.invalidate_layout_snapshot();
    let count = find(&mut e, "cat").count;
    let even = (0..count)
        .find(|i| find_from(&mut e, q("cat"), *i, 1).rows[0].before == "even ")
        .expect("listed");
    go(&mut e, "cat", MatchTarget::Index { index: even - 1 });
    go(&mut e, "cat", MatchTarget::Next);
    assert_eq!(find(&mut e, "cat").current, Some(even + 1));
}

/// 900 paragraphs, "needle" in the last one and in a footnote of the one
/// before.
fn long() -> Engine {
    let mut blocks: Vec<Block> = (0..900)
        .map(|i| p(&format!("Paragraph {i} of a document with many pages.")))
        .collect();
    blocks.push(p("The needle is here."));
    let doc = DocumentTree::from_blocks(blocks);
    let (mut doc, id) = doc.insert_note_at(
        engine::LogicalPos::new(EngineBlockPath::top(899), 9),
        NoteKind::Footnote,
    );
    doc.footnote_stories
        .get_mut(&(id as i32))
        .expect("the note")
        .body = vec![p("A needle at the foot.")];
    let mut e = engine_with(doc);
    e.lazy_layout = LazyLayoutState {
        viewport_y: 0.0,
        viewport_h: 100.0,
        min_target_y: INITIAL_COLD_OPEN_BUDGET_PT,
    };
    e.invalidate_layout_snapshot();
    e
}

fn laid_pages(e: &Engine) -> usize {
    e.layout_snapshot
        .borrow()
        .as_ref()
        .map_or(0, |s| s.pages.len())
}

#[test]
fn a_match_past_the_laid_out_pages_is_reached() {
    let mut e = long();
    caret_at(&mut e, 0, 0);
    let first = laid_pages(&e);
    assert_eq!(
        find(&mut e, "needle").count,
        2,
        "found before it is laid out"
    );
    assert_eq!(laid_pages(&e), first, "searching lays nothing out");
    let evt = go(&mut e, "needle", MatchTarget::FromSelection);
    assert_eq!(selected(&e), (None, "needle".to_string()));
    let Event::SelectionChanged { rects, caret, .. } = evt else {
        unreachable!();
    };
    assert_eq!(rects.len(), 1);
    assert!(laid_pages(&e) > first && laid_pages(&e) > 15);
    let top: f32 = {
        let snap = e.layout_snapshot.borrow();
        let pages = &snap.as_ref().unwrap().pages;
        pages[..pages.len() - 1].iter().map(|p| p.size.height).sum()
    };
    assert!(caret.y > top, "on the last page: {} > {top}", caret.y);
    /* The footnote from a fresh, short layout. */
    let mut e = long();
    go(&mut e, "needle", MatchTarget::Previous);
    assert_eq!(selected(&e), (Some(Area::Footnote), "needle".to_string()));
}

#[test]
fn a_match_over_a_field_selects_the_whole_field() {
    let mut para = Paragraph {
        text: "see cat 12 now".into(),
        ..Default::default()
    };
    /* "12" is the cached text of a field the search reads. */
    para.fields.push(engine::Field {
        start: 8,
        end: 10,
        instruction: "REF other".into(),
        span: None,
        source: None,
    });
    let mut e = engine_with(DocumentTree::from_blocks(vec![Block::Paragraph(para)]));
    go(&mut e, "cat 1", MatchTarget::FromSelection);
    assert_eq!(selected(&e).1, "cat 12");
    assert_eq!(find(&mut e, "cat 1").current, Some(0));
    assert_eq!(find(&mut e, "cat").current, None);
}

/// Both select the whole field: the one gone to is the current one, and the
/// one that is replaced.
#[test]
fn two_matches_at_the_ends_of_a_field_are_told_apart() {
    let mut para = Paragraph {
        text: "see cat and cat, cat".into(),
        ..Default::default()
    };
    para.fields.push(engine::Field {
        start: 4,
        end: 15,
        instruction: "REF other".into(),
        span: None,
        source: None,
    });
    let mut e = engine_with(DocumentTree::from_blocks(vec![Block::Paragraph(para)]));
    use MatchTarget::{Next, Previous};
    for (to, want) in [(Next, 0), (Next, 1), (Next, 2), (Next, 0)]
        .into_iter()
        .chain([(Previous, 2), (Previous, 1), (Previous, 0)])
    {
        go(&mut e, "cat", to);
        assert_eq!(find(&mut e, "cat").current, Some(want), "{to:?}");
    }
    go(&mut e, "cat", MatchTarget::Index { index: 1 });
    assert_eq!(selected(&e).1, "cat and cat");
    assert_eq!(replace(&mut e, "cat", "dog").replaced, 1);
    assert_eq!(body_text(&e, 0), "see cat and dog, cat");
}

#[test]
fn a_composition_commits_in_the_story_the_search_leaves() {
    let mut e = everywhere();
    go(&mut e, "cat", MatchTarget::Index { index: 4 });
    select_in_story(&mut e, 0, 0);
    apply(&mut e, Command::BeginComposition { at: None });
    apply(
        &mut e,
        Command::UpdateComposition {
            text: "cat ".into(),
            target_range: None,
        },
    );
    /* The committed "cat " is one more match before the asked one. */
    go(&mut e, "Footer cat", MatchTarget::Next);
    assert!(e.composition.is_none());
    assert_eq!(selected(&e).0, Some(Area::Footer));
    let header = StoryRef::of(StoryRoot::Header("h1".into()));
    assert_eq!(
        text(&e, &header, &EngineBlockPath::top(0)),
        "cat Header cat"
    );
}

fn select_in_story(e: &mut Engine, block: u32, offset: u32) {
    let evt = apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: bpos_top(block, offset),
                end: bpos_top(block, offset),
            },
            caret: bpos_top(block, offset),
        },
    );
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
}

/* ---- highlights ---- */

fn highlights(e: &mut Engine, query: FindQuery, pages: (u32, u32)) -> Vec<(u32, Vec<BridgeRect>)> {
    match apply(
        e,
        Command::GetFindHighlights {
            query,
            first_page: pages.0,
            last_page: pages.1,
        },
    ) {
        Event::FindHighlights { pages, .. } => {
            pages.into_iter().map(|p| (p.page, p.rects)).collect()
        }
        other => panic!("{other:?}"),
    }
}

/// Every match's highlight is the rectangle its selection paints, wherever
/// it is.
#[test]
fn highlights_are_where_the_matches_are_selected() {
    let mut e = everywhere();
    let mut drawn = highlights(&mut e, q("cat"), (0, 0));
    let (page, mut rects) = drawn.pop().expect("page 1");
    assert!(drawn.is_empty() && page == 0);
    assert_eq!(rects.len(), 8, "{rects:?}");
    for i in 0..8 {
        let evt = go(&mut e, "cat", MatchTarget::Index { index: i });
        let Event::SelectionChanged { rects: want, .. } = evt else {
            unreachable!();
        };
        assert_eq!(want.len(), 1);
        let near = |a: &BridgeRect, b: &BridgeRect| {
            (a.x - b.x).abs() < 0.01
                && (a.y - b.y).abs() < 0.01
                && (a.w - b.w).abs() < 0.01
                && (a.h - b.h).abs() < 0.01
        };
        let k = rects
            .iter()
            .position(|r| near(r, &want[0]))
            .unwrap_or_else(|| panic!("match {i} at {:?} is not in {rects:?}", want[0]));
        rects.remove(k);
    }
}

#[test]
fn highlights_are_of_the_pages_asked_for() {
    let mut e = long();
    caret_at(&mut e, 0, 0);
    let first = laid_pages(&e);
    assert!(highlights(&mut e, q("needle"), (0, 40)).is_empty());
    assert_eq!(laid_pages(&e), first, "asking lays nothing out");
    let of = |e: &mut Engine, a, b| -> Vec<u32> {
        highlights(e, q("Paragraph"), (a, b))
            .iter()
            .map(|(p, rects)| {
                assert!(!rects.is_empty());
                *p
            })
            .collect()
    };
    assert_eq!(of(&mut e, 0, 0), [0]);
    assert_eq!(of(&mut e, 1, 2), [1, 2]);
    go(&mut e, "needle", MatchTarget::FromSelection);
    let last = laid_pages(&e) as u32 - 1;
    let drawn = highlights(&mut e, q("needle"), (last, last));
    assert_eq!(drawn.len(), 1);
    assert_eq!(drawn[0].1.len(), 2, "the text and the footnote");
    for r in &drawn[0].1 {
        assert!(r.y > 0.0 && r.y < 842.0, "from the page's top: {r:?}");
    }
    assert!(highlights(&mut e, q(""), (0, 5)).is_empty());
}

/// The header repeats on every page and is one match.
#[test]
fn a_header_is_highlighted_on_every_page() {
    let mut e = everywhere();
    let mut doc = e.undo.current().clone();
    for i in 0..80 {
        doc.blocks.push_back(p(&format!("filler paragraph {i}")));
    }
    e.undo = UndoStack::new(doc, 100);
    e.invalidate_layout_snapshot();
    assert_eq!(find(&mut e, "Header cat").count, 1);
    let drawn = highlights(&mut e, q("Header cat"), (0, 2));
    assert_eq!(drawn.iter().map(|(p, _)| *p).collect::<Vec<_>>(), [0, 1, 2]);
    assert!(
        drawn
            .iter()
            .all(|(_, r)| r.len() == 1 && r[0].y == drawn[0].1[0].y)
    );
}

/// A header's page number is painted with each page's own value: the text
/// behind it moves, the match with it.
#[test]
fn a_highlight_behind_a_live_page_number_is_on_its_word() {
    let mut header = Paragraph {
        text: "1 cat".into(),
        ..Default::default()
    };
    header.fields.push(engine::Field {
        start: 0,
        end: 1,
        instruction: "PAGE".into(),
        span: None,
        source: None,
    });
    let mut doc = DocumentTree::from_blocks(
        (0..500)
            .map(|i| p(&format!("filler paragraph {i}")))
            .collect::<Vec<_>>(),
    );
    doc.headers
        .insert("h1".into(), vec![Block::Paragraph(header)]);
    doc.body_section.header_refs.default = Some("h1".into());
    let mut e = engine_with(doc);
    go(&mut e, "paragraph 499", MatchTarget::FromSelection);
    let rect = |e: &mut Engine, page| {
        let drawn = highlights(e, q("cat"), (page, page));
        assert_eq!(drawn.len(), 1, "page {page}");
        assert_eq!(drawn[0].1.len(), 1);
        drawn[0].1[0]
    };
    let (one, two) = (rect(&mut e, 0), rect(&mut e, 9));
    let digit = 16.0 * 0.556;
    assert!(
        (two.x - one.x - digit).abs() < 0.2,
        "\"10 cat\" is a digit further than \"1 cat\": {one:?} {two:?}"
    );
    assert!((two.w - one.w).abs() < 0.2, "{one:?} {two:?}");
}

/* ---- replacing ---- */

#[test]
fn replace_takes_the_current_match_and_leaves_the_caret_behind_it() {
    let mut e = body(&["cat one cat", "Cat"]);
    /* No match is selected yet: nothing to replace. */
    assert_eq!(replace(&mut e, "cat", "dog"), ReplaceReport::default());
    assert_eq!(
        (e.undo.depth(), body_text(&e, 0)),
        (1, "cat one cat".into())
    );
    go(&mut e, "cat", MatchTarget::FromSelection);
    assert_eq!(replace(&mut e, "cat", "a horse").replaced, 1);
    assert_eq!(body_text(&e, 0), "a horse one cat");
    let sel = e.selection.clone().unwrap();
    assert_eq!((sel.anchor, sel.caret), (bpos_top(0, 7), bpos_top(0, 7)));
    assert_eq!(e.undo.depth(), 2);
    go(&mut e, "cat", MatchTarget::Next);
    assert_eq!(find(&mut e, "cat").current, Some(0));
    replace(&mut e, "cat", "dog");
    go(&mut e, "cat", MatchTarget::Next);
    replace(&mut e, "cat", "dog");
    assert_eq!(body_text(&e, 1), "Dog", "the match's own case");
    assert_eq!(find(&mut e, "cat").count, 0);
    /* Each one is a step of its own. */
    assert_eq!(e.undo.depth(), 4);
    apply(&mut e, Command::Undo);
    assert_eq!(body_text(&e, 1), "Cat");
    apply(&mut e, Command::Undo);
    assert_eq!(body_text(&e, 0), "a horse one cat");
}

/// The new text holds the word itself: the next match is the one behind it.
#[test]
fn replace_never_finds_its_own_text() {
    let mut e = body(&["cat cat"]);
    go(&mut e, "cat", MatchTarget::FromSelection);
    replace(&mut e, "cat", "cat cat");
    go(&mut e, "cat", MatchTarget::Next);
    let sel = e.selection.clone().unwrap();
    assert_eq!((sel.anchor, sel.caret), (bpos_top(0, 8), bpos_top(0, 11)));
}

#[test]
fn replace_all_is_one_step_over_a_thousand_matches() {
    let mut e = engine_with(DocumentTree::from_blocks(
        (0..600)
            .map(|i| p(&format!("cat {i} and a second CAT")))
            .collect::<Vec<_>>(),
    ));
    caret_at(&mut e, 3, 9);
    let r = replace_all(&mut e, "cat", "horse");
    assert_eq!((r.replaced, r.skipped), (1200, 0));
    assert_eq!(e.undo.depth(), 2, "one undo step");
    assert_eq!(body_text(&e, 3), "horse 3 and a second HORSE");
    assert_eq!(body_text(&e, 599), "horse 599 and a second HORSE");
    assert_eq!(find(&mut e, "cat").count, 0);
    /* The caret stays with the text it stood in. */
    let sel = e.selection.clone().unwrap();
    assert_eq!((sel.anchor, sel.caret), (bpos_top(3, 11), bpos_top(3, 11)));
    apply(&mut e, Command::Undo);
    assert_eq!(find(&mut e, "cat").count, 1200);
    assert_eq!(body_text(&e, 3), "cat 3 and a second CAT");
    assert_eq!(e.selection.as_ref().unwrap().caret, bpos_top(3, 9));
    apply(&mut e, Command::Redo);
    assert_eq!(find(&mut e, "horse").count, 1200);
}

#[test]
fn replace_all_reaches_every_story() {
    let mut e = everywhere();
    /* From inside the text box, whose anchor moves with the text before it. */
    go(&mut e, "cat", MatchTarget::Index { index: 2 });
    let r = replace_all(&mut e, "cat", "horse");
    assert_eq!((r.replaced, r.skipped), (8, 0));
    assert_eq!(e.undo.depth(), 2);
    assert_eq!(find(&mut e, "cat").count, 0);
    assert_eq!(find(&mut e, "horse").count, 8);
    assert_eq!(selected(&e), (Some(Area::TextBox), String::new()));
    /* And typing goes on there. */
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "a ".into(),
        },
    );
    assert_eq!(find(&mut e, "boxed a horse").count, 1);
}

#[test]
fn a_replacement_before_a_text_box_keeps_it_open() {
    let doc = DocumentTree::from_blocks(vec![p("cat here")]);
    let (doc, host, at) = doc.insert_text_box_at(
        engine::LogicalPos::new(EngineBlockPath::top(0), 8),
        1_371_600,
        685_800,
    );
    let doc = doc.with_updated_text_box(&host, at, vec![p("inside")]);
    let mut e = engine_with(doc);
    go(&mut e, "inside", MatchTarget::FromSelection);
    replace_all(&mut e, "cat", "elephant");
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "in ".into(),
        },
    );
    assert_eq!(find(&mut e, "in inside").count, 1);
    /* Back in the body, the caret is where it was. */
    apply(&mut e, Command::ExitHeaderFooter);
    assert_eq!(e.selection.as_ref().unwrap().caret, bpos_top(0, 0));
}

#[test]
fn replacing_with_the_same_text_is_no_edit() {
    let mut e = body(&["cat Cat"]);
    let seq = e.mutation_seq;
    let r = replace_all(&mut e, "cat", "cat");
    assert_eq!((r.replaced, r.skipped), (2, 0));
    assert_eq!((e.undo.depth(), e.mutation_seq), (1, seq));
    /* Nothing found, nothing done. */
    assert_eq!(replace_all(&mut e, "dog", "x"), ReplaceReport::default());
    assert_eq!(e.undo.depth(), 1);
    /* One at a time: the caret goes on to the next match all the same. */
    for review in [false, true] {
        let mut e = body(&["cat Cat"]);
        apply(&mut e, Command::ToggleTrackChanges { enabled: review });
        let (depth, seq) = (e.undo.depth(), e.mutation_seq);
        for end in [3, 7] {
            go(&mut e, "cat", MatchTarget::FromSelection);
            assert_eq!(replace(&mut e, "cat", "cat").replaced, 1);
            assert_eq!(e.selection.as_ref().unwrap().caret, bpos_top(0, end));
        }
        assert_eq!((e.undo.depth(), e.mutation_seq), (depth, seq));
        assert_eq!(body_text(&e, 0), "cat Cat");
    }
}

#[test]
fn review_mode_records_every_replacement() {
    let mut e = everywhere();
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    let r = replace_all(&mut e, "cat", "dog");
    assert_eq!((r.replaced, r.skipped), (8, 0));
    assert_eq!(e.undo.depth(), 2);
    assert_eq!(find(&mut e, "cat").count, 0, "deleted text is not found");
    assert_eq!(find(&mut e, "dog").count, 8);
    apply(&mut e, Command::RejectAllRevisions);
    assert_eq!(find(&mut e, "cat").count, 8);
    assert_eq!(find(&mut e, "dog").count, 0);
    /* One at a time: the next match is found behind the recorded one. */
    let mut e = body(&["cat cat"]);
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    go(&mut e, "cat", MatchTarget::FromSelection);
    for _ in 0..2 {
        assert_eq!(replace(&mut e, "cat", "dog").replaced, 1);
        go(&mut e, "cat", MatchTarget::Next);
    }
    assert_eq!(find(&mut e, "cat").count, 0);
    apply(&mut e, Command::AcceptAllRevisions);
    assert_eq!(body_text(&e, 0), "dog dog");
}

/// Issue #731's rule: a paragraph that holds nothing but the replacement
/// takes its direction from it, as when it is typed there.
#[test]
fn a_paragraph_replaced_by_arabic_reads_right_to_left() {
    let mut e = body(&["cat cat", "cat and more"]);
    replace_all(&mut e, "cat", "قطة");
    let direction = |e: &Engine, b| {
        e.undo
            .current()
            .nth_paragraph(b)
            .and_then(|p| p.props.direction)
    };
    assert_eq!(direction(&e, 0), Some(engine::TextDirection::Rtl));
    assert_eq!(direction(&e, 1), None);
    assert_eq!(e.undo.depth(), 2);

    /* The rule asks each paragraph, in every story, in one step. */
    let left = |text: &str| {
        let mut p = Paragraph {
            text: text.into(),
            ..Default::default()
        };
        p.props.direction = Some(engine::TextDirection::Ltr);
        Block::Paragraph(p)
    };
    let mut doc = DocumentTree::from_blocks(vec![
        p("cat"),
        left("cat"),
        table(vec![vec![p("cat"), p("a cat")]]),
        p(" cat "),
    ]);
    doc.headers.insert("h1".into(), vec![p("cat"), p("cat b")]);
    doc.body_section.header_refs.default = Some("h1".into());
    let mut e = engine_with(doc);
    let count = find(&mut e, "cat").count;
    assert_eq!(replace_all(&mut e, "cat", "قطة").replaced, count);
    assert_eq!(e.undo.depth(), 2);
    let mut at = Vec::new();
    e.undo.current().for_each_paragraph_anywhere(&mut |p| {
        at.push(format!("{} {:?}", p.text.trim(), p.props.direction));
    });
    at.sort();
    assert_eq!(
        at,
        [
            "a قطة None",
            "قطة Some(Ltr)",
            "قطة Some(Rtl)",
            "قطة Some(Rtl)",
            "قطة Some(Rtl)",
            "قطة Some(Rtl)",
            "قطة b None",
        ]
    );
}

/* ---- hidden text (#857) ---- */

/// `text` with the bytes `[from, to)` hidden.
fn hides(text: &str, from: u32, to: u32) -> Block {
    let hidden = engine::SpanStyle {
        vanish: Some(true),
        ..Default::default()
    };
    let p = Paragraph {
        text: text.into(),
        ..Default::default()
    };
    Block::Paragraph(p.apply_style(from, to, hidden))
}

/// The price list whose old price nobody sees: it is not listed, not gone
/// to, not highlighted, and "replace all" leaves it alone.
#[test]
fn hidden_text_is_neither_listed_nor_replaced() {
    let mut e = engine_with(DocumentTree::from_blocks(vec![
        hides("cost 100, price: 100", 0, 8),
        hides("100", 0, 3),
        p("100"),
    ]));
    let found = find(&mut e, "100");
    assert_eq!(
        (found.count, found.rows[0].before.as_str()),
        (2, ", price: ")
    );
    assert_eq!(find(&mut e, "cost").count, 0);
    assert_eq!(highlights(&mut e, q("cost"), (0, 0)), []);
    assert_eq!(highlights(&mut e, q("100"), (0, 0))[0].1.len(), 2);
    go(&mut e, "100", MatchTarget::FromSelection);
    let sel = e.selection.clone().unwrap();
    assert_eq!((sel.anchor, sel.caret), (bpos_top(0, 17), bpos_top(0, 20)));
    assert_eq!(replace_all(&mut e, "100", "200").replaced, 2);
    let texts: Vec<String> = (0..3).map(|b| body_text(&e, b)).collect();
    assert_eq!(texts, ["cost 100, price: 200", "100", "200"]);
}

#[test]
fn a_match_around_hidden_text_is_one_and_leaves_it_there() {
    let mut e = engine_with(DocumentTree::from_blocks(vec![hides(
        "ABsecretCD cat",
        2,
        8,
    )]));
    for beside in ["ab", "cd"] {
        go(&mut e, beside, MatchTarget::FromSelection);
        assert_eq!(find(&mut e, beside).current, Some(0), "{beside}");
        caret_at(&mut e, 0, 0);
    }
    go(&mut e, "abcd", MatchTarget::FromSelection);
    let found = find(&mut e, "abcd");
    assert_eq!((found.count, found.current), (1, Some(0)));
    assert_eq!(found.rows[0].found, "ABCD");
    let Event::FindSeed { text } = apply(&mut e, Command::GetFindSeed) else {
        panic!("a seed");
    };
    assert_eq!(text.as_deref(), Some("ABCD"));
    /* Drawn over what shows, without a gap for what does not. */
    let rects = highlights(&mut e, q("abcd"), (0, 0)).remove(0).1;
    let [ab, cd] = rects.as_slice() else {
        panic!("{rects:?}");
    };
    assert!((ab.x + ab.w - cd.x).abs() < 0.01, "{rects:?}");
    let cat = highlights(&mut e, q("cat"), (0, 0)).remove(0).1.remove(0);
    assert!(cd.x + cd.w < cat.x);
    /* The case is that of what shows. */
    assert_eq!(replace(&mut e, "abcd", "xy").replaced, 1);
    assert_eq!(body_text(&e, 0), "XYsecret cat");
    assert_eq!(e.selection.as_ref().unwrap().caret, bpos_top(0, 2));
    assert_eq!(find(&mut e, "secret").count, 0);
    assert_eq!(find(&mut e, "xy cat").count, 1);
}

/* ---- protection ---- */

fn protected(mode: &str, xml: &str) -> Engine {
    let mut e = engine_with(DocumentTree::from_text(""));
    let bytes = format_docx::test_fixtures::protected_docx(
        xml,
        &format!("<w:documentProtection w:edit=\"{mode}\" w:enforcement=\"1\"/>"),
    );
    let evt = apply(
        &mut e,
        Command::OpenDocument {
            bytes,
            format: bridge::DocFormat::Docx,
            name: None,
            password: None,
            defaults: None,
            limits: None,
        },
    );
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    e
}

fn is_protected(evt: &Event) -> bool {
    matches!(
        evt,
        Event::Error {
            kind: Some(bridge::ErrorKind::Protected),
            ..
        }
    )
}

#[test]
fn a_read_only_document_is_searched_and_not_replaced_in() {
    let mut e = protected("readOnly", "<w:p><w:r><w:t>a cat</w:t></w:r></w:p>");
    go(&mut e, "cat", MatchTarget::FromSelection);
    assert_eq!(selected(&e).1, "cat");
    for cmd in [
        Command::ReplaceMatch {
            query: q("cat"),
            replacement: "dog".into(),
        },
        Command::ReplaceAllMatches {
            query: q("cat"),
            replacement: "dog".into(),
        },
    ] {
        let evt = apply(&mut e, cmd);
        assert!(is_protected(&evt), "{evt:?}");
    }
    assert_eq!(body_text(&e, 0), "a cat");
}

#[test]
fn a_protected_form_is_replaced_in_only_inside_its_controls() {
    let mut e = protected(
        "forms",
        "<w:p><w:r><w:t>a cat</w:t></w:r></w:p>\
         <w:sdt><w:sdtPr/><w:sdtContent><w:p><w:r><w:t>my cat</w:t></w:r></w:p>\
         </w:sdtContent></w:sdt><w:p><w:r><w:t>cat</w:t></w:r></w:p>",
    );
    assert_eq!(find(&mut e, "cat").count, 3);
    go(&mut e, "cat", MatchTarget::Index { index: 0 });
    let evt = apply(
        &mut e,
        Command::ReplaceMatch {
            query: q("cat"),
            replacement: "dog".into(),
        },
    );
    assert!(is_protected(&evt), "{evt:?}");
    go(&mut e, "cat", MatchTarget::Next);
    assert_eq!(replace(&mut e, "cat", "Cat").replaced, 1);
    let r = replace_all(&mut e, "cat", "dog");
    assert_eq!((r.replaced, r.skipped), (1, 2));
    let texts: Vec<String> = (0..3).map(|b| body_text(&e, b)).collect();
    assert_eq!(texts, ["a cat", "my Dog", "cat"]);
}
