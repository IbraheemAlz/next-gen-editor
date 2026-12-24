//! Issue #1171 — two generated lists that meet in one paragraph, and one with
//! nothing in it: of two ends at one place the first in `fields` comes first.

use super::*;

const CONTENTS: &str = r#"TOC \o "1-3" \h \z \u"#;
const FIGURES: &str = r#"TOC \h \z \c "Figure""#;

fn head(start: u32, code: &str) -> Field {
    Field {
        start,
        end: 0,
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

fn block(text: &str, style: &str, fields: Vec<Field>) -> Block {
    let len = text.len() as u32;
    let ends = |f: Field| Field {
        end: if f.span == Some(FieldSpan::Head) {
            len
        } else {
            f.end
        },
        ..f
    };
    Block::Paragraph(Paragraph {
        text: text.into(),
        style_id: (!style.is_empty()).then(|| style.into()),
        fields: fields.into_iter().map(ends).collect(),
        ..Default::default()
    })
}

fn caption(text: &str) -> Block {
    let number = Field {
        start: 7,
        end: 8,
        instruction: "SEQ Figure \\* ARABIC".into(),
        span: None,
        source: None,
    };
    block(text, "Caption", vec![number])
}

fn doc_of(blocks: Vec<Block>) -> DocumentTree {
    let mut doc = DocumentTree::from_text("");
    doc.blocks = blocks.into_iter().collect();
    doc
}

fn texts(doc: &DocumentTree) -> Vec<&str> {
    let blocks = doc.blocks.iter();
    blocks
        .filter_map(|b| Some(b.as_paragraph()?.text.as_str()))
        .collect()
}

/// `(first, last, closed)` of every list.
fn regions(doc: &DocumentTree) -> Vec<(u32, u32, bool)> {
    let of = |r: &TocRegion| (r.first, r.last, r.closed);
    doc.toc_regions().iter().map(of).collect()
}

/// The ends in a paragraph as a file has them: `(place, is a beginning)`.
fn ends(doc: &DocumentTree, b: u32) -> Vec<(u32, bool)> {
    let p = doc.nth_paragraph(b).expect("a paragraph");
    let end = |(at, i): (u32, usize)| (at, p.fields[i].span == Some(FieldSpan::Head));
    p.field_ends().into_iter().map(end).collect()
}

const PAGES: &dyn Fn(TocPlace) -> Option<String> = &|_| Some("7".to_owned());

/// `doc` updated: a second update finds nothing to do.
fn updated(doc: &DocumentTree) -> DocumentTree {
    let (doc, _) = doc.regenerate_tocs(PAGES);
    let (again, changed) = doc.regenerate_tocs(PAGES);
    assert!(!changed, "{:?}\n{:?}", texts(&doc), texts(&again));
    doc
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

/// The figures begin in the paragraph the contents end in.
fn meeting() -> DocumentTree {
    doc_of(vec![
        block("Old\t3", "", vec![head(0, CONTENTS)]),
        block("Figure 1: A\t3", "", vec![tail(0), head(0, FIGURES)]),
        block("", "", vec![tail(0)]),
        block("First", "Heading1", vec![]),
        caption("Figure 1: Boats"),
    ])
}

#[test]
fn two_lists_that_meet_in_one_paragraph_are_both_updated() {
    let doc = meeting();
    assert_eq!(regions(&doc), [(0, 1, true), (1, 2, true)]);
    let doc = updated(&doc);
    let lines = [
        "First\t7",
        "Figure 1: Boats\t7",
        "",
        "First",
        "Figure 1: Boats",
    ];
    assert_eq!(texts(&doc), lines);
    assert_eq!(regions(&doc), [(0, 1, true), (1, 2, true)]);
    assert_eq!(ends(&doc, 1), [(0, false), (0, true)]);
}

/// Every way two lists can share a paragraph, with and without text around.
#[test]
fn wherever_they_meet_the_text_beside_them_stays() {
    for before in ["", "Before "] {
        for between in ["", "Between "] {
            for behind in ["", " behind"] {
                let list = "Figure 1: A\t3";
                let text = format!("{before}Old\t3{between}{list}{behind}");
                let a = before.len() as u32;
                let end = a + 5;
                let b = end + between.len() as u32;
                let fields = vec![
                    head(a, CONTENTS),
                    tail(end),
                    head(b, FIGURES),
                    tail(b + list.len() as u32),
                ];
                let doc = doc_of(vec![
                    block(&text, "", fields),
                    block("First", "Heading1", vec![]),
                    caption("Figure 1: Boats"),
                ]);
                assert_eq!(regions(&doc), [(0, 0, true), (0, 0, true)], "{text}");
                let doc = updated(&doc);
                let all = texts(&doc).join("|");
                let first = format!("{before}First\t7");
                assert!(all.starts_with(&first), "{all}");
                assert!(
                    all.contains(&format!("{between}Figure 1: Boats\t7")),
                    "{all}"
                );
                assert!(all.ends_with("First|Figure 1: Boats"), "{all}");
                assert_eq!(all.contains("behind"), !behind.is_empty(), "{all}");
                assert!(!all.contains("Old") && !all.contains(": A"), "{all}");
                assert!(regions(&doc).iter().all(|r| r.2), "{all}");
                assert_eq!(regions(&doc).len(), 2, "{all}");
            }
        }
    }
}

#[test]
fn a_list_with_nothing_in_it_in_front_of_text_is_filled() {
    let one = |text: &str, code: &str| {
        let fields = vec![head(0, code), tail(0)];
        doc_of(vec![
            block(text, "Heading1", fields),
            block("Second", "Heading1", vec![]),
        ])
    };
    let doc = one("Introduction", CONTENTS);
    assert_eq!(regions(&doc), [(0, 0, true)]);
    let doc = updated(&doc);
    let lines = ["Introduction\t7", "Second\t7", "Introduction", "Second"];
    assert_eq!(texts(&doc), lines);
    let style = |b: u32| doc.nth_paragraph(b).and_then(|p| p.style_id.clone());
    assert_eq!(style(2).as_deref(), Some("Heading1"), "a heading as before");
    assert_eq!(regions(&doc), [(0, 2, true)]);

    let doc = updated(&one("Introduction", FIGURES));
    assert_eq!(texts(&doc), [NO_FIGURES_TEXT, "Introduction", "Second"]);
    let doc = updated(&one("", FIGURES));
    assert_eq!(texts(&doc), [NO_FIGURES_TEXT, "Second"]);
}

/// Two with nothing in them, one behind the other, in one paragraph.
#[test]
fn two_empty_lists_in_a_row_stay_two() {
    let fields = vec![head(0, CONTENTS), tail(0), head(0, FIGURES), tail(0)];
    let doc = doc_of(vec![
        block("Text", "", fields),
        block("First", "Heading1", vec![]),
    ]);
    let doc = updated(&doc);
    let lines = ["First\t7", NO_FIGURES_TEXT, "Text", "First"];
    assert_eq!(texts(&doc), lines);
    let codes: Vec<String> = doc
        .toc_regions()
        .into_iter()
        .map(|r| r.instruction)
        .collect();
    assert_eq!(codes, [CONTENTS, FIGURES]);
}

/// A field over several paragraphs in front of the list, around it and in it.
#[test]
fn the_ends_of_other_fields_are_not_the_lists() {
    let other = r#"INCLUDETEXT "a.docx""#;
    let around = doc_of(vec![
        block("Old\t3", "", vec![head(0, other), head(0, CONTENTS)]),
        block("Kept", "", vec![tail(0)]),
        block("Kept too", "", vec![tail(4)]),
        block("First", "Heading1", vec![]),
    ]);
    assert_eq!(regions(&around), [(0, 1, true)]);
    let done = updated(&around);
    assert_eq!(texts(&done), ["First\t7", "Kept", "Kept too", "First"]);
    assert_eq!(ends(&done, 0), [(0, true), (0, true)]);

    let inside = doc_of(vec![
        block("Old\t3", "", vec![head(0, CONTENTS), head(3, other)]),
        block("Old\t3", "", vec![tail(3)]),
        block("Kept", "", vec![tail(0)]),
        block("First", "Heading1", vec![]),
    ]);
    assert_eq!(regions(&inside), [(0, 2, true)]);
    let done = updated(&inside);
    assert_eq!(texts(&done), ["First\t7", "Kept", "First"]);
}

#[test]
fn text_and_enter_go_between_the_two() {
    let typed = meeting().insert_text(at(1, 0), "X");
    assert_eq!(ends(&typed, 1), [(0, false), (1, true)]);
    assert_eq!(regions(&typed), [(0, 1, true), (1, 2, true)]);
    let parted = meeting().split_paragraph(at(1, 0));
    assert_eq!(ends(&parted, 1), [(0, false)]);
    assert_eq!(ends(&parted, 2), [(0, true)]);
    assert_eq!(regions(&parted), [(0, 1, true), (2, 3, true)]);
}

#[test]
fn a_list_with_nothing_in_it_moves_as_one() {
    let doc = doc_of(vec![block("Text", "", vec![head(0, FIGURES), tail(0)])]);
    let typed = doc.insert_text(at(0, 0), "X");
    assert_eq!(ends(&typed, 0), [(1, true), (1, false)]);
    let parted = doc.split_paragraph(at(0, 0));
    assert_eq!((ends(&parted, 0).len(), ends(&parted, 1).len()), (0, 2));
}

#[test]
fn the_text_between_two_lists_can_go() {
    let between = "Figures below";
    let p = match block(between, "", vec![tail(0), head(13, FIGURES)]) {
        Block::Paragraph(p) => p,
        Block::Table(_) => unreachable!(),
    };
    let left = p.delete_text(0, 13);
    let spans: Vec<_> = left.fields.iter().map(|f| f.span).collect();
    assert_eq!(spans, [Some(FieldSpan::Tail), Some(FieldSpan::Head)]);
    /* All of a list, begun and ended here, goes as a whole. */
    let whole = doc_of(vec![block("Old\t3", "", vec![head(0, CONTENTS), tail(5)])]);
    let cut = whole.delete_range(at(0, 0), at(0, 5));
    assert!(regions(&cut.with_whole_fields(&whole)).is_empty());
}

#[test]
fn a_new_list_goes_behind_another_one_never_into_it() {
    let sw = TocSwitches::default();
    let doc = doc_of(vec![
        block("Old\t3", "", vec![head(0, CONTENTS)]),
        block("Behind", "Heading1", vec![tail(0)]),
    ]);
    let put = |doc: &DocumentTree, block, offset| {
        let (doc, first) = doc.insert_toc_at(&at(block, offset), &sw)?;
        Some((doc, first.top_block_index()))
    };
    let into = |block, offset| put(&doc, block, offset);
    assert!(into(0, 0).is_none(), "at the start of its first entry");
    assert!(into(0, 3).is_none(), "in it");
    let (new, first) = into(1, 0).expect("behind its end");
    assert_eq!(texts(&new), ["Old\t3", "", "", "Behind"]);
    assert_eq!(
        (first, regions(&new)),
        (2, vec![(0, 1, true), (2, 2, true)])
    );
    let style = |b: u32| new.nth_paragraph(b).and_then(|p| p.style_id.clone());
    assert_eq!((style(1), style(3)), (None, Some("Heading1".into())));
    let (new, first) = into(1, 6).expect("behind the text behind it");
    assert_eq!(
        (first, regions(&new)),
        (2, vec![(0, 1, true), (2, 2, true)])
    );

    let two = meeting();
    assert!(put(&two, 1, 0).is_none(), "in the second");
    let (new, first) = put(&two, 2, 0).expect("behind both");
    let three = [(0, 1, true), (1, 2, true), (3, 3, true)];
    assert_eq!((first, &regions(&new)[..]), (3, &three[..]));

    let last = doc_of(vec![block("Old\t3", "", vec![head(0, CONTENTS), tail(5)])]);
    let (new, first) = put(&last, 0, 5).expect("behind it");
    assert_eq!(
        (first, regions(&new)),
        (1, vec![(0, 0, true), (1, 1, true)])
    );
}
