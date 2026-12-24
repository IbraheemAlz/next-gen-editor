//! Issue #852 — the one door marks what an edit brings in and leaves alone
//! what somebody else marked (`run_direction.rs` module docs). The rule itself
//! is tested in `text_pipeline`'s `typed_marks_tests`.

use super::*;
use crate::{
    BlockPath, InlineObject, LogicalPos, PathStep, Revision, RowDelete, StoryRef, StoryRoot,
    StyleRun, TableCell, TableRow,
};

const A: &str = "\u{0646}\u{0635}"; // نص
const HE: &str = "\u{05E9}\u{05DC}"; // של

/// A paragraph from its marked-up text: `@` is an Arabic word, `[...]` is in
/// a run marked `<w:rtl/>`, `{...}` in one that says it is not.
fn marked(text: &str, direction: TextDirection) -> Paragraph {
    let mut p = Paragraph::default();
    p.props.direction = Some(direction);
    let mut open = (0, None);
    for c in text.chars() {
        let at = p.text.len() as u32;
        match c {
            '[' => open = (at, Some(true)),
            '{' => open = (at, Some(false)),
            ']' | '}' => p.spans.push(StyleRun {
                start: open.0,
                end: at,
                style: SpanStyle {
                    rtl: open.1,
                    ..Default::default()
                },
            }),
            '@' => p.text.push_str(A),
            c => p.text.push(c),
        }
    }
    p
}

/// The marks of `p` in the notation of [`marked`], what a style gives it aside.
fn runs(p: &Paragraph) -> String {
    let mut out = String::new();
    let mut own = own_marks(p);
    let mut open = None;
    let close = |open| match open {
        Some(true) => "]",
        Some(false) => "}",
        None => "",
    };
    for (at, c) in p.text.char_indices() {
        let mark = own(at as u32);
        if mark != open {
            out.push_str(close(open));
            out.push_str(match mark {
                Some(true) => "[",
                Some(false) => "{",
                None => "",
            });
            open = mark;
        }
        out.push(c);
    }
    out.push_str(close(open));
    out.replace(A, "@")
}

fn object(at: u32, kind: InlineKind) -> InlineObject {
    InlineObject {
        at,
        kind,
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    }
}

fn doc(paragraphs: Vec<Paragraph>) -> DocumentTree {
    DocumentTree::from_blocks(paragraphs.into_iter().map(Block::Paragraph))
}

/// [`doc`], all of it new.
fn made(paragraphs: Vec<Paragraph>) -> DocumentTree {
    doc(paragraphs).with_run_marks(&DocumentTree::default(), None)
}

fn pos(block: u32, offset: usize) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset as u32)
}

/// Where the `nth` character of paragraph `block` starts.
fn at(d: &DocumentTree, block: u32, nth: usize) -> LogicalPos {
    let text = &d.nth_paragraph(block).unwrap().text;
    let byte = text.char_indices().nth(nth).map_or(text.len(), |c| c.0);
    pos(block, byte)
}

fn typed(d: &DocumentTree, place: LogicalPos, text: &str) -> DocumentTree {
    let text = text.replace('@', A);
    d.insert_text(place, &text).with_run_marks(d, None)
}

/// [`typed`] at the end of the only paragraph, a key at a time.
fn keys(mut d: DocumentTree, text: &str) -> DocumentTree {
    for c in text.replace('@', A).chars() {
        let end = d.nth_paragraph(0).unwrap().text.len();
        d = typed(&d, pos(0, end), c.encode_utf8(&mut [0; 4]));
    }
    d
}

fn first(d: &DocumentTree) -> String {
    runs(d.nth_paragraph(0).unwrap())
}

const LTR: TextDirection = TextDirection::Ltr;
const RTL: TextDirection = TextDirection::Rtl;

/* ---- what comes in follows the rule ---- */

#[test]
fn a_typed_line_is_marked_as_it_grows() {
    let empty = |direction| doc(vec![marked("", direction)]);
    let line = "@ (word) 12 @, 34.";
    assert_eq!(first(&keys(empty(LTR), line)), "[@] (word) 12 [@, 34].");
    /* The bracket behind the Latin word was the paragraph's while it was the
    last character, and is the word's now. */
    assert_eq!(first(&keys(empty(RTL), line)), "[@ (]word[) ]12[ @, 34.]");
    /* Pasted in one piece it is the same. */
    for direction in [LTR, RTL] {
        let pasted = typed(&empty(direction), pos(0, 0), line);
        assert_eq!(first(&pasted), first(&keys(empty(direction), line)));
    }
}

/// Whatever way a text came about here, its marks are the rule's for the text
/// as it stands: typing, deleting, splitting and joining at random places.
#[test]
fn the_marks_do_not_depend_on_the_way_a_text_was_made() {
    let pieces = [
        "@", " ", "a", "12", ".", "(", ")", "@ @", "b c", "\u{0663}", "/", "%",
    ];
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut random = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for direction in [LTR, RTL] {
        for _ in 0..150 {
            let mut d = made(vec![marked("", direction)]);
            for _ in 0..14 {
                let block = random(d.blocks.len()) as u32;
                let len = d.nth_paragraph(block).unwrap().text.chars().count();
                let place = at(&d, block, random(len + 1));
                d = match random(6) {
                    0 => d.split_paragraph(place).with_run_marks(&d, None),
                    1 => {
                        let block = random(d.blocks.len()) as u32;
                        let len = d.nth_paragraph(block).unwrap().text.chars().count();
                        let other = at(&d, block, random(len + 1));
                        let (next, _) = d.delete_range_at(place, other, RowDelete::Remove);
                        next.with_run_marks(&d, None)
                    }
                    _ => typed(&d, place, pieces[random(pieces.len())]),
                };
            }
            for block in &d.blocks {
                let p = block.as_paragraph().unwrap();
                let plain = Paragraph {
                    spans: Vec::new(),
                    mark_style: None,
                    ..p.clone()
                };
                let fresh = made(vec![plain]);
                let fresh = fresh.nth_paragraph(0).unwrap();
                assert_eq!(runs(p), runs(fresh), "{:?}", p.text);
                assert_eq!(p.mark_style, fresh.mark_style, "{:?}", p.text);
            }
        }
    }
}

/// The space beside a word belongs to the word on its other side once that
/// one is gone.
#[test]
fn a_neighbour_follows_when_the_rule_says_otherwise_now() {
    let d = doc(vec![marked("[@] word [@]", LTR)]);
    let (cut, _) = d.delete_range_at(at(&d, 0, 3), at(&d, 0, 7), RowDelete::Remove);
    assert_eq!(first(&cut), "[@]  [@]", "the model alone marks nothing");
    assert_eq!(first(&cut.with_run_marks(&d, None)), "[@  @]");
}

/// A letter pasted over itself has lost its mark in the clipboard.
#[test]
fn text_pasted_over_itself_is_marked_again() {
    let d = doc(vec![marked("a [@] b", LTR)]);
    let same = doc(vec![marked("a @ b", LTR)]);
    assert_eq!(first(&same.with_run_marks(&d, None)), "a [@] b");
}

/// The style of the paragraph may say it for all its text; a run then only
/// says what differs.
#[test]
fn a_run_says_only_what_its_paragraph_style_does_not() {
    let mut d = doc(vec![marked("", RTL)]);
    let style = crate::ParagraphStyle {
        id: "Arabic".into(),
        run: SpanStyle {
            rtl: Some(true),
            ..Default::default()
        },
        ..Default::default()
    };
    d.styles.insert("Arabic".into(), style);
    d.blocks[0].as_paragraph_mut().unwrap().style_id = Some("Arabic".into());
    let d = typed(&d, pos(0, 0), "@ word @");
    assert_eq!(first(&d), "@ {word} @");
    assert_eq!(d.nth_paragraph(0).unwrap().mark_style, None);
}

/* ---- what somebody else marked stays ---- */

/// A file written without marks: Word shows its Arabic at the Latin size, and
/// a letter that comes into a word must look like the word.
#[test]
fn text_typed_beside_unmarked_arabic_is_not_marked_either() {
    let d = doc(vec![marked("@ @. 12", RTL)]);
    for place in 0..=8 {
        for text in ["\u{0628}", "@ @", " ", "7", "."] {
            let now = typed(&d, at(&d, 0, place), text);
            let p = now.nth_paragraph(0).unwrap();
            assert!(p.spans.is_empty(), "{text:?} at {place}: {}", runs(p));
        }
    }
    /* A Latin word needs no mark anyway; its brackets are the paragraph's. */
    assert_eq!(first(&typed(&d, at(&d, 0, 2), " (word)")), "@ (word) @. 12");
}

/// A file whose every run is marked.
#[test]
fn text_typed_beside_marked_latin_is_marked_too() {
    let d = doc(vec![marked("[@ word 12 @]", RTL)]);
    assert_eq!(first(&typed(&d, at(&d, 0, 5), "x")), "[@ woxrd 12 @]");
    assert_eq!(first(&typed(&d, at(&d, 0, 9), "3")), "[@ word 132 @]");
    /* The first Latin word of such a paragraph has none to go by, and the
    number behind it is a part of it now. */
    let d = doc(vec![marked("[@ 12 @]", RTL)]);
    assert_eq!(first(&typed(&d, at(&d, 0, 3), "x ")), "[@ ]x 12[ @]");
}

/// Word itself leaves a comma behind an Arabic word in its run, in front of a
/// Latin one; the rule would not. It stays, and what is typed there does not
/// go to the far side of the word with it.
#[test]
fn a_run_word_made_stays_and_the_next_word_stands_free() {
    let d = doc(vec![marked("[@,] word", LTR)]);
    assert_eq!(first(&typed(&d, at(&d, 0, 3), " x")), "[@,] x word");
    assert_eq!(first(&typed(&d, at(&d, 0, 8), "s [@]")), "[@,] words [[@]]");
}

/// Replacing in several places does not reach the text between them.
#[test]
fn several_changes_in_one_paragraph_leave_the_text_between_them_alone() {
    let d = doc(vec![marked("a @ a @ a", LTR)]);
    let now = doc(vec![marked("bb @ bb @ bb", LTR)]);
    let now = now.with_run_marks(&d, None);
    assert_eq!(first(&now), "bb @ bb @ bb");
    /* New Arabic text would have been marked. */
    let now = made(vec![marked("bb @ bb @ bb", LTR)]);
    assert_eq!(first(&now), "bb [@] bb [@] bb");
}

/// Only what the edit reached is read: everything else, source bytes
/// included, is the same object.
#[test]
fn paragraphs_the_edit_did_not_reach_stay_as_they_are() {
    let mut paragraphs: Vec<Paragraph> = (0..200).map(|_| marked("@ word.", RTL)).collect();
    for p in &mut paragraphs {
        p.source_xml = Some(b"<w:p/>".to_vec());
    }
    let d = doc(paragraphs);
    let now = d.insert_text(at(&d, 100, 2), " x").with_run_marks(&d, None);
    for (k, (a, b)) in d.blocks.iter().zip(&now.blocks).enumerate() {
        let (a, b) = (a.as_paragraph().unwrap(), b.as_paragraph().unwrap());
        assert_eq!(b.source_xml.is_some(), k != 100);
        assert_eq!(b.dirty, k == 100);
        assert_eq!(a.spans, b.spans);
    }
    let same = d.clone().with_run_marks(&d, None);
    assert!(same.blocks.ptr_eq(&d.blocks));
}

/* ---- the direction of the paragraph ---- */

#[test]
fn a_new_direction_moves_the_neutrals_and_the_paragraph_mark() {
    let rtl_mark = SpanStyle {
        rtl: Some(true),
        ..Default::default()
    };
    let d = doc(vec![marked("word ([@]).", LTR), marked("", LTR)]);
    let turned = d
        .set_direction(pos(0, 0), pos(1, 0), RTL)
        .with_run_marks(&d, None);
    assert_eq!(first(&turned), "word[ (@).]");
    for block in 0..2 {
        let mark = &turned.nth_paragraph(block).unwrap().mark_style;
        assert_eq!(mark.as_deref(), Some(&rtl_mark));
    }
    let back = turned.set_direction(pos(0, 0), pos(1, 0), LTR);
    let back = back.with_run_marks(&turned, None);
    assert_eq!(first(&back), "word ([@]).");
    assert_eq!(back.nth_paragraph(0).unwrap().mark_style, None);

    /* A line of a file without marks stays without. */
    let d = doc(vec![marked("word (@).", LTR)]);
    let turned = d
        .set_direction(pos(0, 0), pos(0, 3), RTL)
        .with_run_marks(&d, None);
    assert_eq!(first(&turned), "word (@).");
}

/// Enter in a file whose right-to-left paragraphs do not mark their pilcrow
/// makes another one like them.
#[test]
fn a_new_paragraph_is_marked_like_the_one_it_came_from() {
    let split = |mark: Option<bool>| {
        let mut p = marked("[@ @]", RTL);
        p.mark_style = mark.map(|rtl| {
            Box::new(SpanStyle {
                rtl: Some(rtl),
                ..Default::default()
            })
        });
        let d = doc(vec![p]);
        let now = d.split_paragraph(at(&d, 0, 2)).with_run_marks(&d, None);
        [0, 1].map(|k| now.nth_paragraph(k).unwrap().mark_style.as_deref()?.rtl)
    };
    assert_eq!(split(Some(true)), [Some(true); 2]);
    assert_eq!(split(None), [None; 2]);
}

/* ---- the language ---- */

#[test]
fn hebrew_text_names_its_language_and_arabic_takes_it_off() {
    let language = |p: &Paragraph, at: usize| {
        let style = p.style_at(at as u32);
        let bag = GrabBag::fragments_of(&style.grab_bag).concat();
        (
            style.lang.and_then(|l| l.bidi),
            String::from_utf8(bag).unwrap(),
        )
    };
    let named = |tag: &str| (Some(tag.to_owned()), format!("<w:lang w:bidi=\"{tag}\"/>"));
    let d = keys(doc(vec![marked("", RTL)]), &format!("{HE} 12-34, @ word"));
    let p = d.nth_paragraph(0).unwrap();
    assert_eq!(language(p, 0), named("he-IL"));
    assert_eq!(
        language(p, HE.len() + 1),
        named("he-IL"),
        "the number behind it"
    );
    let arabic = p.text.find(A).unwrap();
    assert_eq!(language(p, arabic), named("ar-SA"));
    assert_eq!(p.spans.len(), 3, "{:?}", p.spans);

    /* A document that says nothing is Arabic to Word. */
    let d = keys(doc(vec![marked("", RTL)]), "@ 12");
    assert_eq!(
        language(d.nth_paragraph(0).unwrap(), 0),
        (None, String::new())
    );
    /* In one whose styles say Hebrew, only the Arabic has to say so. */
    let mut d = doc(vec![marked("", RTL)]);
    d.style_run_defaults.lang = Some(Box::new(Lang {
        bidi: Some("he-IL".into()),
        ..Default::default()
    }));
    let d = keys(d, &format!("{HE} @"));
    let p = d.nth_paragraph(0).unwrap();
    assert_eq!(language(p, 0), (None, String::new()));
    assert_eq!(language(p, HE.len() + 1), named("ar-SA"));
}

#[test]
fn the_language_element_keeps_what_else_it_says() {
    let named = |f: &str| {
        let out = with_language(f.as_bytes(), LangSlot::ComplexScript, "he-IL")?;
        Some(String::from_utf8(out).unwrap())
    };
    let out = |f: &str| Some(f.to_owned());
    assert_eq!(named("<w:lang/>"), out("<w:lang w:bidi=\"he-IL\"/>"));
    assert_eq!(
        named("<w:lang w:val=\"en-US\"/>"),
        out("<w:lang w:val=\"en-US\" w:bidi=\"he-IL\"/>")
    );
    assert_eq!(
        named("<w:lang w:val='a>b' w:bidi='ar-SA' w:eastAsia='x' ></w:lang>"),
        out("<w:lang w:val='a>b' w:bidi='he-IL' w:eastAsia='x' ></w:lang>")
    );
    assert_eq!(
        named("<w:lang w:val=\"en-US\" ></w:lang>"),
        out("<w:lang w:val=\"en-US\" w:bidi=\"he-IL\"></w:lang>")
    );
    for other in ["<w:language/>", "<w:cs/>", "<w:lang", "<w:lang w:bidi=\"x"] {
        assert_eq!(named(other), None, "{other}");
    }
}

/* ---- every story, every place ---- */

#[test]
fn cells_text_boxes_notes_headers_and_footers_go_through_the_door() {
    let empty = |b: &Block| {
        Block::Paragraph(marked(
            "",
            b.as_paragraph().unwrap().props.direction.unwrap(),
        ))
    };
    let text = || Block::Paragraph(marked("@ word.", RTL));
    let boxed = |inside: Block| {
        let mut p = marked("x", LTR);
        p.text.push('\u{FFFC}');
        let story = Box::new(TextBoxStory {
            body: vec![inside],
            ..Default::default()
        });
        let kind = InlineKind::TextBox {
            width_emu: 1,
            height_emu: 1,
            story,
        };
        p.inline_objects.push(object(1, kind));
        Block::Paragraph(p)
    };
    let table = |blocks: Vec<Block>| {
        let cell = TableCell {
            blocks,
            ..Default::default()
        };
        Block::Table(Table {
            grid: vec![2000],
            rows: vec![TableRow {
                cells: vec![cell],
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        })
    };
    let whole = |text: &dyn Fn() -> Block| {
        let mut d =
            DocumentTree::from_blocks([table(vec![table(vec![text()]), text()]), boxed(text())]);
        d.headers.insert("h".into(), vec![text()]);
        d.footers.insert("f".into(), vec![text()]);
        for kind in [NoteKind::Footnote, NoteKind::Endnote] {
            let note = NoteStory {
                id: 1,
                kind,
                body: vec![text()],
                ..Default::default()
            };
            d.note_stories_mut(kind).insert(1, note);
        }
        d
    };
    let before = whole(&|| empty(&text())).with_run_marks(&DocumentTree::default(), None);
    let now = whole(&text).with_run_marks(&before, None);
    fn marked_ones(blocks: &[Block]) -> usize {
        let one = |b: &Block| match b {
            Block::Paragraph(p) if p.text.contains(A) => {
                assert_eq!(runs(p), "[@ ]word[.]");
                assert_eq!(p.mark_style.as_deref().unwrap().rtl, Some(true));
                1
            }
            Block::Paragraph(p) => text_boxes(p).map(|(_, s)| marked_ones(&s.body)).sum(),
            Block::Table(t) => {
                assert!(t.dirty);
                let cells = t.rows.iter().flat_map(|r| &r.cells);
                cells.map(|c| marked_ones(&c.blocks)).sum()
            }
        };
        blocks.iter().map(one).sum()
    }
    let body: Vec<Block> = now.blocks.iter().cloned().collect();
    assert_eq!(marked_ones(&body), 3, "a nested cell, a cell, a text box");
    assert_eq!(marked_ones(&now.headers["h"]), 1);
    assert_eq!(marked_ones(&now.footers["f"]), 1);
    assert_eq!(marked_ones(&now.footnote_stories[&1].body), 1);
    assert_eq!(marked_ones(&now.endnote_stories[&1].body), 1);
    assert!(now.hf_dirty.headers.contains("h") && now.hf_dirty.footers.contains("f"));
    assert!(now.notes_dirty.footnotes && now.notes_dirty.endnotes);

    /* Text typed in front of a text box moves its anchor, not its text. */
    let foreign = DocumentTree::from_blocks([boxed(Block::Paragraph(marked("@ @", RTL)))]);
    let moved = typed(&foreign, pos(0, 0), "@ ");
    let story = StoryRef {
        root: StoryRoot::Body,
        boxes: vec![(BlockPath::top(0), (A.len() + 2) as u32)],
    };
    let blocks = moved.story_blocks(&story).expect("the box is there");
    assert_eq!(runs(blocks[0].as_paragraph().unwrap()), "@ @");
}

/// Every key asks here: what the edit shares with the document before it is
/// not compared, however many notes there are.
#[test]
fn a_letter_compares_only_the_parts_it_changed() {
    let mut d = doc(vec![marked("word", LTR)]);
    let text = || vec![Block::Paragraph(marked("a note", LTR))];
    for id in 1..50 {
        for kind in [NoteKind::Footnote, NoteKind::Endnote] {
            let note = NoteStory {
                id,
                kind,
                body: text(),
                ..Default::default()
            };
            d.note_stories_mut(kind).insert(id, note);
        }
        d.headers.insert(format!("h{id}"), text());
        d.footers.insert(format!("f{id}"), text());
    }
    let compared = |edit: DocumentTree| {
        STORIES_READ.set(0);
        let now = edit.with_run_marks(&d, None);
        (STORIES_READ.get(), now)
    };
    assert_eq!(compared(d.insert_text(pos(0, 4), "s")).0, 0);
    let mut edit = d.clone();
    let note = edit
        .note_stories_mut(NoteKind::Endnote)
        .get_mut(&7)
        .unwrap();
    note.body = vec![Block::Paragraph(marked(&format!("a {A} note"), LTR))];
    let (n, now) = compared(edit);
    assert_eq!(n, 49, "the endnotes");
    assert!(runs(now.endnote_stories[&7].body[0].as_paragraph().unwrap()).contains("[@]"));
}

/// A cell's table style may mark its text.
#[test]
fn a_cell_reads_its_table_style() {
    let mut table = Table {
        grid: vec![2000],
        rows: vec![TableRow {
            cells: vec![TableCell {
                blocks: vec![Block::Paragraph(marked("", RTL))],
                ..Default::default()
            }],
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    };
    table.props.table_style_id = Some("Arabic".into());
    let mut d = DocumentTree::from_blocks([Block::Table(table)]);
    let whole = crate::TableStylePart {
        run: SpanStyle {
            rtl: Some(true),
            ..Default::default()
        },
        ..Default::default()
    };
    let style = TableStyle {
        id: "Arabic".into(),
        parts: [(crate::TableRegion::WholeTable, whole)].into(),
        ..Default::default()
    };
    d.table_styles.insert("Arabic".into(), style);
    let steps = vec![
        PathStep::Block(0),
        PathStep::Cell { row: 0, col: 0 },
        PathStep::Block(0),
    ];
    let place = LogicalPos::new(BlockPath { steps }, 0);
    let now = typed(&d, place.clone(), "@ word");
    assert_eq!(
        runs(now.paragraph_at_path(&place.path).unwrap()),
        "@ {word}"
    );
}

/// Issue #1124 - the style is asked once for all the rows that differ, and
/// each cell still reads its own part of it: here the first column is marked.
#[test]
fn every_cell_reads_its_own_part_of_the_table_style() {
    let first = crate::TableStylePart {
        run: SpanStyle {
            rtl: Some(true),
            ..Default::default()
        },
        ..Default::default()
    };
    let style = TableStyle {
        id: "First".into(),
        parts: [(crate::TableRegion::FirstCol, first)].into(),
        ..Default::default()
    };
    let with_rows = |rows: &[&[&str]]| {
        let mut d = table(rows);
        d.table_styles.insert("First".into(), style.clone());
        let Some(Block::Table(t)) = d.blocks.get_mut(0) else {
            panic!("no table");
        };
        t.props.table_style_id = Some("First".into());
        d
    };
    let was = with_rows(&[&["a", "b"], &["c", "d"]]);
    /* Two new rows between the old ones. */
    let now = with_rows(&[&["a", "b"], &["@ e", "@ e"], &["@ g", "@ g"], &["c", "d"]]);
    let now = cells(&now.with_run_marks(&was, None));
    assert_eq!(now[1], ["@ {e}", "[@ ]e"]);
    assert_eq!(now[2], ["@ {g}", "[@ ]g"]);
    assert_eq!([&now[0], &now[3]], [&["a", "b"], &["c", "d"]]);
}

/// A formula is in no run, so nothing marks it.
#[test]
fn a_formula_takes_no_mark() {
    let mut p = marked("@\u{FFFC}@", RTL);
    let kind = InlineKind::Math {
        formula: Default::default(),
    };
    p.inline_objects.push(object(A.len() as u32, kind));
    assert_eq!(first(&made(vec![p])), "[@]\u{FFFC}[@]");
}

/* ---- review mode ---- */

const REVIEW: Option<ReviewStamp<'_>> = Some(ReviewStamp {
    author: "R",
    date: "2026-12-24T08:00:00Z",
});

fn changes(p: &Paragraph) -> Vec<(u32, u32, RevisionKind)> {
    let of = |r: &Revision| (r.start, r.end, r.kind);
    p.revisions.iter().map(of).collect()
}

#[test]
fn in_review_mode_a_changed_mark_is_recorded_and_rejecting_restores_it() {
    let review = REVIEW.unwrap();
    let d = doc(vec![marked("[@] word", LTR)]);
    let insert = |text: &str, place: LogicalPos| {
        let (author, date) = (review.author.to_owned(), review.date.to_owned());
        let text = text.replace('@', A);
        let now = d.tracked_insert_text(place, &text, author, date);
        now.with_run_marks(&d, REVIEW)
    };
    /* The space between the two Arabic words changes hands. */
    let now = insert("@ ", at(&d, 0, 3));
    let p = now.nth_paragraph(0).unwrap();
    assert_eq!(runs(p), "[@ @] word");
    let space = A.len() as u32;
    let typed = (
        space + 1,
        space + 1 + A.len() as u32 + 1,
        RevisionKind::Insert,
    );
    let formatted = (space, space + 1, RevisionKind::FormatChange);
    let mut found = changes(p);
    found.sort_unstable_by_key(|c| c.0);
    assert_eq!(found, [formatted, typed]);
    let rejected = now.resolve_all_revisions(false);
    let back = rejected.nth_paragraph(0).unwrap();
    assert_eq!(runs(back), "[@] word");
    assert_eq!(
        (&back.text, back.revisions.len()),
        (&d.nth_paragraph(0).unwrap().text, 0)
    );

    /* Text that needs no other mark records nothing but itself. */
    let now = insert("@ ", at(&d, 0, 0));
    assert_eq!(changes(now.nth_paragraph(0).unwrap()).len(), 1);
}

#[test]
fn a_recorded_mark_goes_when_the_text_is_as_it_was() {
    let review = REVIEW.unwrap();
    let d = doc(vec![marked("[@] word", LTR)]);
    let direction = |d: &DocumentTree, to| {
        let turned = d.set_direction(pos(0, 0), pos(0, 1), to);
        turned.with_run_marks(d, REVIEW)
    };
    let turned = direction(&d, RTL);
    let p = turned.nth_paragraph(0).unwrap();
    assert_eq!(runs(p), "[@ ]word");
    assert_eq!(p.revisions[0].author, review.author);
    assert_eq!(p.mark_revisions.len(), 1, "the pilcrow says it too");
    let back = direction(&turned, LTR);
    let p = back.nth_paragraph(0).unwrap();
    assert_eq!((runs(p).as_str(), p.revisions.len()), ("[@] word", 0));
    assert_eq!((&p.mark_style, p.mark_revisions.len()), (&None, 0));
}

/* ---- size ---- */

/// A long line with marks of its own and one with thousands of new pieces are
/// both read once.
#[test]
fn a_long_paragraph_is_read_once() {
    let long = "@ word 12, ".repeat(20_000);
    let before = doc(vec![marked(&long, RTL)]);
    let now = typed(&before, at(&before, 0, 90_000), "@ x ");
    assert!(now.nth_paragraph(0).unwrap().spans.is_empty());
    let all = made(vec![marked(&long, RTL)]);
    assert!(all.nth_paragraph(0).unwrap().spans.len() > 20_000);
}

/* ---- what an edit only moves ---- */

/// A right-to-left table, its cells in the notation of [`marked`].
fn table(rows: &[&[&str]]) -> DocumentTree {
    let cell = |text: &&str| TableCell {
        blocks: vec![Block::Paragraph(marked(text, RTL))],
        ..Default::default()
    };
    let row = |cells: &&[&str]| TableRow {
        cells: cells.iter().map(cell).collect(),
        ..Default::default()
    };
    DocumentTree::from_blocks([Block::Table(Table {
        grid: vec![1000; rows[0].len()],
        rows: rows.iter().map(row).collect(),
        ..Default::default()
    })])
}

/// The cells of the first block, their paragraphs one behind the other.
fn cells(d: &DocumentTree) -> Vec<Vec<String>> {
    let Some(Block::Table(t)) = d.blocks.get(0) else {
        panic!("no table");
    };
    let text = |cell: &TableCell| {
        let paragraphs = cell.blocks.iter().filter_map(Block::as_paragraph);
        paragraphs.map(runs).collect::<Vec<_>>().join("|")
    };
    let row = |row: &TableRow| row.cells.iter().map(text).collect();
    t.rows.iter().map(row).collect()
}

/// Issue #1210 — numbers typed in Word with the Arabic keyboard are marked,
/// where the rule leaves a number that stands alone unmarked. And a table
/// written by a script has no marks at all.
#[test]
fn a_table_command_leaves_the_text_it_moves_alone() {
    let word = table(&[&["[@]", "[12]", "[3.50]"], &["[@ @]", "[7]", "[9%]"]]);
    let script = table(&[&["@", "12", "3.50"], &["@ @", "7", "9%"]]);
    let at = || BlockPath::top(0);
    for (d, [a, b, c], [x, y, z]) in [
        (&word, ["[@]", "[12]", "[3.50]"], ["[@ @]", "[7]", "[9%]"]),
        (&script, ["@", "12", "3.50"], ["@ @", "7", "9%"]),
    ] {
        let after = |edited: DocumentTree| cells(&edited.with_run_marks(d, None));
        assert_eq!(
            after(d.insert_column_beside(at(), 0, true)),
            [[a, "", b, c], [x, "", y, z]]
        );
        assert_eq!(after(d.delete_column(at(), 0)), [[b, c], [y, z]]);
        let merged = d.try_merge_cells(at(), 0, 1, 0, 2).unwrap();
        let merged = merged.with_run_marks(d, None);
        let both = format!("{b}|{c}");
        assert_eq!(cells(&merged), [vec![a, &both], vec![x, y, z]]);
        let split = merged.try_split_cell(at(), 0, 1).unwrap();
        let split = cells(&split.with_run_marks(&merged, None));
        assert_eq!(split, [[a, &both, ""], [x, y, z]]);
        let key = crate::SortKey {
            column: 1,
            kind: crate::SortKind::Number,
            descending: false,
        };
        let sorted = d.try_sort_rows(&at(), (0, 1), &[key], false).unwrap();
        assert_eq!(after(sorted.unwrap()), [[x, y, z], [a, b, c]]);
    }
}

#[test]
fn sorted_paragraphs_and_copied_headers_keep_their_marks() {
    let was = ["[12]", "[@]", "{(}a{)}", "@", "[3%]"].map(|t| marked(t, RTL));
    let [a, b, c, d, e] = was.clone();
    let was = doc(was.to_vec());
    for now in [
        vec![e.clone(), d.clone(), c.clone(), b.clone(), a.clone()],
        /* Another number of them. */
        vec![e.clone(), marked("", RTL), a.clone(), c.clone()],
    ] {
        let want: Vec<String> = now.iter().map(runs).collect();
        let now = doc(now).with_run_marks(&was, None);
        let got: Vec<String> = (0..want.len() as u32)
            .map(|k| runs(now.nth_paragraph(k).unwrap()))
            .collect();
        assert_eq!(got, want);
    }

    let mut was = doc(vec![Paragraph::default()]);
    was.headers.insert("rId1".into(), vec![Block::Paragraph(a)]);
    let (now, rid) = was.with_copied_part(true, "rId1");
    let now = now.with_run_marks(&was, None);
    let copied = now.headers[&rid][0].as_paragraph().unwrap();
    assert_eq!(runs(copied), "[12]");
}

/// A paragraph with a new direction is marked anew, although one like it has
/// stood beside it all the time.
#[test]
fn text_that_stays_is_compared_with_itself() {
    let (ltr, rtl) = (marked("(a)", LTR), marked("(a)", RTL));
    let was = doc(vec![marked("x", RTL), rtl.clone(), ltr]);
    let now = doc(vec![marked("y", RTL), rtl.clone(), rtl]).with_run_marks(&was, None);
    let text = |k| runs(now.nth_paragraph(k).unwrap());
    assert_eq!([text(1), text(2)], ["(a)", "[(]a[)]"]);
}

/// F9 on a page number, an amount typed over another one.
#[test]
fn a_number_in_the_place_of_another_reads_like_it() {
    for (was, now, want) in [
        ("[3]", "4", "[4]"),
        ("[250]", "31.7", "[31.7]"),
        ("[12] [@]", "4 [@]", "[4] [@]"),
        /* Nobody said anything about these. */
        ("3", "4", "4"),
        ("", "4", "4"),
        /* A letter has a direction of its own. */
        ("[a]", "b", "b"),
    ] {
        let was = doc(vec![marked(was, RTL)]);
        let now = doc(vec![marked(now, RTL)]).with_run_marks(&was, None);
        assert_eq!(first(&now), want);
    }
}
