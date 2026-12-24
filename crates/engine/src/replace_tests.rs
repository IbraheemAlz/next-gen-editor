//! Issue #845 — the matches of a search swapped for other text.

use super::*;
use crate::find::{FindQuery, FindResults, FindView};
use crate::replace::{Replacement, follow_case, within_a_paragraph};

fn para(text: &str) -> Paragraph {
    Paragraph {
        text: text.into(),
        ..Default::default()
    }
}

fn block(text: &str) -> Block {
    Block::Paragraph(para(text))
}

fn doc_of(p: Paragraph) -> DocumentTree {
    DocumentTree::from_blocks(vec![Block::Paragraph(p)])
}

fn find(doc: &DocumentTree, text: &str) -> FindResults {
    let query = FindQuery {
        text: text.into(),
        ..Default::default()
    };
    doc.find_all(&query, &FindView::default())
}

fn all(results: &FindResults, text: &str) -> Vec<Replacement> {
    (0..results.matches.len())
        .map(|index| Replacement {
            index,
            text: text.into(),
            direction: None,
        })
        .collect()
}

/// Every match of `find_text` in `doc` replaced, review mode off.
fn replaced(doc: &DocumentTree, find_text: &str, with: &str) -> DocumentTree {
    let r = find(doc, find_text);
    assert!(!r.matches.is_empty(), "{find_text:?} is found");
    doc.replace_matches(&r, &all(&r, with), None).doc
}

const ME: ReviewStamp<'static> = ReviewStamp {
    author: "Me",
    date: "2026-12-24T00:00:00Z",
};

fn reviewed(doc: &DocumentTree, find_text: &str, with: &str) -> DocumentTree {
    let r = find(doc, find_text);
    assert!(!r.matches.is_empty(), "{find_text:?} is found");
    doc.replace_matches(&r, &all(&r, with), Some(ME)).doc
}

fn first(doc: &DocumentTree) -> &Paragraph {
    doc.nth_paragraph(0).expect("a paragraph")
}

fn bold() -> SpanStyle {
    SpanStyle {
        bold: Some(true),
        ..Default::default()
    }
}

fn italic() -> SpanStyle {
    SpanStyle {
        italic: Some(true),
        ..Default::default()
    }
}

fn revision(kind: RevisionKind, start: u32, end: u32, author: &str) -> Revision {
    Revision {
        start,
        end,
        kind,
        author: author.into(),
        date: "2026-12-01T00:00:00Z".into(),
        id: None,
        prev_attrs: None,
        move_name: None,
    }
}

/// The paragraph's text with its tracked changes marked: `[+ins]`, `[-del]`.
fn marked(p: &Paragraph) -> String {
    let mut out = String::new();
    for (i, c) in p.text.char_indices() {
        for r in &p.revisions {
            if r.start == i as u32 {
                out.push('[');
                out.push(if r.kind.removes_on_accept() { '-' } else { '+' });
            }
        }
        out.push(c);
        for r in &p.revisions {
            if r.end == (i + c.len_utf8()) as u32 {
                out.push(']');
            }
        }
    }
    out
}

#[test]
fn the_new_text_takes_the_formatting_of_the_first_character_it_replaces() {
    let p = para("a zcat b")
        .apply_style(2, 3, bold())
        .apply_style(3, 6, italic());
    let doc = replaced(&doc_of(p), "zcat", "zebra");
    let p = first(&doc);
    assert_eq!(p.text, "a zebra b");
    assert_eq!(p.style_at(2), bold());
    assert_eq!(p.style_at(6), bold(), "the whole of it");
    assert_eq!(p.style_at(7), SpanStyle::default());
    assert!(p.dirty);
}

#[test]
fn every_match_of_a_paragraph_is_replaced_whatever_the_lengths() {
    for (with, want) in [
        ("x", "x and x, x"),
        ("elephant", "elephant and elephant, elephant"),
        ("", " and , "),
    ] {
        let doc = replaced(&DocumentTree::from_text("cat and cat, cat"), "cat", with);
        assert_eq!(first(&doc).text, want);
    }
}

#[test]
fn a_link_whose_text_is_replaced_stays_a_link() {
    let link = |start, end| Hyperlink {
        start,
        end,
        target: "https://example.org".into(),
        ..Default::default()
    };
    let range = |doc: &DocumentTree| {
        first(doc)
            .hyperlinks
            .iter()
            .map(|h| first(doc).text[h.start as usize..h.end as usize].to_string())
            .collect::<Vec<_>>()
    };
    let with = |start, end| {
        let mut p = para("see zcat now");
        p.hyperlinks = vec![link(start, end)];
        doc_of(p)
    };
    assert_eq!(range(&replaced(&with(4, 8), "zcat", "zebra")), ["zebra"]);
    assert_eq!(
        range(&reviewed(&with(4, 8), "zcat", "zebra")),
        ["zebrazcat"]
    );
    /* A link the match runs into: the new text belongs where its first
    character did. */
    assert_eq!(
        range(&replaced(&with(0, 6), "zcat", "zebra")),
        ["see zebra"]
    );
    assert_eq!(range(&replaced(&with(6, 12), "zcat", "zebra")), [" now"]);
    assert!(range(&replaced(&with(4, 8), "zcat", "")).is_empty());
}

#[test]
fn a_comment_stays_on_the_text_it_was_made_on() {
    let commented = |s: u32, e: u32| {
        let mut doc = DocumentTree::from_text("a zcat, a zcat");
        doc.comment_ranges.push(CommentRange {
            id: 1,
            start: LogicalPos::new(BlockPath::top(0), s),
            end: LogicalPos::new(BlockPath::top(0), e),
        });
        doc
    };
    let covered = |doc: &DocumentTree| {
        let r = &doc.comment_ranges[0];
        first(doc).text[r.start.offset as usize..r.end.offset as usize].to_string()
    };
    assert_eq!(covered(&replaced(&commented(10, 14), "zcat", "x")), "x");
    assert_eq!(covered(&replaced(&commented(6, 8), "zcat", "zebra")), ", ");
    assert_eq!(
        covered(&replaced(&commented(0, 14), "zcat", "zebra")),
        "a zebra, a zebra"
    );
    assert_eq!(covered(&reviewed(&commented(6, 8), "zcat", "zebra")), ", ");
}

#[test]
fn a_field_keeps_a_replaced_result_and_a_broken_one_becomes_text() {
    let with = |instruction: &str, start, end| {
        let mut p = para("see Figure 1 below");
        p.fields = vec![Field {
            start,
            end,
            instruction: instruction.into(),
            span: None,
            source: None,
        }];
        doc_of(p)
    };
    let result = |doc: &DocumentTree| {
        first(doc)
            .fields
            .iter()
            .map(|f| first(doc).text[f.start as usize..f.end as usize].to_string())
            .collect::<Vec<_>>()
    };
    let doc = replaced(&with("REF x", 4, 12), "figure 1", "Plate 2");
    assert_eq!(
        (first(&doc).text.as_str(), result(&doc)),
        ("see Plate 2 below", vec!["Plate 2".into()])
    );
    let doc = replaced(&with("REF x", 4, 12), "figure", "Plate");
    assert_eq!(result(&doc), ["Plate 1"]);
    /* The match runs out of the field: what is left of it is plain text. */
    let doc = replaced(&with("REF x", 4, 12), "1 below", "one");
    assert_eq!(first(&doc).text, "see Figure one");
    assert!(result(&doc).is_empty());
    let doc = replaced(&with("REF x", 4, 5), "Figure", "Plate");
    assert_eq!(first(&doc).text, "see Plate 1 below");
    assert!(
        result(&doc).is_empty(),
        "never a field over half the new text"
    );
    /* An emptied form field shows its placeholder again, and a placeholder
    is nothing to find. */
    let doc = replaced(&with("FORMTEXT", 4, 12), "figure 1", "");
    assert_eq!(result(&doc), [protection::FORM_TEXT_PLACEHOLDER]);
    assert_eq!(
        find(&doc, " ").matches.len(),
        2,
        "the two typed spaces only"
    );
}

#[test]
fn deleted_text_inside_a_match_goes_with_it() {
    /* z[del c][ins k]at */
    let mut p = para("a zckat b");
    p.revisions = vec![
        revision(RevisionKind::Delete, 3, 4, "Other"),
        revision(RevisionKind::Insert, 4, 5, "Other"),
    ];
    let doc = replaced(&doc_of(p), "zkat", "zebra");
    assert_eq!(marked(first(&doc)), "a zebra b");
    /* The letter is what is left of `é` once its accent is deleted. */
    let mut p = para("cafe\u{301}!");
    p.revisions = vec![revision(RevisionKind::Delete, 4, 6, "Other")];
    let doc = replaced(&doc_of(p), "cafe", "tea");
    assert_eq!(marked(first(&doc)), "tea!");
}

#[test]
fn text_in_a_pending_insertion_is_replaced_in_it() {
    let mut p = para("a zcat b");
    p.revisions = vec![revision(RevisionKind::Insert, 0, 8, "Other")];
    let doc = replaced(&doc_of(p), "zcat", "zebra");
    assert_eq!(marked(first(&doc)), "[+a zebra b]");
}

#[test]
fn review_mode_marks_the_old_text_deleted_and_the_new_inserted() {
    let p = para("a zcat b").apply_style(2, 6, bold());
    let doc = reviewed(&doc_of(p), "zcat", "zebra");
    let p = first(&doc);
    assert_eq!(marked(p), "a [+zebra][-zcat] b");
    assert_eq!(p.style_at(2), bold());
    assert_eq!(p.style_at(7), bold());
    assert!(p.revisions.iter().all(|r| r.author == "Me"));
    assert_eq!(
        find(&doc, "zcat").matches.len(),
        0,
        "what is deleted is gone"
    );
    /* The same shape typing over the match leaves. */
    let typed = {
        let doc = DocumentTree::from_text("a zcat b");
        let at = |o| LogicalPos::new(BlockPath::top(0), o);
        doc.tracked_delete_range(at(2), at(6), "Me".into(), ME.date.into())
            .tracked_insert_text(at(2), "zebra", "Me".into(), ME.date.into())
    };
    let doc = reviewed(&DocumentTree::from_text("a zcat b"), "zcat", "zebra");
    assert_eq!(first(&doc).text, first(&typed).text);
    assert_eq!(first(&doc).revisions, first(&typed).revisions);
    /* Nothing to insert: only the deletion. */
    let doc = reviewed(&DocumentTree::from_text("a zcat b"), "zcat", "");
    assert_eq!(marked(first(&doc)), "a [-zcat] b");
    /* The reviewer's own insertion is not marked, it changes. */
    let mut p = para("a zcat b");
    p.revisions = vec![revision(RevisionKind::Insert, 1, 7, "Me")];
    let doc = reviewed(&doc_of(p), "zcat", "zebra");
    assert_eq!(marked(first(&doc)), "a[+ zebra ]b");
}

#[test]
fn every_story_is_edited_and_only_what_matched() {
    let cell = |blocks| TableCell {
        blocks,
        ..Default::default()
    };
    let table = |cells: Vec<TableCell>| {
        Block::Table(Table {
            grid: vec![1000; cells.len()],
            rows: vec![TableRow {
                cells,
                ..Default::default()
            }],
            ..Default::default()
        })
    };
    let untouched = Paragraph {
        source_xml: Some(b"<w:p/>".to_vec()),
        ..para("nothing here")
    };
    let doc = DocumentTree::from_blocks(vec![
        Block::Paragraph(untouched),
        table(vec![cell(vec![
            block("cat a"),
            table(vec![cell(vec![block("cat b")])]),
        ])]),
        block("cat c and cat e"),
    ]);
    let (doc, host, at) =
        doc.insert_text_box_at(LogicalPos::new(BlockPath::top(2), 5), 914_400, 914_400);
    let doc = doc.with_updated_text_box(&host, at, vec![block("cat d")]);
    let (mut doc, id) =
        doc.insert_note_at(LogicalPos::new(BlockPath::top(0), 7), NoteKind::Footnote);
    if let Some(n) = doc.footnote_stories.get_mut(&(id as i32)) {
        n.body = vec![block("cat note")];
        n.dirty = false;
    }
    doc.headers.insert("h1".into(), vec![block("cat header")]);
    doc.footers.insert("f1".into(), vec![block("no match")]);
    doc.body_section.header_refs.default = Some("h1".into());
    doc.body_section.footer_refs.default = Some("f1".into());
    doc.hf_dirty = Default::default();

    let r = find(&doc, "cat");
    assert_eq!(r.matches.len(), 7);
    for review in [None, Some(ME)] {
        let out = doc.replace_matches(&r, &all(&r, "horse"), review).doc;
        let text = |path: BlockPath| out.paragraph_at_path(&path).expect("a paragraph").clone();
        let in_cell = |inner: &[u32]| BlockPath {
            steps: std::iter::once(PathStep::Block(1))
                .chain(
                    inner
                        .iter()
                        .flat_map(|b| [PathStep::Cell { row: 0, col: 0 }, PathStep::Block(*b)]),
                )
                .collect(),
        };
        let new = |with: &str| match review {
            Some(_) => format!("[+horse][-cat] {with}"),
            None => format!("horse {with}"),
        };
        assert_eq!(marked(&text(in_cell(&[0]))), new("a"));
        assert_eq!(marked(&text(in_cell(&[1, 0]))), new("b"));
        assert_eq!(
            marked(&text(BlockPath::top(2))).replace('\u{FFFC}', "¤"),
            format!("{}¤ and {}", new("c"), new("e"))
        );
        /* The box's anchor moved with the text before it. */
        let host = text(BlockPath::top(2));
        let boxed = host
            .inline_objects
            .iter()
            .find_map(|io| match &io.kind {
                InlineKind::TextBox { story, .. } => Some((io.at, story)),
                _ => None,
            })
            .expect("the box");
        assert_eq!(&host.text[boxed.0 as usize..][..3], "\u{FFFC}");
        let first_of = |blocks: &[Block]| marked(blocks[0].as_paragraph().expect("a paragraph"));
        assert_eq!(first_of(&boxed.1.body), new("d"));
        assert!(boxed.1.dirty);
        assert_eq!(first_of(&out.headers["h1"]), new("header"));
        assert_eq!(
            first_of(&out.footnote_stories[&(id as i32)].body),
            new("note")
        );
        assert!(out.footnote_stories[&(id as i32)].dirty);
        assert!(out.hf_dirty.headers.contains("h1"));
        assert!(
            !out.hf_dirty.footers.contains("f1"),
            "no match, no new bytes"
        );
        let untouched = text(BlockPath::top(0));
        assert_eq!(untouched.dirty, doc.nth_paragraph(0).unwrap().dirty);
    }
    /* Only the ones named. */
    let some = doc
        .replace_matches(
            &r,
            &[Replacement {
                index: 6,
                text: "horse".into(),
                direction: None,
            }],
            None,
        )
        .doc;
    assert_eq!(find(&some, "cat").matches.len(), 6);
    assert_eq!(find(&some, "horse").matches.len(), 1);
}

#[test]
fn a_paragraph_without_a_match_keeps_its_source_bytes() {
    let clean = |text: &str| {
        Block::Paragraph(Paragraph {
            source_xml: Some(b"<w:p/>".to_vec()),
            ..para(text)
        })
    };
    let doc = DocumentTree::from_blocks(vec![clean("cat"), clean("dog"), clean("cat")]);
    let doc = replaced(&doc, "cat", "horse");
    let kept: Vec<bool> = doc
        .blocks
        .iter()
        .map(|b| {
            b.as_paragraph()
                .is_some_and(|p| p.source_xml.is_some() && !p.dirty)
        })
        .collect();
    assert_eq!(kept, [false, true, false]);
}

#[test]
fn a_replacement_follows_the_case_of_the_match() {
    for (matched, text, want) in [
        ("zcat", "zdog", "zdog"),
        ("ZCAT", "zdog", "ZDOG"),
        ("Zcat", "zdog", "Zdog"),
        ("ZCat", "zdog", "Zdog"),
        ("zCat", "zdog", "zdog"),
        ("A", "the", "The"),
        ("zcat", "NGO", "NGO"),
        ("Zcat", "NGO", "NGO"),
        ("“Zcat”", "“zdog”", "“Zdog”"),
        ("3D", "flat", "flat"),
        ("ZCAT", "straße", "STRASSE"),
        ("Zcat", "ßa", "SSa"),
        ("كتاب", "قلم", "قلم"),
        ("Zcat", "قلم", "قلم"),
        ("Zcat", "", ""),
        ("", "zdog", "zdog"),
    ] {
        assert_eq!(follow_case(matched, text), want, "{matched:?} -> {text:?}");
    }
}

#[test]
fn a_replacement_never_makes_a_paragraph() {
    assert_eq!(
        within_a_paragraph("a\r\nb\nc\rd"),
        "a\u{2028}b\u{2028}c\u{2028}d"
    );
    assert_eq!(within_a_paragraph("a\tb"), "a\tb");
}

#[test]
fn a_place_moves_with_the_text_around_it() {
    let doc = DocumentTree::from_blocks(vec![Block::Paragraph(para("cat a cat b"))]);
    let r = find(&doc, "cat");
    let out = doc.replace_matches(&r, &all(&r, "horse"), None);
    /* "horse a horse b" */
    for (before, after) in [
        (0, 0),
        (1, 5),
        (3, 5),
        (5, 7),
        (6, 8),
        (7, 13),
        (9, 13),
        (11, 15),
    ] {
        assert_eq!(out.moved(0, before), after, "{before}");
    }
    assert_eq!(out.moved(1, 7), 7, "another paragraph");
}
