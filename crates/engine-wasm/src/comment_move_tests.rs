//! Issue #1277 — a comment goes with the text it is on: cut and pasted it is
//! the very same one, answers and all; a copy has one of its own; and review
//! mode takes neither away before the change is decided.

use super::review_record_tests::{
    A4, assert_reads_the_same, assert_same_package, check, done, open, p, parts, save, track,
    without_unused_styles,
};
use super::story_tab_tests::apply;
use super::*;
use format_docx::test_fixtures as fixtures;

/// A letter whose words "the big offer" have a comment with an answer, marked
/// as Word marks them, and a table under it.
fn letter() -> Vec<u8> {
    let cell = |text: &str| {
        format!(
            "<w:tc><w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/></w:tcPr>{}</w:tc>",
            p(text)
        )
    };
    let body = format!(
        "{}{}<w:tbl><w:tblPr><w:tblW w:w=\"6000\" w:type=\"dxa\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr>{}{}</w:tr></w:tbl>{}",
        p("We accept the big offer today."),
        p("Second line."),
        cell("in a cell"),
        cell("beside it"),
        p("The end."),
    );
    let mut e = open(&fixtures::settings_docx(&body, A4, "", ""));
    e.review_date = "2026-12-01T10:00:00Z".into();
    done(apply(
        &mut e,
        Command::InsertComment {
            range: Some(range((0, 10), (0, 23))),
            text: "Is that all?".into(),
            author: "Sara".into(),
        },
    ));
    done(apply(
        &mut e,
        Command::ReplyToComment {
            parent_id: 1,
            text: "نعم".into(),
            author: "Omar".into(),
        },
    ));
    save(&mut e)
}

fn range(from: (u32, u32), to: (u32, u32)) -> BridgeLogicalRange {
    BridgeLogicalRange {
        start: bpos_top(from.0, from.1),
        end: bpos_top(to.0, to.1),
    }
}

fn select(e: &mut Engine, range: BridgeLogicalRange) {
    let caret = range.end.clone();
    done(apply(e, Command::SetSelection { range, caret }));
}

/// What a copy keeps for this page: what it hands to others names no comment
/// and says nothing of one.
fn copy(e: &mut Engine) -> String {
    let include_docx = Some(true);
    match apply(e, Command::GetSelectionAsClipboard { include_docx }) {
        Event::ClipboardPayload {
            plain,
            html,
            own_html,
            docx_fragment,
            ..
        } => {
            let parts = parts(&docx_fragment);
            let others = format!("{plain}{html}{}", parts["word/document.xml"]);
            for word in ["omment", "Sara", "Is that"] {
                assert!(!others.contains(word), "{others}");
            }
            let own = own_html.unwrap_or(html);
            assert!(!own.contains("Sara") && !own.contains("Is that"), "{own}");
            own
        }
        other => panic!("{other:?}"),
    }
}

fn cut(e: &mut Engine) -> String {
    let own = copy(e);
    done(apply(
        e,
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
    ));
    own
}

fn paste(e: &mut Engine, at: BridgeLogicalPos, html: &str) {
    let (start, end) = (at.clone(), at);
    select(e, BridgeLogicalRange { start, end });
    done(apply(
        e,
        Command::PasteHtml {
            html: html.into(),
            media: Vec::new(),
        },
    ));
    #[cfg(feature = "fuzz-native")]
    e.check_invariants_for_fuzzing().expect("invariants");
}

/// Every comment: its number, whom it answers, who wrote it, what it says, and
/// the text it is on.
fn comments(e: &Engine) -> Vec<(u32, Option<u32>, String, String)> {
    let doc = e.undo.current();
    let rows = doc.comment_ranges.iter().map(|r| {
        let def = &doc.comment_defs[&r.id];
        let on = doc.text_range(r.start.clone(), r.end.clone());
        (
            r.id,
            def.parent_id,
            format!("{}: {}", def.author, def.paragraphs.join("/")),
            on,
        )
    });
    let mut rows: Vec<_> = rows.collect();
    rows.sort();
    rows
}

fn thread(id: u32, on: &str) -> [(u32, Option<u32>, String, String); 2] {
    [
        (id, None, "Sara: Is that all?".into(), on.into()),
        (id + 1, Some(id), "Omar: نعم".into(), on.into()),
    ]
}

/// The saved file has each comment once, and its marks once each, start, end
/// and reference in this order.
#[track_caller]
fn saved_whole(e: &mut Engine, ids: &[u32]) {
    let parts = parts(&save(e));
    let (body, list) = (&parts["word/document.xml"], &parts["word/comments.xml"]);
    let mut marks = 0;
    for id in ids {
        let place = |mark: &str| {
            let mark = format!("<w:{mark} w:id=\"{id}\"/>");
            assert_eq!(body.matches(&mark).count(), 1, "{mark} in {body}");
            body.find(&mark).expect("it is there")
        };
        let (start, end) = (place("commentRangeStart"), place("commentRangeEnd"));
        assert!(start < end && end < place("commentReference"), "{body}");
        assert_eq!(list.matches(&format!("w:id=\"{id}\"")).count(), 1, "{list}");
        marks += 3;
    }
    assert_eq!(body.matches("<w:comment").count(), marks, "{body}");
    assert_eq!(list.matches("<w:comment ").count(), ids.len(), "{list}");
}

const OFFER: ((u32, u32), (u32, u32)) = ((0, 10), (0, 23));

fn cell(col: u32, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 2 },
                BridgePathStep::Cell { row: 0, col },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset,
    }
}

#[test]
fn text_that_is_cut_and_pasted_takes_its_comment_along() {
    let places = [bpos_top(1, 7), bpos_top(3, 0), cell(1, 7)];
    for (i, at) in places.into_iter().enumerate() {
        let mut e = open(&letter());
        assert_eq!(comments(&e), thread(1, "the big offer"));
        select(&mut e, range(OFFER.0, OFFER.1));
        let own = cut(&mut e);
        assert_eq!(comments(&e), thread(1, ""), "it waits where the text was");
        paste(&mut e, at.clone(), &own);
        assert_eq!(comments(&e), thread(1, "the big offer"), "{i}");
        let there = e.undo.current().comment_ranges[0].start.clone();
        assert_eq!(there, to_engine_pos(at), "{i}");
        saved_whole(&mut e, &[1, 2]);

        done(apply(&mut e, Command::Undo));
        assert_eq!(comments(&e), thread(1, ""), "{i}: the paste is one step");
        done(apply(&mut e, Command::Undo));
        assert_eq!(comments(&e), thread(1, "the big offer"), "{i}");
        saved_whole(&mut e, &[1, 2]);
    }
}

#[test]
fn a_copy_has_a_comment_of_its_own_with_its_answers() {
    for at in [bpos_top(1, 7), cell(0, 3)] {
        let mut e = open(&letter());
        done(apply(
            &mut e,
            Command::ResolveComment {
                id: 1,
                resolved: true,
            },
        ));
        select(&mut e, range((0, 3), (0, 30)));
        let own = copy(&mut e);
        paste(&mut e, at, &own);
        let both = [thread(1, "the big offer"), thread(3, "the big offer")].concat();
        assert_eq!(comments(&e), both);
        let defs = &e.undo.current().comment_defs;
        assert_eq!(defs[&3].date, "2026-12-01T10:00:00Z");
        assert!(defs[&1].resolved && defs[&3].resolved);
        saved_whole(&mut e, &[1, 2, 3, 4]);

        let mut again = open(&save(&mut e));
        assert_eq!(comments(&again), both);
        /* One deleted, the other stays. */
        done(apply(&mut again, Command::DeleteComment { id: 3 }));
        assert_eq!(comments(&again), thread(1, "the big offer"));
        saved_whole(&mut again, &[1, 2]);

        done(apply(&mut e, Command::Undo));
        assert_eq!(comments(&e), thread(1, "the big offer"));
    }
}

/// Cut text can be pasted again and again: the comment is on the first one.
#[test]
fn a_second_paste_is_a_copy_and_so_is_one_of_a_cut_that_was_undone() {
    let mut e = open(&letter());
    select(&mut e, range(OFFER.0, OFFER.1));
    let own = cut(&mut e);
    paste(&mut e, bpos_top(1, 0), &own);
    paste(&mut e, bpos_top(3, 0), &own);
    let both = [thread(1, "the big offer"), thread(3, "the big offer")].concat();
    assert_eq!(comments(&e), both);
    for _ in 0..3 {
        done(apply(&mut e, Command::Undo));
    }
    paste(&mut e, bpos_top(3, 0), &own);
    assert_eq!(comments(&e), both);
    saved_whole(&mut e, &[1, 2, 3, 4]);
}

/// The whole paragraph with its mark, all of the document, a selection that
/// goes over several paragraphs and ends in a table's cell.
#[test]
fn whole_paragraphs_take_it_along_too() {
    let mut e = open(&letter());
    select(&mut e, range((0, 0), (1, 0)));
    let own = cut(&mut e);
    paste(&mut e, bpos_top(2, 0), &own);
    assert_eq!(comments(&e), thread(1, "the big offer"));
    saved_whole(&mut e, &[1, 2]);

    let mut e = open(&letter());
    done(apply(&mut e, Command::SelectAll));
    let own = cut(&mut e);
    paste(&mut e, bpos_top(0, 0), &own);
    assert_eq!(comments(&e), thread(1, "the big offer"));
    saved_whole(&mut e, &[1, 2]);
}

/// [`letter`] with the marks of its comment around `text` in `body`, where a
/// `[` is the start of it, a `]` the end and a `*` the reference.
fn marked_as(body: &str) -> Engine {
    let mut parts = parts(&letter());
    let xml = parts.get_mut("word/document.xml").expect("a body");
    let from = xml.find("<w:body>").expect("a body") + "<w:body>".len();
    let to = xml.rfind("<w:sectPr").expect("a section");
    let one = |mark: &str, id: u32| match mark {
        "commentReference" => format!("<w:r><w:{mark} w:id=\"{id}\"/></w:r>"),
        _ => format!("<w:{mark} w:id=\"{id}\"/>"),
    };
    let both = |mark: &str| [1, 2].map(|id| one(mark, id)).concat();
    let body = body
        .replace('[', &both("commentRangeStart"))
        .replace(']', &both("commentRangeEnd"))
        .replace('*', &both("commentReference"));
    xml.replace_range(from..to, &body);
    let entries = parts.iter();
    let entries = entries.map(|(name, text)| (name.as_str(), text.as_bytes()));
    open(&fixtures::zip_entries(entries.collect()))
}

/// Issue #1401 — a file can have the marks of a comment in front of a table
/// and between its rows and its cells. They go along: one that stays is taken
/// for the mark of the new place, and the comment has no reference there.
#[test]
fn marks_between_blocks_cells_and_rows_go_along() {
    const TEXT: &str = "<w:r><w:t>text</w:t></w:r>";
    let table = |marks: [&str; 10]| {
        let [first, a, between, b, rest, behind, c, under, d, last] = marks;
        let cell = |text: &str| format!("<w:tc><w:tcPr/><w:p>{text}</w:p></w:tc>");
        let (a, b, c, d) = (cell(a), cell(b), cell(c), cell(d));
        format!(
            "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3000\"/>\
             </w:tblGrid>{first}<w:tr>{a}{between}{b}{rest}</w:tr>{behind}<w:tr>{c}{under}{d}\
             </w:tr>{last}</w:tbl>"
        )
    };
    let plain = table([""; 10]);
    let all = &format!("[{TEXT}]*");
    let begun = &format!("[{TEXT}*");
    let ended = &format!("{TEXT}]*");
    let (line, end) = (|text: &str| format!("<w:p>{text}</w:p>"), p("The end."));
    let in_table = |marks| format!("{}{}{end}", line(""), table(marks));
    let first_cell = table(["", ended, "", "", "", "", "", "", "", ""]);
    let top = (bpos_top(0, 0), bpos_top(0, 4));
    let at = |row: u32, col: u32| {
        let place = |offset: u32| {
            let mut at = cell(col, offset);
            at.path.steps[0] = BridgePathStep::Block { idx: 1 };
            at.path.steps[1] = BridgePathStep::Cell { row, col };
            at
        };
        (place(0), place(4))
    };
    let cases = [
        (format!("{}{plain}{end}", line(all)), top.clone()),
        (format!("[{}{plain}{end}", line(ended)), top.clone()),
        (format!("{}]{plain}{end}", line(begun)), top),
        (format!("{}[{first_cell}{end}", line("")), at(0, 0)),
        (
            in_table(["[", ended, "", "", "", "", "", "", "", ""]),
            at(0, 0),
        ),
        (
            in_table(["", "", "[", ended, "", "", "", "", "", ""]),
            at(0, 1),
        ),
        (
            in_table(["", "", "", begun, "]", "", "", "", "", ""]),
            at(0, 1),
        ),
        (
            in_table(["", "", "", "", "", "[", ended, "", "", ""]),
            at(1, 0),
        ),
        (
            in_table(["", "", "", "", "", "", "", "", begun, "]"]),
            at(1, 1),
        ),
    ];
    for (body, (start, end)) in cases {
        let mut e = marked_as(&body);
        assert_eq!(comments(&e), thread(1, "text"), "{body}");
        let before = parts(&save(&mut e));
        let edit = |e: &mut Engine| {
            let (start, end) = (start.clone(), end.clone());
            select(e, BridgeLogicalRange { start, end });
            let own = cut(e);
            paste(e, bpos_top(2, 4), &own);
        };
        let moved = |e: &mut Engine| {
            assert_eq!(comments(e), thread(1, "text"), "{body}");
            let there = e.undo.current().comment_ranges[0].start.clone();
            assert_eq!(there, to_engine_pos(bpos_top(2, 4)), "{body}");
            saved_whole(e, &[1, 2]);
        };
        edit(&mut e);
        moved(&mut e);
        done(apply(&mut e, Command::Undo));
        done(apply(&mut e, Command::Undo));
        assert_eq!(parts(&save(&mut e)), before, "{body}");
        /* In review mode it moves when the change is accepted. */
        track(&mut e, true);
        edit(&mut e);
        done(apply(&mut e, Command::AcceptAllRevisions));
        moved(&mut e);
    }
}

/// Where only some of its text is copied the comment stays with the rest.
#[test]
fn a_part_of_the_text_takes_no_comment() {
    let mut e = open(&letter());
    select(&mut e, range((0, 14), (0, 23)));
    let own = cut(&mut e);
    paste(&mut e, bpos_top(1, 0), &own);
    assert_eq!(comments(&e), thread(1, "the "));
    saved_whole(&mut e, &[1, 2]);
}

/// A name is worth nothing where that comment is not: in another document, in
/// markup that made it up, in a header.
#[test]
fn nothing_but_the_document_itself_says_what_a_comment_is() {
    let mut e = open(&letter());
    select(&mut e, range(OFFER.0, OFFER.1));
    let own = copy(&mut e);
    assert!(own.contains("data-nge-comment=\"start 1 "), "{own}");

    let mut other = open(&fixtures::settings_docx(&p("Another letter"), A4, "", ""));
    done(apply(
        &mut other,
        Command::InsertComment {
            range: Some(range((0, 0), (0, 7))),
            text: "Mine".into(),
            author: "Sara".into(),
        },
    ));
    let before = comments(&other);
    paste(&mut other, bpos_top(0, 14), &own);
    assert_eq!(comments(&other), before);

    let before = comments(&e);
    for name in ["1 0000000000000000", "1", "", "99 1", "-1 zz", "1 1 1 1"] {
        let html = format!(
            "<p><span data-nge-comment=\"start {name}\"></span>made up\
             <span data-nge-comment=\"end {name}\"></span></p>"
        );
        paste(&mut e, bpos_top(3, 0), &html);
        assert_eq!(comments(&e), before, "{name}");
    }
    /* Named a thousand times, it comes once. */
    let html = own.repeat(1000);
    paste(&mut e, bpos_top(3, 0), &html);
    assert_eq!(comments(&e).len(), 4);
    saved_whole(&mut e, &[1, 2, 3, 4]);
}

#[test]
fn in_review_mode_it_is_there_twice_until_the_move_is_decided() {
    let source = letter();
    for to in [bpos_top(1, 7), cell(1, 7)] {
        let edit = |e: &mut Engine| {
            select(e, range(OFFER.0, OFFER.1));
            let own = cut(e);
            paste(e, to.clone(), &own);
        };
        let mut plain = open(&source);
        let before = parts(&save(&mut plain));
        edit(&mut plain);
        let moved = parts(&save(&mut plain));

        let mut e = open(&source);
        track(&mut e, true);
        edit(&mut e);
        track(&mut e, false);
        let recorded = save(&mut e);
        done(apply(&mut e, Command::RejectAllRevisions));
        let rejected = without_unused_styles(parts(&save(&mut e)), &before);
        assert_same_package(&before, &rejected, "rejected");
        done(apply(&mut e, Command::Undo));
        done(apply(&mut e, Command::AcceptAllRevisions));
        assert_same_package(&moved, &parts(&save(&mut e)), "accepted");

        let mut again = open(&recorded);
        done(apply(&mut again, Command::RejectAllRevisions));
        let rejected = parts(&save(&mut again));
        assert_reads_the_same(&before, &rejected, "reopened and rejected");
        saved_whole(&mut again, &[1, 2]);
        done(apply(&mut again, Command::Undo));
        done(apply(&mut again, Command::AcceptAllRevisions));
        let accepted = parts(&save(&mut again));
        assert_reads_the_same(&moved, &accepted, "reopened and accepted");
        saved_whole(&mut again, &[1, 2]);
    }
    let mut e = open(&source);
    track(&mut e, true);
    select(&mut e, range(OFFER.0, OFFER.1));
    let own = cut(&mut e);
    paste(&mut e, bpos_top(1, 7), &own);
    let both = [thread(1, "the big offer"), thread(3, "the big offer")].concat();
    assert_eq!(comments(&e), both);
    saved_whole(&mut e, &[1, 2, 3, 4]);
    done(apply(&mut e, Command::AcceptAllRevisions));
    assert_eq!(comments(&e), thread(1, "the big offer"));
    let there = e.undo.current().comment_ranges[0].start.clone();
    assert_eq!(there, to_engine_pos(bpos_top(1, 7)));
    saved_whole(&mut e, &[1, 2]);
    done(apply(&mut e, Command::Undo));
    done(apply(&mut e, Command::RejectAllRevisions));
    assert_eq!(comments(&e), thread(1, "the big offer"));
    saved_whole(&mut e, &[1, 2]);
}

/// What somebody has just typed in review mode is really gone when it is cut:
/// its comment goes along, like without review mode.
#[test]
fn a_comment_on_ones_own_insertion_moves_with_it() {
    let mut e = open(&fixtures::settings_docx(&p("One. "), A4, "", ""));
    e.review_date = "2026-12-01T10:00:00Z".into();
    track(&mut e, true);
    select(&mut e, range((0, 5), (0, 5)));
    let (at, text) = (None, "Two.".into());
    done(apply(&mut e, Command::InsertText { at, text }));
    done(apply(
        &mut e,
        Command::InsertComment {
            range: Some(range((0, 5), (0, 9))),
            text: "New".into(),
            author: "Sara".into(),
        },
    ));
    select(&mut e, range((0, 5), (0, 9)));
    let own = cut(&mut e);
    paste(&mut e, bpos_top(0, 0), &own);
    let moved = [(1, None, "Sara: New".to_owned(), "Two.".to_owned())];
    assert_eq!(comments(&e), moved);
    saved_whole(&mut e, &[1]);
}

/// Two comments that say the same of different words are two.
#[test]
fn a_decision_joins_no_comments_on_other_words() {
    let mut e = open(&fixtures::settings_docx(&p("one two three"), A4, "", ""));
    e.review_date = "2026-12-01T10:00:00Z".into();
    for (from, to) in [(0, 3), (4, 7)] {
        done(apply(
            &mut e,
            Command::InsertComment {
                range: Some(range((0, from), (0, to))),
                text: "?".into(),
                author: "Sara".into(),
            },
        ));
    }
    track(&mut e, true);
    select(&mut e, range((0, 4), (0, 8)));
    cut(&mut e);
    done(apply(&mut e, Command::AcceptAllRevisions));
    let on: Vec<_> = comments(&e).into_iter().map(|c| (c.0, c.3)).collect();
    assert_eq!(on, [(1, "one".to_owned()), (2, String::new())]);
}

/// An answer that was written meanwhile is not lost with either of the two.
#[test]
fn an_answer_to_one_of_the_two_stays() {
    let mut e = open(&letter());
    track(&mut e, true);
    select(&mut e, range(OFFER.0, OFFER.1));
    let own = cut(&mut e);
    paste(&mut e, bpos_top(1, 7), &own);
    done(apply(
        &mut e,
        Command::ReplyToComment {
            parent_id: 3,
            text: "Later".into(),
            author: "Mona".into(),
        },
    ));
    done(apply(&mut e, Command::AcceptAllRevisions));
    let said: Vec<_> = comments(&e).into_iter().map(|c| c.2).collect();
    assert!(said.contains(&"Mona: Later".to_owned()), "{said:?}");
}

#[test]
fn a_copy_in_review_mode_goes_when_it_is_rejected() {
    check(&letter(), &|e| {
        select(e, range(OFFER.0, OFFER.1));
        let own = copy(e);
        paste(e, bpos_top(1, 7), &own);
    });
}
