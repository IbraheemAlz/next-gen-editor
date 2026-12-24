use super::*;
use crate::reader::read_docx;
use crate::test_fixtures::{PAGE_COLOR, page_marks_docx, rich_numbering_docx, settings_docx};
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
    for format in [1, 2, 3] {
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
