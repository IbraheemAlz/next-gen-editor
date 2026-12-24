//! Issue #1121 — a form filled in with review mode on: a control that a
//! decision empties shows its prompt again, and what is typed over the text
//! in a control stays in the control.

use super::review_look_tests::{check_with, nothing, select};
use super::review_record_tests::{caret, done, open, save, track};
use super::*;
use crate::story_tab_tests::apply;
use format_docx::test_fixtures::{self as fixtures, docx_with_styles};

const PROMPT: &str = "Click or tap here to enter text.";
const STYLES: &str = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
                      <w:name w:val=\"Normal\"/></w:style>\
                      <w:style w:type=\"character\" w:styleId=\"PlaceholderText\">\
                      <w:name w:val=\"Placeholder Text\"/><w:rPr><w:color w:val=\"666666\"/>\
                      </w:rPr></w:style>";

fn run(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

/// `label [content] behind`, the content in a text control.
fn line(id: u32, label: &str, content: &str, behind: &str) -> String {
    let (flag, style) = match content == PROMPT {
        true => (
            "<w:showingPlcHdr/>",
            /* The editor spells the style's colour beside its name. */
            "<w:rPr><w:rStyle w:val=\"PlaceholderText\"/><w:color w:val=\"666666\"/></w:rPr>",
        ),
        false => ("", ""),
    };
    format!(
        "<w:p>{}<w:sdt><w:sdtPr><w:id w:val=\"{id}\"/>{flag}<w:text/></w:sdtPr><w:sdtContent>\
         <w:r>{style}<w:t xml:space=\"preserve\">{content}</w:t></w:r></w:sdtContent></w:sdt>{}</w:p>",
        run(label),
        run(behind)
    )
}

fn form() -> [String; 2] {
    [
        line(11, "Name: ", "John Smith", " (required)"),
        line(12, "City: ", PROMPT, " ."),
    ]
}

fn typed(e: &mut Engine, text: &str) {
    let text = text.to_owned();
    done(apply(e, Command::InsertText { at: None, text }));
}

fn delete(e: &mut Engine) {
    let (forward, by_word) = (true, false);
    done(apply(e, Command::DeleteAtCaret { forward, by_word }));
}

#[track_caller]
fn check(places: ((u32, u32), (u32, u32)), keys: &dyn Fn(&mut Engine)) {
    let form = form();
    check_with(STYLES, &[&form[0], &form[1]], &nothing, places, keys);
}

#[test]
fn a_prompt_comes_back_with_the_decision_that_empties_its_control() {
    /* Typed into the prompt, and rejected. */
    check(((1, 8), (1, 8)), &|e| typed(e, "Riyadh"));
    check(((1, 8), (1, 8)), &|e| {
        typed(e, "Riy");
        typed(e, "adh");
        caret(e, 0, 0);
        typed(e, "x");
    });
    /* All of the text deleted, and accepted. */
    check(((0, 6), (0, 16)), &delete);
}

#[test]
fn text_over_the_text_of_a_control_stays_in_it() {
    let (first, last) = (((0, 6), (0, 10)), ((0, 11), (0, 16)));
    for places in [((0, 6), (0, 16)), first, last, ((0, 7), (0, 12))] {
        check(places, &|e| typed(e, "Ann"));
        check(places, &|e| {
            typed(e, "An");
            typed(e, "n");
        });
    }
}

/// The controls of the document: what each shows, and whether as its prompt.
fn shown(e: &Engine) -> Vec<(String, bool)> {
    let doc = e.undo.stored();
    let mut out = Vec::new();
    for at in doc.story_refs() {
        let tree = doc.story_tree(&at).expect("a story");
        for c in tree.content_controls() {
            let p = tree.paragraph_at_path(&c.start.path).expect("its line");
            let text = &p.text[c.start.offset as usize..c.end.offset as usize];
            out.push((text.to_owned(), c.control.placeholder));
        }
    }
    out
}

/// One step, whatever control the caret is in, in every story; the caret
/// stays at its text.
#[test]
fn every_emptied_control_gets_its_prompt_and_the_caret_stays_where_it_is() {
    let three = format!(
        "<w:p>{}</w:p>",
        [11, 12, 13]
            .map(|id| {
                let line = line(id, "", "old", "");
                let end = line.len() - "</w:p>".len();
                line["<w:p>".len()..end].to_owned()
            })
            .join(&run(" "))
    );
    let source = docx_with_styles(&(three + &line(14, "", "old", "")), STYLES);
    let mut e = open(&source);
    track(&mut e, true);
    for (from, to) in [(0, 3), (4, 7)] {
        let range = BridgeLogicalRange {
            start: bpos_top(0, from),
            end: bpos_top(0, to),
        };
        let caret = range.end.clone();
        done(apply(&mut e, Command::SetSelection { range, caret }));
        delete(&mut e);
    }
    /* The caret behind the first letter of the third. */
    caret(&mut e, 0, 9);
    let recorded = save(&mut e);
    for mut e in [e, open(&recorded)] {
        caret(&mut e, 0, 9);
        let steps = e.undo.depth();
        done(apply(&mut e, Command::AcceptAllRevisions));
        let prompt = (PROMPT.to_owned(), true);
        let old = ("old".to_owned(), false);
        let all = [prompt.clone(), prompt, old.clone(), old];
        assert_eq!(shown(&e), all);
        assert_eq!(e.undo.depth(), steps + 1, "one step");
        let at = e.selection.clone().expect("a caret").caret;
        assert_eq!(at, bpos_top(0, 2 * (PROMPT.len() as u32 + 1) + 1));
        /* What is saved shows its prompts too. */
        assert_eq!(shown(&open(&save(&mut e))), all);
        done(apply(&mut e, Command::Undo));
        done(apply(&mut e, Command::RejectAllRevisions));
        assert!(
            shown(&e)
                .iter()
                .all(|(text, prompt)| text == "old" && !prompt)
        );
    }
}

/// Issue #1309 — text deleted from the start of a control to a place behind
/// it: in the saved file the control holds its own text, struck, and what is
/// struck behind it stands behind it.
#[test]
fn a_deletion_past_the_end_of_a_control_leaves_it_its_size() {
    for to in [17, 20, 27] {
        check(((0, 6), (0, to)), &delete);
        /* From in front of it to behind it. */
        check(((0, 3), (0, to)), &delete);
    }
    /* Three controls with nothing between them. */
    let touching = [11, 12, 13].map(|id| {
        let line = line(id, "", "old", "");
        let end = line.len() - "</w:p>".len();
        line["<w:p>".len()..end].replace(&run(""), "")
    });
    let source = docx_with_styles(&format!("<w:p>{}</w:p>", touching.concat()), STYLES);
    let was = shown(&open(&source));
    assert_eq!(was.len(), 3);
    for deleted in [
        &[(0, 3), (3, 6)][..],
        &[(3, 6), (0, 3)],
        &[(0, 6)],
        &[(3, 8)],
        &[(1, 6)],
    ] {
        let mut e = open(&source);
        track(&mut e, true);
        for &(from, to) in deleted {
            select(&mut e, false, (0, from), (0, to));
            delete(&mut e);
        }
        assert_eq!(shown(&e), was, "{deleted:?}");
        let mut again = open(&save(&mut e));
        assert_eq!(shown(&again), was, "saved, {deleted:?}");
        done(apply(&mut again, Command::RejectAllRevisions));
        assert_eq!(shown(&again), was, "rejected, {deleted:?}");
    }
}

/// A control in a text box, emptied by the file's own change.
#[test]
fn a_control_in_a_text_box_gets_its_prompt_too() {
    let control = line(21, "", "old", "").replace(
        "<w:r><w:t xml:space=\"preserve\">old</w:t></w:r>",
        "<w:del w:id=\"90\" w:author=\"A\" w:date=\"2026-12-24T09:00:00Z\"><w:r>\
         <w:delText>old</w:delText></w:r></w:del>",
    );
    let control = &control["<w:p>".len()..control.len() - "</w:p>".len()];
    let boxed = fixtures::alternate_content_text_box("wps").replace(
        "<w:t>choice story</w:t></w:r>",
        &format!("<w:t>a box </w:t></w:r>{control}"),
    );
    let host = format!("<w:p>{}<w:r>{boxed}</w:r></w:p>", run("Host "));
    let mut e = open(&docx_with_styles(&host, STYLES));
    assert_eq!(shown(&e), [("old".to_owned(), false)]);
    done(apply(&mut e, Command::AcceptAllRevisions));
    assert_eq!(shown(&e), [(PROMPT.to_owned(), true)]);
    assert_eq!(shown(&open(&save(&mut e))), [(PROMPT.to_owned(), true)]);
    done(apply(&mut e, Command::Undo));
    done(apply(&mut e, Command::RejectAllRevisions));
    assert_eq!(shown(&e), [("old".to_owned(), false)]);
}

/// Issue #1432 — a value chosen in a control whose content holds tracked
/// changes is the value, whatever is decided about the old one.
#[test]
fn a_value_chosen_over_tracked_changes_outlives_the_decision() {
    let who = "w:author=\"A\" w:date=\"2026-12-24T09:00:00Z\"";
    let item = |s: &str| format!("<w:listItem w:displayText=\"{s}\" w:value=\"{s}\"/>");
    let body = format!(
        "<w:p>{}<w:sdt><w:sdtPr><w:id w:val=\"31\"/><w:dropDownList>{}{}{}</w:dropDownList>\
         </w:sdtPr><w:sdtContent><w:del w:id=\"90\" {who}><w:r><w:delText>Draft</w:delText></w:r>\
         </w:del><w:ins w:id=\"91\" {who}><w:r><w:t>Final</w:t></w:r></w:ins></w:sdtContent>\
         </w:sdt><w:ins w:id=\"92\" {who}>{}</w:ins></w:p>",
        run("Status: "),
        item("Draft"),
        item("Final"),
        item("Approved"),
        run(" today")
    );
    let chosen = [("Approved".to_owned(), false)];
    for decision in [Command::AcceptAllRevisions, Command::RejectAllRevisions] {
        let mut e = open(&docx_with_styles(&body, STYLES));
        let value = bridge::ControlValue::Item { index: 2 };
        let at = bpos_top(0, 9);
        done(apply(&mut e, Command::SetControlValue { at, value }));
        assert_eq!(shown(&e), chosen);
        done(apply(&mut e, decision));
        assert_eq!(shown(&e), chosen);
        assert_eq!(shown(&open(&save(&mut e))), chosen);
    }
}

/// A control that holds nothing but another control: the inner one shows its
/// prompt, and that is what the outer one holds.
#[test]
fn of_two_controls_emptied_in_each_other_one_shows_a_prompt() {
    let inner = "<w:sdt><w:sdtPr><w:id w:val=\"42\"/><w:text/></w:sdtPr><w:sdtContent>\
                 <w:ins w:id=\"90\" w:author=\"A\" w:date=\"2026-12-24T09:00:00Z\"><w:r>\
                 <w:t>old</w:t></w:r></w:ins></w:sdtContent></w:sdt>";
    let body = format!(
        "<w:p>{}<w:sdt><w:sdtPr><w:id w:val=\"41\"/></w:sdtPr><w:sdtContent>{inner}\
         </w:sdtContent></w:sdt>{}</w:p>",
        run("Name: "),
        run(" .")
    );
    let text = |e: &Engine| {
        let at = engine::BlockPath::top(0);
        let line = e.undo.stored().paragraph_at_path(&at).expect("a line");
        line.text.to_string()
    };
    let mut e = open(&docx_with_styles(&body, STYLES));
    done(apply(&mut e, Command::RejectAllRevisions));
    let line = format!("Name: {PROMPT} .");
    assert_eq!(text(&e), line);
    assert_eq!(shown(&e).iter().filter(|(_, prompt)| *prompt).count(), 1);
    assert_eq!(text(&open(&save(&mut e))), line);
}
