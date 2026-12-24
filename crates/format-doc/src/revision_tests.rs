//! Styles applied over older formatting (issue #1093), over files built in
//! memory. Every document is saved as a `.docx` and read again too.

use engine::{Block, DocumentTree, Paragraph, SpanStyle};

use crate::describe::assert_survives_a_save;
use crate::test_builder::lists::{LevelSpec, ListsSpec};
use crate::test_builder::{
    DocSpec, Para, StyleSheetSpec, StyleSpec, build, changes, run, sprm, styled_sample,
};
use crate::{NotImported, read_doc};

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
        crate::test_builder::ISTD_NIL,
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
