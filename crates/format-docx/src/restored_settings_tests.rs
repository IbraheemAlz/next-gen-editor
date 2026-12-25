use super::*;
use crate::reader::read_docx;
use crate::test_fixtures::{
    LOOK_NORMAL_TABLE, LOOK_STYLE, PAGE_COLOR, RICH_NUMBERING_XML, docx_with_styles, list_document,
    page_marks_docx, protected_docx, rich_numbering_docx, settings_docx, style_tab_stops_docx,
    styled_look_body, table_look_docx,
};
use crate::writer::save_docx;
use engine::{BlockPath, LinkEdit, LinkScope, LogicalPos};

/// `docx` as opened, and as a snapshot of version `format` brings it back
/// whose build did not know what `forget` clears.
fn recovered(
    docx: &[u8],
    format: u8,
    forget: impl Fn(&mut DocumentSettings),
) -> (DocumentTree, DocumentTree) {
    let doc = read_docx(docx).expect("read").document;
    let mut history = vec![doc.clone(), doc.clone()];
    for d in &mut history {
        forget(&mut d.settings);
    }
    complete_restored_settings(&mut history, format);
    assert_eq!(history[0].settings, history[1].settings, "every undo step");
    (doc, history.remove(1))
}

fn part(docx: &[u8], name: &str) -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("zip");
    let mut out = Vec::new();
    std::io::Read::read_to_end(&mut zip.by_name(name).expect("part"), &mut out).expect("read");
    out
}

/// The writer compares the page colour with the file: a session that does
/// not know there is one would delete it with its next save.
#[test]
fn an_older_sessions_page_colour_survives_the_next_save() {
    let docx = page_marks_docx();
    let (doc, old) = recovered(&docx, 2, |s| {
        s.page_color = None;
        s.display_background = false;
    });
    assert_eq!(old.settings.shown_page_color(), Some(PAGE_COLOR));
    assert_eq!(old.settings, doc.settings);
    let saved = save_docx(&old).expect("save");
    for name in ["word/document.xml", "word/settings.xml"] {
        assert!(part(&saved, name) == part(&docx, name), "{name}");
    }
}

/// A setting no command changes comes from the file whatever the version.
#[test]
fn a_setting_the_build_did_not_read_comes_from_the_file() {
    let docx = settings_docx(
        "<w:p/>",
        "",
        "<w:gutterAtTop/>",
        "<w:ulTrailSpace/><w:doNotExpandShiftReturn/><w:doNotUseHTMLParagraphAutoSpacing/>",
    );
    for format in [1, 2, 3, 4] {
        let (doc, old) = recovered(&docx, format, |s| *s = DocumentSettings::default());
        assert_eq!(old.settings, doc.settings, "format {format}");
        let s = &old.settings;
        let numbers = (s.compatibility_mode, s.default_tab_stop);
        assert_eq!(numbers, (Some(15), Some(720)));
        assert!(s.do_not_expand_shift_return && s.no_html_auto_spacing && s.gutter_at_top);
        assert!(s.ul_trail_space);
    }
}

/// What a command switched off stays off.
#[test]
fn what_the_user_took_away_does_not_come_back() {
    let (_, old) = recovered(&page_marks_docx(), 3, |s| {
        s.page_color = None;
        s.display_background = false;
        s.even_and_odd_headers = false;
    });
    let s = &old.settings;
    assert_eq!(s.page_color, None);
    assert!(!s.display_background && !s.even_and_odd_headers);
}

/// Issue #967 — a section whose change was never decided would lose it with
/// the next save; one whose change was accepted has none.
#[test]
fn an_older_sessions_section_change_survives_the_next_save() {
    let was = "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr>";
    let changed = |size: &str| {
        format!(
            "<w:sectPr><w:pgSz {size}/>\
             <w:sectPrChange w:id=\"4\" w:author=\"Ada\">{was}</w:sectPrChange></w:sectPr>"
        )
    };
    let body = format!(
        "<w:p><w:pPr>{}</w:pPr></w:p><w:p/>",
        changed("w:w=\"9000\" w:h=\"9000\"")
    );
    let docx = settings_docx(&body, &changed("w:w=\"8000\" w:h=\"8000\""), "", "");
    let doc = read_docx(&docx).expect("read").document;
    assert_eq!(doc.revision_entries().len(), 2);
    let mut forgotten = doc.clone();
    forgotten.body_section.change = None;
    let mut first = doc.nth_paragraph(0).expect("a paragraph").clone();
    first.section_end.as_mut().expect("a section").change = None;
    forgotten.blocks.set(0, engine::Block::Paragraph(first));
    for (format, changes) in [(3, 2), (4, 0)] {
        let mut history = vec![forgotten.clone()];
        complete_restored_settings(&mut history, format);
        let old = history.remove(0);
        assert_eq!(old.revision_entries().len(), changes, "format {format}");
        if changes > 0 {
            let saved = save_docx(&old).expect("save");
            let name = "word/document.xml";
            assert!(part(&saved, name) == part(&docx, name));
        }
    }
}

/// Issues #885 / #886 — a session of a build that did not read where a
/// number stands and how it looks: a list edit after the recovery used to
/// save the levels without them.
#[test]
fn an_older_sessions_list_levels_come_from_the_file() {
    let docx = rich_numbering_docx();
    let read = read_docx(&docx).expect("read").document;
    /* Num 1 moved by the older build: levels of its own, copied. */
    let doc = read
        .shift_list_indent_at(&BlockPath::top(0), 1)
        .expect("a list");
    let mut old = doc.clone();
    for level in old.numbering_mut().levels_mut() {
        level.suffix = Default::default();
        level.align = Default::default();
        level.tab_stops.clear();
        level.marker_style = None;
    }
    assert_ne!(old.numbering, doc.numbering);
    let mut history = vec![read.clone(), old.clone(), old];
    complete_restored_settings(&mut history, 3);
    assert_eq!(history[0].numbering, read.numbering);
    assert_eq!(history[2].numbering, doc.numbering);
    assert!(Arc::ptr_eq(&history[1].numbering, &history[2].numbering));
    let at = LogicalPos::new(BlockPath::top(3), 0);
    let edit = |d: &DocumentTree| {
        d.toggle_list_on_range(
            at.clone(),
            at.clone(),
            engine::numbering::ListSynthesisKind::Number,
        )
    };
    let name = "word/numbering.xml";
    let saved = |d: &DocumentTree| part(&save_docx(&edit(d)).expect("save"), name);
    assert!(saved(&history[2]) == saved(&doc), "the same part");
}

/// Issue #726 — a build that knew text, fills and lines of a table style
/// only: margins, places and rows come from the file, or from Word's own
/// definition of a style the editor added.
#[test]
fn an_older_sessions_table_styles_are_completed() {
    let styles = format!("{LOOK_NORMAL_TABLE}{LOOK_STYLE}");
    let docx = table_look_docx(&styled_look_body("", "", "", 1), &styles, 15);
    let mut doc = read_docx(&docx).expect("read").document;
    let added = builtin_table_style("PlainTable1", None).expect("a built-in style");
    doc.table_styles.insert("PlainTable1".into(), added);
    let mut old = doc.clone();
    for style in old.table_styles.values_mut() {
        style.props = Default::default();
        for part in style.parts.values_mut() {
            /* Issue #1208 — what is drawn at the letters is new again. */
            part.run = Default::default();
            part.cell_margins = None;
            part.v_align = None;
            part.row = Default::default();
        }
        style.parts.retain(|_, part| !part.is_empty());
    }
    assert_ne!(old.table_styles, doc.table_styles);
    let mut history = [old.clone(), old];
    complete_restored_settings(&mut history, 3);
    for old in &history {
        assert_eq!(old.table_styles, doc.table_styles);
    }
}

/// Issue #1182 — styles as a session of an older build brings them back:
/// without the other half of a linked style, `<w:rtl/>`, hidden text and
/// spacing, with a highlight in the shading's place, and without any character
/// style. The first link of the session adds a style, and with it every style
/// that differs from the file's was written anew.
#[test]
fn an_older_sessions_styles_are_the_files() {
    let styles = r#"<w:docDefaults><w:rPrDefault><w:rPr><w:spacing w:val="4"/><w:kern w:val="2"/><w:sz w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>
<w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/></w:style>
<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:link w:val="Heading1Char"/><w:rPr><w:b/><w:color w:val="0F4761" w:themeColor="accent1"/></w:rPr></w:style>
<w:style w:type="character" w:customStyle="1" w:styleId="Heading1Char"><w:name w:val="Heading 1 Char"/><w:link w:val="Heading1"/><w:rPr><w:b/><w:color w:val="0F4761" w:themeColor="accent1"/></w:rPr></w:style>
<w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:rPr><w:color w:val="C00000"/><w:u w:val="double"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Quote2"><w:name w:val="Marked"/><w:rPr><w:vanish w:val="0"/><w:spacing w:val="20"/><w:highlight w:val="yellow"/><w:rtl/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Both"><w:name w:val="Both"/><w:rPr><w:highlight w:val="cyan"/><w:shd w:val="clear" w:color="auto" w:fill="FFEE00"/></w:rPr></w:style>"#;
    let body = r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Title</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Quote2"/></w:pPr><w:r><w:t>Text</w:t></w:r></w:p>"#;
    let docx = docx_with_styles(body, styles);
    let doc = read_docx(&docx).expect("read").document;
    let mut old = doc.clone();
    old.char_styles = Default::default();
    let forget = |run: &mut SpanStyle| {
        run.bg_color = run.bg_color.or(run.highlight.take());
        run.rtl = None;
        run.vanish = None;
        run.advanced = Default::default();
    };
    forget(&mut old.style_run_defaults);
    for style in old.styles.values_mut() {
        style.link = None;
        forget(&mut style.run);
    }
    assert_ne!(old.styles, doc.styles);
    let mut history = [old.clone(), old];
    complete_restored_settings(&mut history, 8);
    let linked = |d: &DocumentTree| {
        let scope = LinkScope::Text {
            path: BlockPath::top(1),
            lo: 0,
            hi: 4,
        };
        let edit = LinkEdit {
            address: Some("https://example.org/"),
            ..LinkEdit::default()
        };
        let (doc, _) = d.try_set_link(&scope, edit, None).expect("a link");
        save_docx(&doc).expect("save")
    };
    for old in &history {
        assert_eq!(old.styles, doc.styles);
        assert_eq!(old.char_styles, doc.char_styles);
        assert_eq!(old.style_run_defaults, doc.style_run_defaults);
        let name = "word/styles.xml";
        assert!(part(&linked(old), name) == part(&docx, name), "{name}");
    }
}

/// Issue #935 — a session of a build that did not read what lies over the page
/// colour: it comes from the file, unless the page got another colour since, and
/// a save keeps it.
#[test]
fn an_older_sessions_page_keeps_its_fill() {
    use crate::test_fixtures::{flag_png, page_fill_docx};
    let docx = page_fill_docx("r:id=\"rId4\" type=\"tile\"", &flag_png());
    let doc = read_docx(&docx).expect("read").document;
    assert!(doc.settings.page_fill.as_ref().is_some_and(|f| f.tiled));
    let mut old = doc.clone();
    old.settings.page_fill = None;
    let mut white = old.clone();
    white.settings.page_color = None;
    let mut history = [old, white];
    complete_restored_settings(&mut history, 8);
    assert_eq!(history[0].settings.page_fill, doc.settings.page_fill);
    assert_eq!(history[1].settings.page_fill, None);
    let saved = save_docx(&history[0]).expect("save");
    let name = "word/document.xml";
    assert!(part(&saved, name) == part(&docx, name));
    /* In a snapshot of this build it means that it was taken away. */
    history[0].settings.page_fill = None;
    complete_restored_settings(&mut history, engine::snapshot::FORMAT_VERSION);
    assert_eq!(history[0].settings.page_fill, None);
}

/// Issue #1182 — what the session changed in a style stays changed.
#[test]
fn a_style_the_session_changed_stays_changed() {
    let styles = r#"<w:style w:type="paragraph" w:styleId="Marked"><w:name w:val="Marked"/><w:rPr><w:b/><w:highlight w:val="yellow"/><w:rtl/></w:rPr></w:style>"#;
    let docx = docx_with_styles("<w:p/>", styles);
    let doc = read_docx(&docx).expect("read").document;
    let patch = SpanStyle {
        bold: Some(false),
        rtl: Some(false),
        ..SpanStyle::default().with_color_behind(Some([0, 0, 0, 0]))
    };
    let changed = doc.modify_style("Marked", None, Some(patch), None, Some("Mine".into()));
    assert_ne!(changed.styles, doc.styles);
    for format in [8, engine::snapshot::FORMAT_VERSION] {
        let mut history = [doc.clone(), changed.clone()];
        complete_restored_settings(&mut history, format);
        assert_eq!(history[0].styles, doc.styles);
        assert_eq!(history[1].styles, changed.styles);
    }
}

/// Issue #1426 — a protection somebody ended is not back after a crash, in no
/// step of the history. A session that did not know there was one has the file's.
#[test]
fn a_protection_that_was_ended_stays_ended() {
    let element = "<w:documentProtection w:edit=\"readOnly\" w:enforcement=\"1\"/>";
    let docx = protected_docx("<w:p><w:r><w:t>alpha</w:t></w:r></w:p>", element);
    let ended = |s: &mut DocumentSettings| s.protection = None;
    let (doc, old) = recovered(&docx, engine::snapshot::FORMAT_VERSION, ended);
    assert!(doc.settings.protection.is_some());
    assert_eq!(old.settings.protection, None);
    let saved = part(&save_docx(&old).expect("save"), "word/settings.xml");
    let saved = String::from_utf8(saved).expect("text");
    assert!(!saved.contains("documentProtection"), "{saved}");
    let (doc, older) = recovered(&docx, 2, ended);
    assert_eq!(older.settings.protection, doc.settings.protection);
}

/// Issue #1424 — letters in the place of a file's bullets do not get the
/// bullets' font back: Word would draw them as Greek ones.
#[test]
fn a_list_somebody_changed_keeps_its_new_look() {
    use engine::{ListFormat, ListMarker, ListReach, numbering::NumFmt};
    /* Word's bullets, which say nothing of themselves but the font. */
    let bullets = RICH_NUMBERING_XML.replace("<w:color w:val=\"auto\"/>", "");
    let item = "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"2\"/></w:numPr></w:pPr>\
         <w:r><w:t>item</w:t></w:r></w:p>";
    let read = read_docx(&list_document(item, &bullets))
        .expect("read")
        .document;
    let letters = ListFormat::Marker(ListMarker::number(NumFmt::LowerLetter, "."));
    let bullet = BlockPath::top(0);
    let doc = read
        .try_set_list_format(std::slice::from_ref(&bullet), &letters, ListReach::List)
        .expect("letters");
    let list = |d: &DocumentTree| part(&save_docx(d).expect("save"), "word/numbering.xml");
    for (format, kept) in [(8, false), (engine::snapshot::FORMAT_VERSION, true)] {
        let mut history = [read.clone(), doc.clone()];
        complete_restored_settings(&mut history, format);
        assert_eq!(history[0].numbering, read.numbering);
        let same = history[1].numbering == doc.numbering;
        assert_eq!(same, kept, "format {format}");
        assert_eq!(list(&history[1]) == list(&doc), kept, "format {format}");
    }
}

/// What a command took out of a style, or a style that was deleted, is gone
/// after a crash too; a session of a build that did not read it has the file's.
#[test]
fn what_a_style_lost_stays_lost() {
    let styles = r#"<w:style w:type="paragraph" w:styleId="Marked"><w:name w:val="Marked"/><w:next w:val="Other"/><w:pPr><w:tabs><w:tab w:val="left" w:pos="900"/></w:tabs></w:pPr><w:rPr><w:b/><w:spacing w:val="20"/></w:rPr></w:style>
<w:style w:type="character" w:styleId="Red"><w:name w:val="Red"/><w:rPr><w:color w:val="C00000"/></w:rPr></w:style>"#;
    let docx = docx_with_styles("<w:p/>", styles);
    let doc = read_docx(&docx).expect("read").document;
    assert!(!doc.char_styles.is_empty());
    let mut less = doc.clone();
    less.char_styles = Default::default();
    let marked = less.styles.get_mut("Marked").expect("the style");
    marked.next = None;
    marked.run = SpanStyle::default();
    marked.para.tab_stops.clear();
    let completed = |format: u8| {
        let mut history = [less.clone()];
        complete_restored_settings(&mut history, format);
        let [completed] = history;
        completed
    };
    let now = completed(engine::snapshot::FORMAT_VERSION);
    assert_eq!(now.styles, less.styles);
    assert!(now.char_styles.is_empty());
    let older = completed(8);
    assert_eq!(older.styles, doc.styles);
    assert_eq!(older.char_styles, doc.char_styles);
}

/// Issue #1073 — a session of a build that did not read the tab stops of a
/// style: they come from the file, for the paragraphs in the style as well,
/// in the header and in the notes too.
#[test]
fn an_older_sessions_styles_get_their_tab_stops() {
    let docx = style_tab_stops_docx();
    let doc = read_docx(&docx).expect("read").document;
    let mut old = doc.clone();
    for style in old.styles.values_mut() {
        style.para.tab_stops.clear();
    }
    let forget = |block: &mut engine::Block| {
        if let engine::Block::Paragraph(p) = block {
            p.props.tab_stops.clone_from(&p.direct_overrides.tab_stops);
        }
    };
    let mut body: Vec<engine::Block> = old.blocks.iter().cloned().collect();
    body.iter_mut().for_each(forget);
    old.blocks = body.into();
    old.headers.values_mut().flatten().for_each(forget);
    let mut history = [old.clone(), old];
    complete_restored_settings(&mut history, 4);
    let stops = |d: &DocumentTree| {
        let header = d.headers.values().flatten();
        let blocks = d.blocks.iter().chain(header);
        let paragraphs = blocks.filter_map(engine::Block::as_paragraph);
        let all: Vec<_> = paragraphs.map(|p| p.props.tab_stops.clone()).collect();
        all
    };
    for old in &history {
        assert_eq!(old.styles, doc.styles);
        assert_eq!(stops(old), stops(&doc));
    }
    let saved = save_docx(&history[1]).expect("save");
    for name in ["word/document.xml", "word/styles.xml", "word/header1.xml"] {
        assert!(part(&saved, name) == part(&docx, name), "{name}");
    }
}

#[test]
fn the_settings_part_is_found_by_its_relationship() {
    let rels = |ty: &str, target: &str| {
        format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
             <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/\
             2006/relationships/{ty}\" Target=\"{target}\"/></Relationships>"
        )
    };
    let entries = [
        ("_rels/.rels", rels("officeDocument", "/doc/main.xml")),
        (
            "doc/_rels/main.xml.rels",
            rels("settings", "conf/my%20settings.xml"),
        ),
        ("doc/conf/my settings.xml", String::new()),
        ("doc/numbering.xml", String::new()),
    ];
    let get = |name: &str| {
        entries
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, b)| b.as_bytes())
    };
    assert_eq!(PartNames::settings_name(&get), "doc/conf/my settings.xml");
    assert_eq!(PartNames::settings_name(&|_| None), "word/settings.xml");
    assert_eq!(PartNames::numbering_name(&get), "doc/numbering.xml");
}

/// Issue #1115 — older builds drew every mark of a note small and raised, and
/// said so nowhere: their marks get Word's style, in a file and without one.
/// Since then such a mark stands on the line.
#[test]
fn an_older_sessions_note_marks_stay_small() {
    let at = LogicalPos {
        path: BlockPath::top(0),
        offset: 0,
    };
    let file = settings_docx("<w:p><w:r><w:t>word</w:t></w:r></w:p>", "", "", "");
    let file = read_docx(&file).expect("read").document;
    for doc in [file, DocumentTree::from_text("word")] {
        let (doc, _) = doc.insert_note_at(at.clone(), engine::NoteKind::Footnote);
        let mut plain = doc.nth_paragraph(0).expect("the text").clone();
        plain.spans.clear();
        for (format, raised) in [(5, true), (engine::snapshot::FORMAT_VERSION, false)] {
            let mut older = doc.clone();
            older.blocks.set(0, engine::Block::Paragraph(plain.clone()));
            let mut history = vec![older];
            complete_restored_settings(&mut history, format);
            let mark = history[0].nth_paragraph(0).expect("the text").style_at(0);
            let style = raised.then_some("FootnoteReference");
            assert_eq!(mark.char_style.as_deref(), style, "format {format}");
        }
    }
}

/// Issue #372 — builds before version 10 left what they had no field for in the
/// bytes of a paragraph's mark, and never changed it there: it belongs to the
/// look of the mark, and to what was recorded of that look here.
#[test]
fn an_older_sessions_marks_are_whole() {
    let kern = "<w:kern w:val=\"28\"/>";
    let mark = |rpr: String| format!("<w:p><w:pPr><w:rPr>{rpr}</w:rPr></w:pPr></w:p>");
    let change = "<w:rPrChange w:id=\"9\" w:author=\"Reader\"><w:rPr><w:i/></w:rPr></w:rPrChange>";
    let cell = format!(
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr><w:tc>\
         <w:tcPr/>{}</w:tc></w:tr></w:tbl>",
        mark(format!("<w:b/>{kern}"))
    );
    let recorded = mark(format!("<w:b/>{kern}{change}"));
    let docx = settings_docx(&format!("{recorded}{cell}{recorded}"), "", "", "");
    let doc = read_docx(&docx).expect("read").document;

    /* The change of the last one was made by that build: without an id, and
    without the kerning the mark had then too. */
    let mut old = doc.map_paragraphs(&|p| {
        let mut p = p.clone();
        if let Some(look) = p.mark_style.as_deref_mut() {
            assert!(look.grab_bag.take().is_some());
        }
        p
    });
    let last = old.blocks.len() - 1;
    let Some(engine::Block::Paragraph(p)) = old.blocks.get_mut(last) else {
        panic!("a paragraph");
    };
    p.mark_revisions[0].id = None;
    p.dirty = true;
    let mut history = [old.clone(), old.clone()];
    complete_restored_settings(&mut history, 9);
    for back in &history {
        let looks = |d: &DocumentTree| {
            let paragraphs = (0..3).filter_map(|i| d.nth_paragraph(i).cloned());
            paragraphs.map(|p| p.mark_style).collect::<Vec<_>>()
        };
        assert_eq!(looks(back), looks(&doc));
        let saved = save_docx(back).expect("save");
        let saved = String::from_utf8(part(&saved, "word/document.xml")).expect("text");
        let was = |i: usize| saved.split("<w:rPrChange ").nth(i).expect("a change");
        assert!(
            !was(1)
                .split("</w:rPrChange>")
                .next()
                .unwrap()
                .contains(kern)
        );
        assert!(
            was(2)
                .split("</w:rPrChange>")
                .next()
                .unwrap()
                .contains(kern)
        );
    }
    /* A build that knew the whole look says so. */
    let mut history = [old.clone()];
    complete_restored_settings(&mut history, 10);
    assert_eq!(history[0].nth_paragraph(0), old.nth_paragraph(0));
}
