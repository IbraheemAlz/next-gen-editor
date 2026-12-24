//! Issue #1171 — two fields over several paragraphs that meet in one
//! paragraph, as Word leaves them where a list of figures begins right behind
//! the table of contents.

use crate::{
    Block, BlockPath, DocumentTree, Field, FieldSpan, LogicalPos, NoteKind, Paragraph, PathStep,
    TocPlace,
};

const CONTENTS: &str = r#"TOC \o "1-3" \h \z \u"#;
const FIGURES: &str = r#"TOC \h \z \c "Figure""#;

fn head(start: u32, end: u32, code: &str) -> Field {
    Field {
        start,
        end,
        instruction: code.into(),
        span: Some(FieldSpan::Head),
        source: None,
    }
}

fn tail(end: u32) -> Field {
    Field {
        start: 0,
        end,
        instruction: String::new(),
        span: Some(FieldSpan::Tail),
        source: None,
    }
}

fn para(text: &str, style: &str, fields: Vec<Field>) -> Paragraph {
    Paragraph {
        text: text.into(),
        style_id: (!style.is_empty()).then(|| style.into()),
        fields,
        ..Default::default()
    }
}

fn doc_of(paragraphs: Vec<Paragraph>) -> DocumentTree {
    let mut doc = DocumentTree::from_text("");
    doc.blocks = paragraphs.into_iter().map(Block::Paragraph).collect();
    doc
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

/// Each paragraph with `⟨` where a field over several paragraphs begins and
/// `⟩` where one ends, in the order they are read.
fn shown(doc: &DocumentTree) -> Vec<String> {
    let one = |p: &Paragraph| {
        let mut ends: Vec<(u32, char)> = Vec::new();
        for f in &p.fields {
            match f.span {
                Some(FieldSpan::Head) => ends.push((f.start, '⟨')),
                Some(FieldSpan::Tail) => ends.push((f.end, '⟩')),
                None => {}
            }
        }
        crate::sort::by_key(&mut ends, |(at, _)| *at);
        let mut out = p.text.clone();
        for (at, sign) in ends.into_iter().rev() {
            out.insert(at as usize, sign);
        }
        out
    };
    doc.blocks
        .iter()
        .map(|b| match b {
            Block::Paragraph(p) => one(p),
            Block::Table(_) => "table".into(),
        })
        .collect()
}

const PAGES: &dyn Fn(TocPlace) -> Option<String> = &|at| Some((at.paragraph + 1).to_string());

/// The last pages of a thesis' lists: the contents end where the list of
/// figures begins, and that list ends in an empty paragraph.
fn thesis() -> DocumentTree {
    let caption = Field {
        start: 7,
        end: 8,
        instruction: r"SEQ Figure \* ARABIC".into(),
        span: None,
        source: None,
    };
    doc_of(vec![
        para("Old\t1", "TOC1", vec![head(0, 5, CONTENTS)]),
        para(
            "Figure 9 Old\t3",
            "TableofFigures",
            vec![tail(0), head(0, 14, FIGURES)],
        ),
        para("", "", vec![tail(0)]),
        para("Introduction", "Heading1", vec![]),
        para("Figure 1 A map", "Caption", vec![caption]),
    ])
}

fn regions(doc: &DocumentTree) -> Vec<(u32, u32, bool, bool)> {
    let one = |r: crate::toc::TocRegion| (r.first, r.last, r.closed, r.tail_kept);
    doc.toc_regions().into_iter().map(one).collect()
}

#[test]
fn a_list_that_begins_where_the_contents_end_is_updated() {
    let doc = thesis();
    assert_eq!(regions(&doc), [(0, 1, true, true), (1, 2, true, true)]);
    let (updated, changed) = doc.regenerate_tocs(PAGES);
    assert!(changed);
    assert_eq!(
        shown(&updated),
        [
            "⟨Introduction\t1",
            "⟩⟨Figure 1 A map\t2",
            "⟩",
            "Introduction",
            "Figure 1 A map",
        ]
    );
    assert_eq!(regions(&updated), regions(&doc));
    assert!(!updated.regenerate_tocs(PAGES).1, "nothing left to update");
    assert_eq!(updated.toc_places(None).len(), 2);
}

/// Every way two lists can meet in one paragraph, with more entries than
/// before and with fewer.
#[test]
fn lists_that_meet_in_one_paragraph_are_each_updated() {
    let entry = |n: u32| format!("Figure {n} Old\t3");
    let headings = |n: usize| {
        let one = |i| para(&format!("Chapter {i}"), "Heading1", vec![]);
        (0..n).map(one).collect::<Vec<_>>()
    };
    for chapters in [0, 1, 3] {
        /* One after the other in one paragraph, the second going on. */
        let text = format!("Old\t1{}", entry(1));
        let len = text.len() as u32;
        let mut blocks = vec![
            para(
                &text,
                "TOC1",
                vec![head(0, len, CONTENTS), tail(5), head(5, len, FIGURES)],
            ),
            para("", "", vec![tail(0)]),
        ];
        blocks.extend(headings(chapters));
        /* Both ended there, with a word behind them. */
        let whole = vec![
            head(0, len + 5, CONTENTS),
            tail(5),
            head(5, len + 5, FIGURES),
            tail(len),
        ];
        let mut both = vec![para(&format!("{text}Words"), "TOC1", whole)];
        both.extend(headings(chapters));
        /* Nothing in either, as libraries write them. */
        let bare = vec![head(0, 0, CONTENTS), tail(0), head(0, 0, FIGURES), tail(0)];
        let mut empty = vec![para("", "", bare)];
        empty.extend(headings(chapters));
        for (what, blocks, rest) in [
            ("going on", blocks, vec!["⟩".to_string()]),
            ("both there", both, vec!["⟩Words".to_string()]),
            ("empty", empty, vec![]),
        ] {
            let doc = doc_of(blocks);
            let (updated, _) = doc.regenerate_tocs(PAGES);
            let mut want: Vec<String> = match chapters {
                0 => vec!["No table of contents entries found.".into()],
                _ => (0..chapters)
                    .map(|i| format!("Chapter {i}\t{}", i + 1 + usize::from(what == "both there")))
                    .collect(),
            };
            want[0].insert(0, '⟨');
            assert_eq!(shown(&updated)[..want.len()], want, "{what} {chapters}");
            let after = &shown(&updated)[want.len()..];
            assert!(
                after[0].starts_with("⟩⟨No table of figures"),
                "{what}: {after:?}"
            );
            assert_eq!(&after[1..1 + rest.len()], rest, "{what} {chapters}");
            assert!(regions(&updated).iter().all(|r| r.2), "{what} {chapters}");
            assert!(!updated.regenerate_tocs(PAGES).1, "{what} {chapters}");
        }
    }
}

/// A field without a result in front of the heading it stands in: the list
/// gets paragraphs of its own, the heading stays.
#[test]
fn an_empty_field_in_front_of_a_text_is_updated() {
    let fields = vec![head(0, 12, CONTENTS), tail(0)];
    let doc = doc_of(vec![para("Introduction", "Heading1", fields)]);
    let (updated, _) = doc.regenerate_tocs(PAGES);
    assert_eq!(shown(&updated), ["⟨Introduction\t1", "⟩Introduction"]);
    let style = |b| {
        updated
            .paragraph_at_path(&BlockPath::top(b))
            .unwrap()
            .style_id
            .clone()
    };
    assert_eq!(
        (style(0), style(1)),
        (Some("TOC1".into()), Some("Heading1".into()))
    );
    assert!(!updated.regenerate_tocs(PAGES).1, "nothing left to update");
}

/// `text` between the end of one field and the begin of the next.
fn between(text: &str) -> DocumentTree {
    let len = text.len() as u32;
    let line = format!("{text}Figure 1\t3");
    let all = line.len() as u32;
    doc_of(vec![
        para("One\t1", "TOC1", vec![head(0, 5, CONTENTS)]),
        para(&line, "", vec![tail(0), head(len, all, FIGURES)]),
        para("", "", vec![tail(0)]),
    ])
}

#[test]
fn deleting_the_text_between_two_fields_keeps_both() {
    let doc = between("Figures below");
    let cut = doc.delete_range(at(1, 0), at(1, 13));
    assert_eq!(shown(&cut), ["⟨One\t1", "⟩⟨Figure 1\t3", "⟩"]);
    assert!(regions(&cut).iter().all(|r| r.2));
    /* And typed there again, between the two. */
    let typed = cut.insert_text(at(1, 0), "See ");
    assert_eq!(shown(&typed)[1], "⟩See ⟨Figure 1\t3");
    /* A footnote as well. */
    let (with, _) = cut.insert_note_at(at(1, 0), NoteKind::Footnote);
    assert_eq!(shown(&with)[1], "⟩\u{FFFC}⟨Figure 1\t3");
}

/// Enter, typing, a deletion at the place of a field that shows nothing: its
/// two ends stay together and in their order.
#[test]
fn a_field_that_shows_nothing_stays_whole() {
    let bare = |text: &str, at: u32| {
        let len = text.len() as u32;
        doc_of(vec![para(
            text,
            "",
            vec![head(at, len, CONTENTS), tail(at)],
        )])
    };
    let doc = bare("beforeafter", 6);
    let enter = doc.split_paragraph(at(0, 6));
    assert_eq!(shown(&enter), ["before", "⟨⟩after"]);
    assert_eq!(shown(&doc.insert_text(at(0, 6), "x")), ["beforex⟨⟩after"]);
    let cut = doc.delete_range(at(0, 3), at(0, 8));
    assert_eq!(shown(&cut), ["bef⟨⟩ter"]);
    /* One that showed something is gone with all of it (issue #1002), and so
    is what was in it. */
    let nested = vec![head(0, 8, "INDEX"), head(2, 8, CONTENTS), tail(5), tail(8)];
    let doc = doc_of(vec![para("abcdefgh", "", nested)]);
    let cut = |a, b| shown(&doc.delete_range(at(0, a), at(0, b)).with_whole_fields(&doc));
    assert_eq!(cut(2, 5), ["⟨abfgh⟩"]);
    assert_eq!(cut(0, 8), [""]);
}

/// A deletion over several paragraphs up to an end of a field, over one of its
/// two ends (issue #1177: the rest is text) and over all of it.
#[test]
fn a_deletion_over_paragraphs_never_opens_a_field() {
    let doc = doc_of(vec![
        para("Title", "", vec![]),
        para("One\t1", "TOC1", vec![head(0, 5, CONTENTS)]),
        para("Two\t2", "TOC1", vec![]),
        para("Words", "", vec![tail(0)]),
        para("More", "", vec![]),
    ]);
    let cut = |a, b| shown(&doc.delete_range(a, b).with_whole_fields(&doc));
    assert_eq!(cut(at(1, 2), at(3, 0)), ["Title", "⟨On⟩Words", "More"]);
    assert_eq!(cut(at(2, 0), at(3, 2)), ["Title", "One\t1", "rds", "More"]);
    assert_eq!(cut(at(1, 3), at(4, 2)), ["Title", "Onere"]);
    assert_eq!(cut(at(0, 2), at(2, 3)), ["Ti\t2", "Words", "More"]);
    assert_eq!(cut(at(0, 2), at(3, 2)), ["Tirds", "More"]);
    assert_eq!(cut(at(0, 5), at(3, 0)), ["TitleWords", "More"]);

    /* Two fields that meet: up to that place, from it, and over one of them. */
    let doc = thesis();
    let cut = |a, b| shown(&doc.delete_range(a, b).with_whole_fields(&doc));
    let rest = ["Introduction", "Figure 1 A map"];
    let is = |lines: &[&str]| -> Vec<String> {
        lines.iter().chain(&rest).map(|l| l.to_string()).collect()
    };
    assert_eq!(cut(at(0, 3), at(1, 0)), is(&["⟨Old⟩⟨Figure 9 Old\t3", "⟩"]));
    assert_eq!(cut(at(1, 0), at(2, 0)), is(&["⟨Old\t1", "⟩"]));
    assert_eq!(cut(at(0, 0), at(1, 0)), is(&["⟨Figure 9 Old\t3", "⟩"]));
    /* The begin of the one and the end of the other are one field again. */
    assert_eq!(cut(at(0, 3), at(1, 6)), is(&["⟨Old 9 Old\t3", "⟩"]));
    /* One that shows nothing, where a deletion begins. */
    let bare = vec![head(3, 3, CONTENTS), tail(3)];
    let doc = doc_of(vec![para("One", "", bare), para("Two", "", vec![])]);
    let cut = doc.delete_range(at(0, 3), at(1, 1));
    assert_eq!(shown(&cut.with_whole_fields(&doc)), ["One⟨⟩wo"]);
}

/// The list of figures is put in behind the contents: Word ends them in the
/// paragraph the next text stands in.
#[test]
fn a_list_goes_in_behind_the_end_of_another() {
    let switches = crate::TocSwitches::default();
    let doc = |text: &str| {
        doc_of(vec![
            para("One\t1", "TOC1", vec![head(0, 5, CONTENTS)]),
            para(text, "", vec![tail(0)]),
        ])
    };
    let put = |doc: &DocumentTree, pos| {
        let (doc, first) = doc.insert_toc_at(&pos, &switches)?;
        Some((shown(&doc), first.top_block_index()))
    };
    let list = |lines: &[&str], first| Some((lines.iter().map(|l| l.to_string()).collect(), first));
    assert_eq!(put(&doc(""), at(1, 0)), list(&["⟨One\t1", "⟩", "⟨⟩"], 2));
    assert_eq!(
        put(&doc("Text"), at(1, 0)),
        list(&["⟨One\t1", "⟩", "⟨⟩", "Text"], 2)
    );
    assert_eq!(
        put(&doc("Text"), at(1, 2)),
        list(&["⟨One\t1", "⟩Te", "⟨⟩", "xt"], 2)
    );
    assert_eq!(put(&doc("Text"), at(0, 2)), None, "not among the entries");
    let nested = BlockPath {
        steps: vec![PathStep::Block(0), PathStep::Cell { row: 0, col: 0 }],
    };
    assert_eq!(put(&doc("Text"), LogicalPos::new(nested, 0)), None);
}
