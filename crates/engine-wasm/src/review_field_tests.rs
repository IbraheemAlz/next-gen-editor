//! Issue #1095 — fields brought up to date (F9) and field codes changed with
//! review mode on: the old result deleted, the new one inserted, inside the
//! field, through the whole life of a record ([`crate::review_record_tests`]).

use crate::review_record_tests::{A4, check, open, p, parts, save, track};
use crate::story_tab_tests::apply;
use crate::*;
use engine::RevisionKind;
use format_docx::test_fixtures as fixtures;

/// A field as Word writes it, its result in one run.
fn field(code: &str, result: &str) -> String {
    let mark = |kind: &str| format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>");
    format!(
        "{}<w:r><w:instrText xml:space=\"preserve\"> {code} </w:instrText></w:r>{}\
         <w:r w:rsidR=\"00D1\"><w:rPr><w:noProof/></w:rPr><w:t>{result}</w:t></w:r>{}",
        mark("begin"),
        mark("separate"),
        mark("end")
    )
}

fn text(t: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>")
}

fn caption(id: u32, number: &str, says: &str) -> String {
    format!(
        "<w:p w:rsidR=\"00A{id}\"><w:pPr><w:pStyle w:val=\"Caption\"/></w:pPr>\
         <w:bookmarkStart w:id=\"{id}\" w:name=\"_Ref{id}\"/>{}{}<w:bookmarkEnd w:id=\"{id}\"/>{}</w:p>",
        text("Figure "),
        field("SEQ Figure \\* ARABIC", number),
        text(says)
    )
}

fn sees(id: u32, says: &str, page: &str) -> String {
    format!(
        "<w:p>{}{}{}{}{}</w:p>",
        text("See "),
        field(&format!("REF _Ref{id} \\h"), says),
        text(" on page "),
        field(&format!("PAGEREF _Ref{id} \\h"), page),
        text(".")
    )
}

fn update(e: &mut Engine) {
    let evt = apply(e, Command::UpdateFields);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

/// The first top-level paragraphs, what is deleted struck through as `-…-`
/// and what is inserted as `+…+`.
fn marked(e: &Engine, block: u32) -> String {
    let p = e.undo.stored();
    let p = p.paragraph_at_path(&EngineBlockPath::top(block)).unwrap();
    let mut out = String::new();
    for (i, c) in p.text.char_indices() {
        let around = |edge: fn(&engine::Revision) -> u32, at: u32| {
            let signs = p.revisions.iter().filter(move |r| edge(r) == at);
            let sign = signs.map(|r| match r.kind {
                RevisionKind::Delete => '-',
                RevisionKind::Insert => '+',
                _ => '~',
            });
            sign.collect::<String>()
        };
        out += &around(|r| r.start, i as u32);
        out.push(c);
        out += &around(|r| r.end, (i + c.len_utf8()) as u32);
    }
    out
}

#[test]
fn numbers_and_references_brought_up_to_date_are_recorded() {
    let body = format!(
        "{}{}{}{}{}",
        sees(2, "Figure 3", "9"),
        caption(1, "4", ": Boats"),
        p("Between them."),
        caption(2, "4", ": Ships"),
        p("After.")
    );
    let source = fixtures::settings_docx(&body, A4, "", "");
    check(&source, &update);

    let mut e = open(&source);
    track(&mut e, true);
    update(&mut e);
    assert_eq!(marked(&e, 0), "See -Figure 3-+Figure 2+ on page -9-+1+.");
    assert_eq!(marked(&e, 1), "Figure -4-+1+: Boats");
    /* All of them are current now: nothing to do. */
    let step = e.undo.revision();
    update(&mut e);
    assert_eq!(e.undo.revision(), step);
}

/// A number that changes again changes its record, and a number that is what
/// it was has none.
#[test]
fn a_number_that_changes_twice_has_one_record() {
    let body = format!(
        "{}{}{}{}",
        caption(1, "1", ": Boats"),
        caption(2, "2", ": Ships"),
        sees(2, "Figure 2", "1"),
        p("After.")
    );
    let source = fixtures::settings_docx(&body, A4, "", "");
    let mut e = open(&source);
    track(&mut e, true);
    let before = parts(&save(&mut e));
    let caption = |e: &mut Engine| {
        let evt = apply(
            e,
            Command::InsertCaption {
                label: "Figure".into(),
                text: ": New".into(),
                number: bridge::CaptionNumber::Arabic,
                above: true,
                without_label: false,
                picture: None,
            },
        );
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    };
    crate::review_record_tests::caret(&mut e, 0, 0);
    caption(&mut e);
    assert_eq!(marked(&e, 1), "Figure -1-+2+: Boats");
    assert_eq!(marked(&e, 2), "Figure -2-+3+: Ships");
    crate::review_record_tests::caret(&mut e, 0, 0);
    caption(&mut e);
    assert_eq!(marked(&e, 2), "Figure -1-+3+: Boats");
    update(&mut e);
    assert_eq!(marked(&e, 4), "See -Figure 2-+Figure 4+ on page 1.");
    for _ in 0..3 {
        apply(&mut e, Command::Undo);
    }
    update(&mut e);
    assert!(before == parts(&save(&mut e)), "nothing to update");
}

fn heading(id: u32, says: &str) -> String {
    format!(
        "<w:p w:rsidR=\"00B{id}\"><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr>\
         <w:bookmarkStart w:id=\"{id}\" w:name=\"_Toc{id}\"/>{}<w:bookmarkEnd w:id=\"{id}\"/></w:p>",
        text(says)
    )
}

/// An entry as Word writes it, `lead` in front of it in its paragraph.
fn entry(lead: &str, id: u32, says: &str, page: &str, behind: &str) -> String {
    format!(
        "<w:p w:rsidR=\"00C{id}\"><w:pPr><w:pStyle w:val=\"TOC1\"/><w:tabs>\
         <w:tab w:val=\"right\" w:leader=\"dot\" w:pos=\"9016\"/></w:tabs>\
         <w:rPr><w:noProof/></w:rPr></w:pPr>{lead}\
         <w:hyperlink w:anchor=\"_Toc{id}\" w:history=\"1\">{}<w:r><w:tab/></w:r>{}</w:hyperlink>\
         {behind}</w:p>",
        text(says),
        field(&format!("PAGEREF _Toc{id} \\h"), page)
    )
}

const TOC_BEGINS: &str = "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>\
    <w:r><w:instrText xml:space=\"preserve\"> TOC \\o \"1-3\" \\h \\z \\u </w:instrText></w:r>\
    <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>";
const FIELD_ENDS: &str = "<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>";

/// Where the field ends: in a paragraph behind the last entry, in one with
/// text, or in the last entry's own.
#[derive(Clone, Copy, Debug)]
enum End {
    Behind,
    InFrontOf,
    Inside,
}

/// A table of contents that lists `listed`, over the headings `headings`.
fn contents(listed: &[(u32, &str, &str)], headings: &[(u32, &str)], end: End) -> Vec<u8> {
    let mut body = p("In front.");
    for (i, (id, says, page)) in listed.iter().enumerate() {
        let lead = if i == 0 { TOC_BEGINS } else { "" };
        let last = i + 1 == listed.len();
        let behind = match end {
            End::Inside if last => FIELD_ENDS.to_owned(),
            End::InFrontOf if last => format!("{FIELD_ENDS}{}", text("Behind it.")),
            _ => String::new(),
        };
        body += &entry(lead, *id, says, page, &behind);
    }
    if matches!(end, End::Behind) {
        body += &format!("<w:p w:rsidR=\"00E1\">{FIELD_ENDS}</w:p>");
    }
    for (id, says) in headings {
        body += &heading(*id, says);
        body += &p("Some text.");
    }
    fixtures::docx_with_styles(&format!("{body}{A4}"), STYLES)
}

const STYLES: &str = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
    <w:name w:val=\"Normal\"/></w:style>\
    <w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/>\
    <w:basedOn w:val=\"Normal\"/><w:pPr><w:outlineLvl w:val=\"0\"/></w:pPr></w:style>\
    <w:style w:type=\"paragraph\" w:styleId=\"TOC1\"><w:name w:val=\"toc 1\"/>\
    <w:basedOn w:val=\"Normal\"/><w:pPr><w:spacing w:after=\"100\"/></w:pPr></w:style>";

#[test]
fn a_table_of_contents_brought_up_to_date_is_recorded() {
    let headings = [(1, "Boats"), (2, "Ships"), (3, "Harbours")];
    let one = [(1, "Boats", "7")];
    let two = [(1, "Rafts", "1"), (2, "Ships", "1")];
    for end in [End::Behind, End::InFrontOf, End::Inside] {
        for listed in [&one[..], &two[..]] {
            for headings in [&headings[..1], &headings[..]] {
                println!("{end:?}: {listed:?} over {headings:?}");
                check(&contents(listed, headings, end), &update);
            }
        }
    }
}

/// Text in front of the field in its paragraph, text behind it that is itself
/// a heading, and a section that ends with the last entry.
#[test]
fn a_table_of_contents_beside_text_is_recorded() {
    let lead = format!("{}{TOC_BEGINS}", text("Contents "));
    let ends = "<w:p><w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p>";
    let headings = format!(
        "{}{}{}",
        heading(1, "Boats"),
        p("Some text."),
        heading(2, "Ships")
    );
    let section = "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" \
        w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" \
        w:gutter=\"0\"/></w:sectPr></w:pPr>";
    let two = |lead: &str, behind: &str| {
        let first = entry(lead, 1, "Rafts", "1", "");
        format!("{first}{}", entry("", 3, "Yawls", "1", behind))
    };
    let title = format!(
        "<w:bookmarkStart w:id=\"9\" w:name=\"_Toc9\"/>{FIELD_ENDS}{}<w:bookmarkEnd w:id=\"9\"/>",
        text("Behind it")
    );
    for body in [
        entry(&lead, 1, "Rafts", "1", FIELD_ENDS),
        entry(&lead, 1, "Rafts", "1", "") + ends,
        two(&lead, FIELD_ENDS),
        two(&lead, "") + ends,
        two(TOC_BEGINS, "").replace("</w:pPr>", section) + ends,
        entry(TOC_BEGINS, 1, "Rafts", "1", &title).replace("TOC1", "Heading1"),
        format!("<w:p>{TOC_BEGINS}{FIELD_ENDS}</w:p>"),
        format!("<w:p>{TOC_BEGINS}{FIELD_ENDS}{}</w:p>", text("Behind it")),
        format!("<w:p>{lead}{FIELD_ENDS}{}</w:p>", text("Behind it")),
        format!("<w:p>{lead}</w:p>{ends}"),
    ] {
        println!("{body}");
        let body = format!("{}{body}{headings}{A4}", p("In front."));
        check(&fixtures::docx_with_styles(&body, STYLES), &update);
    }
}

/// One record, of the entries there were at first, whatever comes after it.
#[test]
fn a_table_of_contents_has_one_record() {
    let headings = [(1, "Boats"), (2, "Ships")];
    let listed = [(1, "Boats", "1"), (2, "Ships", "1")];
    for end in [End::Behind, End::InFrontOf, End::Inside] {
        let source = contents(&listed, &headings, end);
        let mut e = open(&source);
        let first_heading = match end {
            End::Behind => 4,
            _ => 3,
        };
        track(&mut e, true);
        let before = parts(&save(&mut e));
        let entries = |e: &Engine| -> Vec<String> {
            let tree = e.undo.stored();
            let r = tree.toc_regions().remove(0);
            (r.first..=r.last).map(|b| marked(e, b)).collect()
        };
        track(&mut e, false);
        let rename = |e: &mut Engine, len: u32, says: &str| {
            let at = first_heading_of(e);
            let evt = apply(
                e,
                Command::ReplaceRange {
                    range: BridgeLogicalRange {
                        start: bpos_top(at, 0),
                        end: bpos_top(at, len),
                    },
                    text: says.into(),
                },
            );
            assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
        };
        assert_eq!(first_heading_of(&e), first_heading, "{end:?}");
        rename(&mut e, 5, "Rafts");
        track(&mut e, true);
        update(&mut e);
        let once = entries(&e);
        track(&mut e, false);
        rename(&mut e, 5, "Canoes");
        track(&mut e, true);
        update(&mut e);
        let twice = entries(&e);
        assert_eq!(
            once.iter()
                .map(|t| t.replace("Rafts", "Canoes"))
                .collect::<Vec<_>>(),
            twice,
            "{end:?}: the new entries only"
        );
        assert_eq!(twice.concat().matches("Rafts").count(), 0);
        track(&mut e, false);
        rename(&mut e, 6, "Boats");
        track(&mut e, true);
        update(&mut e);
        assert_eq!(e.undo.stored().revision_entries().len(), 0, "{end:?}");
        /* The headings have been typed anew, the contents are as they were. */
        let contents = |p: &std::collections::BTreeMap<String, String>| {
            let xml = &p["word/document.xml"];
            xml.split("<w:p w:rsidR=\"00B1\"").next().map(str::to_owned)
        };
        assert_eq!(
            contents(&before),
            contents(&parts(&save(&mut e))),
            "{end:?}"
        );
    }
}

/// The first heading behind the table of contents.
fn first_heading_of(e: &Engine) -> u32 {
    let tree = e.undo.stored();
    let is = |b: &engine::Block| {
        let p = b.as_paragraph();
        p.is_some_and(|p| p.style_id.as_deref() == Some("Heading1"))
    };
    tree.blocks.iter().position(is).expect("a heading") as u32
}

/// `source` with the part `name` as `change` makes it.
fn with_part(source: &[u8], name: &str, change: &dyn Fn(&str) -> String) -> Vec<u8> {
    let mut source = parts(source);
    let xml = change(&source[name]);
    source.insert(name.to_owned(), xml);
    let entries = source
        .iter()
        .map(|(name, xml)| (name.as_str(), xml.as_bytes()));
    fixtures::zip_entries(entries.collect())
}

/// A reference in a table cell, in a note and in a header.
#[test]
fn references_in_every_story_are_recorded() {
    let captions = caption(1, "1", ": Boats") + &caption(2, "2", ": Ships");
    let see = field("REF _Ref2 \\h", "Figure 8");
    let cell = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w=\"4000\" \
         w:type=\"dxa\"/></w:tcPr>{}</w:tc></w:tr></w:tbl>",
        sees(2, "Figure 9", "7")
    );
    let noted = fixtures::note_reference("footnote", 1);
    let body = format!("{captions}{cell}<w:p>{}{noted}</w:p>{A4}", text("Noted."));
    let note = fixtures::note_xml("footnote", 1, "", "").replace("</w:p>", &format!("{see}</w:p>"));
    let notes = fixtures::note_separators("footnote", "") + &note;
    let source = fixtures::notes_docx(&body, &notes, "", "", "");
    /* The line break with which a save writes a part of notes. */
    let source = with_part(&source, "word/footnotes.xml", &|xml| {
        xml.replacen("?>", "?>\n", 1)
    });
    check(&source, &update);

    let source = fixtures::page_margins_docx(1440, 1440, 1, 0);
    let source = with_part(&source, "word/header1.xml", &|xml| {
        xml.replacen("</w:p>", &format!("{see}</w:p>"), 1)
    });
    let source = with_part(&source, "word/document.xml", &|xml| {
        xml.replacen("<w:body>", &format!("<w:body>{captions}"), 1)
    });
    check(&source, &update);
    let mut e = open(&source);
    track(&mut e, true);
    update(&mut e);
    let entries = e.undo.stored().revision_entries();
    assert!(!entries.is_empty() && entries.iter().all(|r| !r.at.story.is_body()));
}

/// One put in with review mode on stays an insertion through every update.
#[test]
fn a_new_table_of_contents_stays_an_insertion() {
    let body = format!(
        "{}{}{}{}",
        p("In front."),
        heading(1, "Boats"),
        p("Some text."),
        heading(2, "Ships")
    );
    let source = fixtures::docx_with_styles(&format!("{body}{A4}"), STYLES);
    for at in [0, 3, 9] {
        let mut e = open(&source);
        track(&mut e, true);
        let before = e.undo.stored().to_plain_text();
        let evt = apply(
            &mut e,
            Command::InsertToc {
                at: Some(bpos_top(0, at)),
                switches: Default::default(),
            },
        );
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
        let made = e.undo.stored().revision_entries().len();
        /* One heading less, then one more, each taken back. */
        for (says, to, from) in [
            ("Boats", "Normal", "Heading1"),
            ("Some text.", "Heading1", "Normal"),
        ] {
            for id in [to, from] {
                let tree = e.undo.stored().clone();
                let is = |b: &engine::Block| b.as_paragraph().is_some_and(|p| p.text == says);
                let block = tree.blocks.iter().rposition(is).expect("the paragraph") as u32;
                let range = BridgeLogicalRange {
                    start: bpos_top(block, 0),
                    end: bpos_top(block, 0),
                };
                track(&mut e, false);
                apply(
                    &mut e,
                    Command::ApplyStyle {
                        range: Some(range),
                        style_id: Some(id.into()),
                    },
                );
                track(&mut e, true);
                update(&mut e);
                let entries = e.undo.stored().revision_entries();
                let added = |r: &&engine::RevisionEntry| r.revision.kind == RevisionKind::Insert;
                assert_eq!(entries.iter().filter(added).count(), entries.len());
                assert_eq!(entries.len() == made, id == from, "{at}: {says} {id}");
            }
        }
        assert_eq!(e.undo.stored().revision_entries().len(), made, "{at}");
        apply(&mut e, Command::RejectAllRevisions);
        let tree = e.undo.stored();
        assert_eq!(tree.to_plain_text(), before, "{at}");
        assert!(tree.toc_regions().is_empty() && tree.revision_entries().is_empty());
        let field = |b: &engine::Block| b.as_paragraph().is_some_and(|p| !p.fields.is_empty());
        assert!(
            !tree.blocks.iter().any(field),
            "{at}: no end of the field stays"
        );
    }
}

/// A table of figures, whose entries have a style of their own.
#[test]
fn a_table_of_figures_brought_up_to_date_is_recorded() {
    let listed = |says: &str, page: &str, lead: &str| {
        format!(
            "<w:p><w:pPr><w:pStyle w:val=\"TableofFigures\"/><w:tabs><w:tab w:val=\"right\" \
             w:leader=\"dot\" w:pos=\"9016\"/></w:tabs></w:pPr>{lead}{}<w:r><w:tab/></w:r>{}</w:p>",
            text(says),
            text(page)
        )
    };
    let begins = TOC_BEGINS.replace("TOC \\o \"1-3\" \\h \\z \\u", "TOC \\z \\c \"Figure\"");
    let style = "<w:style w:type=\"paragraph\" w:styleId=\"TableofFigures\">\
        <w:name w:val=\"table of figures\"/><w:basedOn w:val=\"Normal\"/></w:style>\
        <w:style w:type=\"paragraph\" w:styleId=\"Caption\"><w:name w:val=\"caption\"/>\
        <w:basedOn w:val=\"Normal\"/></w:style>";
    for styles in [STYLES.to_owned() + style, STYLES.to_owned()] {
        let named = styles.contains("TableofFigures");
        let body = format!(
            "{}{}<w:p>{FIELD_ENDS}</w:p>{}{}{}",
            listed("Figure 1: Rafts", "3", &begins),
            listed("Figure 2: Ships", "1", ""),
            caption(1, "1", ": Boats"),
            p("Between them."),
            caption(2, "2", ": Ships")
        );
        let body = match named {
            true => body,
            false => body.replace("<w:pStyle w:val=\"TableofFigures\"/>", ""),
        };
        /* The marks its page numbers look for are there. */
        let body = body.replace("_Ref", "_Toc");
        check(
            &fixtures::docx_with_styles(&format!("{body}{A4}"), &styles),
            &update,
        );
    }
}

/// Deleting a whole table of contents leaves nothing of the field, as without
/// review mode, and is taken back whole.
#[test]
fn a_deleted_table_of_contents_goes_whole() {
    let headings = [(1, "Boats"), (2, "Ships")];
    let listed = [(1, "Boats", "1"), (2, "Ships", "1")];
    for end in [End::Behind, End::InFrontOf, End::Inside] {
        let source = contents(&listed, &headings, end);
        let tree = open(&source);
        let r = tree.undo.stored().toc_regions().remove(0);
        for command in [Command::DeleteRange {
            range: BridgeLogicalRange {
                start: bpos_top(r.first, 0),
                end: bpos_top(r.last, r.tail_end),
            },
        }] {
            println!("{end:?} {command:?}");
            check(&source, &|e| {
                let evt = apply(e, command.clone());
                assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
            });
        }
    }
}

/// What is deleted above a list that was brought up to date does not take the
/// beginning of the field along.
#[test]
fn a_list_stays_one_when_the_line_above_it_goes_too() {
    let headings = [(1, "Boats"), (2, "Ships")];
    let edit = |e: &mut Engine| {
        let above = BridgeLogicalRange {
            start: bpos_top(0, 0),
            end: bpos_top(1, 0),
        };
        let evt = apply(e, Command::DeleteRange { range: above });
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
        update(e);
    };
    for end in [End::Behind, End::InFrontOf, End::Inside] {
        let source = contents(&[(1, "Rafts", "1"), (2, "Ships", "1")], &headings, end);
        let mut plain = open(&source);
        edit(&mut plain);
        let mut e = open(&source);
        let first = e.undo.stored().to_plain_text();
        track(&mut e, true);
        edit(&mut e);
        apply(&mut e, Command::AcceptAllRevisions);
        let (is, wanted) = (e.undo.stored(), plain.undo.stored());
        assert_eq!(is.to_plain_text(), wanted.to_plain_text(), "{end:?}");
        assert_eq!(wanted.toc_regions().len(), 1, "{end:?}");
        assert_eq!(is.toc_regions().len(), 1, "{end:?}");
        apply(&mut e, Command::Undo);
        apply(&mut e, Command::RejectAllRevisions);
        assert_eq!(e.undo.stored().to_plain_text(), first, "{end:?}");
        assert_eq!(e.undo.stored().toc_regions().len(), 1, "{end:?}");
    }
}

/// The code of the only field is `code` now.
fn recode(e: &mut Engine, at: BridgeLogicalPos, code: &str) -> Event {
    apply(
        e,
        Command::SetFieldInstruction {
            at: Some(at),
            instruction: code.into(),
        },
    )
}

/// A field whose code changed is the old field, deleted, and the new one.
#[test]
fn a_changed_field_code_is_recorded() {
    let see = field("REF _Ref1 \\h", "Figure 1");
    let two_runs = see.replace(
        "Figure 1</w:t></w:r>",
        "Figure</w:t></w:r><w:r><w:t> 1</w:t></w:r>",
    );
    let marks = |id: &str, inner: &str| {
        format!(
            "<w:bookmarkStart w:id=\"{id}\" w:name=\"m{id}\"/>{inner}<w:bookmarkEnd w:id=\"{id}\"/>"
        )
    };
    let link = format!(
        "<w:hyperlink w:anchor=\"_Ref1\">{}{see}</w:hyperlink>",
        text("a link to ")
    );
    let shown = "<w:r w:rsidR=\"00D1\"><w:rPr><w:noProof/></w:rPr><w:t>OUTER</w:t></w:r>";
    let quoted = |inner: &str| field("QUOTE x", "OUTER").replace(shown, inner);
    let outer = quoted(&see);
    let around = quoted(&format!("{}{see}{}", text("say "), text("!")));
    assert!(outer.contains("REF") && around.contains("REF"));
    for (content, offset) in [
        (format!("{}{see}{}", text("See "), text(" for more.")), 12),
        (see.clone(), 8),
        (see.clone(), 0),
        (format!("{}{two_runs}", text("See ")), 12),
        (format!("{}{}", text("See "), marks("7", &see)), 12),
        (
            format!("{}{}", marks("7", &(text("See ") + &see)), text(" there")),
            12,
        ),
        (format!("{see}{see}"), 8),
        (link, 18),
        (outer, 8),
        (around, 12),
    ] {
        println!("{content}");
        let body = format!("{}<w:p>{content}</w:p>{A4}", caption(1, "1", ": Boats"));
        let source = fixtures::settings_docx(&body, "", "", "");
        check(&source, &|e| {
            let evt = recode(e, bpos_top(1, offset), "PAGEREF _Ref1");
            assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
        });
    }
}

/// The reviewer's own field is edited, and with its first code it is the
/// first field again.
#[test]
fn a_field_code_that_changes_twice_has_one_record() {
    let see = field("REF _Ref1 \\h", "Figure 1");
    let body = format!(
        "{}<w:p>{}{see}{}</w:p>{A4}",
        caption(1, "1", ": Boats"),
        text("See "),
        text(" for more.")
    );
    let source = fixtures::settings_docx(&body, "", "", "");
    let mut e = open(&source);
    track(&mut e, true);
    let before = save(&mut e);
    let field_there = |evt: Event| match evt {
        Event::SelectionChanged {
            field_at_caret,
            range,
            ..
        } => (field_at_caret.expect("the field"), range.end.offset),
        other => panic!("{other:?}"),
    };
    apply(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: bpos_top(1, 12),
                end: bpos_top(1, 12),
            },
            caret: bpos_top(1, 12),
        },
    );
    for (code, records) in [
        ("PAGEREF _Ref1", 2),
        ("NOTEREF _Ref1", 2),
        ("REF _Ref1 \\h", 0),
    ] {
        let evt = e.selection_changed();
        let (field, _) = field_there(evt);
        let (now, caret) = field_there(recode(&mut e, field.end, code));
        assert_eq!(now.instruction, code);
        assert_eq!(
            caret, now.end.offset,
            "{code}: the caret stays behind the field"
        );
        assert_eq!(e.undo.stored().revision_entries().len(), records, "{code}");
    }
    assert_eq!(parts(&save(&mut e)), parts(&before));

    /* The code it has already is no edit. */
    let steps = e.undo.current_step();
    let (field, _) = field_there(e.selection_changed());
    recode(&mut e, field.end, "REF _Ref1 \\h");
    assert_eq!(e.undo.current_step(), steps);
}

/// In a table cell, in a header, and in a line that reads from right to left.
#[test]
fn a_changed_field_code_is_recorded_in_every_story() {
    let captions = caption(1, "1", ": Boats");
    let see = field("REF _Ref1 \\h", "Figure 1");
    let line = format!("<w:p>{}{see}{}</w:p>", text("See "), text("."));
    let cell = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w=\"4000\" \
         w:type=\"dxa\"/></w:tcPr>{line}</w:tc></w:tr></w:tbl>{}",
        p("Behind it.")
    );
    let source = fixtures::settings_docx(&format!("{captions}{cell}{A4}"), "", "", "");
    let changed = |evt: Event| assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    check(&source, &|e| {
        let mut at = bpos_top(1, 6);
        let (row, col, block) = (0, 0, BridgePathStep::Block { idx: 0 });
        at.path
            .steps
            .extend([BridgePathStep::Cell { row, col }, block]);
        changed(recode(e, at, "PAGEREF _Ref1"));
    });

    let source = fixtures::page_margins_docx(1440, 1440, 1, 0);
    let source = with_part(&source, "word/header1.xml", &|xml| {
        xml.replacen("</w:p>", &format!("{see}</w:p>"), 1)
    });
    let source = with_part(&source, "word/document.xml", &|xml| {
        xml.replacen("<w:body>", &format!("<w:body>{captions}"), 1)
    });
    check(&source, &|e| {
        let evt = apply(
            e,
            Command::EnterHeaderFooter {
                page: 0,
                area: bridge::HeaderFooterArea::Header,
                slot: None,
            },
        );
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
        let end = e.with_selection_doc(|d| d.nth_paragraph(0).unwrap().text.len() as u32);
        changed(recode(e, bpos_top(0, end), "PAGEREF _Ref1"));
    });

    let rtl = "<w:rPr><w:rtl/></w:rPr>";
    let arabic = |t: &str| text(t).replacen("<w:r>", &format!("<w:r>{rtl}"), 1);
    let line = format!(
        "<w:p><w:pPr><w:bidi/></w:pPr>{}{see}{}</w:p>",
        arabic("انظر "),
        arabic(" هنا")
    );
    let source = fixtures::settings_docx(&format!("{captions}{line}{A4}"), "", "", "");
    check(&source, &|e| {
        changed(recode(e, bpos_top(1, 12), "PAGEREF _Ref1"))
    });
}

/// The result of a table of contents is whole paragraphs: its code can not be
/// recorded, and a refusal changes nothing.
#[test]
fn the_code_of_a_table_of_contents_is_refused() {
    let source = contents(&[(1, "Boats", "1")], &[(1, "Boats")], End::Behind);
    let code = "TOC \\o \"1-2\" \\h";
    let mut e = open(&source);
    track(&mut e, true);
    let (before, steps) = (parts(&save(&mut e)), e.undo.current_step());
    let evt = recode(&mut e, bpos_top(1, 2), code);
    let refused = Some(bridge::ErrorKind::CannotTrackChange);
    assert!(
        matches!(&evt, Event::Error { kind, .. } if *kind == refused),
        "{evt:?}"
    );
    assert_eq!(e.undo.current_step(), steps);
    assert_eq!(parts(&save(&mut e)), before);
    track(&mut e, false);
    let evt = recode(&mut e, bpos_top(1, 2), code);
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
}
