//! Tracked changes (issue #1081) and styles applied over older formatting
//! (issue #1093), over files built in memory. Every document is saved as a
//! `.docx` and read again too.

use engine::RevisionKind::{Delete, FormatChange, Insert};
use engine::{Block, DocumentTree, Paragraph, Revision, RevisionKind, SpanStyle, Table};

use crate::describe::assert_survives_a_save;
use crate::test_builder::lists::{LevelSpec, ListsSpec};
use crate::test_builder::stories::{CommentSpec, NoteSpec, comment_story, dttm, note_story};
use crate::test_builder::{
    DocSpec, ISTD_NIL, Para, PieceSpec, Run, StyleSheetSpec, StyleSpec, Tc, build, changes, run,
    sprm, streams, styled_sample,
};
use crate::{LegacyContent, NotImported, read_doc};

#[track_caller]
fn import(spec: &DocSpec) -> DocumentTree {
    let import = read_doc(&build(spec)).expect("the built document imports");
    assert_eq!(import.not_imported, Vec::<NotImported>::new());
    assert_survives_a_save(&import.document);
    import.document
}

fn body(d: &DocumentTree) -> Vec<&Paragraph> {
    d.blocks.iter().filter_map(Block::as_paragraph).collect()
}

/// `paragraphs` in the styles of [`styled_sample`].
fn styled(paragraphs: Vec<Para>) -> DocSpec {
    DocSpec {
        paragraphs,
        ..styled_sample()
    }
}

/// The same with a list of bullets.
fn listed(paragraphs: Vec<Para>) -> DocSpec {
    DocSpec {
        lists: ListsSpec {
            lists: vec![vec![LevelSpec::new(0x17, "•")]],
            overrides: vec![(0, Vec::new())],
        },
        ..styled(paragraphs)
    }
}

/// A list item with an indent, borders, shading, a tab stop and its own
/// spacing.
fn much() -> Vec<u8> {
    [
        sprm::list(1),
        sprm::list_level(0),
        sprm::indent_start(1440),
        sprm::paragraph_border80(0, sprm::brc80(8, 1, 1)),
        sprm::paragraph_shading([0xFF, 0xFF, 0]),
        sprm::tabs_papx(&[], &[(2880, 0)]),
        sprm::space_after(480),
        sprm::keep_lines(true),
    ]
    .concat()
}

#[test]
fn a_style_applied_later_takes_the_formatting_before_it_away() {
    let restyled = [
        much(),
        changes::paragraph_wall(true),
        sprm::paragraph_style(1),
    ]
    .concat();
    let centred = [restyled.clone(), sprm::jc(1)].concat();
    let plain = || vec![run("Chapter", Vec::new())];
    let cell = Para::cell("Chapter", restyled.clone());
    let d = import(&listed(vec![
        Para::new(plain(), Vec::new()).styled(1),
        Para::new(plain(), restyled),
        Para::new(plain(), centred),
        cell,
        Para::row_end(sprm::def_table(&[0, 4000], &[Default::default()])),
        Para::new(vec![run("item", Vec::new())], much()),
    ]));
    let [heading, restyled, centred, _] = body(&d)[..] else {
        panic!("{:?}", body(&d))
    };
    let formatting = |p: &Paragraph| (p.style_id.clone(), p.props.clone(), p.list_item);
    assert_eq!(formatting(heading).0.as_deref(), Some("Heading1"));
    assert_eq!(formatting(restyled), formatting(heading));
    assert_eq!(centred.props.alignment, Some(engine::Alignment::Center));
    assert_eq!((centred.list_item, centred.props.shading), (None, None));
    /* It stays in its cell. */
    let table = d.blocks.iter().find_map(Block::as_table).expect("a table");
    let [Block::Paragraph(in_cell)] = &table.rows[0].cells[0].blocks[..] else {
        panic!("{table:?}")
    };
    assert_eq!(formatting(in_cell), formatting(heading));
}

#[test]
fn a_style_named_first_leaves_what_follows() {
    let papx = [sprm::paragraph_style(1), much()].concat();
    let d = import(&listed(vec![Para::new(
        vec![run("item", Vec::new())],
        papx,
    )]));
    let p = body(&d)[0];
    assert_eq!(p.style_id.as_deref(), Some("Heading1"));
    assert_eq!(p.resolved_marker.as_deref(), Some("•"));
    assert_eq!(p.props.indent.start_twips, 1440);
    assert_eq!(p.props.spacing.after_twips, 480);
    assert_eq!(p.props.keep_lines, Some(true));
    assert!(p.props.borders.is_some() && p.props.shading.is_some());
}

#[test]
fn a_permutation_of_the_styles_is_a_style_applied() {
    let permuted = |first, styles: &[u16]| {
        [
            sprm::space_after(480),
            changes::permute_paragraph_styles(first, styles),
        ]
        .concat()
    };
    let text = || vec![run("text", Vec::new())];
    let d = import(&styled(vec![
        Para::new(text(), permuted(0, &[1, 0])),
        Para::new(text(), permuted(1, &[0])),
        Para::new(text(), permuted(1, &[0])).styled(1),
    ]));
    let shown: Vec<_> = body(&d)
        .into_iter()
        .map(|p| {
            (
                p.style_id.as_deref(),
                p.direct_overrides.spacing.after_twips,
            )
        })
        .collect();
    let untouched = (None, 480);
    assert_eq!(shown, [(Some("Heading1"), 0), untouched, (None, 0)]);
}

#[test]
fn a_character_style_takes_the_formatting_of_its_text_away() {
    let own = [sprm::highlight(7), sprm::bold(true), sprm::underline(1)].concat();
    let quoted = SpanStyle {
        char_style: Some("QuoteChar".into()),
        ..SpanStyle::default()
    };
    let marked = SpanStyle {
        highlight: Some([255, 255, 0, 255]),
        ..quoted.clone()
    };
    let runs = vec![
        run("a", [own.clone(), sprm::char_style(15)].concat()),
        run("b", [sprm::char_style(15), sprm::bold(true)].concat()),
        /* A permutation keeps what the text says of its own. */
        run(
            "c",
            [
                sprm::char_style(10),
                sprm::bold(true),
                changes::permute_character_styles(10, &[15]),
            ]
            .concat(),
        ),
    ];
    let d = import(&styled(vec![Para::new(runs, Vec::new())]));
    let styles: Vec<_> = body(&d)[0].spans.iter().map(|s| s.style.clone()).collect();
    let bold = SpanStyle {
        bold: Some(true),
        ..quoted
    };
    assert_eq!(styles, [marked, bold]);
}

/// A document whose styles nobody made: only the sheet's own.
#[test]
fn a_style_that_is_not_there_is_the_default_one() {
    let sheet = StyleSheetSpec::new(vec![Some(StyleSpec::paragraph(
        0,
        "Normal",
        ISTD_NIL,
        sprm::space_after(160),
        Vec::new(),
    ))]);
    let papx = [sprm::space_after(480), sprm::paragraph_style(7)].concat();
    let d = import(&DocSpec {
        styles: Some(sheet),
        ..DocSpec::new(vec![Para::new(vec![run("text", Vec::new())], papx)])
    });
    let p = body(&d)[0];
    assert_eq!(
        (p.style_id.as_deref(), p.props.spacing.after_twips),
        (None, 160)
    );
}

/// The authors of the changes below, as `By` counts them.
const FIRST: u16 = 1;
const SECOND: u16 = 2;
/// `at(3)` as a record says it.
const DAY_3: &str = "2003-12-03T06:18:00Z";
const DAY_4: &str = "2003-12-04T06:18:00Z";

fn at(day: u32) -> u32 {
    dttm(2003, 12, day, 6, 18)
}

/// `paragraphs` in the styles of [`styled_sample`], reviewed.
fn reviewed(paragraphs: Vec<Para>) -> DocSpec {
    DocSpec {
        reviewers: ["Unknown", "First", "Zweiter"].map(String::from).to_vec(),
        ..styled(paragraphs)
    }
}

fn plain(text: &str) -> Run {
    run(text, Vec::new())
}

/// `text` whose own mark carries `mark_chpx`.
fn marked(text: &str, mark_chpx: Vec<u8>) -> Para {
    Para {
        mark_chpx,
        ..Para::plain(text)
    }
}

/// Each change of the text of `p`: what it did to which text, who, when.
fn said(p: &Paragraph) -> Vec<(RevisionKind, &str, &str, &str)> {
    let text = |r: &Revision| &p.text[r.start as usize..r.end as usize];
    let one = |r| said_of(r, text(r));
    p.revisions.iter().map(one).collect()
}

fn said_of<'r>(r: &'r Revision, text: &'r str) -> (RevisionKind, &'r str, &'r str, &'r str) {
    (r.kind, text, &r.author, &r.date)
}

fn texts(d: &DocumentTree) -> Vec<&str> {
    body(d).into_iter().map(|p| p.text.as_str()).collect()
}

fn table(d: &DocumentTree) -> &Table {
    d.blocks.iter().find_map(Block::as_table).expect("a table")
}

#[test]
fn deleted_and_inserted_text_are_changes_by_their_authors() {
    let d = import(&reviewed(vec![Para::new(
        vec![
            plain("It ends in "),
            run("May", changes::deleted(FIRST, at(3))),
            run("June", changes::inserted(SECOND, at(4))),
            /* A change goes on under other formatting. */
            run(
                " or July",
                [changes::inserted(SECOND, at(4)), sprm::bold(true)].concat(),
            ),
            plain("."),
        ],
        Vec::new(),
    )]));
    assert_eq!(
        said(body(&d)[0]),
        [
            (Delete, "May", "First", DAY_3),
            (Insert, "June or July", "Zweiter", DAY_4)
        ]
    );
    let (taken, back) = (
        d.resolve_all_revisions(true),
        d.resolve_all_revisions(false),
    );
    assert_eq!(texts(&taken), ["It ends in June or July."]);
    assert_eq!(texts(&back), ["It ends in May."]);
}

#[test]
fn text_one_inserted_and_another_deleted_has_both_changes() {
    let both = [
        changes::inserted(FIRST, at(3)),
        changes::deleted(SECOND, at(4)),
    ]
    .concat();
    let d = import(&reviewed(vec![Para::new(
        vec![
            plain("a"),
            run("b", changes::inserted(FIRST, at(3))),
            run("c", both),
            run("d", changes::inserted(FIRST, at(3))),
        ],
        Vec::new(),
    )]));
    assert_eq!(
        said(body(&d)[0]),
        [
            (Insert, "bcd", "First", DAY_3),
            (Delete, "c", "Zweiter", DAY_4)
        ]
    );
    assert_eq!(texts(&d.resolve_all_revisions(true)), ["abd"]);
    assert_eq!(texts(&d.resolve_all_revisions(false)), ["a"]);
}

#[test]
fn a_paragraph_is_inserted_and_deleted_by_its_mark() {
    let d = import(&reviewed(vec![
        marked("one", changes::inserted(FIRST, at(3))),
        marked("two", changes::deleted(SECOND, at(4))),
        Para::plain("three"),
    ]));
    let marks: Vec<_> = body(&d)
        .iter()
        .flat_map(|p| p.mark_revisions.iter().map(|r| said_of(r, "")))
        .collect();
    assert_eq!(
        marks,
        [(Insert, "", "First", DAY_3), (Delete, "", "Zweiter", DAY_4)]
    );
    assert_eq!(texts(&d.resolve_all_revisions(true)), ["one", "twothree"]);
    assert_eq!(texts(&d.resolve_all_revisions(false)), ["onetwo", "three"]);
}

#[test]
fn other_formatting_is_a_change_from_what_stands_before_the_wall() {
    let italic = [
        sprm::bold(true),
        sprm::char_style(15),
        changes::text_wall(true),
        /* The style takes the bold away, and not what is known of it. */
        sprm::char_style(10),
        sprm::italic(true),
        changes::text_changed(FIRST, at(3)),
    ]
    .concat();
    let d = import(&reviewed(vec![Para {
        mark_chpx: italic.clone(),
        ..Para::new(vec![plain("a "), run("word", italic)], Vec::new())
    }]));
    let p = body(&d)[0];
    assert_eq!(said(p), [(FormatChange, "word", "First", DAY_3)]);
    let was = SpanStyle {
        /* What the character style brings came first. */
        char_style: Some("QuoteChar".into()),
        ..SpanStyle::default()
    };
    let is = SpanStyle {
        italic: Some(true),
        ..SpanStyle::default()
    };
    assert_eq!(p.spans[0].style, is);
    assert_eq!(p.revisions[0].prev_attrs, Some(was.clone()));
    assert_eq!(p.mark_revisions[0].prev_attrs, Some(was.clone()));
    let back = d.resolve_all_revisions(false);
    let p = body(&back)[0];
    assert_eq!(p.spans[0].style, was);
    assert_eq!(p.mark_style.as_deref(), Some(&was));
    assert!(!back.has_revisions());
}

#[test]
fn a_change_whose_former_formatting_nobody_kept_is_none() {
    let mark = changes::text_changed(FIRST, at(3));
    let unkept = [
        sprm::bold(true),
        changes::text_wall(true),
        changes::text_wall(false),
        mark.clone(),
    ]
    .concat();
    let d = import(&reviewed(vec![Para::new(
        vec![
            run("a", [sprm::bold(true), mark].concat()),
            run("b", unkept),
            run("c", [changes::text_wall(true), sprm::bold(true)].concat()),
        ],
        [sprm::jc(1), changes::paragraph_changed(FIRST, at(3))].concat(),
    )]));
    assert!(!d.has_revisions());
    assert_eq!(body(&d)[0].spans.len(), 1);
}

#[test]
fn a_paragraph_restyled_in_review_goes_back_to_its_list() {
    let papx = [
        much(),
        changes::paragraph_wall(true),
        sprm::paragraph_style(1),
        sprm::jc(1),
        changes::paragraph_changed(SECOND, at(4)),
    ]
    .concat();
    let d = import(&DocSpec {
        reviewers: reviewed(Vec::new()).reviewers,
        ..listed(vec![
            Para::new(vec![plain("item")], much()),
            Para::new(vec![plain("Chapter")], papx),
        ])
    });
    let [item, p] = body(&d)[..] else { panic!() };
    assert_eq!(
        (p.style_id.as_deref(), p.list_item),
        (Some("Heading1"), None)
    );
    let change = p.props_change().expect("a change");
    assert_eq!(
        said_of(&change.revision, ""),
        (FormatChange, "", "Zweiter", DAY_4)
    );
    assert_eq!(
        (&change.style_id, change.list_item),
        (&None, item.list_item)
    );
    let kept = d.resolve_all_revisions(true);
    assert_eq!(body(&kept)[1].style_id.as_deref(), Some("Heading1"));
    assert!(!kept.has_revisions());
    let back = d.resolve_all_revisions(false);
    let looks = |p: &Paragraph| (p.style_id.clone(), p.list_item, p.props.clone());
    assert_eq!(looks(body(&back)[1]), looks(item));
}

#[test]
fn rows_are_inserted_and_deleted_by_their_marks() {
    let row = |text: &str, chpx: Vec<u8>| {
        let cell = Para {
            mark_chpx: chpx.clone(),
            runs: vec![run(text, chpx.clone())],
            ..Para::cell("", Vec::new())
        };
        let end = Para {
            mark_chpx: chpx,
            ..Para::row_end(sprm::def_table(&[0, 4000], &[Tc::default()]))
        };
        [cell, end]
    };
    let rows = [
        row("old", Vec::new()),
        row("gone", changes::deleted(FIRST, at(3))),
        row("new", changes::inserted(SECOND, at(4))),
    ];
    let d = import(&reviewed(
        rows.into_iter()
            .flatten()
            .chain([Para::plain("end")])
            .collect(),
    ));
    let rows: Vec<_> = table(&d).rows.iter().map(|r| &r.props.revisions).collect();
    assert_eq!(rows[0], &[]);
    assert_eq!(said_of(&rows[1][0], ""), (Delete, "", "First", DAY_3));
    assert_eq!(said_of(&rows[2][0], ""), (Insert, "", "Zweiter", DAY_4));
    let cells = |d: &DocumentTree| -> Vec<String> {
        let rows = table(d).rows.iter();
        rows.map(|r| r.cells[0].blocks[0].as_paragraph().unwrap().text.clone())
            .collect()
    };
    assert_eq!(cells(&d.resolve_all_revisions(true)), ["old", "new"]);
    assert_eq!(cells(&d.resolve_all_revisions(false)), ["old", "gone"]);
}

#[test]
fn a_changed_table_shows_its_new_formatting_and_is_reported() {
    let tap = [
        sprm::def_table(&[0, 4000], &[Tc::default()]),
        changes::row_wall(true),
        sprm::def_table(&[0, 2000], &[Tc::default()]),
        changes::row_changed(FIRST, at(3)),
    ]
    .concat();
    let rows = |tap: &Vec<u8>| [Para::cell("a", Vec::new()), Para::row_end(tap.clone())];
    let paragraphs = rows(&tap).into_iter().chain(rows(&tap));
    let spec = reviewed(paragraphs.chain([Para::plain("end")]).collect());
    let import = read_doc(&build(&spec)).expect("it imports");
    assert_eq!(table(&import.document).grid, [2000]);
    let one = NotImported {
        content: LegacyContent::TrackedChanges,
        count: 1,
    };
    assert_eq!(import.not_imported, [one], "one table, not two rows");
}

/// Every kind at once, decided at once.
#[test]
fn a_reviewed_document_becomes_what_either_side_wanted() {
    use crate::test_builder::changes::reviewed_sample;
    let import = read_doc(&build(&reviewed_sample())).expect("it imports");
    let d = import.document;
    assert_survives_a_save(&d);
    let shown = |d: &DocumentTree| {
        let band = d.headers.values().next().expect("a header");
        let band = band[0].as_paragraph().expect("text").text.clone();
        (texts(d).join("|"), table(d).rows.len(), band)
    };
    let kept = d.resolve_all_revisions(true);
    let text = "It ends in June|inserted|Chapter|bold now|end";
    assert_eq!(shown(&kept), (text.into(), 2, "Header of June".into()));
    let back = d.resolve_all_revisions(false);
    let text = "It ends in May|deleted|Chapter|bold now|end";
    assert_eq!(shown(&back), (text.into(), 2, "Header of May".into()));
    assert!(!kept.has_revisions() && !back.has_revisions());
}

/// A field, a link and a note's number inside a change are part of it.
#[test]
fn what_stands_in_changed_text_goes_with_it() {
    let new = || changes::inserted(SECOND, at(4));
    let field = |code: &str, result: &str| {
        [
            run("\u{13}", [new(), sprm::special(true)].concat()),
            run(code, new()),
            run("\u{14}", [new(), sprm::special(true)].concat()),
            run(result, new()),
            run("\u{15}", [new(), sprm::special(true)].concat()),
        ]
    };
    let raised = [sprm::special(true), sprm::vert_align(1), new()].concat();
    let mut runs = vec![plain("Page ")];
    runs.extend(field(" PAGE ", "7"));
    runs.push(run(" of ", new()));
    runs.extend(field(" HYPERLINK \"https://example.com/\" ", "here"));
    runs.push(run("\u{2}", raised));
    let mut spec = reviewed(vec![Para::new(runs, Vec::new())]);
    spec.footnotes = vec![NoteSpec {
        cp: spec.cp_of("\u{2}"),
        numbered: true,
        paragraphs: note_story(&["a note"]),
    }];
    let d = import(&spec);
    let p = body(&d)[0];
    let inserted = (Insert, "7 of here\u{FFFC}", "Zweiter", DAY_4);
    assert_eq!(said(p), [inserted]);
    assert_eq!(
        (p.fields.len(), p.hyperlinks.len(), p.inline_objects.len()),
        (1, 1, 1)
    );
    let back = d.resolve_all_revisions(false);
    let p = body(&back)[0];
    assert_eq!(p.text, "Page ");
    assert_eq!(
        (p.fields.len(), p.hyperlinks.len(), p.inline_objects.len()),
        (0, 0, 0)
    );
}

#[test]
fn a_changed_page_setup_goes_back() {
    let sepx = [
        sprm::page_size(12240, 15840),
        changes::section_wall(true),
        sprm::page_size(15840, 12240),
        changes::section_changed(FIRST, at(3)),
    ]
    .concat();
    let mut spec = reviewed(vec![Para::plain("wide")]);
    spec.sections = vec![(5, sepx)];
    let d = import(&spec);
    let sides = |d: &DocumentTree| {
        let g = &d.body_section.geometry;
        (g.width, g.height)
    };
    let change = d.body_section.change.as_deref().expect("a change");
    assert_eq!(
        said_of(&change.revision, ""),
        (FormatChange, "", "First", DAY_3)
    );
    assert_eq!(sides(&d.resolve_all_revisions(true)), (792.0, 612.0));
    assert_eq!(sides(&d.resolve_all_revisions(false)), (612.0, 792.0));
}

#[test]
fn every_story_has_its_changes_and_a_comment_only_what_stays() {
    let changed = |stays: &str| {
        Para::new(
            vec![
                plain(stays),
                run("gone", changes::deleted(FIRST, at(3))),
                run("new", changes::inserted(SECOND, at(4))),
            ],
            Vec::new(),
        )
    };
    let raised = [sprm::special(true), sprm::vert_align(1)].concat();
    let reference = |c: &str| run(c, raised.clone());
    let mut spec = reviewed(vec![Para::new(
        vec![plain("text"), reference("\u{2}"), reference("\u{5}")],
        Vec::new(),
    )]);
    spec.sections = vec![(7, Vec::new())];
    spec.headers = vec![Vec::new(); 12];
    spec.headers[7] = vec![changed("band ")];
    let mut note = note_story(&[""]);
    note[0].runs.extend(changed("note ").runs);
    spec.footnotes = vec![NoteSpec {
        cp: spec.cp_of("\u{2}"),
        numbered: true,
        paragraphs: note,
    }];
    let mut comment = comment_story(&["", "all of it", "end"]);
    comment[0].runs.extend(changed("comment ").runs);
    /* The second paragraph goes with its mark. */
    comment[1].runs[0].chpx = changes::deleted(FIRST, at(3));
    comment[1].mark_chpx = changes::deleted(FIRST, at(3));
    spec.comment_authors = vec!["First".into()];
    spec.comments = vec![CommentSpec {
        cp: spec.cp_of("\u{5}"),
        paragraphs: comment,
        ..CommentSpec::default()
    }];
    let d = import(&spec);
    let expected = [
        (Delete, "gone", "First", DAY_3),
        (Insert, "new", "Zweiter", DAY_4),
    ];
    let header = d.headers.values().next().expect("a header");
    assert_eq!(said(header[0].as_paragraph().unwrap()), expected);
    let note = &d.footnote_stories[&1].body;
    assert_eq!(said(note[0].as_paragraph().unwrap()), expected);
    assert_eq!(d.comment_defs[&0].paragraphs, ["comment new", "end"]);
}

#[test]
fn a_piece_marks_its_text_as_deleted() {
    /* A Prm0: the isprm in seven bits from bit 1, the operand above it. */
    let deleted = 0x41 << 1 | 1 << 8;
    let encoding = crate::test_builder::Encoding::Compressed;
    let piece = |cps, prm| PieceSpec { cps, encoding, prm };
    let d = import(&DocSpec {
        pieces: vec![piece(4, 0), piece(4, deleted), piece(2, 0)],
        ..reviewed(vec![Para::plain("stayGONE.")])
    });
    assert_eq!(said(body(&d)[0]), [(Delete, "GONE", "Unknown", "")]);
}

#[test]
fn a_change_stands_without_the_name_of_its_author() {
    let paragraphs = || {
        vec![Para::new(
            vec![plain("a"), run("b", changes::deleted(9, 0))],
            Vec::new(),
        )]
    };
    let d = import(&reviewed(paragraphs()));
    assert_eq!(said(body(&d)[0]), [(Delete, "b", "Unknown", "")]);
    /* The names lie behind the end of the stream. */
    let (mut word, table) = streams(&reviewed(paragraphs()));
    word[0x9A + 8 * 51..][..4].copy_from_slice(&u32::MAX.to_le_bytes());
    let entries: [(&str, &[u8]); 2] = [("WordDocument", &word), ("1Table", &table)];
    let import = read_doc(&format_docx::opc::cfb::test_writer::build(&entries)).expect("opens");
    assert_eq!(said(body(&import.document)[0]).len(), 1);
    assert_eq!(
        import.not_imported[0].content,
        LegacyContent::TrackedChanges
    );
}
