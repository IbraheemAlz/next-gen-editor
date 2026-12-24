use super::*;
use crate::reader::read_docx;
use crate::test_fixtures::{
    LOOK_NORMAL_TABLE, LOOK_STYLE, PAGE_COLOR, page_marks_docx, rich_numbering_docx, settings_docx,
    style_tab_stops_docx, styled_look_body, table_look_docx,
};
use crate::writer::save_docx;
use engine::{BlockPath, LogicalPos};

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
        "<w:doNotExpandShiftReturn/><w:doNotUseHTMLParagraphAutoSpacing/>",
    );
    for format in [1, 2, 3, 4] {
        let (doc, old) = recovered(&docx, format, |s| *s = DocumentSettings::default());
        assert_eq!(old.settings, doc.settings, "format {format}");
        let s = &old.settings;
        let numbers = (s.compatibility_mode, s.default_tab_stop);
        assert_eq!(numbers, (Some(15), Some(720)));
        assert!(s.do_not_expand_shift_return && s.no_html_auto_spacing && s.gutter_at_top);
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
