//! Headers and footers, notes, comments, bookmarks, fields and links, the
//! document's and the sections' properties (issues #578, #577, #873), over
//! files built in memory by [`crate::test_builder`]. Every document is saved
//! as a `.docx` and read again too.

use engine::{
    Block, DocumentTree, FieldSpan, InlineKind, LineNumberRestart, NoteKind, NoteNumRestart,
    NotePosition, PageBorderDisplay, PageBorderOffset, PageNumFormat, Paragraph, SectionProps,
};

use crate::describe::assert_survives_a_save;
use crate::test_builder::stories::{
    BookmarkSpec, CommentSpec, NoteSpec, comment_story, dttm, note_story,
};
use crate::test_builder::{DocSpec, Encoding, Para, PieceSpec, Run, build, run, sprm, streams};
use crate::{DocImport, LegacyContent, NotImported, read_doc};

/// The built document, which leaves nothing out and survives a save.
#[track_caller]
fn import(spec: &DocSpec) -> DocImport {
    let import = read_doc(&build(spec)).expect("the built document imports");
    assert_eq!(import.not_imported, Vec::new());
    assert_survives_a_save(&import.document);
    import
}

/// The text of `blocks`: paragraphs by `|`, a table's cells by `/`.
fn text(blocks: &[Block]) -> String {
    let of = |b: &Block| match b {
        Block::Paragraph(p) => p.text.clone(),
        Block::Table(t) => {
            let cells = t.rows.iter().flat_map(|r| &r.cells);
            let cells: Vec<String> = cells.map(|c| text(&c.blocks)).collect();
            format!("[{}]", cells.join("/"))
        }
    };
    blocks.iter().map(of).collect::<Vec<_>>().join("|")
}

fn body(d: &DocumentTree) -> Vec<&Paragraph> {
    fn own(b: &Block) -> Option<&Paragraph> {
        match b {
            Block::Paragraph(p) => Some(p),
            Block::Table(_) => None,
        }
    }
    d.blocks.iter().filter_map(own).collect()
}

/// The stories a section names: default, first and even header, then the
/// same footers. `-` where it takes the one of the section before.
fn bands(d: &DocumentTree, s: &SectionProps) -> [String; 6] {
    let (h, f) = (&s.header_refs, &s.footer_refs);
    [
        (&h.default, &d.headers),
        (&h.first, &d.headers),
        (&h.even, &d.headers),
        (&f.default, &d.footers),
        (&f.first, &d.footers),
        (&f.even, &d.footers),
    ]
    .map(|(rid, stories)| {
        rid.as_ref()
            .map_or("-".into(), |rid| text(&stories[rid.as_str()]))
    })
}

fn special(c: char) -> Run {
    run(&c.to_string(), sprm::special(true))
}

fn plain(text: &str) -> Run {
    run(text, Vec::new())
}

/// The characters of a field: its instruction and what it last showed.
fn field(instruction: &str, result: &str) -> Vec<Run> {
    vec![
        special('\u{13}'),
        plain(instruction),
        special('\u{14}'),
        plain(result),
        special('\u{15}'),
    ]
}

fn para(runs: impl IntoIterator<Item = Vec<Run>>) -> Para {
    Para::new(runs.into_iter().flatten().collect(), Vec::new())
}

/// Two sections: the first with every kind of header and footer, the second
/// with a header of its own and an empty footer.
fn banded() -> DocSpec {
    let story = |text: &str| vec![Para::plain(text)];
    let mut spec = DocSpec::new(vec![
        Para {
            mark: '\u{C}',
            ..Para::plain("One")
        },
        Para::plain("Two"),
    ]);
    spec.sections = vec![
        (4, sprm::title_page(true)),
        (
            8,
            [sprm::title_page(false), sprm::section_start(2)].concat(),
        ),
    ];
    spec.headers = vec![Vec::new(); 6];
    spec.headers.extend([
        story("even header"),
        story("odd header"),
        story("even footer"),
        vec![para([vec![plain("Page ")], field(" PAGE ", "1")])],
        story("first header"),
        story("first footer"),
        Vec::new(),
        story("second header"),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    ]);
    spec
}

#[test]
fn each_section_names_its_headers_and_footers() {
    let d = import(&banded()).document;
    let first = body(&d)[0].section_end.as_deref().expect("a section mark");
    assert!(first.title_pg);
    assert_eq!(
        bands(&d, first),
        [
            "odd header",
            "first header",
            "even header",
            "Page 1",
            "first footer",
            "even footer"
        ]
    );
    assert!(!d.body_section.title_pg);
    assert_eq!(
        bands(&d, &d.body_section),
        ["second header", "-", "-", "-", "-", "-"]
    );
    let rid = first.footer_refs.default.as_ref().expect("a footer");
    let Block::Paragraph(footer) = &d.footers[rid][0] else {
        panic!("a paragraph");
    };
    assert_eq!(footer.fields.len(), 1, "{:?}", footer.fields);
    assert_eq!(footer.fields[0].instruction, "PAGE");
    assert_eq!((footer.fields[0].start, footer.fields[0].end), (5, 6));
}

#[test]
fn a_header_holds_tables_and_is_formatted_like_the_text() {
    let mut spec = DocSpec::new(vec![Para::plain("Body")]);
    spec.headers = vec![Vec::new(); 7];
    spec.headers.push(vec![
        Para::cell("Left", Vec::new()),
        Para::cell("Right", sprm::jc(2)),
        Para::row_end(sprm::def_table(&[0, 2880, 5760], &[])),
        Para::new(vec![run("Bold", sprm::bold(true))], sprm::jc(1)),
    ]);
    /* A document without a section table is one section all the same. */
    let d = import(&spec).document;
    let rid = d.body_section.header_refs.default.as_ref().expect("one");
    let story = &d.headers[rid];
    assert_eq!(text(story), "[Left/Right]|Bold");
    let Block::Paragraph(p) = &story[1] else {
        panic!("a paragraph");
    };
    assert_eq!(p.props.alignment, Some(engine::Alignment::Center));
    assert_eq!(p.spans[0].style.bold, Some(true));
}

/// Two numbered footnotes (the second in a table cell), one with a mark of
/// its own, and an endnote.
fn noted() -> DocSpec {
    let raised = [sprm::special(true), sprm::vert_align(1)].concat();
    let reference = || run("\u{2}", raised.clone());
    let mut spec = DocSpec::new(vec![
        Para::new(
            vec![
                plain("First"),
                reference(),
                plain(" own"),
                run("*", sprm::vert_align(1)),
                plain(" end"),
                reference(),
            ],
            Vec::new(),
        ),
        Para::new(vec![plain("cell"), reference()], sprm::in_table(true)),
        Para::row_end(sprm::def_table(&[0, 2880], &[])),
        Para::plain("After"),
    ]);
    spec.paragraphs[1].mark = '\u{7}';
    let first = spec.cp_of("\u{2}");
    let star = spec.cp_of("*");
    let end = spec.cp_of(" end") + 4;
    let cell = spec.cp_of("cell") + 4;
    let note = |cp, numbered, paragraphs| NoteSpec {
        cp,
        numbered,
        paragraphs,
    };
    spec.footnotes = vec![
        note(first, true, note_story(&["one", "more of it"])),
        note(star, false, vec![Para::plain("* mine")]),
        note(cell, true, note_story(&["three"])),
    ];
    spec.endnotes = vec![note(end, true, note_story(&["the end"]))];
    spec
}

#[test]
fn footnotes_and_endnotes_stand_where_the_text_refers_to_them() {
    let d = import(&noted()).document;
    let p = body(&d)[0];
    assert_eq!(p.text, "First\u{FFFC} own\u{FFFC}* end\u{FFFC}");
    let kinds: Vec<_> = p.inline_objects.iter().map(|o| (o.at, &o.kind)).collect();
    assert_eq!(
        kinds,
        vec![
            (
                5,
                &InlineKind::FootnoteRef {
                    id: 1,
                    custom_mark_follows: false
                }
            ),
            (
                12,
                &InlineKind::FootnoteRef {
                    id: 2,
                    custom_mark_follows: true
                }
            ),
            (
                20,
                &InlineKind::EndnoteRef {
                    id: 1,
                    custom_mark_follows: false
                }
            ),
        ]
    );
    let Block::Table(t) = &d.blocks[1] else {
        panic!("a table");
    };
    let Block::Paragraph(in_cell) = &t.rows[0].cells[0].blocks[0] else {
        panic!("a paragraph");
    };
    assert_eq!(in_cell.text, "cell\u{FFFC}");
    assert_eq!(
        text(&d.footnote_stories[&1].body),
        "\u{FFFC} one|more of it"
    );
    assert_eq!(text(&d.footnote_stories[&2].body), "* mine");
    assert_eq!(text(&d.footnote_stories[&3].body), "\u{FFFC} three");
    assert_eq!(text(&d.endnote_stories[&1].body), "\u{FFFC} the end");
    let Block::Paragraph(own) = &d.endnote_stories[&1].body[0] else {
        panic!("a paragraph");
    };
    let mark = InlineKind::NoteSelfRef {
        kind: NoteKind::Endnote,
    };
    assert_eq!(own.inline_objects[0].kind, mark);
}

/// Two comments: one on a word, one answering it; one of them in a cell.
fn commented() -> DocSpec {
    let mut spec = DocSpec::new(vec![
        Para::new(
            vec![plain("Look here please"), special('\u{5}')],
            Vec::new(),
        ),
        Para::new(vec![plain("cell"), special('\u{5}')], sprm::in_table(true)),
        Para::row_end(sprm::def_table(&[0, 2880], &[])),
        Para::plain("After"),
    ]);
    spec.paragraphs[1].mark = '\u{7}';
    spec.n_fib = 0x0101;
    spec.comment_authors = vec!["Alpha <A&B>".into(), "بيتا".into()];
    spec.comments = vec![
        CommentSpec {
            cp: spec.cp_of("\u{5}"),
            author: 1,
            about: Some(spec.cps_of("here")),
            paragraphs: comment_story(&["Why\there?", "Second line"]),
            dttm: dttm(2003, 12, 24, 6, 18),
            parent: 0,
        },
        CommentSpec {
            cp: spec.cp_of("cell") + 4,
            author: 0,
            about: None,
            paragraphs: comment_story(&["Because"]),
            dttm: 0,
            parent: -1,
        },
    ];
    spec
}

#[test]
fn comments_keep_their_author_date_text_and_what_they_are_about() {
    let d = import(&commented()).document;
    assert_eq!(body(&d)[0].text, "Look here please");
    let said = |id: u32| {
        let c = &d.comment_defs[&id];
        let paragraphs: Vec<&str> = c.paragraphs.iter().map(String::as_str).collect();
        (c.author.as_str(), c.date.as_str(), paragraphs, c.parent_id)
    };
    assert_eq!(
        said(0),
        (
            "بيتا",
            "2003-12-24T06:18:00Z",
            vec!["Why here?", "Second line"],
            None
        )
    );
    assert_eq!(said(1), ("Alpha <A&B>", "", vec!["Because"], Some(0)));
    let ranges: Vec<_> = d
        .comment_ranges
        .iter()
        .map(|r| (r.id, r.start.offset, r.end.offset, r.start.path.steps.len()))
        .collect();
    assert_eq!(ranges, vec![(0, 5, 9, 1), (1, 4, 4, 3)]);
}

#[test]
fn a_file_of_word_97_has_comments_without_dates() {
    let mut spec = commented();
    spec.n_fib = 0x00C1;
    let d = import(&spec).document;
    assert_eq!(d.comment_defs[&0].date, "");
    assert_eq!(d.comment_defs[&0].author, "بيتا");
    assert_eq!(d.comment_defs[&1].parent_id, None);
    /* Issue #1211 — a `.docx` made of it does not say either: an empty
    `w:date` is no date. */
    let saved = format_docx::save_docx(&d).expect("it saves");
    let saved = format_docx::read_docx(&saved).expect("it opens");
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let part = |name: &str| {
        let mut parts = saved.other_entries.iter();
        let found = parts.find(|(entry, _)| entry == name);
        text(&found.expect("the part is there").1)
    };
    assert!(part("word/comments.xml").contains("w:author=\"بيتا\""));
    for (name, bytes) in &saved.other_entries {
        assert!(!text(bytes).contains("w:date="), "{name}");
    }
}

#[test]
fn bookmarks_surround_the_same_text() {
    let mut spec = DocSpec::new(vec![
        Para::plain("Chapter One"),
        Para::plain("to the next"),
        Para::cell("a", Vec::new()),
        Para::cell("b", Vec::new()),
        Para::row_end(sprm::def_table(&[0, 1440, 2880], &[])),
        Para::plain("last"),
    ]);
    let mark = |name: &str, cps, columns| BookmarkSpec {
        name: name.into(),
        cps,
        columns,
    };
    let heading = spec.cps_of("Chapter One");
    let across = spec.cp_of("One")..spec.cp_of(" the next");
    let row = spec.cp_of("a\u{7}")..spec.cp_of("last");
    let point = spec.cp_of("last");
    spec.bookmarks = vec![
        mark("_Toc12345", heading, None),
        mark("spot \"<1>\"", across, None),
        mark("column", row, Some((1, 2))),
        mark("point", point..point, None),
    ];
    let d = import(&spec).document;
    let markers = |p: &Paragraph| -> Vec<(u32, String)> {
        let all = p.source_markup.iter().flat_map(|m| &m.markers);
        all.map(|m| (m.at, String::from_utf8(m.xml.clone()).expect("text")))
            .collect()
    };
    let ps = body(&d);
    assert_eq!(ps[0].bookmarks.len(), 1);
    assert_eq!(ps[0].bookmarks[0].name, "_Toc12345");
    assert_eq!(
        markers(ps[0]),
        vec![(
            8,
            "<w:bookmarkStart w:id=\"2\" w:name=\"spot &quot;&lt;1&gt;&quot;\"/>".into()
        )]
    );
    assert_eq!(
        markers(ps[1]),
        vec![(2, "<w:bookmarkEnd w:id=\"2\"/>".into())]
    );
    let Block::Table(t) = &d.blocks[2] else {
        panic!("a table");
    };
    let Block::Paragraph(a) = &t.rows[0].cells[0].blocks[0] else {
        panic!("a paragraph");
    };
    assert_eq!(
        markers(a),
        vec![(
            0,
            "<w:bookmarkStart w:id=\"3\" w:name=\"column\" w:colFirst=\"1\" w:colLast=\"1\"/>"
                .into()
        )]
    );
    assert_eq!(
        markers(ps[2]),
        vec![
            (0, "<w:bookmarkEnd w:id=\"3\"/>".into()),
            (0, "<w:bookmarkStart w:id=\"4\" w:name=\"point\"/>".into()),
            (0, "<w:bookmarkEnd w:id=\"4\"/>".into()),
        ]
    );
}

#[test]
fn links_go_where_the_field_says_and_nested_fields_flatten() {
    let link = |instruction: &str, shown: &str| para([field(instruction, shown)]);
    let spec = DocSpec::new(vec![
        link(" HYPERLINK \"https://example.com/a?b=1\" ", "a page"),
        link(" HYPERLINK \\l \"mark1\" \\o \"A tip\" ", "a place"),
        link(" HYPERLINK \"https://example.com/b\" \\l \"part\" ", "both"),
        para([
            vec![special('\u{13}'), plain(" IF ")],
            field(" PAGE ", "2"),
            vec![
                plain(" > 1 \"yes\" \"no\" "),
                special('\u{14}'),
                plain("yes"),
                special('\u{15}'),
                plain(" end"),
            ],
        ]),
        /* A field that never showed anything is no text. */
        para([
            vec![plain("a"), special('\u{13}'), plain(" SET x 1 ")],
            vec![special('\u{15}'), plain("b")],
        ]),
    ]);
    let d = import(&spec).document;
    let ps = body(&d);
    let target = |i: usize| -> &str { &ps[i].hyperlinks[0].target };
    assert_eq!(target(0), "https://example.com/a?b=1");
    assert_eq!(target(1), "#mark1");
    let tip = ps[1].hyperlinks[0]
        .attrs
        .iter()
        .find(|a| a.name == "w:tooltip");
    assert_eq!(tip.map(|a| a.value.as_str()), Some("A tip"));
    assert_eq!(target(2), "https://example.com/b#part");
    assert_eq!(ps[3].text, "yes end");
    assert_eq!(
        ps[3].fields[0].instruction,
        "IF { PAGE } > 1 \"yes\" \"no\""
    );
    assert_eq!(ps[4].text, "ab");
    assert!(ps.iter().all(|p| p.fields.len() + p.hyperlinks.len() <= 1));
}

#[test]
fn a_table_of_contents_is_one_field_over_its_paragraphs() {
    let entry = |link: &str, text: &str, page: &str| {
        let mut runs = vec![
            special('\u{13}'),
            plain(&format!(" HYPERLINK \\l \"{link}\" ")),
            special('\u{14}'),
            plain(&format!("{text}\t")),
        ];
        runs.extend(field(&format!(" PAGEREF {link} \\h "), page));
        runs.push(special('\u{15}'));
        runs
    };
    let spec = DocSpec::new(vec![
        para([
            vec![
                special('\u{13}'),
                plain(" TOC \\o \"1-3\" \\h "),
                special('\u{14}'),
            ],
            entry("_Toc1", "One", "1"),
        ]),
        para([entry("_Toc2", "Two", "5"), vec![special('\u{15}')]]),
        Para::plain("Text"),
    ]);
    let d = import(&spec).document;
    let ps = body(&d);
    assert_eq!(
        (ps[0].text.as_str(), ps[1].text.as_str()),
        ("One\t1", "Two\t5")
    );
    let spans = |p: &Paragraph| -> Vec<_> {
        let of = |f: &engine::Field| (f.instruction.clone(), f.span);
        p.fields.iter().map(of).collect()
    };
    let head = ("TOC \\o \"1-3\" \\h".to_owned(), Some(FieldSpan::Head));
    assert!(spans(ps[0]).contains(&head), "{:?}", spans(ps[0]));
    let tail = (String::new(), Some(FieldSpan::Tail));
    assert!(spans(ps[1]).contains(&tail), "{:?}", spans(ps[1]));
    assert_eq!(ps[1].hyperlinks[0].target, "#_Toc2");
}

#[test]
fn the_document_properties_are_the_settings() {
    let mut spec = noted();
    let mut dop = vec![0u8; 610];
    dop[0] = 0x01 | 1 << 5; // fFacingPages, fpc 1
    dop[5] = 0x18; // fHyphCapitals, fAutoHyphen
    dop[6] = 0x20; // fMirrorMargins
    dop[9] = 0x20; // copts60: fExpShRtn
    dop[10..12].copy_from_slice(&567u16.to_le_bytes()); // dxaTab
    dop[14..16].copy_from_slice(&425u16.to_le_bytes()); // dxaHotZ
    dop[16..18].copy_from_slice(&3u16.to_le_bytes()); // cConsecHypLim
    dop[54] = 3; // epc
    dop[83] = 0x80; // iGutterPos
    dop[512] = 0x04; // fDontUseHTMLParagraphAutoSpacing
    spec.dop = dop.clone();
    spec.n_fib = 0x0101;
    let s = import(&spec).document.settings;
    assert!(s.even_and_odd_headers && s.mirror_margins && s.gutter_at_top);
    assert!(s.auto_hyphenation && !s.do_not_hyphenate_caps);
    assert!(!s.do_not_expand_shift_return && s.no_html_auto_spacing);
    assert_eq!(s.default_tab_stop, Some(567));
    assert_eq!(s.hyphenation_zone, Some(425));
    assert_eq!(s.consecutive_hyphen_limit, Some(3));
    assert_eq!(s.compatibility_mode, Some(11));
    assert!(!s.track_revisions);

    /* The numbering of the notes: the sections' affair since Word 2002, the
    document's before. */
    dop[0] = 2 << 5; // fpc: beneath the text
    dop[2] = 2 | 5 << 2; // rncFtn, nFtn
    dop[52] = 1 | 4 << 2; // rncEdn, nEdn
    dop[54] = 0; // epc: the section's end
    dop[492] = 1; // nfcFtnRef: upper roman
    dop[494] = 4; // nfcEdnRef: lower letter
    spec.dop = dop;
    let d = import(&spec).document;
    assert_eq!(d.footnote_props, engine::NoteProps::default());
    assert_eq!(d.endnote_props.position, Some(NotePosition::SectEnd));
    assert_eq!(d.endnote_props.num_format, Some(PageNumFormat::LowerRoman));
    spec.n_fib = 0x00C1;
    let d = import(&spec).document;
    let f = d.footnote_props;
    assert_eq!(f.position, Some(NotePosition::BeneathText));
    assert_eq!(f.num_restart, Some(NoteNumRestart::EachPage));
    assert_eq!(f.num_start, Some(5));
    assert_eq!(f.num_format, Some(PageNumFormat::UpperRoman));
    let e = d.endnote_props;
    assert_eq!(e.num_restart, Some(NoteNumRestart::EachSect));
    assert_eq!(e.num_start, Some(4));
    assert_eq!(e.num_format, Some(PageNumFormat::LowerLetter));
}

#[test]
fn a_section_numbers_its_pages_and_lines_and_has_borders() {
    let mut spec = DocSpec::new(vec![Para::plain("Text")]);
    let edge = sprm::brc80(8, 3, 6); // 1 pt, double, red
    let sepx = [
        sprm::page_numbers(2, Some(5)),
        sprm::line_numbers(5, 1, 360, 10),
        sprm::page_border80(0, [edge[0], edge[1], edge[2], 24]),
        sprm::page_border80(1, sprm::brc80(12, 0xA0, 0)),
        /* Offset from the page edge, behind the text, first page only. */
        sprm::page_border_properties(1 | 1 << 3 | 1 << 5),
    ];
    spec.sections = vec![(5, sepx.concat())];
    let s = import(&spec).document.body_section;
    assert_eq!(s.page_num.format, PageNumFormat::LowerRoman);
    assert_eq!(s.page_num.start, Some(5));
    let lines = s.line_numbering.expect("line numbers");
    assert_eq!((lines.count_by, lines.start), (5, 10));
    assert_eq!(lines.distance_pt, Some(18.0));
    assert_eq!(lines.restart, LineNumberRestart::NewSection);
    let b = s.page_borders.expect("borders");
    assert_eq!(b.offset_from, PageBorderOffset::Page);
    assert_eq!(b.display, PageBorderDisplay::FirstPage);
    let top = b.top.as_ref().expect("a top edge");
    assert_eq!(top.style, engine::BorderStyle::Double);
    assert_eq!((top.size_eighth_pt, top.space_pt), (8, Some(24)));
    assert!(b.left.is_some() && b.right.is_none() && b.bottom.is_none());
}

#[test]
fn a_story_reads_the_same_from_scattered_pieces() {
    let whole = noted();
    let mut cut = whole.clone();
    let total = cut.ccp_total();
    let piece = |cps| PieceSpec {
        cps,
        encoding: Encoding::Utf16,
        prm: 0,
    };
    let mut cps = vec![piece(7); (total / 7) as usize];
    cps.push(piece(total % 7));
    cut.physical_order = (0..cps.len()).rev().collect();
    cut.pieces = cps;
    cut.fast_saved = true;
    crate::describe::assert_same(&import(&whole).document, &import(&cut).document);
}

/// Where the pair `i` of a built file is, and its `(fc, lcb)`.
fn pair(word: &[u8], i: usize) -> (usize, u32, u32) {
    let at = 0x9A + 8 * i;
    let dword = |at: usize| u32::from_le_bytes(word[at..at + 4].try_into().expect("four"));
    (at, dword(at), dword(at + 4))
}

/// The file of `spec` after `change` had its way with its two streams.
fn changed(spec: &DocSpec, change: impl FnOnce(&mut Vec<u8>, &mut Vec<u8>)) -> Vec<u8> {
    let (mut word, mut table) = streams(spec);
    change(&mut word, &mut table);
    format_docx::opc::cfb::test_writer::build(&[("WordDocument", &word), ("1Table", &table)])
}

#[test]
fn a_damaged_list_of_stories_is_reported_and_costs_only_itself() {
    for (spec, i, content) in [
        (noted(), 2, LegacyContent::Notes),
        (noted(), 47, LegacyContent::Notes),
        (commented(), 5, LegacyContent::Comments),
        (commented(), 37, LegacyContent::Comments),
        (banded(), 11, LegacyContent::HeadersFooters),
    ] {
        let text = |d: &DocumentTree| -> String {
            body(d)
                .iter()
                .map(|p| p.text.replace('\u{FFFC}', ""))
                .collect()
        };
        let whole = text(&import(&spec).document);
        for (fc, lcb) in [(u32::MAX, 8u32), (0x7FFF_FFFF, 0x7FFF_FFFF), (0, 7)] {
            let bytes = changed(&spec, |word, _| {
                let (at, _, _) = pair(word, i);
                word[at..at + 4].copy_from_slice(&fc.to_le_bytes());
                word[at + 4..at + 8].copy_from_slice(&lcb.to_le_bytes());
            });
            let got = read_doc(&bytes).expect("it opens");
            assert_eq!(text(&got.document), whole, "pair {i}");
            assert!(
                got.not_imported.iter().any(|n| n.content == content),
                "pair {i}: {:?}",
                got.not_imported
            );
            assert_survives_a_save(&got.document);
        }
    }
}

#[test]
fn positions_that_lead_nowhere_are_held_to_their_part() {
    for spec in [noted(), commented(), banded()] {
        for i in [2, 3, 4, 5, 11, 42, 43, 46, 47] {
            for value in [0u32, 1, 0x7FFF_FFFF, u32::MAX] {
                let bytes = changed(&spec, |word, table| {
                    let (_, fc, lcb) = pair(word, i);
                    let cps = table.get_mut(fc as usize..(fc + lcb.min(12)) as usize);
                    for cp in cps.into_iter().flat_map(|b| b.chunks_exact_mut(4)) {
                        cp.copy_from_slice(&value.to_le_bytes());
                    }
                });
                if let Ok(got) = read_doc(&bytes) {
                    let saved = format_docx::save_docx(&got.document).expect("it saves");
                    format_docx::read_docx(&saved).expect("it opens");
                }
            }
        }
    }
}

#[test]
fn a_reference_without_a_note_is_reported() {
    let spec = DocSpec::new(vec![Para::new(
        vec![plain("a"), special('\u{2}'), plain("b")],
        Vec::new(),
    )]);
    let got = read_doc(&build(&spec)).expect("it opens");
    assert_eq!(body(&got.document)[0].text, "ab");
    let lost = NotImported {
        content: LegacyContent::Notes,
        count: 1,
    };
    assert_eq!(got.not_imported, vec![lost]);
}
