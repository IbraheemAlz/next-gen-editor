//! Issue #1088 — content controls that are copied, cut and pasted, through the
//! real dispatcher: what the file says of them then, in the same document and
//! in another one. In what is `drawn` a control around paragraphs begins in
//! front of the `|` of its first one.

use super::split::{control_of, drawn, ids, p, r, rich, shape};
use super::*;
use format_docx::test_fixtures::docx_with_body;

fn open_body(body: &str) -> Engine {
    open_docx(docx_with_body(body))
}

fn select_from(e: &mut Engine, (i, from): (u32, u32), (j, to): (u32, u32)) {
    let (start, end) = (bpos_top(i, from), bpos_top(j, to));
    let range = BridgeLogicalRange {
        start,
        end: end.clone(),
    };
    apply(e, Command::SetSelection { range, caret: end });
}

struct Copied {
    html: String,
    /// `word/document.xml` of the `.docx` flavour.
    docx: String,
}

fn copy(e: &mut Engine) -> Copied {
    let include_docx = Some(true);
    match apply(e, Command::GetSelectionAsClipboard { include_docx }) {
        Event::ClipboardPayload {
            html,
            docx_fragment,
            ..
        } => {
            let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx_fragment)).expect("zip");
            let mut docx = String::new();
            let mut part = zip.by_name("word/document.xml").expect("part");
            std::io::Read::read_to_string(&mut part, &mut docx).expect("utf-8");
            Copied { html, docx }
        }
        other => panic!("{other:?}"),
    }
}

fn cut(e: &mut Engine) -> Copied {
    let copied = copy(e);
    let evt = apply(
        e,
        Command::DeleteRange {
            range: selection(e),
        },
    );
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    copied
}

fn selection(e: &Engine) -> BridgeLogicalRange {
    let sel = e.selection.as_ref().expect("a selection");
    let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
    BridgeLogicalRange { start, end }
}

fn paste(e: &mut Engine, html: &str) {
    let html = html.to_string();
    let evt = apply(
        e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
}

/// Saved, opened and saved again: the same.
fn lasts(e: &mut Engine) -> String {
    let once = saved(e);
    let Event::DocumentSaved { bytes, .. } = apply(e, Command::SaveDocx) else {
        panic!("save");
    };
    assert_eq!(saved(&mut open_docx(bytes)), once);
    once
}

const NAMED: &str = "<w:alias w:val=\"Client &amp; Co\"/><w:tag w:val=\"client\"/>";

/// The control's `<w:sdtPr>` without its id.
fn unnamed(xml: &str, id: &str) -> String {
    let found = sdt(xml, id.parse().expect("a number"));
    let head = &found[..found.find("<w:sdtContent>").expect("content")];
    head.replace(&format!("<w:id w:val=\"{id}\"/>"), "")
}

#[test]
fn a_copied_control_is_a_second_one_and_a_cut_one_is_moved() {
    let line = p(&(r("ab") + &control_of(7, NAMED, &r("cd")) + &r("ef"))) + &p(&r("end"));
    let mut e = open_body(&line);
    let before = saved(&mut e);
    select_from(&mut e, (0, 1), (0, 5));
    let copied = copy(&mut e);
    place(&mut e, 1, 3);
    let depth = e.undo.depth();
    paste(&mut e, &copied.html);
    assert_eq!(e.undo.depth(), depth + 1, "one step");
    assert_eq!(shape(&mut e), "ab<cd>ef|endb<cd>e");
    let xml = lasts(&mut e);
    let two = ids(&xml);
    assert!(two.len() == 2 && two[0] == "7" && two[1] != "7", "{two:?}");
    assert_eq!(unnamed(&xml, two[0]), unnamed(&xml, two[1]));
    apply(&mut e, Command::Undo);
    assert_eq!(saved(&mut e), before);

    /* Every copy has an id of its own, always the same one. */
    for _ in 0..2 {
        place(&mut e, 1, 0);
        paste(&mut e, &copied.html);
    }
    let xml = saved(&mut e);
    let three = ids(&xml);
    let all: std::collections::HashSet<_> = three.iter().collect();
    assert_eq!((three.len(), all.len()), (3, 3), "{three:?}");
    apply(&mut e, Command::Undo);
    apply(&mut e, Command::Undo);

    /* Cut, it is the one that was there. */
    select_from(&mut e, (0, 1), (0, 5));
    let moved = cut(&mut e);
    assert_eq!(shape(&mut e), "af|end");
    place(&mut e, 1, 0);
    paste(&mut e, &moved.html);
    assert_eq!(shape(&mut e), "af|b<cd>eend");
    let xml = lasts(&mut e);
    assert_eq!(ids(&xml), ["7"]);
    /* What is typed in it stays in it. */
    place(&mut e, 1, 2);
    type_text(&mut e, "x");
    assert_eq!(shape(&mut e), "af|b<cxd>eend");
}

/// Issue #1035 — a bookmark over the same text goes along with it.
#[test]
fn a_bookmark_and_the_control_in_it_go_together() {
    let marked = "<w:bookmarkStart w:id=\"1\" w:name=\"Both\"/>".to_owned()
        + &control_of(7, NAMED, &r("cd"))
        + &r("ef")
        + "<w:bookmarkEnd w:id=\"1\"/>";
    let mut e = open_body(&(p(&(r("ab") + &marked + &r("gh"))) + &p(&r("end"))));
    select_from(&mut e, (0, 1), (0, 7));
    let moved = cut(&mut e);
    assert_eq!(e.undo.current().all_bookmarks(), []);
    place(&mut e, 1, 1);
    paste(&mut e, &moved.html);
    assert_eq!(shape(&mut e), "ah|eb<cd>efgnd");
    let there = e.undo.current().all_bookmarks();
    assert_eq!(there.len(), 1, "{there:?}");
    assert_eq!((there[0].1.start.offset, there[0].1.end.offset), (2, 6));
    let xml = lasts(&mut e);
    assert_eq!(ids(&xml), ["7"]);
    let at = |what: &str| xml.find(what).expect("in the file");
    let order = ["w:name=\"Both\"", "<w:sdt>", "</w:sdt>", "<w:bookmarkEnd"].map(at);
    assert!(order.is_sorted(), "{xml}");
}

#[test]
fn a_part_of_a_control_is_its_text() {
    let line = p(&(r("ab") + &rich(7, &r("cde")) + &r("f"))) + &p(&r("end"));
    for (from, to, there) in [
        (3, 4, "endd"),
        (1, 4, "endbcd"),
        (3, 6, "enddef"),
        /* All of its text, and nothing beside it. */
        (2, 5, "endcde"),
        (1, 5, "endb<cde>"),
        (2, 6, "end<cde>f"),
    ] {
        let mut e = open_body(&line);
        select_from(&mut e, (0, from), (0, to));
        let copied = copy(&mut e);
        assert_eq!(copied.docx.contains("<w:sdt>"), there.contains('<'));
        place(&mut e, 1, 3);
        paste(&mut e, &copied.html);
        assert_eq!(shape(&mut e), format!("ab<cde>f|{there}"), "{from}..{to}");
    }
}

#[test]
fn every_kind_of_control_says_the_same_where_it_is_pasted() {
    let mut e = open("");
    let last = CONTROL_TEXTS.len() as u32 - 1;
    let whole = CONTROL_TEXTS[last as usize].len() as u32;
    let source = saved(&mut e);
    select_from(&mut e, (0, 0), (last, whole));
    let copied = copy(&mut e);
    let mut there = open_body(&p(&r("there")));
    place(&mut there, 0, 5);
    paste(&mut there, &copied.html);
    let xml = lasts(&mut there);
    assert_eq!(ids(&xml), ids(&source), "all of them, none twice");
    let text = |xml: &str| drawn(&xml[xml.find("<w:body>").expect("a body")..]);
    /* A sign of a symbol font is copied as the character it shows. */
    let source_text = text(&source).replacen("Wingdings: <>", "Wingdings: <☑>", 1);
    assert_eq!(text(&xml).replacen("there", "", 1), source_text);
    for id in ids(&source) {
        /* What is in other parts of the first file is not there. */
        assert_eq!(names(&xml, id), names(&source, id), "{id}");
        let other = ["<w:dataBinding", "<w:placeholder>"];
        assert!(other.iter().all(|part| !unnamed(&xml, id).contains(part)));
    }
}

/// What the control's properties are, but for those that name another part.
fn names(xml: &str, id: &str) -> Vec<String> {
    let head = unnamed(xml, id);
    let tags = head.split('<').skip(1);
    let names = tags.map(|t| t.split([' ', '/', '>']).next().unwrap_or_default());
    let names =
        names.filter(|n| !matches!(*n, "" | "w:placeholder" | "w:docPart" | "w:dataBinding"));
    names.map(str::to_string).collect()
}

#[test]
fn a_prompt_is_a_prompt_after_the_paste() {
    let prompt = "<w:showingPlcHdr/><w:text/>";
    let line = p(&(r("Name: ") + &control_of(7, prompt, &r("Who?")))) + &p(&r("end"));
    let mut e = open_body(&line);
    /* The prompt is not text: the control is what is copied. */
    select_from(&mut e, (0, 6), (0, 10));
    let copied = copy(&mut e);
    place(&mut e, 1, 3);
    paste(&mut e, &copied.html);
    assert_eq!(shape(&mut e), "Name: <Who?>|end<Who?>");
    assert_eq!(saved(&mut e).matches("<w:showingPlcHdr/>").count(), 2);
    /* A click selects all of it, and what is typed takes its place. */
    place(&mut e, 1, 5);
    assert_eq!(selected(&e), (3, 7));
    type_text(&mut e, "Me");
    assert_eq!(shape(&mut e), "Name: <Who?>|end<Me>");
    /* Emptied, it asks for the same thing again. */
    delete(&mut e, false);
    delete(&mut e, false);
    assert_eq!(shape(&mut e), "Name: <Who?>|end<Who?>");
}

#[test]
fn a_control_around_paragraphs_goes_along_whole() {
    let held = rich(7, &(p(&r("one")) + &p(&r("two"))));
    let body = p(&r("a")) + &held + &p(&r("b")) + &p("") + &p(&r("cd"));
    let mut e = open_body(&body);
    let before = saved(&mut e);
    assert_eq!(shape(&mut e), "a<|one|two>|b||cd");
    select_from(&mut e, (0, 0), (3, 1));
    let copied = copy(&mut e);
    /* Into an empty paragraph, and into a text. */
    place(&mut e, 4, 0);
    paste(&mut e, &copied.html);
    assert_eq!(shape(&mut e), "a<|one|two>|b|a<|one|two>|b|cd");
    let xml = lasts(&mut e);
    assert_eq!(ids(&xml).len(), 2);
    apply(&mut e, Command::Undo);
    place(&mut e, 5, 1);
    paste(&mut e, &copied.html);
    assert_eq!(shape(&mut e), "a<|one|two>|b||ca<|one|two>|bd");
    apply(&mut e, Command::Undo);
    assert_eq!(saved(&mut e), before);

    /* With nothing beside it only its text is copied; a part of it too. */
    select_from(&mut e, (1, 0), (2, 3));
    let copied = copy(&mut e);
    place(&mut e, 4, 0);
    paste(&mut e, &copied.html);
    assert_eq!(shape(&mut e), "a<|one|two>|b|one|two|cd");
    apply(&mut e, Command::Undo);
    select_from(&mut e, (0, 0), (1, 3));
    let copied = copy(&mut e);
    place(&mut e, 4, 0);
    paste(&mut e, &copied.html);
    assert_eq!(shape(&mut e), "a<|one|two>|b|a|one|cd");
}

#[test]
fn a_control_that_begins_or_ends_the_copy_takes_no_text_in() {
    let held = rich(7, &(p(&r("one")) + &p(&r("two"))));
    let mut e = open_body(&(held.clone() + &p(&r("b")) + &p(&r("cd"))));
    select_from(&mut e, (0, 0), (2, 1));
    let copied = copy(&mut e);
    place(&mut e, 3, 1);
    paste(&mut e, &copied.html);
    assert_eq!(shape(&mut e), "<one|two>|b|c<|one|two>|bd");

    let mut e = open_body(&(p(&r("a")) + &held + &p(&r("cd"))));
    select_from(&mut e, (0, 0), (2, 3));
    let copied = copy(&mut e);
    place(&mut e, 3, 1);
    paste(&mut e, &copied.html);
    assert_eq!(shape(&mut e), "a<|one|two>|ca<|one|two>|d");
}

#[test]
fn a_line_that_is_all_control_is_cut_with_it() {
    let body = p(&rich(7, &r("cd"))) + &p(&r("end")) + &p("");
    let mut e = open_body(&body);
    let before = saved(&mut e);
    select_from(&mut e, (0, 0), (1, 0));
    let copied = cut(&mut e);
    assert_eq!(shape(&mut e), "end|");
    paste(&mut e, &copied.html);
    assert_eq!(shape(&mut e), "<cd>|end|");
    apply(&mut e, Command::Undo);
    apply(&mut e, Command::Undo);
    assert_eq!(saved(&mut e), before);
}

#[test]
fn a_cell_brings_its_controls() {
    let cell =
        |c: &str| format!("<w:tc><w:tcPr><w:tcW w:w=\"2000\" w:type=\"dxa\"/></w:tcPr>{c}</w:tc>");
    let row = cell(&p(&(r("ab") + &rich(7, &r("cd"))))) + &cell(&rich(8, &p(&r("ef"))));
    let table = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"4000\" w:type=\"dxa\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"2000\"/><w:gridCol w:w=\"2000\"/></w:tblGrid><w:tr>{row}</w:tr></w:tbl>"
    );
    let mut e = open_body(&(p(&r("a")) + &table + &p(&r("b")) + &p("")));
    assert_eq!(shape(&mut e), "a|ab<cd><|ef>|b|");
    select_from(&mut e, (0, 0), (2, 1));
    let copied = copy(&mut e);
    place(&mut e, 3, 0);
    paste(&mut e, &copied.html);
    assert_eq!(shape(&mut e), "a|ab<cd><|ef>|b|a|ab<cd><|ef>|b");
    let xml = lasts(&mut e);
    let all: std::collections::HashSet<_> = ids(&xml).into_iter().collect();
    assert_eq!(all.len(), 4, "{all:?}");
}

#[test]
fn a_control_of_a_page_that_is_not_ours_is_checked() {
    let line = p(&(r("ab") + &rich(7, &r("cd")) + &r("ef"))) + &p(&r("end"));
    let mut e = open_body(&line);
    select_from(&mut e, (0, 1), (0, 5));
    let html = copy(&mut e).html;
    let at = html.find("data-nge-control=\"").expect("the control") + 18;
    let payload = &html[at..at + html[at..].find('"').expect("its end")];
    let with = |xml: &str| html.replace(payload, &engine::base64::encode(xml.as_bytes()));
    let main = |inside: &str| {
        format!(
            "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
             <w:body><w:p>{inside}</w:p></w:body></w:document>"
        )
    };
    let whole = |pr: &str, content: &str| {
        main(&format!(
            "<w:sdt><w:sdtPr>{pr}</w:sdtPr><w:sdtContent>{content}</w:sdtContent></w:sdt>"
        ))
    };
    let mut pasted = |html: &str| {
        place(&mut e, 1, 3);
        paste(&mut e, html);
        let out = (shape(&mut e), saved(&mut e));
        apply(&mut e, Command::Undo);
        out
    };
    let as_text = "ab<cd>ef|endbcde";
    let as_control = "ab<cd>ef|endb<cd>e";
    for bad in [
        "no xml".to_string(),
        main(""),
        main(&(rich(9, "") + &rich(10, ""))),
        "<!DOCTYPE x>".to_string() + &whole("", ""),
        "<w:sdt/>".to_string(),
    ] {
        assert_eq!(pasted(&with(&bad)).0, as_text, "{bad}");
    }
    let named = "<w:id w:val=\"9\"/>";
    let (shape, xml) = pasted(&with(&whole(named, "")));
    assert_eq!((shape.as_str(), ids(&xml)), (as_control, vec!["7", "9"]));
    /* What the payload says is in it or behind it is not what is pasted. */
    for more in [whole(named, &r("more")), whole(named, "") + "more"] {
        let (shape, xml) = pasted(&with(&more));
        assert!([as_text, as_control].contains(&shape.as_str()), "{shape}");
        assert!(!xml.contains("more"));
    }
    let (shape, xml) = pasted(&with(&whole(
        "<w:id w:val=\"none\"/><w:tag w:val=\"t\"/><w:evil/><w:rPr><w:b/><w:pict/></w:rPr>",
        "",
    )));
    assert_eq!(shape, as_control);
    let two = ids(&xml);
    assert!(two[1].parse::<u32>().is_ok(), "{two:?}");
    assert!(!xml.contains("evil") && xml.contains("<w:tag w:val=\"t\"/>"));
}

#[test]
fn a_reviewed_paste_is_text_and_is_rejected_whole() {
    let line = p(&(r("ab") + &rich(7, &r("cd")) + &r("ef"))) + &p(&r("end"));
    let mut e = open_body(&line);
    let before = saved(&mut e);
    select_from(&mut e, (0, 1), (0, 5));
    let html = copy(&mut e).html;
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    place(&mut e, 1, 3);
    paste(&mut e, &html);
    assert_eq!(shape(&mut e), "ab<cd>ef|endbcde");
    apply(&mut e, Command::RejectAllRevisions);
    assert_eq!(saved(&mut e), before);
}

#[test]
fn a_session_played_back_has_the_ids_it_had() {
    let line = p(&(r("ab") + &rich(7, &r("cd")) + &r("ef"))) + &p(&r("end"));
    let play = || {
        let mut e = open_body(&line);
        select_from(&mut e, (0, 1), (0, 5));
        let html = copy(&mut e).html;
        for _ in 0..3 {
            place(&mut e, 1, 3);
            paste(&mut e, &html);
        }
        saved(&mut e)
    };
    assert_eq!(play(), play());
}
