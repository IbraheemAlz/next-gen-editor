//! What a table of contents lists and looks like, as in Word (issues #146,
//! #147, #148, #984).

use super::*;
use crate::{
    MarkerRole, ParagraphStyle, SourceMarker, SourceMarkup, StoryRef, for_each_paragraph_nested,
};

fn styled(text: &str, style: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.into(),
        style_id: (!style.is_empty()).then(|| style.into()),
        ..Default::default()
    })
}

fn doc_of(blocks: Vec<Block>) -> DocumentTree {
    let mut doc = DocumentTree::from_text("");
    doc.blocks = blocks.into_iter().collect();
    doc
}

fn style(doc: &mut DocumentTree, id: &str, name: &str, level: Option<u8>) {
    let para = ParaProperties {
        outline_level: level,
        ..Default::default()
    };
    let style = ParagraphStyle {
        id: id.into(),
        name: name.into(),
        para,
        ..Default::default()
    };
    doc.styles.insert(id.into(), style);
}

/// `doc` with the contents `code` in front, updated: every place is on the
/// page of its ordinal.
fn with_toc(doc: &DocumentTree, code: &str) -> DocumentTree {
    let top = LogicalPos::new(BlockPath::top(0), 0);
    let (doc, first) = doc
        .insert_toc_at(&top, &TocSwitches::default())
        .expect("a place for it");
    let doc = doc
        .set_field_instruction(LogicalPos::new(BlockPath::top(first), 0), code)
        .expect("its code");
    let pages = |at: TocPlace| Some((at.paragraph + 1).to_string());
    let (doc, _) = doc.regenerate_tocs(&pages);
    assert!(!doc.regenerate_tocs(&pages).1, "nothing left to update");
    doc
}

fn entries(doc: &DocumentTree) -> Vec<(String, String)> {
    let r = &doc.toc_regions()[0];
    let last = if r.tail_kept { r.last - 1 } else { r.last };
    (r.first..=last)
        .map(|b| {
            let p = doc.paragraph_at_path(&BlockPath::top(b)).expect("an entry");
            (p.text.clone(), p.style_id.clone().unwrap_or_default())
        })
        .collect()
}

fn listed(doc: &DocumentTree, code: &str) -> Vec<String> {
    entries(&with_toc(doc, code))
        .into_iter()
        .map(|(text, _)| text)
        .collect()
}

const ALL: &str = r#"TOC \o "1-3" \h \z \u"#;

/* ---- #146: the styles of the entries --------------------------------- */

#[test]
fn the_entries_are_formatted_by_the_toc_styles_the_document_now_defines() {
    let doc = doc_of(vec![
        styled("One", "Heading1"),
        styled("Two", "Heading2"),
        styled("Three", "Heading3"),
    ]);
    let doc = with_toc(&doc, ALL);
    assert_eq!(
        entries(&doc),
        [
            ("One\t1".into(), "TOC1".into()),
            ("Two\t2".into(), "TOC2".into()),
            ("Three\t3".into(), "TOC3".into()),
        ]
    );
    assert!(doc.styles_dirty);
    for (b, id, name, left) in [
        (0, "TOC1", "toc 1", 0),
        (1, "TOC2", "toc 2", 240),
        (2, "TOC3", "toc 3", 480),
    ] {
        let s = &doc.styles[id];
        assert_eq!(s.name, name);
        assert_eq!(s.based_on.as_deref(), Some("Normal"));
        assert_eq!(s.gallery.ui_priority, Some(39));
        assert_eq!(
            (s.para.indent.start_twips, s.para.spacing.after_twips),
            (left, 100)
        );
        let p = doc.paragraph_at_path(&BlockPath::top(b)).unwrap();
        assert_eq!(p.direct_overrides.indent, Default::default());
        assert_eq!(p.direct_overrides.spacing, Default::default());
        assert_eq!(p.props.indent.start_twips, left, "through the style");
        assert_eq!(p.props.spacing.after_twips, 100);
        assert_eq!(p.direct_overrides.tab_stops.len(), 1);
    }
    assert!(!doc.styles.contains_key("TOC4"), "only what is used");
}

/// 11 pt body text steps in by 220 twips, as in Word.
#[test]
fn a_level_steps_in_by_the_size_of_the_body_text() {
    let mut doc = doc_of(vec![styled("Two", "Heading2")]);
    doc.style_run_defaults.font_size = Some(11.0);
    let doc = with_toc(&doc, ALL);
    assert_eq!(doc.styles["TOC2"].para.indent.start_twips, 220);
}

/// The document's own `toc 1`, under a localized id, with a tab stop of its
/// own: the entry takes both and adds nothing.
#[test]
fn the_documents_own_style_and_its_tab_stop_are_used() {
    let mut doc = doc_of(vec![styled("Eins", "Heading1")]);
    style(&mut doc, "Verzeichnis1", "toc 1", None);
    doc.styles.get_mut("Verzeichnis1").unwrap().para.tab_stops = vec![TabStop {
        position_pt: 300.0,
        kind: TabKind::Right,
        leader: TabLeader::None,
    }];
    let doc = with_toc(&doc, ALL);
    assert_eq!(entries(&doc), [("Eins\t1".into(), "Verzeichnis1".into())]);
    let p = doc.paragraph_at_path(&BlockPath::top(0)).unwrap();
    assert!(p.direct_overrides.tab_stops.is_empty());
    assert_eq!(p.props.tab_stops.len(), 1);
    assert_eq!(p.props.tab_stops[0].position_pt, 300.0);
    assert!(!doc.styles.contains_key("TOC1"));
}

/// A document saved before the styles were written: its entries name styles
/// nothing defines and carry their look themselves. An update defines them.
#[test]
fn an_update_defines_the_styles_an_older_save_left_out() {
    let mut doc = with_toc(&doc_of(vec![styled("Two", "Heading2")]), ALL);
    doc.styles.remove("TOC2");
    let (again, changed) = doc.regenerate_tocs(&|_| Some("1".into()));
    assert!(changed);
    assert!(again.styles.contains_key("TOC2"));
}

/* ---- #147: headings in table cells ----------------------------------- */

fn cell(table: u32, row: u32, col: u32, block: u32) -> BlockPath {
    BlockPath {
        steps: vec![
            PathStep::Block(table),
            PathStep::Cell { row, col },
            PathStep::Block(block),
        ],
    }
}

#[test]
fn a_heading_in_a_table_cell_is_listed_at_its_place() {
    let doc = doc_of(vec![
        styled("Before", "Heading1"),
        styled("text", ""),
        styled("After", "Heading1"),
    ])
    .insert_table(BlockPath::top(2), 2, 2);
    let put = |doc: DocumentTree, path: &BlockPath, text: &str, id: &str| {
        doc.with_paragraph(path, |p| {
            p.text = text.into();
            p.style_id = Some(id.into());
        })
        .expect("a cell")
    };
    let doc = put(doc, &cell(2, 0, 1, 0), "In a cell", "Heading2");
    let doc = put(doc, &cell(2, 1, 0, 0), "Below it", "Heading1");
    let doc = with_toc(&doc, ALL);
    assert_eq!(
        entries(&doc),
        [
            ("Before\t1".into(), "TOC1".into()),
            /* Ordinals: Before, text, four cells, After. */
            ("In a cell\t4".into(), "TOC2".into()),
            ("Below it\t5".into(), "TOC1".into()),
            ("After\t7".into(), "TOC1".into()),
        ]
    );
    /* The link leads into the cell. */
    let r = &doc.toc_regions()[0];
    let entry = doc.paragraph_at_path(&BlockPath::top(1)).unwrap();
    let (_, mark) = doc.bookmark(&entry.hyperlinks[0].target[1..]).unwrap();
    assert_eq!(mark.start.path, cell(r.last + 3, 0, 1, 0));

    /* What another cell is merged over does not show. */
    let mut merged = doc.clone();
    let at = (r.last + 3) as usize;
    if let Some(Block::Table(t)) = merged.blocks.get_mut(at) {
        t.rows[1].cells[0].props.v_merge = VMergeRole::Continue;
    }
    let (merged, changed) = merged.regenerate_tocs(&|_| Some("1".into()));
    assert!(changed);
    let texts: Vec<String> = entries(&merged).into_iter().map(|e| e.0).collect();
    assert_eq!(texts, ["Before\t1", "In a cell\t1", "After\t1"]);
}

/* ---- #148: the switches ---------------------------------------------- */

/// `\o` lists the built-in heading styles, `\u` every paragraph with an
/// outline level: a style of one's own with a level is listed by `\u` only.
#[test]
fn heading_styles_and_outline_levels_are_two_switches() {
    let mut doc = doc_of(vec![
        styled("Built in", "Heading1"),
        styled("Own style", "Chapter"),
        styled("Direct", ""),
        styled("Deep", "Heading4"),
    ]);
    style(&mut doc, "Chapter", "Chapter", Some(1));
    if let Some(Block::Paragraph(p)) = doc.blocks.get_mut(2) {
        p.direct_overrides.outline_level = Some(2);
        p.props.outline_level = Some(2);
    }
    assert_eq!(listed(&doc, r#"TOC \o "1-3""#), ["Built in\t1"]);
    assert_eq!(
        listed(&doc, r#"TOC \o "1-3" \u"#),
        ["Built in\t1", "Own style\t2", "Direct\t3"]
    );
    assert_eq!(
        listed(&doc, r"TOC \u"),
        ["Built in\t1", "Own style\t2", "Direct\t3", "Deep\t4"]
    );
    assert_eq!(listed(&doc, r#"TOC \o "2-2" \u"#), ["Own style\t2"]);
}

#[test]
fn styles_of_ones_own_are_listed_at_the_level_the_code_gives_them() {
    let mut doc = doc_of(vec![
        styled("Name", "Title"),
        styled("Part", "Teil"),
        styled("One", "Heading1"),
    ]);
    style(&mut doc, "Title", "Title", None);
    style(&mut doc, "Teil", "Teil, klein", None);
    let with = with_toc(&doc, r#"TOC \o "1-1" \t "Title,2""#);
    assert_eq!(
        entries(&with),
        [
            ("Name\t1".into(), "TOC2".into()),
            ("One\t3".into(), "TOC1".into())
        ]
    );
    /* Where `;` parts the list, a comma belongs to the name. */
    assert_eq!(
        listed(&doc, r#"TOC \t "Title;1;Teil, klein;2""#),
        ["Name\t1", "Part\t2"]
    );
    /* A heading can be given another level. */
    let moved = with_toc(&doc, r#"TOC \o "1-3" \t "Heading1,3""#);
    assert_eq!(entries(&moved), [("One\t3".into(), "TOC3".into())]);
}

#[test]
fn levels_without_a_page_number_and_links_only_where_the_code_asks() {
    let doc = doc_of(vec![styled("One", "Heading1"), styled("Two", "Heading2")]);
    assert_eq!(
        listed(&doc, r#"TOC \o "1-3" \n "2-2" \h"#),
        ["One\t1", "Two"]
    );
    assert_eq!(listed(&doc, r#"TOC \o "1-3" \n"#), ["One", "Two"]);

    let linked = with_toc(&doc, r#"TOC \o "1-3" \h"#);
    let plain = with_toc(&doc, r#"TOC \o "1-3""#);
    for (doc, links) in [(linked, 1), (plain, 0)] {
        let p = doc.paragraph_at_path(&BlockPath::top(0)).unwrap();
        assert_eq!(p.hyperlinks.len(), links);
        /* The number is a `PAGEREF` in both, as Word writes it. */
        let number = p.fields.iter().find(|f| f.is_local()).expect("a PAGEREF");
        assert!(number.instruction.starts_with("PAGEREF _Toc"));
        assert_eq!(p.text.get(number.start as usize..), Some("1"));
        assert!(doc.bookmark(&number.instruction[8..21]).is_some() || !doc.bookmarks().is_empty());
    }
}

#[test]
fn a_separator_stands_in_place_of_the_tab() {
    let doc = doc_of(vec![styled("One", "Heading1")]);
    let doc = with_toc(&doc, r#"TOC \o "1-3" \h \z \p " ""#);
    let p = doc.paragraph_at_path(&BlockPath::top(0)).unwrap();
    assert_eq!(p.text, "One 1");
    assert!(p.props.tab_stops.is_empty());
}

#[test]
fn tabs_and_line_breaks_of_a_heading_stay_where_the_code_keeps_them() {
    let doc = doc_of(vec![styled("One\ttwo\u{2028}three", "Heading1")]);
    assert_eq!(listed(&doc, ALL), ["One two three\t1"]);
    assert_eq!(listed(&doc, r#"TOC \o \w"#), ["One\ttwo three\t1"]);
    assert_eq!(listed(&doc, r#"TOC \o \x"#), ["One two\u{2028}three\t1"]);
}

#[test]
fn a_bookmark_bounds_what_is_listed() {
    let doc = doc_of(vec![
        styled("Alpha", "Heading1"),
        styled("Beta", "Heading1"),
        styled("Gamma", "Heading1"),
        styled("Delta", "Heading1"),
    ]);
    let mark = |from: (u32, u32), to: (u32, u32)| {
        let at = |(b, o)| LogicalPos::new(BlockPath::top(b), o);
        doc.with_bookmark(&StoryRef::body(), "Part", &at(from), &at(to))
            .expect("marked")
    };
    let code = r#"TOC \o "1-3" \h \b part"#;
    assert_eq!(listed(&mark((1, 0), (2, 5)), code), ["Beta\t2", "Gamma\t3"]);
    /* It begins behind one heading and ends in front of another. */
    assert_eq!(listed(&mark((0, 5), (2, 0)), code), ["Beta\t2"]);
    /* A part of a heading is enough. */
    assert_eq!(listed(&mark((1, 2), (1, 3)), code), ["Beta\t2"]);
    assert_eq!(listed(&doc, code), [NO_ENTRIES_TEXT], "no such bookmark");
}

/// A paragraph with the `TC` fields `codes` (offset, code), as the reader
/// keeps them.
fn marked(text: &str, style: &str, codes: &[(u32, &str)]) -> Block {
    let Block::Paragraph(mut p) = styled(text, style) else {
        unreachable!()
    };
    let field = |code: &str| {
        let code = code.replace('&', "&amp;").replace('"', "&quot;");
        format!(
            "<w:r><w:rPr><w:vanish/></w:rPr><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r>\
             <w:instrText xml:space=\"preserve\"> {code} </w:instrText></w:r><w:r>\
             <w:fldChar w:fldCharType=\"end\"/></w:r>"
        )
    };
    p.source_markup = Some(Box::new(SourceMarkup {
        text_len: p.text.len() as u32,
        markers: codes
            .iter()
            .map(|&(at, code)| SourceMarker {
                at,
                xml: field(code).into_bytes(),
                role: MarkerRole::Content,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }));
    Block::Paragraph(p)
}

#[test]
fn entries_marked_in_the_text_are_listed_beside_the_headings() {
    let doc = doc_of(vec![
        styled("One", "Heading1"),
        marked(
            "some text",
            "",
            &[
                (4, r#"TC "Marked & kept" \f C \l "2""#),
                (9, r#"TC "A map" \f m"#),
            ],
        ),
        marked("Two", "Heading1", &[(3, r#"TC "Also this" \n \l 3"#)]),
    ]);
    let all = with_toc(&doc, r#"TOC \f \o "1-3" \h"#);
    assert_eq!(
        entries(&all),
        [
            ("One\t1".into(), "TOC1".into()),
            ("Marked & kept\t2".into(), "TOC2".into()),
            ("Two\t3".into(), "TOC1".into()),
            ("Also this".into(), "TOC3".into()),
        ]
    );
    /* A list of its own, and the levels of `\l`. */
    assert_eq!(listed(&doc, r"TOC \f m \h"), ["A map\t2"]);
    assert_eq!(listed(&doc, r#"TOC \l "1-2""#), ["Marked & kept\t2"]);
    /* Without a switch for them they are not listed. */
    assert_eq!(listed(&doc, ALL), ["One\t1", "Two\t3"]);
    /* Two entries of one paragraph share its bookmark. */
    let mut names = Vec::new();
    for_each_paragraph_nested(all.blocks.iter(), &mut |_, p| names.push(p.bookmarks.len()));
    assert_eq!(names[4..], [1, 1, 1]);
}

/// The text of an entry may come from a field inside its code.
#[test]
fn a_field_in_the_code_of_an_entry_counts_with_its_result() {
    let run = |inner: &str| format!("<w:r>{inner}</w:r>");
    let mark = |kind: &str| run(&format!("<w:fldChar w:fldCharType=\"{kind}\"/>"));
    let code = |text: &str| run(&format!("<w:instrText>{text}</w:instrText>"));
    let xml = [
        mark("begin"),
        code(" TC \"Table "),
        mark("begin"),
        code(" SEQ Table "),
        mark("separate"),
        run("<w:t>4</w:t>"),
        mark("end"),
        code("\" \\f t "),
        mark("end"),
    ]
    .concat();
    let Block::Paragraph(mut p) = marked("x", "", &[(1, "TC")]) else {
        unreachable!()
    };
    p.source_markup.as_mut().unwrap().markers[0].xml = xml.into_bytes();
    let entries = p.tc_fields();
    assert_eq!(entries.len(), 1);
    assert_eq!((entries[0].text.as_str(), entries[0].level), ("Table 4", 1));
    assert_eq!(entries[0].list, "t");
}

/* ---- #984: the closing mark ------------------------------------------ */

#[test]
fn a_tracked_change_beside_the_closing_mark_leaves_it() {
    /* Word's shape: the end stands in front of the text below the entries. */
    let mut doc = with_toc(&doc_of(vec![styled("Below it", "Heading1")]), ALL);
    let at_end = Field {
        start: 0,
        end: 0,
        instruction: String::new(),
        span: Some(FieldSpan::Tail),
        source: None,
    };
    for (b, p) in doc.blocks.iter_mut().enumerate() {
        if let Block::Paragraph(p) = p {
            p.fields.retain(|f| f.span != Some(FieldSpan::Tail));
            if b == 1 {
                p.fields.push(at_end.clone());
            }
        }
    }
    let closed = |d: &DocumentTree, what: &str| {
        let r = &d.toc_regions()[0];
        assert!(r.closed && r.tail_kept && r.last == 1, "{what}: {r:?}");
        assert_eq!(r.tail_end, 0, "{what}");
    };
    closed(&doc, "at first");
    let at = |o| LogicalPos::new(BlockPath::top(1), o);
    let by = || ("R".to_owned(), "2026-12-24T09:00:00Z".to_owned());

    let (a, d) = by();
    let typed = doc.tracked_insert_text(at(0), "x", a, d);
    closed(&typed, "typed");
    let (a, d) = by();
    closed(
        &typed.tracked_delete_range(at(0), at(1), a, d),
        "taken back",
    );
    closed(&typed.resolve_all_revisions(false), "rejected");
    closed(&typed.resolve_all_revisions(true), "accepted");

    let (a, d) = by();
    let deleted = doc.tracked_delete_range(at(0), at(5), a, d);
    closed(&deleted, "marked deleted");
    let accepted = deleted.resolve_all_revisions(true);
    closed(&accepted, "deleted for good");
    assert_eq!(
        accepted.paragraph_at_path(&BlockPath::top(1)).unwrap().text,
        " it"
    );

    /* The opening mark, when the entry it stands in goes. */
    let (a, d) = by();
    let top = |o| LogicalPos::new(BlockPath::top(0), o);
    let gone = doc
        .tracked_delete_range(top(0), top(8), a, d)
        .resolve_all_revisions(true);
    closed(&gone, "the entry deleted");
    let (again, changed) = gone.regenerate_tocs(&|_| Some("1".into()));
    assert!(changed);
    assert_eq!(entries(&again)[0].0, "Below it\t1");
}

/// Issue #1111 — the numbers follow the edge of the text, and Word's own
/// place for them, half a point in front of it, is no reason to write.
#[test]
fn the_page_numbers_stand_at_the_edge_the_text_has_now() {
    let doc = doc_of(vec![styled("One", "Heading1"), styled("Two", "Heading2")]);
    let doc = with_toc(&doc, ALL);
    let pages = |at: TocPlace| Some((at.paragraph + 1).to_string());
    let stops = |doc: &DocumentTree| {
        let entry = |b| doc.paragraph_at_path(&BlockPath::top(b)).expect("an entry");
        [0, 1].map(|b| entry(b).props.tab_stops[0].position_pt)
    };
    let edge = doc.section_for_block(0).column_width_pt();
    assert_eq!(stops(&doc), [edge; 2]);

    let moved = |by: f32| {
        let paths = [0, 1].map(BlockPath::top);
        let moved = doc.with_paragraphs(&paths, |_, p| {
            p.direct_overrides.tab_stops[0].position_pt += by;
            p.props.tab_stops[0].position_pt += by;
        });
        moved.expect("two entries")
    };
    assert!(!moved(-0.5).regenerate_tocs(&pages).1, "as Word writes it");
    let (updated, changed) = moved(-180.0).regenerate_tocs(&pages);
    assert!(changed);
    assert_eq!(stops(&updated), [edge; 2]);
}
