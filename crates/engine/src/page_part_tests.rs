//! Issue #1076 — pages for "This point forward" and "Selected text": where the
//! breaks go, and that the document says the same without them.

use crate::content_control::ControlRefusal;
use crate::*;

const REVIEW: ReviewStamp<'static> = ReviewStamp {
    author: "Reviewer A",
    date: "2026-12-24T09:00:00Z",
};

const LANDSCAPE: PageSetupChange = PageSetupChange {
    paper: None,
    landscape: Some(true),
    rtl: None,
    margins: PageMargins {
        top: None,
        right: None,
        bottom: None,
        left: None,
    },
    v_align: None,
    mirror_margins: None,
};

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn cell(block: u32, row: u32, col: u32, offset: u32) -> LogicalPos {
    let steps = vec![
        PathStep::Block(block),
        PathStep::Cell { row, col },
        PathStep::Block(0),
    ];
    LogicalPos::new(BlockPath { steps }, offset)
}

fn text(from: LogicalPos, to: LogicalPos) -> PagePart {
    PagePart::Text {
        from,
        to,
        with_end_mark: false,
    }
}

/// Upright pages: "one", "two words", an empty paragraph, a table of two
/// cells, "last".
fn doc() -> DocumentTree {
    let lines = ["one", "two words", "", "last"].map(String::from);
    let doc = DocumentTree::from_paragraphs(lines).insert_table(BlockPath::top(3), 1, 2);
    let doc = doc.insert_text(cell(3, 0, 0, 0), "a");
    doc.insert_text(cell(3, 0, 1, 0), "b")
}

/// The sections: `P` upright, `L` on the long side, and their paragraphs.
fn shape(doc: &DocumentTree) -> Vec<String> {
    let mut out = Vec::new();
    let mut lines = Vec::new();
    let mut close = |lines: &mut Vec<String>, s: &SectionProps| {
        let way = if s.geometry.width > s.geometry.height {
            'L'
        } else {
            'P'
        };
        out.push(format!("{way} {}", std::mem::take(lines).join("/")));
    };
    for block in &doc.blocks {
        match block {
            Block::Paragraph(p) => {
                lines.push(p.text.clone());
                if let Some(s) = &p.section_end {
                    close(&mut lines, s);
                }
            }
            Block::Table(_) => lines.push("[]".into()),
        }
    }
    close(&mut lines, &doc.body_section);
    out
}

fn turned(doc: &DocumentTree, part: &PagePart) -> PartPages {
    let pages = doc.try_set_page_setup_of(part, &LANDSCAPE, None);
    pages.expect("they fit").expect("a change")
}

#[test]
fn from_a_point_on_the_pages_are_others() {
    let doc = doc();
    for (from, want) in [
        /* The start of the document: no break. */
        (at(0, 0), vec!["L one/two words//[]/last"]),
        (at(0, 2), vec!["P on", "L e/two words//[]/last"]),
        /* Whole paragraphs keep their own: the break is one between them. */
        (at(1, 0), vec!["P one/", "L two words//[]/last"]),
        (at(1, 3), vec!["P one/two", "L  words//[]/last"]),
        /* Behind the last letter the page begins with the caret's own line. */
        (at(1, 9), vec!["P one/two words", "L //[]/last"]),
        (at(2, 0), vec!["P one/two words/", "L /[]/last"]),
        (at(4, 4), vec!["P one/two words//[]/last", "L "]),
    ] {
        let pages = turned(&doc, &PagePart::From(from.clone()));
        assert_eq!(shape(&pages.doc), want, "{from:?}");
        let caret = pages.moved(&from, false);
        let (block, _) = pages.doc.blocks_of_scope(&SectionScope::At(caret.clone()));
        assert_eq!(
            pages.doc.section_for_block(block).geometry.width,
            PageGeometry::a4().height,
            "the caret goes along: {from:?}"
        );
        let begins = want.len() - 1;
        let kinds: Vec<_> = pages.doc.section_props().map(|s| s.section_type).collect();
        assert!(kinds[begins] == SectionType::NextPage, "{kinds:?}");
    }
    let in_table = doc.try_set_page_setup_of(&PagePart::From(cell(3, 0, 0, 0)), &LANDSCAPE, None);
    assert_eq!(in_table.err(), Some(PartRefusal::InTable));
}

#[test]
fn the_selected_text_gets_pages_of_its_own() {
    let doc = doc();
    let all = "one/two words//[]/last";
    for (from, to, want) in [
        (at(0, 0), at(4, 4), vec![format!("L {all}")]),
        (
            at(1, 0),
            at(1, 9),
            svec(["P one/", "L two words/", "P /[]/last"]),
        ),
        (
            at(1, 4),
            at(1, 7),
            svec(["P one/two ", "L wor", "P ds//[]/last"]),
        ),
        /* Behind "one", and in front of the empty paragraph (#901). */
        (
            at(0, 3),
            at(2, 0),
            svec(["P one/", "L two words/", "P /[]/last"]),
        ),
        /* A table goes along whole. */
        (
            cell(3, 0, 1, 0),
            at(4, 2),
            svec(["P one/two words//", "L []/la", "P st"]),
        ),
        (
            cell(3, 0, 0, 0),
            cell(3, 0, 0, 1),
            svec(["P one/two words//", "L []/", "P last"]),
        ),
        (at(4, 0), at(4, 4), svec(["P one/two words//[]/", "L last"])),
    ] {
        let pages = turned(&doc, &text(from.clone(), to.clone()));
        assert_eq!(shape(&pages.doc), want, "{from:?} to {to:?}");
        let said = |doc: &DocumentTree, from: &LogicalPos, to: &LogicalPos| {
            let mut said = String::new();
            for block in doc.slice_blocks(from.clone(), to.clone()) {
                match block {
                    Block::Paragraph(p) => said += &p.text,
                    Block::Table(_) => said += "[]",
                }
            }
            said
        };
        let now = (pages.moved(&from, false), pages.moved(&to, true));
        assert_eq!(said(&pages.doc, &now.0, &now.1), said(&doc, &from, &to));
    }
    let in_table = cell(3, 0, 0, 1);
    for (from, to) in [
        (at(1, 3), at(1, 3)),
        (at(0, 3), at(1, 0)),
        (in_table.clone(), in_table),
    ] {
        let nothing = doc.try_set_page_setup_of(&text(from, to), &LANDSCAPE, None);
        assert_eq!(nothing.err(), Some(PartRefusal::Nothing));
    }
    /* Select All on nothing but an empty paragraph. */
    let empty = DocumentTree::from_text("");
    let all = PagePart::Text {
        from: at(0, 0),
        to: at(0, 0),
        with_end_mark: true,
    };
    assert_eq!(shape(&turned(&empty, &all).doc), ["L "]);
}

fn svec<const N: usize>(lines: [&str; N]) -> Vec<String> {
    lines.map(String::from).to_vec()
}

/// "one", "two", "three", "four" with a section end on "two".
fn halves() -> DocumentTree {
    let lines = ["one", "two", "three", "four"].map(String::from);
    let mut doc = DocumentTree::from_paragraphs(lines);
    let refs = HeaderFooterRefs {
        default: Some("rId7".into()),
        ..HeaderFooterRefs::default()
    };
    let first = SectionProps {
        header_refs: refs,
        section_type: SectionType::OddPage,
        ..SectionProps::default()
    };
    let _ = mutate_paragraph_in_top(&mut doc.blocks, &BlockPath::top(1), |p| {
        p.section_end = Some(Box::new(first));
    });
    doc.body_section.section_type = SectionType::Continuous;
    doc
}

#[test]
fn no_break_where_a_section_begins() {
    let doc = halves();
    for part in [
        PagePart::From(at(2, 0)),
        /* Behind the text in front of it. */
        PagePart::From(at(1, 3)),
        text(at(2, 0), at(3, 4)),
        text(at(1, 3), at(3, 4)),
    ] {
        let pages = turned(&doc, &part);
        assert_eq!(shape(&pages.doc), ["P one/two", "L three/four"], "{part:?}");
        let kinds: Vec<_> = pages.doc.section_props().map(|s| s.section_type).collect();
        assert_eq!(kinds, [SectionType::OddPage, SectionType::Continuous]);
    }
    for part in [text(at(0, 0), at(1, 3)), text(at(0, 1), at(2, 0))] {
        let last = shape(&turned(&doc, &part).doc).pop();
        assert_eq!(last.as_deref(), Some("P three/four"), "{part:?}");
    }
    /* From a point in the first section on, the second one too. */
    let pages = turned(&doc, &PagePart::From(at(1, 0)));
    assert_eq!(shape(&pages.doc), ["P one/", "L two", "L three/four"]);
    let of = |i: usize| pages.doc.section_props().nth(i).expect("a section").clone();
    /* The first keeps how it begins and its header, the new one is linked. */
    assert_eq!(of(0).section_type, SectionType::OddPage);
    assert_eq!(of(0).header_refs.default.as_deref(), Some("rId7"));
    assert_eq!(of(1).section_type, SectionType::NextPage);
    assert_eq!(of(1).header_refs, HeaderFooterRefs::default());
    assert_eq!(of(2).section_type, SectionType::Continuous);
}

#[test]
fn a_break_is_put_in_for_a_change_only() {
    let doc = doc();
    let upright = PageSetupChange {
        landscape: Some(false),
        ..PageSetupChange::default()
    };
    let part = PagePart::From(at(1, 3));
    let same = doc.try_set_page_setup_of(&part, &upright, None);
    assert!(same.expect("they fit").is_none());
    /* Mirrored margins are the document's. */
    let mirrored = PageSetupChange {
        mirror_margins: Some(true),
        ..upright
    };
    let pages = doc.try_set_page_setup_of(&part, &mirrored, None);
    let pages = pages.expect("they fit").expect("a change");
    assert!(pages.doc.settings.mirror_margins);
    assert_eq!(shape(&pages.doc), shape(&doc));
    assert_eq!(pages.moved(&at(1, 3), false), at(1, 3));
    /* The section in front has these pages: no break in it, the one behind
    changes. */
    let two = halves();
    let other = two.set_section_orientation_at(at(3, 0), true);
    for part in [PagePart::From(at(1, 2)), text(at(0, 1), at(3, 4))] {
        let pages = other.try_set_page_setup_of(&part, &upright, None);
        let pages = pages.expect("they fit").expect("a change");
        assert_eq!(shape(&pages.doc), shape(&two), "{part:?}");
    }
    /* No room for text: nothing at all. */
    let wide = PageSetupChange {
        margins: PageMargins::all(0.0, 300.0, 0.0, 300.0),
        ..PageSetupChange::default()
    };
    let refused = doc.try_set_page_setup_of(&part, &wide, None).err();
    assert!(matches!(refused, Some(PartRefusal::NoTextArea(_))));
}

/// The breaks of a paragraph's edge say nothing of the paragraph: no list
/// number, no style.
#[test]
fn a_break_beside_a_heading_is_a_plain_paragraph() {
    let doc = halves().set_paragraph_style(at(3, 0), at(3, 4), Some("Heading1".into()));
    let pages = turned(&doc, &PagePart::From(at(3, 0)));
    let p = |n: usize| pages.doc.blocks[n].as_paragraph().expect("a paragraph");
    assert!(p(3).text.is_empty() && p(3).section_end.is_some());
    assert_eq!(p(3).style_id, None);
    assert_eq!(p(4).style_id.as_deref(), Some("Heading1"));
}

/// Hidden text beside the place does not count, a reader sees none.
#[test]
fn a_reader_sees_where_a_paragraph_begins() {
    let mut doc = halves();
    let hidden = |start, end| StyleRun {
        start,
        end,
        style: SpanStyle {
            vanish: Some(true),
            ..SpanStyle::default()
        },
    };
    doc.blocks[2].as_paragraph_mut().expect("p").spans = vec![hidden(0, 2), hidden(4, 5)];
    let doc = doc.insert_text(at(0, 0), "zero ");
    let from = |offset| shape(&turned(&doc, &PagePart::From(at(2, offset))).doc);
    assert_eq!(
        from(2),
        ["P zero one/two", "L three/four"],
        "a section begins"
    );
    assert_eq!(from(3), ["P zero one/two", "P thr", "L ee/four"]);
    let to = |offset| shape(&turned(&doc, &text(at(0, 0), at(2, offset))).doc);
    assert_eq!(to(2), ["L zero one/two", "P three/four"]);
    assert_eq!(to(4), ["L zero one/two", "L three/", "P four"]);
}

#[test]
fn comments_stay_on_their_text() {
    let ranges = |doc: &DocumentTree| {
        let c = &doc.comment_ranges[0];
        (c.start.clone(), c.end.clone())
    };
    let doc = doc();
    let (doc, _) = doc.insert_comment(at(1, 0), at(4, 4), "c".into(), "A".into(), "d".into());
    let pages = turned(&doc, &PagePart::From(at(1, 0)));
    assert_eq!(ranges(&pages.doc), (at(2, 0), at(5, 4)));
    let pages = turned(&doc, &text(at(1, 4), at(4, 1)));
    assert_eq!(ranges(&pages.doc), (at(1, 0), at(6, 3)));
}

/// A locked control takes no break, but there may be one beside it.
#[test]
fn a_locked_control_takes_no_break() {
    let mut doc = DocumentTree::from_paragraphs(["a", "bb", "cc", "d"].map(String::from));
    let open = b"<w:sdt><w:sdtPr><w:lock w:val=\"contentLocked\"/></w:sdtPr><w:sdtContent>";
    let around = |before: Vec<BodyFragment>, after: Vec<BodyFragment>| BodyPassthrough {
        before,
        after,
        ..BodyPassthrough::default()
    };
    let begin = BodyFragment::Open {
        id: 1,
        open_xml: open.to_vec(),
        close_xml: b"</w:sdtContent></w:sdt>".to_vec(),
    };
    let end = BodyFragment::Close { id: 1 };
    let mut on = |n: usize, b| {
        doc.blocks[n].as_paragraph_mut().expect("p").body_xml = Some(Box::new(b));
    };
    on(1, around(vec![begin], Vec::new()));
    on(2, around(Vec::new(), vec![end]));
    let refused = |part: &PagePart| {
        let pages = doc.try_set_page_setup_of(part, &LANDSCAPE, None);
        pages.err()
    };
    let locked = Some(PartRefusal::Control(ControlRefusal::ContentLocked));
    for inside in [at(1, 1), at(1, 2), at(2, 0), at(2, 1)] {
        assert_eq!(
            refused(&PagePart::From(inside.clone())),
            locked,
            "{inside:?}"
        );
    }
    for beside in [at(0, 1), at(1, 0), at(3, 0)] {
        assert_eq!(refused(&PagePart::From(beside.clone())), None, "{beside:?}");
    }
    assert_eq!(refused(&text(at(1, 0), at(2, 2))), None);
    assert_eq!(refused(&text(at(0, 0), at(1, 1))), locked);
}

/// In review the breaks are inserted and the sections changed: accepted it is
/// the document made without review, rejected the one from before.
#[test]
fn a_decision_leaves_one_of_the_two_documents() {
    let blocks = |doc: &DocumentTree| {
        let plain = |b: &Block| match b {
            Block::Paragraph(p) => format!(
                "{:?}",
                Paragraph {
                    dirty: false,
                    ..p.clone()
                }
            ),
            Block::Table(t) => format!("{t:?}"),
        };
        doc.blocks.iter().map(plain).collect::<Vec<_>>()
    };
    let same = |a: &DocumentTree, b: &DocumentTree, what: &str| {
        assert_eq!(shape(a), shape(b), "{what}");
        assert_eq!(blocks(a), blocks(b), "{what}");
        assert_eq!(a.body_section, b.body_section, "{what}");
    };
    for (what, doc) in [("one section", doc()), ("two", halves())] {
        let mut places = vec![at(0, 0), at(0, 2), at(1, 0), at(1, 2), at(1, 3), at(2, 0)];
        places.push(at(doc.blocks.len() as u32 - 1, 4));
        let mut parts: Vec<PagePart> = places.iter().cloned().map(PagePart::From).collect();
        for (i, from) in places.iter().enumerate() {
            parts.extend(
                places[i + 1..]
                    .iter()
                    .map(|to| text(from.clone(), to.clone())),
            );
        }
        if what == "one section" {
            parts.push(text(cell(3, 0, 0, 0), at(4, 2)));
            parts.push(text(at(1, 0), cell(3, 0, 1, 1)));
        }
        for part in parts {
            let Ok(Some(plain)) = doc.try_set_page_setup_of(&part, &LANDSCAPE, None) else {
                continue;
            };
            let what = format!("{what}, {part:?}");
            let made = doc.try_set_page_setup_of(&part, &LANDSCAPE, Some(REVIEW));
            let made = made.expect("they fit").expect("a change").doc;
            assert_eq!(shape(&made), shape(&plain.doc), "{what}");
            assert!(made.has_revisions(), "{what}");
            same(&made.resolve_all_revisions(true), &plain.doc, &what);
            same(&made.resolve_all_revisions(false), &doc, &what);
        }
    }
}
