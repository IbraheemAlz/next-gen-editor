//! Issue #273 — Enter inside a content control, through the real dispatcher:
//! which control the two lines are in, what the file says, and that every way
//! back (Backspace, Undo, Reject All, a restored session) gives the bytes that
//! were there.

use super::*;
use crate::review_record_tests::check;
use format_docx::test_fixtures::docx_with_body;

pub(super) fn r(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

pub(super) fn p(content: &str) -> String {
    format!("<w:p>{content}</w:p>")
}

/// A control of the kind `kind` says (nothing: rich text).
pub(super) fn control_of(id: u32, kind: &str, content: &str) -> String {
    format!(
        "<w:sdt><w:sdtPr><w:id w:val=\"{id}\"/>{kind}</w:sdtPr>\
         <w:sdtContent>{content}</w:sdtContent></w:sdt>"
    )
}

pub(super) fn rich(id: u32, content: &str) -> String {
    control_of(id, "", content)
}

const PLAIN: &str = "<w:text/>";
const PLAIN_LINES: &str = "<w:text w:multiLine=\"1\"/>";
const COMBO: &str = "<w:comboBox><w:listItem w:displayText=\"a\" w:value=\"a\"/></w:comboBox>";
const DATE: &str = "<w:date><w:dateFormat w:val=\"d/M/yyyy\"/></w:date>";

fn enter(e: &mut Engine) -> Event {
    let evt = apply(e, Command::SplitParagraph { at: None });
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    evt
}

/// The body of the saved file: `<` a control begins, `>` ends, `|` between two
/// paragraphs, `~` for a line break.
pub(super) fn shape(e: &mut Engine) -> String {
    let xml = saved(e);
    drawn(&xml[xml.find("<w:body>").expect("a body")..])
}

pub(super) fn drawn(xml: &str) -> String {
    let mut out = String::new();
    let mut rest = xml;
    let mut paragraphs = 0;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.find('>').expect("a tag");
        match &rest[1..end] {
            "w:sdtContent" => out.push('<'),
            "/w:sdtContent" => out.push('>'),
            "w:br/" => out.push('~'),
            t if t == "w:p" || t.starts_with("w:p ") || t == "w:p/" => {
                if paragraphs > 0 {
                    out.push('|');
                }
                paragraphs += 1;
            }
            _ => {}
        }
        rest = &rest[end + 1..];
    }
    out
}

pub(super) fn ids(xml: &str) -> Vec<&str> {
    let after = xml.split("<w:id w:val=\"").skip(1);
    after.filter_map(|s| s.split('"').next()).collect()
}

#[test]
fn enter_in_a_control_that_is_the_line_gives_it_a_second_paragraph() {
    let mut e = open_docx(docx_with_body(
        &(p(&rich(7, &r("one two"))) + &p(&r("end"))),
    ));
    let before = saved(&mut e);
    place(&mut e, 0, 3);
    let c = control(&enter(&mut e));
    assert!(c.block, "the caret is still in it: {c:?}");
    assert_eq!(shape(&mut e), "<one| two>|end");
    assert_eq!(ids(&saved(&mut e)), ["7"]);
    /* A second one, and text in every line. */
    type_text(&mut e, "x");
    enter(&mut e);
    type_text(&mut e, "y");
    assert_eq!(shape(&mut e), "<one|x|y two>|end");

    /* Backspace joins the lines again; one line is a control of the line. */
    delete(&mut e, false);
    delete(&mut e, false);
    delete(&mut e, false);
    delete(&mut e, false);
    assert_eq!(saved(&mut e), before);
    for _ in 0..8 {
        apply(&mut e, Command::Undo);
    }
    assert_eq!(saved(&mut e), before);

    /* At its end too: the new, empty line is in the control. */
    place(&mut e, 0, "one two".len());
    enter(&mut e);
    assert_eq!(shape(&mut e), "<one two|>|end");
    type_text(&mut e, "z");
    assert_eq!(shape(&mut e), "<one two|z>|end");
    /* In front of all of it the empty line is outside. */
    apply(&mut e, Command::Undo);
    apply(&mut e, Command::Undo);
    place(&mut e, 0, 0);
    enter(&mut e);
    assert_eq!(shape(&mut e), "|<one two>|end");
}

#[test]
fn enter_in_a_control_beside_text_makes_two() {
    let line = p(&(r("ab") + &rich(7, &r("cd")) + &r("ef")));
    let mut e = open_docx(docx_with_body(&line));
    let before = saved(&mut e);
    place(&mut e, 0, 3);
    enter(&mut e);
    assert_eq!(shape(&mut e), "ab<c>|<d>ef");
    let xml = saved(&mut e);
    let two = ids(&xml);
    assert!(two.len() == 2 && two[0] == "7" && two[1] != "7", "{two:?}");
    /* The same Enter gives the same id: a session that is played back after a
    crash is the session that was there. */
    let mut again = open_docx(docx_with_body(&line));
    place(&mut again, 0, 3);
    enter(&mut again);
    assert_eq!(saved(&mut again), xml);

    /* The file opens as two controls that hold their text, and what is typed
    in each stays in it. */
    let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
        panic!("save");
    };
    let mut back = open_docx(bytes);
    place(&mut back, 0, 3);
    type_text(&mut back, "x");
    place(&mut back, 1, 1);
    type_text(&mut back, "y");
    assert_eq!(shape(&mut back), "ab<cx>|<dy>ef");

    delete(&mut e, false);
    assert_eq!(saved(&mut e), before);
    apply(&mut e, Command::Undo);
    apply(&mut e, Command::Undo);
    assert_eq!(saved(&mut e), before);
}

/// A control nobody may delete is still one after Enter and Backspace.
#[test]
fn a_control_that_may_not_go_can_be_split_and_joined() {
    let locked = "<w:lock w:val=\"sdtLocked\"/>";
    for line in [
        p(&(r("ab") + &control_of(7, locked, &r("cd")) + &r("ef"))),
        p(&control_of(7, locked, &r("abcd"))),
    ] {
        let mut e = open_docx(docx_with_body(&line));
        let before = saved(&mut e);
        place(&mut e, 0, 3);
        enter(&mut e);
        assert_ne!(saved(&mut e), before);
        let evt = delete(&mut e, false);
        assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
        assert_eq!(saved(&mut e), before);
    }
}

/// A control that holds one line keeps it, in the line and around it.
#[test]
fn enter_in_a_control_of_one_line() {
    for (kind, want) in [
        (PLAIN, "abcd"),
        (COMBO, "abcd"),
        (DATE, "abcd"),
        (PLAIN_LINES, "ab~cd"),
    ] {
        let lines = [
            p(&(r("x") + &control_of(7, kind, &r("abcd")))),
            p(&control_of(7, kind, &r("abcd"))),
            control_of(7, kind, &p(&r("abcd"))),
            format!(
                "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"3000\"/></w:tblGrid>\
                 <w:tr><w:tc><w:tcPr/>{}</w:tc></w:tr></w:tbl>{}",
                control_of(7, kind, &p(&r("abcd"))),
                p("")
            ),
        ];
        for (i, body) in lines.iter().enumerate() {
            let mut e = open_docx(docx_with_body(body));
            let mut at = bpos_top(0, if i == 0 { 3 } else { 2 });
            if i == 3 {
                at.path.steps.extend([
                    BridgePathStep::Cell { row: 0, col: 0 },
                    BridgePathStep::Block { idx: 0 },
                ]);
            }
            let range = BridgeLogicalRange {
                start: at.clone(),
                end: at.clone(),
            };
            apply(&mut e, Command::SetSelection { range, caret: at });
            let step = e.undo.current_step();
            enter(&mut e);
            assert!(
                shape(&mut e).contains(&format!("<{want}>")),
                "{kind} {i}: {}",
                shape(&mut e)
            );
            assert_eq!(e.undo.current_step() == step, want == "abcd", "{kind} {i}");
        }
    }
}

/// Enter over a selected prompt: the prompt goes, the control stays.
#[test]
fn enter_over_a_prompt() {
    let flag = "<w:showingPlcHdr/>";
    let mut e = open_docx(docx_with_body(&p(&control_of(7, flag, &r("Click here")))));
    place(&mut e, 0, 4);
    assert_eq!(selected(&e), (0, 10));
    enter(&mut e);
    assert_eq!(shape(&mut e), "<|>");
    assert!(!saved(&mut e).contains("showingPlcHdr"));
    type_text(&mut e, "x");
    assert_eq!(shape(&mut e), "<|x>");

    /* Beside other text the control goes down with its prompt. */
    let line = r("ab") + &control_of(7, flag, &r("Click here")) + &r("cd");
    let mut e = open_docx(docx_with_body(&p(&line)));
    place(&mut e, 0, 4);
    enter(&mut e);
    assert_eq!(shape(&mut e), "ab|<Click here>cd");
    assert_eq!(selected(&e), (0, 10));
    assert_eq!(ids(&saved(&mut e)), ["7"]);
}

/// Links, tracked changes and fields around a control that is split keep
/// their order.
#[test]
fn a_control_in_other_markup_is_split() {
    let wrap =
        |open: &str, close: &str| p(&(r("ab") + open + &rich(7, &r("cd")) + close + &r("ef")));
    let change = "<w:ins w:id=\"1\" w:author=\"A\" w:date=\"2026-01-01T00:00:00Z\">";
    for (open, close, code) in [
        ("<w:hyperlink w:anchor=\"x\">", "</w:hyperlink>", ""),
        (change, "</w:ins>", ""),
        /* It goes on over both lines, as runs with its code (#1133). */
        (
            "<w:fldSimple w:instr=\" QUOTE x \">",
            "</w:fldSimple>",
            "QUOTE x",
        ),
    ] {
        let mut e = open_docx(docx_with_body(&wrap(open, close)));
        let before = saved(&mut e);
        place(&mut e, 0, 3);
        enter(&mut e);
        let Event::DocumentSaved { notes, .. } = apply(&mut e, Command::SaveDocx) else {
            panic!("save");
        };
        assert!(notes.is_empty(), "{open}: {notes:?}");
        assert_eq!(shape(&mut e), format!("ab{code}<c>|<d>ef"), "{open}");
        apply(&mut e, Command::Undo);
        assert_eq!(saved(&mut e), before);
    }
}

/// What is deleted from one control into the next leaves each its own text.
#[test]
fn a_deletion_over_two_controls() {
    let one = p(&(r("ab") + &rich(7, &r("cd")) + &r("ef")));
    let two = p(&(r("gh") + &rich(8, &r("ij")) + &r("kl")));
    let mut e = open_docx(docx_with_body(&(one + &two)));
    let before = saved(&mut e);
    let caret = bpos_top(1, 3);
    let range = BridgeLogicalRange {
        start: bpos_top(0, 3),
        end: caret.clone(),
    };
    apply(&mut e, Command::SetSelection { range, caret });
    delete(&mut e, false);
    assert_eq!(shape(&mut e), "ab<c><j>kl");
    assert_eq!(ids(&saved(&mut e)), ["7", "8"]);
    apply(&mut e, Command::Undo);
    assert_eq!(saved(&mut e), before);
}

/// Review mode: recorded, and taken back byte for byte, a saved file too.
#[test]
fn a_recorded_enter_in_a_control() {
    let split = |at: usize| {
        move |e: &mut Engine| {
            place(e, 0, at);
            enter(e);
        }
    };
    let beside = p(&(r("ab") + &rich(7, &r("cd")) + &r("ef")));
    let nested = p(&(r("ab") + &rich(7, &(r("cd") + &rich(8, &r("ef")))) + &r("gh")));
    for (line, at) in [
        (&p(&rich(7, &r("one two"))), 0),
        (&beside, 2),
        (&beside, 3),
        (&beside, 4),
        (&nested, 3),
        (&nested, 5),
    ] {
        let source = docx_with_body(&(line.clone() + &p(&r("end"))));
        check(&source, &split(at));
    }
}

/// The same for a control that is all of its line. Its file has it around the
/// two paragraphs and cannot say that it stood in the line: there it stands
/// around the one that is left.
#[test]
fn a_recorded_enter_in_a_control_that_is_the_line() {
    let decide = |e: &mut Engine, accept: bool| {
        let cmd = match accept {
            true => Command::AcceptAllRevisions,
            false => Command::RejectAllRevisions,
        };
        let evt = apply(e, cmd);
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    };
    let alone = p(&rich(7, &r("one two")));
    let nested = p(&rich(7, &(r("one") + &rich(8, &r(" two")))));
    for (line, at, untracked, back) in [
        (&alone, 3, "<one| two>|end", "<one two>|end"),
        (&alone, 7, "<one two|>|end", "<one two>|end"),
        (&nested, 5, "<one< t>|<wo>>|end", "<one< two>>|end"),
    ] {
        let mut e = open_docx(docx_with_body(&(line.clone() + &p(&r("end")))));
        let before = saved(&mut e);
        apply(&mut e, Command::ToggleTrackChanges { enabled: true });
        place(&mut e, 0, at);
        enter(&mut e);
        apply(&mut e, Command::ToggleTrackChanges { enabled: false });
        let Event::DocumentSaved { bytes, notes, .. } = apply(&mut e, Command::SaveDocx) else {
            panic!("save");
        };
        assert!(notes.is_empty(), "{notes:?}");
        decide(&mut e, false);
        assert_eq!(saved(&mut e), before);
        apply(&mut e, Command::Undo);
        decide(&mut e, true);
        assert_eq!(shape(&mut e), untracked);

        let mut again = open_docx(bytes);
        decide(&mut again, false);
        assert_eq!(shape(&mut again), back);
        assert_eq!(ids(&saved(&mut again)), ids(&before));
        apply(&mut again, Command::Undo);
        decide(&mut again, true);
        assert_eq!(shape(&mut again), untracked);
    }
}

/// In a header the same.
#[test]
fn enter_in_a_control_of_a_header() {
    let header = |e: &mut Engine| {
        let Event::DocumentSaved { bytes, .. } = apply(e, Command::SaveDocx) else {
            panic!("save");
        };
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
        let name = |n: &&str| n.starts_with("word/header");
        let part = zip.file_names().find(name).expect("a header").to_owned();
        let mut xml = String::new();
        let mut entry = zip.by_name(&part).expect("part");
        std::io::Read::read_to_string(&mut entry, &mut xml).expect("utf-8");
        drawn(&xml[xml.find("<w:hdr").expect("a root")..])
    };
    for (line, at, want) in [
        (p(&rich(7, &r("one two"))), 3, "<one| two>"),
        (p(&(r("ab") + &rich(7, &r("cd")))), 3, "ab<c>|<d>"),
    ] {
        let read = open_docx(docx_with_body(&line)).undo.current().clone();
        let doc = DocumentTree::from_text("body")
            .with_updated_header_part("ngeHf1", read.blocks.iter().cloned().collect())
            .set_section_hf_default_ref_at(to_engine_pos(bpos_top(0, 0)), true, "ngeHf1");
        let mut e = tests::test_engine_with_doc(doc);
        let area = bridge::HeaderFooterArea::Header;
        let slot = None;
        let evt = apply(
            &mut e,
            Command::EnterHeaderFooter {
                page: 0,
                area,
                slot,
            },
        );
        assert!(e.story_active(), "{evt:?}");
        let before = header(&mut e);
        place(&mut e, 0, at);
        enter(&mut e);
        assert_eq!(header(&mut e), want);
        delete(&mut e, false);
        assert_eq!(header(&mut e), before);
    }
}

/// A session that is played back after a crash has the controls it had.
#[test]
fn a_restored_session_has_the_same_controls() {
    let line = p(&(r("ab") + &rich(7, &r("cd")) + &r("ef")));
    let mut e = open_docx(docx_with_body(&(line + &p(&rich(8, &r("one two"))))));
    let snapshot = e.snapshot_bytes().expect("snapshot");
    let tail = [(0, 3), (2, 3)];
    for (i, at) in tail {
        place(&mut e, i, at);
        enter(&mut e);
    }
    let want = saved(&mut e);
    assert_eq!(shape(&mut e), "ab<c>|<d>ef<|one| two>");
    let split = |(i, at): (usize, usize)| {
        let at = bpos_top(i as u32, at as u32);
        [
            Command::SetSelection {
                range: BridgeLogicalRange {
                    start: at.clone(),
                    end: at.clone(),
                },
                caret: at,
            },
            Command::SplitParagraph { at: None },
        ]
    };
    let mut back = assemble_engine(None, None);
    let evt = apply(
        &mut back,
        Command::Recover {
            snapshot,
            log_tail: tail.into_iter().flat_map(split).collect(),
            renderer_downgrade: None,
            package: None,
        },
    );
    assert!(matches!(evt, Event::Recovered { .. }), "{evt:?}");
    assert_eq!(saved(&mut back), want);
    /* The two are one again when the lines are, in it as well. */
    place(&mut back, 1, 0);
    delete(&mut back, false);
    assert_eq!(shape(&mut back), "ab<cd>ef<|one| two>");
}
