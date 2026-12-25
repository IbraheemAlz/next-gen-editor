//! Issues #1131 / #1132 — a date or a reference corrected by hand: what the
//! keys do at the ends of its result, what the page shows, the file says and
//! an update makes of it.

use super::*;
use crate::live_field_tests::painted_lines;
use crate::review_record_tests::{A4, caret, check, open, p, save};
use crate::story_tab_tests::apply;
use format_docx::test_fixtures::settings_docx;

const DATE: &str = "DATE \\@ \"dd/MM/yyyy\"";

/// A paragraph with a field in it, as Word writes one.
pub(crate) fn with_field(before: &str, code: &str, stored: &str, after: &str) -> String {
    let run = |content: &str| format!("<w:r>{content}</w:r>");
    let text = |t: &str| run(&format!("<w:t xml:space=\"preserve\">{t}</w:t>"));
    let mark = |kind: &str| run(&format!("<w:fldChar w:fldCharType=\"{kind}\"/>"));
    let code = run(&format!(
        "<w:instrText xml:space=\"preserve\"> {code} </w:instrText>"
    ));
    let parts = [
        text(before),
        mark("begin"),
        code,
        mark("separate"),
        text(stored),
        mark("end"),
        text(after),
    ];
    format!("<w:p>{}</w:p>", parts.concat())
}

pub(crate) fn file(body: &str) -> Vec<u8> {
    settings_docx(body, A4, "", "")
}

/// `Riyadh, 01/05/2026 is it.`, on 24 December 2026.
pub(crate) fn dated() -> Vec<u8> {
    file(&with_field("Riyadh, ", DATE, "01/05/2026", " is it."))
}

pub(crate) fn today() -> Command {
    Command::SetRenderDate {
        year: 2026,
        month: 12,
        day: 24,
        hour: Some(9),
        minute: Some(5),
        second: Some(7),
        utc_offset: None,
    }
}

fn tomorrow() -> Command {
    let Command::SetRenderDate { year, month, .. } = today() else {
        unreachable!();
    };
    Command::SetRenderDate {
        year,
        month,
        day: 25,
        hour: None,
        minute: None,
        second: None,
        utc_offset: None,
    }
}

pub(crate) fn opened(source: &[u8]) -> Engine {
    let mut e = open(source);
    apply(&mut e, today());
    e
}

#[track_caller]
pub(crate) fn ok(e: &mut Engine, cmd: Command) {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

/// Keys: `<` Backspace, `>` Delete, `{` Left, `}` Right, all else is typed.
#[track_caller]
pub(crate) fn keys(e: &mut Engine, keys: &str) {
    for key in keys.chars() {
        let step = |direction| Command::MoveCaret {
            direction,
            extend: false,
        };
        let erase = |forward| Command::DeleteAtCaret {
            forward,
            by_word: false,
        };
        ok(
            e,
            match key {
                '<' => erase(false),
                '>' => erase(true),
                '{' => step(MoveDirection::Left),
                '}' => step(MoveDirection::Right),
                text => Command::InsertText {
                    at: None,
                    text: text.into(),
                },
            },
        );
    }
}

fn select(e: &mut Engine, from: u32, to: u32) {
    let (start, end) = (bpos_top(0, from), bpos_top(0, to));
    let range = BridgeLogicalRange {
        start,
        end: end.clone(),
    };
    ok(e, Command::SetSelection { range, caret: end });
}

/// The first paragraph, every result in brackets.
pub(crate) fn marked(p: &engine::Paragraph) -> String {
    let mut text = p.text.clone();
    let fields = p.fields.iter().filter(|f| f.is_local());
    let mut ends: Vec<(u32, char)> = fields
        .flat_map(|f| [(f.start, '['), (f.end, ']')])
        .collect();
    ends.sort_by_key(|&(at, c)| (at, c == '['));
    for (at, c) in ends.into_iter().rev() {
        text.insert(at as usize, c);
    }
    text
}

fn stored(e: &Engine) -> String {
    marked(e.undo.stored().nth_paragraph(0).expect("it"))
}

pub(crate) fn page(e: &Engine) -> String {
    let doc = e.undo.current();
    let (pages, _, paths, _) = e.build_pages(1.0, false, None).expect("layout");
    let source = doc.paragraph_at_path(&paths[0][0]).expect("it");
    let block = pages[0].blocks[0].as_paragraph().expect("text");
    painted_lines(block, source).concat()
}

/// The first paragraph of the saved file, read again.
pub(crate) fn saved(e: &mut Engine) -> String {
    let again = format_docx::read_docx(&save(e)).expect("a document");
    marked(again.document.nth_paragraph(0).expect("it"))
}

/// The issue: the first number of a date taken out and typed anew. The page,
/// the file and the file opened again show what was typed; an update shows
/// today's date.
#[test]
fn the_first_number_of_a_date_corrected_by_hand() {
    let mut e = opened(&dated());
    assert_eq!(page(&e), "Riyadh, 24/12/2026 is it.", "by itself: today");
    assert_eq!(saved(&mut e), "Riyadh, [24/12/2026] is it.");

    caret(&mut e, 0, 10);
    keys(&mut e, "<<23");
    assert_eq!(stored(&e), "Riyadh, [23/12/2026] is it.");
    assert_eq!(page(&e), "Riyadh, 23/12/2026 is it.");
    assert_eq!(saved(&mut e), "Riyadh, [23/12/2026] is it.");

    ok(&mut e, Command::UpdateFields);
    assert_eq!(stored(&e), "Riyadh, [24/12/2026] is it.");
    assert_eq!(page(&e), "Riyadh, 24/12/2026 is it.");
    let steps = e.undo.revision();
    ok(&mut e, Command::UpdateFields);
    assert_eq!(e.undo.revision(), steps, "up to date");
    ok(&mut e, Command::Undo);
    assert_eq!(page(&e), "Riyadh, 23/12/2026 is it.");
}

/// Opened again, a date says today's date by itself.
#[test]
fn a_file_opened_again_shows_the_day_it_is() {
    let mut e = opened(&dated());
    caret(&mut e, 0, 10);
    keys(&mut e, "<<23");
    let mut again = opened(&save(&mut e));
    assert_eq!(page(&again), "Riyadh, 24/12/2026 is it.");
    assert_eq!(saved(&mut again), "Riyadh, [24/12/2026] is it.");
}

#[test]
fn a_correction_at_either_end_belongs_to_the_date() {
    let after = |at: u32, typed: &str| {
        let mut e = opened(&dated());
        caret(&mut e, 0, at);
        keys(&mut e, typed);
        assert_eq!(saved(&mut e), stored(&e), "{at} {typed}");
        let text = stored(&e).replace(['[', ']'], "");
        assert_eq!(page(&e), text, "{at} {typed}");
        stored(&e)
    };
    /* In front: Backspace to the start of it, Delete at its start. */
    assert_eq!(after(9, "<3"), "Riyadh, [34/12/2026] is it.");
    assert_eq!(after(10, "<<>7."), "Riyadh, [7.12/2026] is it.");
    /* At the end: Delete to its end, then Backspaces that go on in it. */
    assert_eq!(after(17, ">7"), "Riyadh, [24/12/2027] is it.");
    assert_eq!(after(16, ">>30"), "Riyadh, [24/12/2030] is it.");
    assert_eq!(after(17, "><<<1999"), "Riyadh, [24/12/1999] is it.");
    assert_eq!(after(17, ">7<8"), "Riyadh, [24/12/2028] is it.");
    /* Behind a space the sentence goes on. */
    assert_eq!(
        after(17, ">7 at last"),
        "Riyadh, [24/12/2027] at last is it."
    );
    /* In the middle. */
    assert_eq!(after(13, "<<11"), "Riyadh, [24/11/2026] is it.");
    /* All of it gone: it is text that is typed there. */
    assert_eq!(after(17, "><<<<<<<<<x"), "Riyadh, x is it.");
}

/// Beside the field nothing changes: text typed there is the document's, and
/// the first Backspace selects the field.
#[test]
fn beside_the_date_text_stays_beside_it() {
    let after = |at: u32, typed: &str| {
        let mut e = opened(&dated());
        caret(&mut e, 0, at);
        keys(&mut e, typed);
        stored(&e)
    };
    assert_eq!(after(8, "on "), "Riyadh, on [01/05/2026] is it.");
    assert_eq!(after(18, "th"), "Riyadh, [01/05/2026]th is it.");
    assert_eq!(after(18, "<x"), "Riyadh, x is it.", "selected, typed over");
    /* A step away and back: beside it. */
    assert_eq!(after(10, "<<{}x"), "Riyadh, x[/12/2026] is it.");
    assert_eq!(after(17, ">}{x"), "Riyadh, [24/12/202]x is it.");
    assert_eq!(after(17, ">}{<<x"), "Riyadh, x is it.");
}

/// A part of the result typed over, in one go as a paste and a composition
/// put it in, too.
#[test]
fn typing_over_a_part_of_the_date_corrects_it() {
    let over = |from: u32, to: u32, put: &dyn Fn(&mut Engine)| {
        let mut e = opened(&dated());
        select(&mut e, from, to);
        put(&mut e);
        assert_eq!(saved(&mut e), stored(&e), "{from}..{to}");
        stored(&e)
    };
    let typed = |e: &mut Engine| keys(e, "30");
    assert_eq!(over(11, 13, &typed), "Riyadh, [24/30/2026] is it.");
    assert_eq!(over(8, 18, &typed), "Riyadh, 30 is it.", "all of it");
    /* A selection from beside a field takes the field as one. */
    assert_eq!(over(8, 10, &typed), "Riyadh, 30 is it.");
    assert_eq!(over(6, 10, &typed), "Riyadh30 is it.");

    let pasted = |e: &mut Engine| {
        let text = "30".to_string();
        ok(e, Command::PastePlain { text });
    };
    assert_eq!(over(11, 13, &pasted), "Riyadh, [24/30/2026] is it.");
    let composed = |e: &mut Engine| {
        ok(e, Command::BeginComposition { at: None });
        for text in ["3", "30"] {
            let text = text.to_string();
            let update = Command::UpdateComposition {
                text,
                target_range: None,
            };
            ok(e, update);
        }
        ok(e, Command::EndComposition { commit: true });
    };
    assert_eq!(over(11, 13, &composed), "Riyadh, [24/30/2026] is it.");
    let erased_and_composed = |e: &mut Engine| {
        keys(e, "<<");
        composed(e);
    };
    let e = over(10, 10, &erased_and_composed);
    assert_eq!(e, "Riyadh, [30/12/2026] is it.");
}

/// Backspace and the letter typed after it are undone each by itself, and the
/// caret is in the result again.
#[test]
fn undo_takes_the_correction_back() {
    let mut e = opened(&dated());
    caret(&mut e, 0, 10);
    keys(&mut e, "<<23");
    ok(&mut e, Command::Undo);
    assert_eq!(stored(&e), "Riyadh, [/12/2026] is it.");
    while e.undo.can_undo() {
        ok(&mut e, Command::Undo);
    }
    assert_eq!(stored(&e), "Riyadh, [24/12/2026] is it.");
    ok(&mut e, tomorrow());
    assert_eq!(page(&e), "Riyadh, 25/12/2026 is it.", "by itself again");
}

/// In review mode a correction is a change: Reject brings the date back,
/// Accept leaves what was typed.
#[test]
fn in_review_mode_a_correction_is_taken_back_exactly() {
    /* Without a clock a date keeps what the file says. */
    let steps: [(u32, u32, &str); 5] = [
        (10, 10, "<"),
        (17, 17, ">"),
        (11, 13, "3"),
        (13, 13, "1"),
        (13, 13, "<"),
    ];
    for (from, to, key) in steps {
        check(&dated(), &|e| {
            select(e, from, to);
            keys(e, key);
        });
    }
    let as_it_was = save(&mut open(&dated()));
    for (at, typed) in [(10, "<<23"), (17, ">7"), (17, ">><19"), (13, "<<12")] {
        let mut e = open(&dated());
        crate::review_record_tests::track(&mut e, true);
        caret(&mut e, 0, at);
        keys(&mut e, typed);
        let shown = stored(&e);
        let mut again = open(&save(&mut e));
        assert_eq!(stored(&again), shown, "{typed}");
        for e in [&mut e, &mut again] {
            ok(e, Command::RejectAllRevisions);
            assert_eq!(stored(e), "Riyadh, [01/05/2026] is it.", "{typed}");
        }
        crate::review_record_tests::track(&mut e, false);
        assert_eq!(save(&mut e), as_it_was, "{typed}");
    }
}

/// Issue #1131 — a letter typed into a date in review mode, saved, opened and
/// rejected: the date is there.
#[test]
fn a_letter_in_a_date_saved_and_rejected() {
    let mut e = opened(&dated());
    crate::review_record_tests::track(&mut e, true);
    caret(&mut e, 0, 12);
    keys(&mut e, "x");
    assert_eq!(page(&e), "Riyadh, 24/1x2/2026 is it.", "the change is seen");
    assert_eq!(saved(&mut e), "Riyadh, [24/1x2/2026] is it.");
    let mut again = opened(&save(&mut e));
    ok(&mut again, Command::RejectAllRevisions);
    assert_eq!(stored(&again), "Riyadh, [24/12/2026] is it.");
    ok(&mut again, tomorrow());
    assert_eq!(page(&again), "Riyadh, 25/12/2026 is it.");
}

/// Accepted, the correction is one by hand: it stays until F9.
#[test]
fn a_correction_that_is_accepted_stays_as_typed() {
    let mut e = opened(&dated());
    crate::review_record_tests::track(&mut e, true);
    caret(&mut e, 0, 10);
    keys(&mut e, "<<23");
    ok(&mut e, Command::AcceptAllRevisions);
    assert_eq!(stored(&e), "Riyadh, [23/12/2026] is it.");
    assert_eq!(page(&e), "Riyadh, 23/12/2026 is it.");
    assert_eq!(saved(&mut e), "Riyadh, [23/12/2026] is it.");
    ok(&mut e, Command::UpdateFields);
    assert_eq!(page(&e), "Riyadh, 24/12/2026 is it.");
}

/// A reference and a page number: the reference is kept as it was typed until
/// F9, the number of a page is the page's.
#[test]
fn a_reference_and_a_page_number() {
    let mut e = opened(&file(&with_field("See ", "AUTHOR", "Someone", ".")));
    caret(&mut e, 0, 5);
    keys(&mut e, "<s");
    assert_eq!(stored(&e), "See [someone].");
    assert_eq!(saved(&mut e), "See [someone].");

    let mut e = opened(&file(&with_field("Page ", "PAGE", "17", ".")));
    caret(&mut e, 0, 6);
    keys(&mut e, "<4");
    assert_eq!(stored(&e), "Page [47].");
    assert_eq!(page(&e), "Page 1.");
    assert_eq!(saved(&mut e), "Page [1].");
}

/// Issue #1440 — the same in review mode: the change stays in the file, and
/// the page says its own number. F9 has nothing to do there.
#[test]
fn a_page_number_changed_in_review_mode_is_the_pages() {
    let mut e = opened(&file(&with_field("Page ", "PAGE", "17", ".")));
    crate::review_record_tests::track(&mut e, true);
    caret(&mut e, 0, 6);
    keys(&mut e, "<4");
    let changed = stored(&e);
    assert_ne!(changed, "Page [17].", "the change is recorded");
    assert_eq!(page(&e), "Page 1.");
    assert_eq!(saved(&mut e), changed, "the file keeps the change");
    let steps = e.undo.current_step();
    ok(&mut e, Command::UpdateFields);
    assert_eq!(stored(&e), changed);
    assert_eq!(e.undo.current_step(), steps, "no step to undo");
}

/// Issue #1440 — a number Word brought up to date while changes were recorded:
/// the old one deleted, the new one inserted, both inside the field.
#[test]
fn a_page_number_read_with_a_change_in_it_is_the_pages() {
    let by = "w:id=\"7\" w:author=\"A\" w:date=\"2026-01-01T00:00:00Z\"";
    let recorded = format!(
        "<w:del {by}><w:r><w:delText>2</w:delText></w:r></w:del>\
         <w:ins {by}><w:r><w:t>3</w:t></w:r></w:ins>"
    );
    let plain = with_field("Page ", "PAGE", "17", ".");
    let result = "<w:r><w:t xml:space=\"preserve\">17</w:t></w:r>";
    assert!(plain.contains(result), "{plain}");
    let mut e = opened(&file(&plain.replace(result, &recorded)));
    assert_eq!(stored(&e), "Page [23].", "both are in the document");
    assert_eq!(page(&e), "Page 1.");
    assert_eq!(saved(&mut e), "Page [23].", "and in the file");
}

/// The keys of a header do what they do in the body.
#[test]
fn a_date_in_a_header_is_corrected_the_same_way() {
    let mut e = opened(&file(&p("Body")));
    ok(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    keys(&mut e, "Riyadh, ");
    let kind = bridge::FieldKind::Date;
    ok(&mut e, Command::InsertField { at: None, kind });
    let story = |e: &Engine| e.with_selection_doc(|d| marked(d.nth_paragraph(0).expect("it")));
    assert_eq!(story(&e), "Riyadh, [12/24/2026]");
    caret(&mut e, 0, 10);
    keys(&mut e, "<<23");
    assert_eq!(story(&e), "Riyadh, [23/24/2026]");
    caret(&mut e, 0, 17);
    keys(&mut e, "><30");
    assert_eq!(story(&e), "Riyadh, [23/24/2030]");
    let again = format_docx::read_docx(&save(&mut e)).expect("a document");
    let header = again.document.headers.values().next().expect("a header");
    let header = header[0].as_paragraph().expect("text");
    assert_eq!(marked(header), "Riyadh, [23/24/2030]");
}

/// A crash in the middle of a correction: the replayed keys go where the live
/// ones did, behind a snapshot.
#[cfg(feature = "fuzz-native")]
#[test]
fn a_replayed_correction_is_the_live_one() {
    let journal = |typed: &str| -> Vec<Command> {
        let text = |c: char| Command::InsertText {
            at: None,
            text: c.into(),
        };
        typed.chars().map(text).collect()
    };
    let mut live = opened(&dated());
    caret(&mut live, 0, 10);
    keys(&mut live, "<<");
    let snapshot = live.snapshot_bytes().expect("a snapshot");
    keys(&mut live, "23");
    assert_eq!(stored(&live), "Riyadh, [23/12/2026] is it.");

    let mut back = Engine::new_headless(DocumentTree::from_text("other"));
    let recover = Command::Recover {
        snapshot,
        log_tail: journal("23"),
        renderer_downgrade: None,
        package: None,
    };
    let evt = back.apply_sync(recover);
    assert!(matches!(evt, Event::Recovered { .. }), "{evt:?}");
    assert_eq!(stored(&back), stored(&live));
}

/// Issue #1350 — the date the page shows is longer or shorter than the one the
/// file says, and stands in another language: what is corrected is what is
/// seen, and what stands behind it keeps its place.
#[test]
fn what_one_corrects_is_what_one_sees() {
    const LONG: &str = "DATE \\@ \"d MMMM yyyy\"";
    let dated = |code: &str, stored: &str| file(&with_field("On ", code, stored, " it is."));
    let mut e = opened(&dated(LONG, "1 May 2026"));
    assert_eq!(page(&e), "On 24 December 2026 it is.");
    caret(&mut e, 0, 5);
    keys(&mut e, "<<23");
    assert_eq!(page(&e), "On 23 December 2026 it is.");
    assert_eq!(saved(&mut e), "On [23 December 2026] it is.");
    assert_eq!(e.selection.as_ref().map(|s| s.caret.offset), Some(5));
    /* The two numbers, then the two keys that made room for them. */
    for day in ["", "24"] {
        ok(&mut e, Command::Undo);
        assert_eq!(page(&e), format!("On {day} December 2026 it is."));
    }

    /* From the text behind the date back into it: both ends are moved. */
    let mut e = opened(&dated(LONG, "30 September 2026"));
    assert_eq!(page(&e), "On 24 December 2026 it is.");
    caret(&mut e, 0, 5);
    ok(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(stored(&e), "On 24");
    let next = |e: &Engine| e.undo.stored().nth_paragraph(1).map(|p| p.text.clone());
    assert_eq!(next(&e).as_deref(), Some(" December 2026 it is."));
}

/// The document gets the shown text when the date is edited, not before: an
/// arrow or a key beside it leaves the stored one.
#[test]
fn the_stored_date_stays_until_the_date_is_edited() {
    let mut e = opened(&dated());
    let steps = e.undo.revision();
    caret(&mut e, 0, 10);
    keys(&mut e, "{{}}");
    assert_eq!(e.undo.revision(), steps);
    assert!(!e.edit_read_clock());
    keys(&mut e, "<");
    assert!(e.edit_read_clock(), "the journal names the clock");
    keys(&mut e, "<23");
    assert!(!e.edit_read_clock(), "only the first edit reads it");
    /* One step for each key, as anywhere. */
    let mut undone = 0;
    while e.undo.can_undo() {
        ok(&mut e, Command::Undo);
        undone += 1;
    }
    assert_eq!(undone, 2, "the deletions and the letters");
}

/// Nor when it is not edited: a key a document that is only read refuses.
#[test]
fn a_refused_key_leaves_the_stored_date() {
    let guard = "<w:documentProtection w:edit=\"readOnly\" w:enforcement=\"1\"/>";
    let body = with_field("On ", "DATE \\@ \"d MMMM yyyy\"", "1 May 2026", " it is.");
    let mut e = opened(&settings_docx(&body, A4, guard, ""));
    select(&mut e, 5, 16);
    let was = (stored(&e), e.selection.clone());
    let text = "7".to_string();
    let evt = apply(&mut e, Command::InsertText { at: None, text });
    let kind = Some(bridge::ErrorKind::Protected);
    assert!(
        matches!(&evt, Event::Error { kind: k, .. } if *k == kind),
        "{evt:?}"
    );
    assert_eq!((stored(&e), e.selection.clone()), was);
    assert!(!e.edit_read_clock());
}

/// The same in a header and in a footnote.
#[test]
fn a_date_of_an_earlier_day_in_a_header_and_in_a_note() {
    let date = |e: &mut Engine| {
        ok(
            e,
            Command::SetRenderDate {
                year: 2026,
                month: 5,
                day: 1,
                hour: None,
                minute: None,
                second: None,
                utc_offset: None,
            },
        );
        let kind = bridge::FieldKind::Date;
        ok(e, Command::InsertField { at: None, kind });
        ok(e, today());
    };
    let story = |e: &Engine| e.with_selection_doc(|d| marked(d.nth_paragraph(0).expect("it")));
    let mut e = opened(&file(&p("Body")));
    ok(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    date(&mut e);
    assert_eq!(story(&e), "[5/1/2026]");
    caret(&mut e, 0, 5);
    keys(&mut e, "<<23");
    assert_eq!(story(&e), "[12/23/2026]");

    let mut e = opened(&file(&p("Body")));
    caret(&mut e, 0, 4);
    ok(&mut e, Command::InsertFootnote { at: None });
    keys(&mut e, "a");
    date(&mut e);
    let before = story(&e);
    let at = before.find('[').expect("a field") as u32;
    caret(&mut e, 0, at + 5);
    keys(&mut e, "<<23");
    assert_eq!(story(&e), before.replace("[5/1/2026]", "[12/23/2026]"));
}

/// A crash behind the first edit of a date: its row in the journal comes with
/// the clock it read, and the replay writes the same date.
#[cfg(feature = "fuzz-native")]
#[test]
fn a_replay_of_the_first_correction_reads_the_same_clock() {
    let mut live = opened(&dated());
    caret(&mut live, 0, 10);
    let snapshot = live.snapshot_bytes().expect("a snapshot");
    keys(&mut live, "<<23");
    let erase = || Command::DeleteAtCaret {
        forward: false,
        by_word: false,
    };
    let text = |text: &str| Command::InsertText {
        at: None,
        text: text.into(),
    };
    let mut back = Engine::new_headless(DocumentTree::from_text("other"));
    let recover = Command::Recover {
        snapshot,
        log_tail: vec![today(), erase(), erase(), text("2"), text("3")],
        renderer_downgrade: None,
        package: None,
    };
    let evt = back.apply_sync(recover);
    assert!(matches!(evt, Event::Recovered { .. }), "{evt:?}");
    assert_eq!(stored(&back), stored(&live));
    assert_eq!(stored(&back), "Riyadh, [23/12/2026] is it.");
}
