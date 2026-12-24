//! Issue #865 — the engine half of Word's Page Borders and Line Numbers
//! menus: which sections a change reaches, what it keeps of a file's own
//! values, and that a change that changes nothing answers `None`.

use crate::{
    Block, BlockPath, BorderSides, BorderStroke, BorderStyle, DocumentTree, GrabBag,
    LineNumberRestart, LineNumbering, LineNumberingPatch, LogicalPos, PageBorderDisplay,
    PageBorderOffset, PageBorderScope, PageBorders, PageBordersPatch, Paragraph, SectionProps,
};

/// `n` one-paragraph sections; section `i`'s only paragraph is block `i`.
fn sections(n: usize) -> DocumentTree {
    let mut doc = DocumentTree::from_text("");
    doc.blocks.clear();
    for i in 0..n {
        let mut p = Paragraph {
            text: format!("section {i}"),
            ..Default::default()
        };
        if i + 1 < n {
            p.section_end = Some(Box::new(SectionProps::default()));
        }
        doc.blocks.push_back(Block::Paragraph(p));
    }
    doc
}

fn at(block: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), 0)
}

fn borders_of(doc: &DocumentTree, section: usize) -> Option<PageBorders> {
    doc.effective_sections()[section].page_borders.clone()
}

fn scope_of(doc: &DocumentTree) -> PageBorderScope {
    let sections = doc.effective_sections();
    PageBorders::scope_of(sections.iter().map(|s| s.page_borders.as_ref()))
}

fn sides(top: bool, left: bool, bottom: bool, right: bool) -> PageBordersPatch {
    PageBordersPatch {
        sides: Some(BorderSides {
            top,
            left,
            bottom,
            right,
        }),
        ..Default::default()
    }
}

fn stroke(size: u16, space: Option<u16>) -> Option<BorderStroke> {
    Some(BorderStroke {
        style: BorderStyle::Double,
        size_eighth_pt: size,
        color: Some([1, 2, 3, 255]),
        space_pt: space,
        ..Default::default()
    })
}

#[test]
fn a_box_is_words_one_point_line_24_points_from_the_page_edge() {
    let doc = sections(1)
        .try_set_page_borders_at(
            at(0),
            &sides(true, true, true, true),
            PageBorderScope::Document,
        )
        .expect("a page without a border gets one");
    let b = borders_of(&doc, 0).expect("borders");
    assert_eq!(b.offset_from, PageBorderOffset::Page);
    assert_eq!(b.display, PageBorderDisplay::AllPages);
    let line = BorderStroke {
        style: BorderStyle::Single,
        size_eighth_pt: 8,
        color: None,
        space_pt: Some(24),
        ..Default::default()
    };
    for edge in [&b.top, &b.left, &b.bottom, &b.right] {
        assert_eq!(edge.as_ref(), Some(&line));
    }
}

/// A width, a style or a colour chosen on a page without a border draws the
/// box with it; on one with a border it changes the lines that are there.
#[test]
fn a_line_choice_draws_the_box_or_changes_the_lines_that_are_there() {
    let width = PageBordersPatch {
        size_eighth_pt: Some(24),
        ..Default::default()
    };
    let doc = sections(1)
        .try_set_page_borders_at(at(0), &width, PageBorderScope::Document)
        .expect("the box");
    assert_eq!(
        borders_of(&doc, 0).expect("borders").sides(),
        BorderSides::ALL
    );

    let doc = sections(1)
        .try_set_page_borders_at(
            at(0),
            &sides(false, false, true, false),
            PageBorderScope::Document,
        )
        .expect("the bottom line");
    let doc = doc
        .try_set_page_borders_at(at(0), &width, PageBorderScope::Document)
        .expect("thicker");
    let b = borders_of(&doc, 0).expect("borders");
    assert_eq!(b.bottom.as_ref().map(|s| s.size_eighth_pt), Some(24));
    assert!(b.top.is_none() && b.left.is_none() && b.right.is_none());
    /* A side switched on takes the line the page has. */
    let doc = doc
        .try_set_page_borders_at(
            at(0),
            &sides(true, false, true, false),
            PageBorderScope::Document,
        )
        .expect("and the top one");
    let b = borders_of(&doc, 0).expect("borders");
    assert_eq!(b.top, b.bottom);
}

/// What a file says about the distances, the pages and the layer stays; a
/// side it does not have stands where the one across from it does.
#[test]
fn the_distances_of_the_file_stay() {
    let mut doc = sections(1);
    doc.body_section.page_borders = Some(PageBorders {
        top: stroke(12, Some(1)),
        left: stroke(12, Some(4)),
        offset_from: PageBorderOffset::Text,
        display: PageBorderDisplay::AllPages,
        z_back: true,
        ..Default::default()
    });
    let doc = doc
        .try_set_page_borders_at(
            at(0),
            &PageBordersPatch {
                style: Some(BorderStyle::Dashed),
                ..sides(true, true, false, true)
            },
            PageBorderScope::Document,
        )
        .expect("changed");
    let b = borders_of(&doc, 0).expect("borders");
    assert_eq!(b.offset_from, PageBorderOffset::Text);
    assert!(b.z_back);
    assert_eq!(b.top.as_ref().and_then(|s| s.space_pt), Some(1));
    assert_eq!(b.right.as_ref().and_then(|s| s.space_pt), Some(4));
    for edge in [&b.top, &b.left, &b.right] {
        let s = edge.as_ref().expect("a line");
        assert_eq!(
            (&s.style, s.size_eighth_pt, s.color),
            (&BorderStyle::Dashed, 12, Some([1, 2, 3, 255]))
        );
    }
    assert!(b.bottom.is_none());
}

/// A distance the file leaves out is not made up, and an artwork border
/// given a line style is no artwork any more.
#[test]
fn an_unwritten_distance_stays_unwritten_and_art_ends_with_a_line_style() {
    let mut doc = sections(1);
    doc.body_section.page_borders = Some(PageBorders {
        top: Some(BorderStroke {
            style: BorderStyle::Other("apples".into()),
            size_eighth_pt: 31,
            ..Default::default()
        }),
        has_art: true,
        ..Default::default()
    });
    let wider = doc
        .try_set_page_borders_at(
            at(0),
            &PageBordersPatch {
                color: Some(Some([9, 9, 9, 255])),
                ..Default::default()
            },
            PageBorderScope::Document,
        )
        .expect("recoloured");
    let b = borders_of(&wider, 0).expect("borders");
    assert!(b.has_art);
    assert_eq!(b.top.as_ref().and_then(|s| s.space_pt), None);
    let line = wider
        .try_set_page_borders_at(
            at(0),
            &PageBordersPatch {
                style: Some(BorderStyle::Single),
                ..Default::default()
            },
            PageBorderScope::Document,
        )
        .expect("a line");
    assert!(!borders_of(&line, 0).expect("borders").has_art);
}

#[test]
fn apply_to_names_the_pages_of_the_document() {
    let on = sides(true, true, true, true);
    let doc = sections(3);
    for (scope, displays) in [
        (
            PageBorderScope::Document,
            [Some(PageBorderDisplay::AllPages); 3],
        ),
        (
            PageBorderScope::FirstPage,
            [Some(PageBorderDisplay::FirstPage), None, None],
        ),
        (
            PageBorderScope::AllButFirstPage,
            [
                Some(PageBorderDisplay::NotFirstPage),
                Some(PageBorderDisplay::AllPages),
                Some(PageBorderDisplay::AllPages),
            ],
        ),
        (
            PageBorderScope::Section,
            [None, Some(PageBorderDisplay::AllPages), None],
        ),
    ] {
        let next = doc
            .try_set_page_borders_at(at(1), &on, scope)
            .expect("borders");
        let got: Vec<_> = (0..3)
            .map(|i| borders_of(&next, i).map(|b| b.display))
            .collect();
        assert_eq!(got, displays, "{scope:?}");
        assert_eq!(scope_of(&next), scope, "and it reads back");
        /* The same again changes nothing. */
        assert!(
            next.try_set_page_borders_at(at(1), &on, scope).is_none(),
            "{scope:?} twice"
        );
        assert!(
            next.try_set_page_borders_at(at(1), &PageBordersPatch::default(), scope)
                .is_none(),
            "{scope:?}: nothing to change"
        );
        /* Removing takes them off every page. */
        let none = next
            .try_set_page_borders_at(
                at(1),
                &sides(false, false, false, false),
                PageBorderScope::Document,
            )
            .expect("removed");
        assert!((0..3).all(|i| borders_of(&none, i).is_none()));
        assert_eq!(scope_of(&none), PageBorderScope::Document);
    }
}

/// With the caret past the only page that has the borders, a change starts
/// from those lines, not from a new box; with "this section" it does not.
#[test]
fn a_change_from_a_section_without_borders_starts_from_the_documents() {
    let double = PageBordersPatch {
        style: Some(BorderStyle::Double),
        ..sides(true, false, true, false)
    };
    let doc = sections(2)
        .try_set_page_borders_at(at(0), &double, PageBorderScope::FirstPage)
        .expect("page 1");
    let all = doc
        .try_set_page_borders_at(
            at(1),
            &PageBordersPatch::default(),
            PageBorderScope::Document,
        )
        .expect("every page");
    for i in 0..2 {
        let b = borders_of(&all, i).expect("borders");
        assert_eq!(b.display, PageBorderDisplay::AllPages);
        assert_eq!(b.top.as_ref().map(|s| &s.style), Some(&BorderStyle::Double));
        assert!(b.left.is_none() && b.right.is_none());
    }
    let own = doc
        .try_set_page_borders_at(
            at(1),
            &PageBordersPatch::default(),
            PageBorderScope::Section,
        )
        .expect("section 2 gets a box");
    let b = borders_of(&own, 1).expect("borders");
    assert_eq!(b.sides(), BorderSides::ALL);
    assert_eq!(b.top.as_ref().map(|s| &s.style), Some(&BorderStyle::Single));
}

/// One section's change leaves the others' properties, and so their source
/// bytes, alone.
#[test]
fn a_section_that_does_not_change_is_not_written() {
    let mut doc = sections(3);
    let source = b"<w:sectPr w:rsidR=\"00112233\"/>".to_vec();
    if let Some(p) = doc.blocks[0].as_paragraph_mut() {
        p.dirty = false;
        if let Some(s) = p.section_end.as_deref_mut() {
            s.source_xml = Some(source.clone());
        }
    }
    let next = doc
        .try_set_page_borders_at(
            at(1),
            &sides(true, true, true, true),
            PageBorderScope::Section,
        )
        .expect("section 2");
    let first = next.blocks[0].as_paragraph().expect("a paragraph");
    assert!(!first.dirty);
    assert_eq!(
        first
            .section_end
            .as_deref()
            .and_then(|s| s.source_xml.as_deref()),
        Some(source.as_slice())
    );
    /* A border that paints nothing is no border to remove. */
    let mut silent = sections(1);
    silent.body_section.page_borders = Some(PageBorders {
        top: Some(BorderStroke {
            style: BorderStyle::None,
            ..Default::default()
        }),
        ..Default::default()
    });
    assert!(
        silent
            .try_set_page_borders_at(
                at(0),
                &sides(false, false, false, false),
                PageBorderScope::Document
            )
            .is_none()
    );
}

#[test]
fn line_numbers_go_to_the_section_of_the_caret_and_keep_what_is_not_named() {
    let restart = |r| {
        Some(LineNumberingPatch {
            restart: Some(r),
            ..Default::default()
        })
    };
    let doc = sections(2)
        .try_set_line_numbering_at(at(1), restart(LineNumberRestart::Continuous))
        .expect("numbered");
    assert!(doc.effective_sections()[0].line_numbering.is_none());
    assert_eq!(
        doc.effective_sections()[1].line_numbering,
        Some(LineNumbering {
            count_by: 1,
            start: 0,
            distance_pt: None,
            restart: LineNumberRestart::Continuous,
        })
    );
    let doc = doc
        .try_set_line_numbering_at(
            at(1),
            Some(LineNumberingPatch {
                restart: None,
                count_by: Some(5),
                start_at: Some(10),
                distance_pt: Some(12.0),
            }),
        )
        .expect("options");
    let doc = doc
        .try_set_line_numbering_at(at(1), restart(LineNumberRestart::NewPage))
        .expect("restart");
    let n = doc.body_section.line_numbering.expect("numbered");
    assert_eq!(
        (n.count_by, n.first_number(), n.distance_pt, n.restart),
        (5, 10, Some(12.0), LineNumberRestart::NewPage)
    );
    assert!(
        doc.try_set_line_numbering_at(at(1), restart(LineNumberRestart::NewPage))
            .is_none(),
        "the same again"
    );
    let auto = doc
        .try_set_line_numbering_at(
            at(1),
            Some(LineNumberingPatch {
                distance_pt: Some(0.0),
                ..Default::default()
            }),
        )
        .expect("automatic distance");
    assert_eq!(
        auto.body_section.line_numbering.and_then(|n| n.distance_pt),
        None
    );
    let none = doc.try_set_line_numbering_at(at(1), None).expect("off");
    assert!(none.body_section.line_numbering.is_none());
    assert!(none.try_set_line_numbering_at(at(1), None).is_none());
}

fn suppressed(doc: &DocumentTree, block: usize) -> (bool, Vec<String>) {
    let p = doc.blocks[block].as_paragraph().expect("a paragraph");
    let own = GrabBag::fragments_of(&p.direct_overrides.grab_bag)
        .iter()
        .map(|f| String::from_utf8_lossy(f).into_owned())
        .collect();
    (
        crate::page_decor::paragraph_suppresses_line_numbers(&p.props),
        own,
    )
}

#[test]
fn suppressing_writes_the_paragraphs_own_element_only_where_it_says_something() {
    let doc = sections(3);
    let on = doc
        .try_suppress_line_numbers(at(0), at(1), true)
        .expect("suppressed");
    for block in 0..2 {
        assert_eq!(
            suppressed(&on, block),
            (true, vec!["<w:suppressLineNumbers/>".to_string()])
        );
    }
    assert_eq!(suppressed(&on, 2), (false, Vec::new()));
    assert!(on.try_suppress_line_numbers(at(0), at(1), true).is_none());
    let off = on
        .try_suppress_line_numbers(at(0), at(0), false)
        .expect("counted again");
    assert_eq!(suppressed(&off, 0), (false, Vec::new()));
    let props = |d: &DocumentTree| {
        let p = d.blocks[0].as_paragraph().expect("a paragraph");
        (p.props.clone(), p.direct_overrides.clone())
    };
    assert_eq!(props(&off), props(&doc), "as before the command");

    /* Under a style that suppresses them, "count again" is the explicit
    off, and going back is saying nothing. */
    let mut styled = sections(1);
    styled.style_defaults.suppress_line_numbers = Some(true);
    if let Some(p) = styled.blocks[0].as_paragraph_mut() {
        p.props.suppress_line_numbers = Some(true);
    }
    assert!(
        styled
            .try_suppress_line_numbers(at(0), at(0), true)
            .is_none()
    );
    let counted = styled
        .try_suppress_line_numbers(at(0), at(0), false)
        .expect("off");
    assert_eq!(
        suppressed(&counted, 0),
        (
            false,
            vec!["<w:suppressLineNumbers w:val=\"0\"/>".to_string()]
        )
    );
    let back = counted
        .try_suppress_line_numbers(at(0), at(0), true)
        .expect("on");
    assert_eq!(suppressed(&back, 0), (true, Vec::new()));
}
