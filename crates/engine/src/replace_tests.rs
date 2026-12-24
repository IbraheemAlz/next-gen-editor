//! Issue #845 — the matches of a search swapped for other text.

use super::*;
use crate::find::{FindQuery, FindResults, FindView};
use crate::replace::{Replacement, follow_case, within_a_paragraph};
use crate::text_remap::TextEdit;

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
            }]
            .into(),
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

/* ---- hidden text (#857) ---- */

fn hidden() -> SpanStyle {
    SpanStyle {
        vanish: Some(true),
        ..Default::default()
    }
}

/// The text with its hidden runs in braces.
fn braced(p: &Paragraph) -> String {
    let mut out = marked(p);
    let hides = |r: &&StyleRun| r.style.vanish == Some(true);
    for r in p.spans.iter().filter(hides) {
        let run = &p.text[r.start as usize..r.end as usize];
        out = out.replacen(run, &format!("{{{run}}}"), 1);
    }
    out
}

#[test]
fn hidden_text_stays_when_what_is_around_it_is_replaced() {
    let around = || doc_of(para("x ABsecretCD y").apply_style(4, 10, hidden()));
    assert_eq!(
        braced(first(&replaced(&around(), "abcd", "Z"))),
        "x Z{secret} y"
    );
    assert_eq!(
        braced(first(&replaced(&around(), "abcd", ""))),
        "x {secret} y"
    );
    assert_eq!(
        braced(first(&replaced(&around(), "bc", "-"))),
        "x A-{secret}D y"
    );
    assert_eq!(
        braced(first(&reviewed(&around(), "abcd", "Z"))),
        "x [+Z][-AB]{secret}[-CD] y"
    );
    /* `Price: 100` with a hidden `cost 100` beside it. */
    let price = para("cost 100, price: 100").apply_style(0, 8, hidden());
    let doc = replaced(&doc_of(price), "100", "200");
    assert_eq!(braced(first(&doc)), "{cost 100}, price: 200");
    /* A hidden picture inside a match keeps its place in the text. */
    let mut p = para("AB\u{FFFC}CD").apply_style(2, 5, hidden());
    p.inline_objects = vec![InlineObject {
        at: 2,
        kind: InlineKind::NoteSelfRef {
            kind: NoteKind::Footnote,
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    }];
    let doc = replaced(&doc_of(p), "abcd", "longer");
    assert_eq!(first(&doc).text, "longer\u{FFFC}");
    assert_eq!(first(&doc).inline_objects[0].at, 6);
}

/* ---- review mode keeps what the text belongs to ---- */

#[test]
fn review_mode_keeps_the_field_and_the_link_of_what_it_replaces() {
    let with = |instruction: &str, start, end| {
        let mut p = para("see zcat now");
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
        let p = first(doc);
        p.fields
            .iter()
            .map(|f| p.text[f.start as usize..f.end as usize].to_string())
            .collect::<Vec<_>>()
    };
    for instruction in ["HYPERLINK \"https://example.org\"", "FORMTEXT"] {
        let doc = reviewed(&with(instruction, 4, 8), "zcat", "zebra");
        assert_eq!(result(&doc), ["zebrazcat"], "{instruction}");
        let kept = doc.resolve_all_revisions(true);
        assert_eq!(first(&kept).text, "see zebra now");
        assert_eq!(result(&kept), ["zebra"], "{instruction}: accepted");
        let back = doc.resolve_all_revisions(false);
        assert_eq!(first(&back).text, "see zcat now");
        assert_eq!(result(&back), ["zcat"], "{instruction}: rejected");
    }
    /* A field that begins behind the first replaced character stays there. */
    let doc = reviewed(&with("REF x", 5, 8), "zcat", "zebra");
    assert_eq!(result(&doc), ["cat"]);
    /* The reviewer's own pending link: its text changes in place. */
    let mut p = para("see zcat now");
    p.hyperlinks = vec![Hyperlink {
        start: 4,
        end: 8,
        target: "https://example.org".into(),
        ..Default::default()
    }];
    p.revisions = vec![revision(RevisionKind::Insert, 4, 8, "Me")];
    let doc = reviewed(&doc_of(p), "zcat", "zebra");
    let p = first(&doc);
    assert_eq!(marked(p), "see [+zebra] now");
    assert_eq!((p.hyperlinks[0].start, p.hyperlinks[0].end), (4, 9));
}

#[test]
fn review_mode_marks_each_match_by_whose_text_it_is() {
    /* "cat |cat |c{at}t cat", the second word mine and pending. */
    let mut p = para("cat cat c12at cat").apply_style(9, 11, hidden());
    p.revisions = vec![revision(RevisionKind::Insert, 4, 8, "Me")];
    let doc = reviewed(&doc_of(p.clone()), "cat", "ox");
    assert_eq!(
        marked(first(&doc)),
        "[+ox][-cat] [+ox ox][-c]12[-at] [+ox][-cat]",
        "one insertion where two of mine meet"
    );
    let kept = doc.resolve_all_revisions(true);
    assert_eq!(first(&kept).text, "ox ox ox12 ox");
    /* All of it mine: nothing is marked. */
    p.revisions = vec![revision(RevisionKind::Insert, 0, 17, "Me")];
    let doc = reviewed(&doc_of(p), "cat", "ox");
    assert_eq!(marked(first(&doc)), "[+ox ox ox12 ox]");
}

/* ---- one pass over a paragraph ---- */

/// The replacements of a paragraph made one at a time with the paragraph's
/// own edits, back to front: what one pass over it must come to.
fn one_by_one(p: &Paragraph, matches: &[(u32, u32)], text: &str) -> Paragraph {
    let mut p = p.clone();
    for &(start, end) in matches.iter().rev() {
        p.fields.retain(|f| {
            !f.is_local() || f.end <= start || end <= f.start || (f.start <= start && end <= f.end)
        });
        let first = p.text[start as usize..]
            .chars()
            .next()
            .expect("a character");
        let first = start + first.len_utf8() as u32;
        if text.is_empty() {
            p = p.delete_text(start, end);
            continue;
        }
        if first < end {
            p = p.delete_text(first, end);
        }
        let len = p.text.len() as u32;
        let mut next = p.with_spliced_range(start, first, text);
        let new = text.len() as u32;
        SourceMarkup::note_replace(&mut next.source_markup, len, start, first, new);
        p = next;
    }
    p
}

/// A paragraph of `words` with every kind of range laid over it, at places
/// `next` picks.
fn overlaid(words: usize, next: &mut impl FnMut(usize) -> usize) -> Paragraph {
    let pool = ["cat", "ca", "t", "قطة", " ", "cat", "é", "dog "];
    let text: String = (0..words).map(|_| pool[next(pool.len())]).collect();
    let mut p = para(&text);
    let stops: Vec<u32> = (text.char_indices().map(|(i, _)| i as u32))
        .chain([text.len() as u32])
        .collect();
    let range = |next: &mut dyn FnMut(usize) -> usize| {
        let (a, b) = (stops[next(stops.len())], stops[next(stops.len())]);
        (a.min(b), a.max(b))
    };
    let mut at = 0;
    while at + 1 < stops.len() {
        let to = (at + 1 + next(6)).min(stops.len() - 1);
        let style = if next(2) == 0 { bold() } else { italic() };
        p.spans.push(StyleRun {
            start: stops[at],
            end: stops[to],
            style,
        });
        at = to + next(2);
    }
    let mut markup = SourceMarkup {
        text_len: text.len() as u32,
        ..Default::default()
    };
    for _ in 0..words / 3 {
        let mut some = || loop {
            let (s, e) = range(next);
            if s < e {
                return (s, e);
            }
        };
        let (start, end) = some();
        p.hyperlinks.push(Hyperlink {
            start,
            end,
            target: "#a".into(),
            ..Default::default()
        });
        let (s, e) = some();
        p.revisions
            .push(revision(RevisionKind::Insert, s, e, "Other"));
        let (start, end) = some();
        p.fields.push(Field {
            start,
            end,
            instruction: "HYPERLINK x".into(),
            span: None,
            source: None,
        });
        let (start, end) = some();
        markup.runs.push(SourceRun {
            start,
            end,
            ..Default::default()
        });
        markup.markers.push(SourceMarker {
            at: start,
            ..Default::default()
        });
    }
    p.source_markup = Some(Box::new(markup));
    p
}

#[test]
fn one_pass_comes_to_what_one_replacement_at_a_time_does() {
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let mut made = 0;
    for round in 0..400 {
        let p = overlaid(3 + round % 25, &mut next);
        let doc = doc_of(p.clone());
        for (query, text) in [
            ("cat", "x"),
            ("ca", "longer"),
            ("t", ""),
            ("قطة", "cat cat"),
        ] {
            let r = find(&doc, query);
            let at: Vec<(u32, u32)> = r.matches.iter().map(|m| (m.start, m.end)).collect();
            made += at.len();
            let out = doc.replace_matches(&r, &all(&r, text), None).doc;
            let mut got = first(&out).clone();
            let mut want = one_by_one(&p, &at, text);
            (got.dirty, want.dirty) = (true, true);
            assert_eq!(
                format!("{got:#?}"),
                format!("{want:#?}"),
                "{query:?} -> {text:?} in {:?}",
                p.text
            );
        }
    }
    assert!(made > 1000, "{made} replacements");
}

/// Every range of `p` moved along with `edit`, a character put in.
fn carry(p: &mut Paragraph, edit: TextEdit) {
    let to = |at: u32| {
        if at >= edit.at {
            at + edit.inserted
        } else {
            at
        }
    };
    for s in &mut p.spans {
        (s.start, s.end) = (to(s.start), to(s.end));
    }
    for f in &mut p.fields {
        (f.start, f.end) = (to(f.start), to(f.end));
    }
    for o in &mut p.inline_objects {
        o.at = to(o.at);
    }
    p.remap_range_overlays(edit);
}

/// What [`overlaid`] lays over a paragraph, with tracked changes of the
/// reviewer's own, hidden text and notes among them. Source runs and one
/// author's changes of one kind lie side by side, as in every document.
fn reviewed_paragraph(words: usize, next: &mut impl FnMut(usize) -> usize) -> Paragraph {
    let mut p = overlaid(words, next);
    let mut stops: Vec<u32> = (p.text.char_indices().map(|(i, _)| i as u32))
        .chain([p.text.len() as u32])
        .collect();
    /* Notes: each has its character in the text. */
    for _ in 0..next(3) {
        let at = stops[next(stops.len())];
        let edit = p.splice_text(at, 0, "\u{FFFC}");
        carry(&mut p, edit);
        p.inline_objects.push(InlineObject {
            at,
            kind: InlineKind::FootnoteRef {
                id: at,
                custom_mark_follows: false,
            },
            anchor: None,
            source_xml: None,
            drawing: None,
            look: None,
        });
        stops = (p.text.char_indices().map(|(i, _)| i as u32))
            .chain([p.text.len() as u32])
            .collect();
    }
    p.inline_objects.sort_by_key(|o| o.at);
    let apart = |least: usize, next: &mut dyn FnMut(usize) -> usize| {
        let (mut out, mut at) = (Vec::new(), next(4));
        while at + 1 < stops.len() {
            let to = (at + 1 + next(5)).min(stops.len() - 1);
            out.push((stops[at], stops[to]));
            at = to + least + next(4);
        }
        out
    };
    let ids = [None, None, Some(7)];
    for (kind, author) in [
        (RevisionKind::Insert, "Me"),
        (RevisionKind::Delete, "Me"),
        (RevisionKind::Delete, "Other"),
        (RevisionKind::MoveFrom, "Other"),
        (RevisionKind::FormatChange, "Me"),
    ] {
        if next(3) == 0 {
            continue;
        }
        /* Two deletions of one author that meet are one already. */
        let least = usize::from(kind == RevisionKind::Delete);
        for (start, end) in apart(least, next) {
            p.revisions.push(Revision {
                id: ids[next(3)],
                ..revision(kind, start, end, author)
            });
        }
    }
    for (start, end) in apart(0, next) {
        if next(4) == 0 {
            p = p.set_style(start, end, hidden());
        }
    }
    let runs = apart(0, next);
    let markup = p.source_markup.as_mut().expect("source markup");
    markup.runs = (runs.into_iter().enumerate())
        .map(|(i, (start, end))| SourceRun {
            start,
            end,
            lead: vec![i as u8],
            ..Default::default()
        })
        .collect();
    let bookmark = |i: usize| format!("<w:bookmarkStart w:id=\"{i}\" w:name=\"b{i}\"/>");
    for (i, (start, end)) in apart(0, next).into_iter().enumerate() {
        let ends = format!("<w:bookmarkEnd w:id=\"{i}\"/>");
        for (at, xml) in [(start, bookmark(i)), (end, ends)] {
            markup.markers.push(SourceMarker {
                at,
                xml: xml.into_bytes(),
                ..Default::default()
            });
        }
    }
    markup.markers.sort_by_key(|m| m.at);
    p
}

/// `p` in one spelling: neighbours that look the same are one span, and
/// ranges that overlap come in one order.
fn in_order(p: &Paragraph) -> String {
    let mut p = p.apply_style(0, p.text.len() as u32, SpanStyle::default());
    p.hyperlinks.sort_by_key(|h| (h.start, h.end));
    p.fields.sort_by_key(|f| (f.start, f.end));
    p.revisions.sort_by_key(|r| {
        let who = (r.kind as u8, r.author.clone(), r.date.clone(), r.id);
        (r.start, r.end, who)
    });
    if let Some(m) = p.source_markup.as_mut() {
        m.markers.sort_by_key(|m| m.at);
    }
    format!("{p:#?}")
}

/// Issue #1036 — with Track Changes on, one pass records what replacing the
/// matches one by one does.
#[test]
fn one_tracked_pass_comes_to_what_one_replacement_at_a_time_does() {
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let (mut made, mut several) = (0, 0);
    for round in 0..250 {
        let p = reviewed_paragraph(3 + round % 30, &mut next);
        let hides = |s: &StyleRun| s.style.vanish == Some(true);
        let hidden: Vec<(u32, u32)> = (p.spans.iter().filter(|s| hides(s)))
            .map(|s| (s.start, s.end))
            .collect();
        for (query, text) in [
            ("cat", "x"),
            ("ca", "longer"),
            ("t", ""),
            ("قطة", "cat cat"),
            ("a", "é"),
            ("cat", ""),
            ("cat", "o"),
            ("قطة", ""),
            ("قطة", "ق"),
        ] {
            let changes: Vec<(u32, u32, &str)> = (p.text.match_indices(query))
                .map(|(i, m)| (i as u32, (i + m.len()) as u32, text))
                .collect();
            if p.is_pending(&changes, &hidden, "Me") {
                continue;
            }
            made += changes.len();
            several += usize::from(changes.len() > 2);
            let mut want = p.clone();
            let one_by_one: Vec<TextEdit> = (changes.iter().rev())
                .flat_map(|c| want.tracked_replace(*c, &hidden, ME))
                .collect();
            let mut got = p.clone();
            let edits = got.tracked_replace_all(&changes, &hidden, ME);
            assert_eq!(edits, one_by_one, "{query:?} -> {text:?} in {:?}", p.text);
            assert_eq!(
                in_order(&got),
                in_order(&want),
                "{query:?} -> {text:?} in {p:#?}"
            );
        }
    }
    assert!(
        made > 1000 && several > 100,
        "{made} replacements, {several}"
    );
}

#[test]
fn a_hundred_thousand_tracked_matches_in_one_paragraph_are_one_pass() {
    const N: usize = 100_000;
    let doc = DocumentTree::from_text(&"a ".repeat(N));
    let r = find(&doc, " ");
    let out = doc.replace_matches(&r, &all(&r, "_"), Some(ME));
    let p = first(&out.doc);
    assert_eq!(p.text, "a_ ".repeat(N));
    assert_eq!(p.revisions.len(), 2 * N);
    assert_eq!(out.moved(0, 2 * N as u32), 3 * N as u32);
}

#[test]
fn a_hundred_thousand_matches_in_one_paragraph_are_one_pass() {
    const N: usize = 100_000;
    let doc = DocumentTree::from_text(&"a ".repeat(N));
    let r = find(&doc, " ");
    assert_eq!(r.matches.len(), N);
    let out = doc.replace_matches(&r, &all(&r, "_"), None);
    assert_eq!(first(&out.doc).text, "a_".repeat(N));
    assert_eq!(out.moved(0, 2 * N as u32), 2 * N as u32);
}

/* ---- many stories ---- */

#[test]
fn a_thousand_notes_are_edited_where_they_are() {
    let mut doc = DocumentTree::from_text("text");
    for i in 0..1000 {
        let at = LogicalPos::new(BlockPath::top(0), 4);
        let id = doc.fresh_note_id(NoteKind::Footnote) as i32;
        let (next, _) = doc.insert_note_at(at, NoteKind::Footnote);
        doc = next;
        let note = doc.footnote_stories.get_mut(&id).expect("the note");
        let text = if i % 2 == 0 { "a cat" } else { "nothing" };
        note.body = vec![block(text)];
        note.dirty = false;
        note.source_xml = Some(b"<w:footnote/>".to_vec());
    }
    doc.notes_dirty = Default::default();
    let out = replaced(&doc, "cat", "horse");
    let changed = |n: &&NoteStory| {
        let text = &n.body[0].as_paragraph().expect("a paragraph").text;
        assert_eq!(n.dirty, text == "a horse", "{text}");
        assert_eq!(n.source_xml.is_none(), n.dirty);
        n.dirty
    };
    assert_eq!(out.footnote_stories.values().filter(changed).count(), 500);
    assert!(out.notes_dirty.footnotes && !out.notes_dirty.endnotes);
}

#[test]
fn a_box_in_a_box_in_a_header_is_edited() {
    let at = |o| LogicalPos::new(BlockPath::top(0), o);
    let boxed = |outer: &str, inner: Vec<Block>| {
        let doc = DocumentTree::from_text(outer);
        let (doc, host, at) = doc.insert_text_box_at(at(3), 914_400, 914_400);
        let doc = doc.with_updated_text_box(&host, at, inner);
        doc.blocks.into_iter().collect::<Vec<_>>()
    };
    let mut doc = DocumentTree::from_text("no match");
    let header = boxed("cat 1", boxed("cat 2", vec![block("cat 3")]));
    doc.headers.insert("h1".into(), header);
    doc.body_section.header_refs.default = Some("h1".into());
    let out = replaced(&doc, "cat", "horse");
    assert_eq!(find(&out, "cat").matches.len(), 0);
    let r = find(&out, "horse");
    let depths: Vec<usize> = r.stories.iter().map(|s| s.boxes.len()).collect();
    assert_eq!((r.matches.len(), depths), (3, vec![0, 1, 2]));
    assert!(out.hf_dirty.headers.contains("h1"));
}

#[test]
fn a_paragraph_takes_the_direction_that_comes_with_its_text() {
    let doc = DocumentTree::from_blocks(vec![block("cat"), block("a cat")]);
    let r = find(&doc, "cat");
    let mut edits = all(&r, "قطة");
    edits[0].direction = Some(TextDirection::Rtl);
    let out = doc.replace_matches(&r, &edits, None).doc;
    let directions: Vec<_> = (out.blocks.iter())
        .filter_map(Block::as_paragraph)
        .map(|p| (p.props.direction, p.direct_overrides.direction))
        .collect();
    let rtl = Some(TextDirection::Rtl);
    assert_eq!(directions, [(rtl, rtl), (None, None)]);
}
