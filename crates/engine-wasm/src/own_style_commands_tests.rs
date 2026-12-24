//! Issues #1298 / #1299 — a style made from the selection, and one brought to
//! match it: through the dispatcher, in every story, in the file, in review
//! mode and in a replay after a crash.

use super::*;
use crate::review_record_tests::{Parts, caret, check, done, letter, open, p, parts, save, track};
use crate::story_tab_tests::apply;
use bridge::{ErrorKind, HeaderFooterArea, StyleKind};

const RED: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};

fn select(e: &mut Engine, from: (u32, u32), to: (u32, u32)) {
    let (start, end) = (bpos_top(from.0, from.1), bpos_top(to.0, to.1));
    let range = BridgeLogicalRange {
        start,
        end: end.clone(),
    };
    done(apply(e, Command::SetSelection { range, caret: end }));
}

/// The selection red and 20 pt.
fn paint_red(e: &mut Engine) {
    let attrs = TextAttrsPatch {
        color: Some(RED),
        font_size: Some(20.0),
        ..Default::default()
    };
    done(apply(e, Command::ApplyFormatting { range: None, attrs }));
}

fn new_style(name: &str, kind: StyleKind) -> Command {
    Command::NewStyle {
        name: name.into(),
        kind,
        based_on: None,
        next: None,
    }
}

fn update(style_id: &str) -> Command {
    Command::UpdateStyle {
        style_id: style_id.into(),
    }
}

fn shape(e: &Engine) -> u64 {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    layout::geometry_fingerprint(&pages)
}

/// The names the style menu lists, and what it says of the selection.
fn gallery(e: &mut Engine) -> (Vec<String>, bool) {
    match apply(e, Command::GetStyleGallery) {
        Event::StyleGallery {
            paragraph_styles,
            character_styles,
            part_of_paragraph,
        } => {
            let rows = paragraph_styles.into_iter().chain(character_styles);
            (rows.map(|r| r.name).collect(), part_of_paragraph)
        }
        other => panic!("{other:?}"),
    }
}

fn paragraph(e: &Engine, block: u32) -> engine::Paragraph {
    e.undo
        .current()
        .nth_paragraph(block)
        .expect("a paragraph")
        .clone()
}

fn kind_of(evt: Event) -> Option<ErrorKind> {
    match evt {
        Event::Error { kind, .. } => kind,
        other => panic!("no refusal: {other:?}"),
    }
}

/// The document has no `styles.xml`.
#[test]
fn a_style_made_from_a_paragraph_is_in_the_gallery_and_in_the_file() {
    let mut e = open(&letter());
    select(&mut e, (0, 0), (0, 20));
    paint_red(&mut e);
    let align = Command::SetParagraphAlign {
        range: None,
        align: BridgeAlignment::Center,
    };
    done(apply(&mut e, align));
    let (look, steps) = (shape(&e), e.undo.current_step());
    done(apply(
        &mut e,
        new_style(" Lead text ", StyleKind::Paragraph),
    ));
    let made = paragraph(&e, 0);
    assert_eq!(made.style_id.as_deref(), Some("Leadtext"));
    assert!(made.spans.is_empty());
    assert_eq!(made.direct_overrides, engine::ParaProperties::default());
    assert_eq!(shape(&e), look, "nothing moves");
    let listed = gallery(&mut e).0;
    assert!(listed.contains(&"Lead text".to_owned()), "{listed:?}");

    let saved = save(&mut e);
    let styles = &parts(&saved)["word/styles.xml"];
    let style = "<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Leadtext\">\
                 <w:name w:val=\"Lead text\"/><w:basedOn w:val=\"Normal\"/>\
                 <w:link w:val=\"LeadtextChar\"/><w:uiPriority w:val=\"1\"/><w:qFormat/>";
    assert!(styles.contains(style), "{styles}");
    let mut again = open(&saved);
    assert_eq!(shape(&again), look);
    assert_eq!(gallery(&mut again).0, listed);
    assert_eq!(parts(&save(&mut again)), parts(&saved));

    apply(&mut e, Command::Undo);
    assert_eq!(e.undo.current_step(), steps, "one step");
    assert!(e.undo.current().styles.get("Leadtext").is_none());
    apply(&mut e, Command::Redo);
    assert_eq!(paragraph(&e, 0).style_id.as_deref(), Some("Leadtext"));
}

#[test]
fn a_bare_caret_is_its_word_its_paragraph_and_what_is_typed_there() {
    let mut e = open(&letter());
    /* What is armed for typing is a part of the look. */
    caret(&mut e, 0, 6);
    paint_red(&mut e);
    done(apply(&mut e, new_style("Armed", StyleKind::Paragraph)));
    assert_eq!(paragraph(&e, 0).style_id.as_deref(), Some("Armed"));
    let run = e.undo.current().styles["Armed"].run.clone();
    assert_eq!(
        run.font_size, None,
        "the paragraph has text: it says the look"
    );
    /* The word at the caret takes a character style. */
    caret(&mut e, 0, 6);
    done(apply(&mut e, new_style("Word", StyleKind::Character)));
    let made = paragraph(&e, 0);
    let named = |at: u32| made.style_at(at).char_style;
    assert_eq!(
        [named(3), named(4), named(8), named(9)],
        [None, Some("Word".to_owned()), Some("Word".to_owned()), None]
    );
    assert!(!gallery(&mut e).1, "a caret is no part of a text");
    select(&mut e, (0, 4), (0, 9));
    assert!(gallery(&mut e).1);
    select(&mut e, (0, 0), (0, 20));
    assert!(!gallery(&mut e).1, "all of it");
}

#[test]
fn a_name_no_style_can_have_changes_nothing() {
    let mut e = open(&letter());
    select(&mut e, (1, 0), (1, 4));
    done(apply(&mut e, new_style("Mine", StyleKind::Character)));
    let (steps, before) = (e.undo.current_step(), parts(&save(&mut e)));
    for (name, why) in [
        ("", ErrorKind::StyleNameInvalid),
        ("one, two", ErrorKind::StyleNameInvalid),
        ("MINE", ErrorKind::StyleNameTaken),
        ("heading 2", ErrorKind::StyleNameTaken),
        ("Table Grid", ErrorKind::StyleNameTaken),
    ] {
        for kind in [StyleKind::Paragraph, StyleKind::Character] {
            assert_eq!(
                kind_of(apply(&mut e, new_style(name, kind))),
                Some(why),
                "{name}"
            );
        }
    }
    let unknown = Command::NewStyle {
        name: "Other".into(),
        kind: StyleKind::Paragraph,
        based_on: Some("Nowhere".into()),
        next: None,
    };
    assert_eq!(
        kind_of(apply(&mut e, unknown)),
        Some(ErrorKind::NoSuchTarget)
    );
    assert_eq!(
        kind_of(apply(&mut e, update("Nowhere"))),
        Some(ErrorKind::NoSuchTarget)
    );
    assert_eq!(
        (e.undo.current_step(), parts(&save(&mut e))),
        (steps, before)
    );
}

/// Two hundred styles of a file from Word, a header and a footnote.
fn long_table_of_styles() -> Vec<u8> {
    let mut styles = String::from("<w:latentStyles w:count=\"376\"/>");
    for n in 0..200 {
        styles += &format!(
            "<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"S{n}\">\
             <w:name w:val=\"House {n}\"/><w:rsid w:val=\"00AB{n:04}\"/>\
             <w:pPr><w:spacing w:after=\"{n}\"/></w:pPr></w:style>\n"
        );
    }
    let styled = |id: &str, text: &str| {
        let ppr = format!("<w:pPr><w:pStyle w:val=\"{id}\"/></w:pPr>");
        format!("<w:p>{ppr}<w:r><w:t>{text}</w:t></w:r></w:p>")
    };
    let body = styled("S7", "seven") + &p("plain") + &styled("S7", "seven again");
    format_docx::test_fixtures::package_with_styles(&body, "", &styles)
}

#[test]
fn a_long_table_of_styles_changes_only_where_the_new_one_stands() {
    const STYLES: &str = "word/styles.xml";
    let source = long_table_of_styles();
    let before = parts(&source);
    let mut e = open(&source);
    select(&mut e, (1, 0), (1, 5));
    paint_red(&mut e);
    done(apply(&mut e, new_style("خط أحمر", StyleKind::Paragraph)));
    assert_eq!(paragraph(&e, 1).style_id.as_deref(), Some("Style1"));
    let saved = parts(&save(&mut e));
    let head = before[STYLES].strip_suffix("</w:styles>").expect("the end");
    let added = saved[STYLES].strip_prefix(head).expect("the source stays");
    assert_eq!(
        added.matches("<w:style ").count(),
        4,
        "Normal, the style, its half, its parent"
    );
    /* One of them brought to match: its own bytes, nothing else. */
    let mut e = open(&source);
    select(&mut e, (0, 0), (0, 5));
    paint_red(&mut e);
    done(apply(&mut e, update("S7")));
    let (first, last) = (paragraph(&e, 0), paragraph(&e, 2));
    assert_eq!((first.spans.len(), last.spans.len()), (0, 0));
    let saved = parts(&save(&mut e));
    assert_eq!(saved["word/document.xml"], before["word/document.xml"]);
    let changed = saved[STYLES].split_inclusive("</w:style>");
    let changed: Vec<&str> = changed.filter(|s| !before[STYLES].contains(s)).collect();
    assert_eq!(changed.len(), 1, "{changed:?}");
    let kept = "<w:name w:val=\"House 7\"/><w:rsid w:val=\"00AB0007\"/>";
    assert!(
        changed[0].contains(kept) && changed[0].contains("FF0000"),
        "{changed:?}"
    );
}

#[test]
fn a_style_updated_in_a_header_reaches_the_body() {
    let mut e = open(&long_table_of_styles());
    let area = HeaderFooterArea::Header;
    let enter = Command::EnterHeaderFooter {
        page: 0,
        area,
        slot: None,
    };
    done(apply(&mut e, enter.clone()));
    done(apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "head".into(),
        },
    ));
    select(&mut e, (0, 0), (0, 4));
    paint_red(&mut e);
    e.pending_announcements.clear();
    done(apply(&mut e, new_style("Head", StyleKind::Paragraph)));
    done(apply(&mut e, update("S7")));
    /* Said there as in the body; the same again changes and says nothing. */
    done(apply(&mut e, update("S7")));
    let said: Vec<&str> = (e.pending_announcements.iter())
        .map(|(_, words)| words.as_str())
        .collect();
    let updated = "Style updated to match the selection";
    assert_eq!(said, ["Style Head created", updated]);
    assert!(e.story_active());
    let leave = Command::ExitHeaderFooter;
    done(apply(&mut e, leave));
    let body = paragraph(&e, 0);
    let run = e
        .undo
        .current()
        .resolve_text_style(body.style_id.as_deref(), None);
    assert_eq!(run.color, Some([255, 0, 0, 255]));
    let look = shape(&e);
    let saved = save(&mut e);
    assert_eq!(shape(&open(&saved)), look);
    assert!(gallery(&mut e).0.contains(&"Head".to_owned()));
}

#[test]
fn an_update_is_one_step_and_the_same_again_is_none() {
    let mut e = open(&long_table_of_styles());
    select(&mut e, (0, 0), (0, 5));
    paint_red(&mut e);
    let steps = e.undo.current_step();
    done(apply(&mut e, update("S7")));
    let updated = e.undo.current_step();
    assert_ne!(updated, steps);
    done(apply(&mut e, update("S7")));
    assert_eq!(e.undo.current_step(), updated, "nothing left to change");
    apply(&mut e, Command::Undo);
    assert_eq!(e.undo.current_step(), steps);
    /* A built-in style nobody has used is made so. */
    done(apply(&mut e, update("Heading3")));
    let made = paragraph(&e, 0);
    assert_eq!(made.style_id.as_deref(), Some("Heading3"));
    let style = &e.undo.current().styles["Heading3"];
    assert_eq!(style.run.color, Some([255, 0, 0, 255]));
}

/// The text's change of style is recorded, the definition is not.
#[test]
fn a_new_style_is_recorded_as_a_change_of_the_text() {
    let whole = |e: &mut Engine| select(e, (1, 0), (1, 19));
    check(&letter(), &|e| {
        whole(e);
        done(apply(e, new_style("Own", StyleKind::Paragraph)));
    });
    check(&letter(), &|e| {
        select(e, (1, 0), (1, 4));
        done(apply(e, new_style("Own", StyleKind::Character)));
    });
    check(&letter(), &|e| {
        select(e, (0, 0), (2, 5));
        done(apply(e, new_style("Own", StyleKind::Paragraph)));
    });
}

#[test]
fn an_updated_style_leaves_no_record_where_the_text_was_in_it() {
    let mut e = open(&long_table_of_styles());
    track(&mut e, true);
    select(&mut e, (1, 0), (1, 5));
    done(apply(&mut e, update("S7")));
    let records = e.undo.stored().revision_entries().len();
    assert!(records > 0, "the paragraph has another style now");
    done(apply(&mut e, Command::RejectAllRevisions));
    assert_eq!(paragraph(&e, 1).style_id, None);
}

/// `Command::Recover` replays without layout and without fonts.
#[test]
fn a_replay_makes_the_same_styles() {
    let run = |e: &mut Engine| {
        select(e, (0, 0), (0, 20));
        let attrs = TextAttrsPatch {
            color: Some(RED),
            ..Default::default()
        };
        for cmd in [
            Command::ApplyFormatting { range: None, attrs },
            new_style("Lead", StyleKind::Paragraph),
            Command::SetSelection {
                range: BridgeLogicalRange {
                    start: bpos_top(1, 0),
                    end: bpos_top(1, 4),
                },
                caret: bpos_top(1, 4),
            },
            new_style("Key", StyleKind::Character),
            update("Lead"),
        ] {
            apply(e, cmd);
        }
    };
    let mut e = open(&letter());
    run(&mut e);
    let mut replayed = open(&letter());
    replayed.layout_cfg = None;
    replayed.fonts.clear();
    run(&mut replayed);
    let (a, b) = (e.undo.current(), replayed.undo.current());
    assert_eq!(format!("{:?}", a.blocks), format!("{:?}", b.blocks));
    assert!(*a.styles == *b.styles && *a.char_styles == *b.char_styles);
    assert!(a.styles.contains_key("Lead") && a.char_styles.contains_key("Key"));
}

/// Text whose control locks its content gives nothing into a style, nor does a
/// style made or updated from the text beside it change what it says.
#[test]
fn locked_text_stays_as_it_is() {
    let locked = "<w:sdt><w:sdtPr><w:id w:val=\"7\"/><w:lock w:val=\"contentLocked\"/><w:text/>\
                  </w:sdtPr><w:sdtContent><w:r><w:rPr><w:b/></w:rPr><w:t>fixed</w:t></w:r>\
                  </w:sdtContent></w:sdt>";
    let body = format!("<w:p><w:r><w:t>Name: </w:t></w:r>{locked}</w:p>");
    let source = format_docx::test_fixtures::package_with_styles(&body, "", "");
    let mut e = open(&source);
    select(&mut e, (0, 7), (0, 10));
    let steps = e.undo.current_step();
    let refused = Some(ErrorKind::ControlContentLocked);
    for kind in [StyleKind::Paragraph, StyleKind::Character] {
        assert_eq!(kind_of(apply(&mut e, new_style("Own", kind))), refused);
    }
    assert_eq!(kind_of(apply(&mut e, update("Heading1"))), refused);
    /* A paragraph hands its new style the formatting of all its text. */
    for (from, to) in [(0, 4), (2, 2)] {
        select(&mut e, (0, from), (0, to));
        for cmd in [new_style("Lines", StyleKind::Paragraph), update("Heading1")] {
            assert_eq!(kind_of(apply(&mut e, cmd)), refused, "{from}");
        }
    }
    assert_eq!(e.undo.current_step(), steps);
    /* Words beside it, and the style the paragraph is in already. */
    select(&mut e, (0, 0), (0, 4));
    done(apply(&mut e, new_style("Words", StyleKind::Character)));
    paint_red(&mut e);
    done(apply(&mut e, update("Normal")));
    assert_ne!(e.undo.current_step(), steps);
    let doc = e.undo.current();
    let normal = doc.styles.get("Normal").expect("defined");
    assert_eq!(normal.run.color, Some([255, 0, 0, 255]));
    let document = &parts(&save(&mut e))["word/document.xml"];
    assert!(document.contains(locked), "{document}");
}

/* ---- Issue #1300: a style goes, and what it may be based on ---- */

/// `A` (centred) on `Heading 1`, `B` on `A`, `C` followed by `A`, a paragraph
/// in each, and one whose recorded change says that it was in `A`.
fn family() -> Vec<u8> {
    let style = |id: &str, more: &str| {
        format!(
            "<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"{id}\">\
             <w:name w:val=\"{id}\"/>{more}</w:style>"
        )
    };
    let styles = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
         <w:name w:val=\"Normal\"/></w:style>\
         <w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/>\
         <w:basedOn w:val=\"Normal\"/><w:rPr><w:sz w:val=\"40\"/></w:rPr></w:style>"
        .to_owned()
        + &style(
            "A",
            "<w:basedOn w:val=\"Heading1\"/><w:pPr><w:jc w:val=\"center\"/></w:pPr>",
        )
        + &style("B", "<w:basedOn w:val=\"A\"/>")
        + &style("C", "<w:next w:val=\"A\"/>");
    let named = |ppr: &str| format!("<w:p><w:pPr>{ppr}</w:pPr><w:r><w:t>text</w:t></w:r></w:p>");
    let body: String = ["A", "B", "C"]
        .iter()
        .map(|id| named(&format!("<w:pStyle w:val=\"{id}\"/>")))
        .collect();
    let was = "<w:pPrChange w:id=\"1\" w:author=\"x\" w:date=\"2026-12-24T09:00:00Z\"><w:pPr>\
         <w:pStyle w:val=\"A\"/></w:pPr></w:pPrChange>";
    format_docx::test_fixtures::package_with_styles(&(body + &named(was)), "", &styles)
}

fn delete(style_id: &str) -> Command {
    Command::DeleteStyle {
        style_id: style_id.into(),
    }
}

/// The file without the style `id`, deleted last: no part names it, it opens as
/// it was saved, and Undo gives the parts of `before` back.
#[track_caller]
fn gone_from_the_file(e: &mut Engine, id: &str, before: &Parts) -> Parts {
    let saved = save(e);
    let written = parts(&saved);
    for part in ["word/document.xml", "word/styles.xml"] {
        let named = format!("\"{id}\"");
        assert!(before[part].contains(&named), "{}", before[part]);
        assert!(!written[part].contains(&named), "{}", written[part]);
    }
    let mut again = open(&saved);
    assert_eq!(shape(&again), shape(e));
    assert_eq!(parts(&save(&mut again)), written);

    apply(e, Command::Undo);
    assert_eq!(&parts(&save(e)), before);
    apply(e, Command::Redo);
    assert_eq!(parts(&save(e)), written);
    written
}

#[test]
fn a_deleted_style_is_in_no_part_of_the_file_and_undo_brings_it_back() {
    let mut e = open(&family());
    let before = parts(&save(&mut e));
    let steps = e.undo.current_step();
    assert!(gallery(&mut e).0.contains(&"A".to_owned()));
    done(apply(&mut e, delete("A")));
    let ids: Vec<Option<String>> = (0..4).map(|i| paragraph(&e, i).style_id).collect();
    let ids: Vec<Option<&str>> = ids.iter().map(Option::as_deref).collect();
    assert_eq!(ids, [Some("Heading1"), Some("B"), Some("C"), None]);
    assert!(!gallery(&mut e).0.contains(&"A".to_owned()));

    let written = gone_from_the_file(&mut e, "A", &before);
    for kept in [
        "<w:name w:val=\"B\"/><w:basedOn w:val=\"Heading1\"/>",
        "<w:name w:val=\"C\"/><w:next w:val=\"Heading1\"/>",
    ] {
        assert!(written["word/styles.xml"].contains(kept), "{written:?}");
    }
    apply(&mut e, Command::Undo);
    assert_eq!(e.undo.current_step(), steps, "one step");
    apply(&mut e, Command::Redo);
    let refused = [
        ("Heading1", ErrorKind::InvalidArgument),
        ("A", ErrorKind::NoSuchTarget),
    ];
    for (id, why) in refused {
        assert_eq!(kind_of(apply(&mut e, delete(id))), Some(why), "{id}");
    }
}

/// The same of a style of characters: text in it, and a text and a paragraph
/// mark whose recorded changes say that they were in it.
#[test]
fn a_deleted_character_style_is_in_no_part_of_the_file_either() {
    let style = |id: &str, more: &str| {
        format!(
            "<w:style w:type=\"character\" w:customStyle=\"1\" w:styleId=\"{id}\">\
             <w:name w:val=\"{id}\"/>{more}</w:style>"
        )
    };
    let styles = style("Quiet", "<w:rPr><w:i/></w:rPr>")
        + &style("Loud", "<w:basedOn w:val=\"Quiet\"/><w:rPr><w:b/></w:rPr>");
    let named = |id: &str| format!("<w:rStyle w:val=\"{id}\"/>");
    let was = |change: u32, id: &str| {
        format!(
            "<w:rPrChange w:id=\"{change}\" w:author=\"x\" w:date=\"2026-12-24T09:00:00Z\">\
             <w:rPr>{}<w:noProof/></w:rPr></w:rPrChange>",
            named(id)
        )
    };
    let red = "<w:color w:val=\"FF0000\"/>";
    let run = |rpr: &str| format!("<w:r><w:rPr>{rpr}</w:rPr><w:t>text</w:t></w:r>");
    let body = format!(
        "<w:p>{}</w:p><w:p>{}{}</w:p><w:p><w:pPr><w:rPr>{red}{}</w:rPr></w:pPr></w:p>",
        run(&named("Loud")),
        run(&(red.to_owned() + &was(5, "Loud"))),
        run(&(red.to_owned() + &was(6, "Quiet"))),
        was(7, "Loud"),
    );
    let file = format_docx::test_fixtures::package_with_styles(&body, "", &styles);
    let mut e = open(&file);
    let before = parts(&save(&mut e));
    done(apply(&mut e, delete("Loud")));
    let written = gone_from_the_file(&mut e, "Loud", &before);
    /* The rest of the records is what it was. */
    let document = &written["word/document.xml"];
    for change in [5, 6, 7] {
        assert!(document.contains(&was(change, "Quiet")), "{document}");
    }
    done(apply(&mut e, Command::RejectAllRevisions));
    let text = paragraph(&e, 1);
    let in_quiet = |run: &engine::StyleRun| run.style.char_style.as_deref() == Some("Quiet");
    assert!(text.spans.iter().any(in_quiet), "{text:?}");
    assert!(text.spans.iter().all(in_quiet), "{text:?}");
}

/// Issue #1378 — the bytes that go back into the file as they were read: around
/// a field's result, a run without text, the openers of controls around words, a
/// paragraph, a row and a cell.
#[test]
fn the_bytes_a_file_gets_back_name_a_deleted_style_no_more() {
    let styles = "<w:style w:type=\"character\" w:customStyle=\"1\" w:styleId=\"Quiet\">\
         <w:name w:val=\"Quiet\"/><w:rPr><w:i/></w:rPr></w:style>\
         <w:style w:type=\"character\" w:customStyle=\"1\" w:styleId=\"Loud\">\
         <w:name w:val=\"Loud\"/><w:basedOn w:val=\"Quiet\"/><w:rPr><w:b/></w:rPr></w:style>";
    let look = "<w:rPr><w:rStyle w:val=\"Loud\"/></w:rPr>";
    let run = |inside: &str| format!("<w:r>{look}{inside}</w:r>");
    let mark = |kind: &str| run(&format!("<w:fldChar w:fldCharType=\"{kind}\"/>"));
    let field = mark("begin")
        + &run("<w:instrText xml:space=\"preserve\"> AUTHOR </w:instrText>")
        + &mark("separate")
        + &run("<w:t>x</w:t>")
        + &mark("end");
    let control = |id: u32, inside: &str| {
        format!(
            "<w:sdt><w:sdtPr>{look}<w:id w:val=\"{id}\"/></w:sdtPr>\
             <w:sdtContent>{inside}</w:sdtContent></w:sdt>"
        )
    };
    let words = run("<w:t>word</w:t>");
    let line = format!("<w:p>{words}</w:p>");
    let cell = format!("<w:tc><w:tcPr><w:tcW w:w=\"4000\" w:type=\"dxa\"/></w:tcPr>{line}</w:tc>");
    let row = control(4, &format!("<w:tr>{}</w:tr>", control(3, &cell)));
    let table = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"4000\" w:type=\"dxa\"/></w:tblPr>\
         <w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid>{row}</w:tbl>"
    );
    let body = format!(
        "<w:p>{}</w:p><w:p>{field}</w:p><w:p>{}{words}</w:p>{}{table}<w:p/>",
        control(1, &words),
        run("<w:lastRenderedPageBreak/>"),
        control(2, &line),
    );
    let file = format_docx::test_fixtures::package_with_styles(&body, "", styles);
    let mut e = open(&file);
    let before = parts(&save(&mut e));
    let document = |parts: &Parts| parts["word/document.xml"].clone();
    assert!(
        document(&before).contains(&body),
        "read and written as it is"
    );
    done(apply(&mut e, delete("Loud")));
    let written = gone_from_the_file(&mut e, "Loud", &before);
    let same = document(&before).replace("\"Loud\"", "\"Quiet\"");
    assert_eq!(document(&written), same, "and nothing else is another");

    /* What is typed into the emptied control has the look its opener says. */
    select(&mut e, (0, 0), (0, 4));
    for cmd in [
        Command::DeleteAtCaret {
            forward: true,
            by_word: false,
        },
        Command::InsertText {
            at: None,
            text: "new".into(),
        },
    ] {
        done(apply(&mut e, cmd));
    }
    let typed = paragraph(&e, 0);
    assert!(typed.text.contains("new"), "{typed:?}");
    for run in &typed.spans {
        assert_eq!(run.style.char_style.as_deref(), Some("Quiet"), "{typed:?}");
    }
}

/// Issue #1377 — a list of the styles is asked for again when this number moves.
#[test]
fn undo_of_a_style_edit_says_that_the_styles_changed() {
    let told = |e: &mut Engine| match e.selection_changed() {
        Event::SelectionChanged {
            styles_revision, ..
        } => styles_revision,
        other => panic!("{other:?}"),
    };
    let mut e = open(&family());
    select(&mut e, (0, 0), (0, 0));
    let opened = told(&mut e);
    let text = Command::InsertText {
        at: None,
        text: "x".into(),
    };
    done(apply(&mut e, text));
    paint_red(&mut e);
    assert_eq!(told(&mut e), opened, "text is no style");

    let rename = Command::ModifyStyle {
        style_id: "A".into(),
        properties: bridge::BridgeStyleProperties {
            display_name: Some("Part".into()),
            ..Default::default()
        },
    };
    let renamed = apply(&mut e, rename);
    let Event::SelectionChanged {
        styles_revision, ..
    } = renamed
    else {
        panic!("{renamed:?}");
    };
    assert_ne!(styles_revision, opened, "the answer itself says it");
    let mut last = styles_revision;
    for (step, name) in [(Command::Undo, "A"), (Command::Redo, "Part")] {
        done(apply(&mut e, step));
        assert_ne!(told(&mut e), last, "{name}");
        last = told(&mut e);
        assert!(gallery(&mut e).0.contains(&name.to_owned()), "{name}");
        assert_eq!(told(&mut e), last, "a question changes nothing");
    }
}

#[test]
fn nothing_is_typed_in_a_style_that_is_gone() {
    let mut e = open(&letter());
    select(&mut e, (1, 0), (1, 4));
    done(apply(&mut e, new_style("Own", StyleKind::Character)));
    select(&mut e, (0, 0), (0, 0));
    let arm = Command::ApplyCharacterStyle {
        range: None,
        style_id: Some("Own".into()),
    };
    done(apply(&mut e, arm));
    done(apply(&mut e, delete("Own")));
    let text = "typed".to_owned();
    done(apply(&mut e, Command::InsertText { at: None, text }));
    let doc = e.undo.current();
    assert!(doc.named_character_styles().is_empty());
    assert!(!doc.char_styles.contains_key("Own"));
}

#[test]
fn a_change_of_a_style_that_cannot_be_says_why() {
    let mut e = open(&family());
    let edit = |based_on: Option<&str>, name: Option<&str>| Command::ModifyStyle {
        style_id: "A".into(),
        properties: bridge::BridgeStyleProperties {
            based_on: based_on.map(str::to_owned),
            display_name: name.map(str::to_owned),
            ..Default::default()
        },
    };
    for (cmd, why) in [
        (edit(Some("B"), None), ErrorKind::InvalidArgument),
        (edit(Some("Nowhere"), None), ErrorKind::NoSuchTarget),
        (edit(None, Some("b")), ErrorKind::StyleNameTaken),
        (edit(None, Some(" ")), ErrorKind::StyleNameInvalid),
    ] {
        assert_eq!(kind_of(apply(&mut e, cmd)), Some(why));
    }
    assert!(!e.undo.can_undo());
    done(apply(&mut e, edit(Some("C"), Some("Lead"))));
    let style = &e.undo.current().styles["A"];
    assert_eq!(
        (style.based_on.as_deref(), style.name.as_str()),
        (Some("C"), "Lead")
    );
}
