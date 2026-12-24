//! Issue #1147 — what an entry of a table of contents says: `\s` and `\d`, the
//! number of a sequence, a chapter's, in front of the page number; and nothing
//! of what somebody formatted by hand in the heading.

use super::*;
use crate::{SpanStyle, StyleRun, VertAlign};

/// `text`, in front of it a `SEQ` with `code` that shows `shown`.
fn numbered(text: &str, style: &str, code: &str, shown: &str) -> Block {
    let number = Field {
        start: 0,
        end: shown.len() as u32,
        instruction: code.into(),
        span: None,
        source: None,
    };
    Block::Paragraph(Paragraph {
        text: format!("{shown}{text}"),
        style_id: Some(style.into()),
        fields: vec![number],
        ..Default::default()
    })
}

fn plain(text: &str, style: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.into(),
        style_id: Some(style.into()),
        ..Default::default()
    })
}

/// The entries of the contents `code` in front of `blocks`; every place is on
/// the page of its ordinal.
fn listed(code: &str, blocks: &[Block]) -> Vec<Paragraph> {
    let doc = DocumentTree::from_blocks(blocks.to_vec());
    let top = LogicalPos::new(BlockPath::top(0), 0);
    let put = doc.insert_toc_at(&top, &TocSwitches::default());
    let (doc, first) = put.expect("a place for it");
    let coded = doc.set_field_instruction(LogicalPos::new(first, 0), code);
    let doc = coded.expect("its code");
    let pages = |at: TocPlace| Some((at.paragraph + 1).to_string());
    let (doc, _) = doc.regenerate_tocs(&pages);
    assert!(!doc.regenerate_tocs(&pages).1, "nothing left to update");
    let r = &doc.toc_regions()[0];
    let there = doc.toc_paragraphs(r, r.last).into_iter().cloned();
    there.collect()
}

fn texts(entries: &[Paragraph]) -> Vec<&str> {
    entries.iter().map(|p| p.text.as_str()).collect()
}

#[test]
fn the_number_of_the_chapter_stands_in_front_of_the_page() {
    let hidden = "SEQ chapter \\h";
    let blocks = [
        plain("Preface", "Heading1"),
        numbered("First", "Heading1", hidden, ""),
        plain("Part", "Heading2"),
        numbered("Second", "Heading1", hidden, ""),
    ];
    let shown = listed(r#"TOC \o "1-3" \h \s chapter"#, &blocks);
    assert_eq!(
        texts(&shown),
        ["Preface\t1", "First\t1-2", "Part\t1-3", "Second\t2-4"]
    );
    let page = &shown[3].fields[0];
    assert!(page.instruction.starts_with("PAGEREF _Toc"));
    let own = &shown[3].text[page.start as usize..page.end as usize];
    assert_eq!(own, "4", "only the page is the page's");

    let colon = listed(r#"TOC \o "1-1" \s Chapter \d ": " \p " ""#, &blocks);
    assert_eq!(
        texts(&colon),
        ["Preface 1", "First 1: 2", "Second 2: 4"],
        "between them stands what is asked for"
    );
    let without = listed(r#"TOC \o "1-3" \n "2-2" \s chapter"#, &blocks);
    assert_eq!(without[2].text, "Part", "no page, no chapter");
    let other = listed(r#"TOC \o "1-3" \s appendix"#, &blocks);
    assert_eq!(other[3].text, "Second\t4", "nothing counts so");
}

/// It is spelled as its field spells it, and counted anew where the numbers in
/// the text are old.
#[test]
fn the_number_is_the_one_the_sequence_shows() {
    let roman = "SEQ chapter \\* ROMAN";
    let blocks = [
        numbered(" One", "Heading1", roman, "I"),
        numbered(" Two", "Heading1", "SEQ chapter \\* ROMAN \\r 4", "II"),
        plain("Part", "Heading2"),
    ];
    let shown = listed(r#"TOC \o "2-2" \s chapter \d ".""#, &blocks);
    assert_eq!(texts(&shown), ["Part\tIV.3"]);
}

/// An entry marked in the text is counted where its mark stands.
#[test]
fn a_marked_entry_takes_the_number_in_front_of_it() {
    let mut marked = Paragraph {
        text: "ab".into(),
        ..Default::default()
    };
    let field = |start: u32, end: u32, code: &str| Field {
        start,
        end,
        instruction: code.into(),
        span: None,
        source: None,
    };
    marked.fields = vec![
        field(1, 1, "TC \"Marked\" \\l 1"),
        field(2, 2, "SEQ part \\h"),
    ];
    let before = numbered("x", "Normal", "SEQ part \\h", "");
    let shown = listed("TOC \\f \\s part", &[before, Block::Paragraph(marked)]);
    assert_eq!(texts(&shown), ["Marked\t1-2"]);
}

#[test]
fn the_switches_are_read_and_written() {
    let code = r#"TOC \o "1-3" \h \z \s chapter \d ":" \u"#;
    let sw = TocSwitches::from_instruction(&crate::FieldInstruction::parse(code));
    assert_eq!(sw.sequence.as_deref(), Some("chapter"));
    assert_eq!(sw.sequence_separator.as_deref(), Some(":"));
    assert_eq!(sw.to_instruction(), code);
    let long = r#"TOC \s a \d "1234567""#;
    let sw = TocSwitches::from_instruction(&crate::FieldInstruction::parse(long));
    assert_eq!(sw.sequence_separator.as_deref(), Some("12345"));
}

/// As in Word for the web: a word in italics, a heading all in italics, and a
/// red, a bold and a raised word are plain in their entries.
#[test]
fn formatting_by_hand_stays_in_the_heading() {
    let italic = SpanStyle {
        italic: Some(true),
        ..Default::default()
    };
    let red = SpanStyle {
        color: Some([255, 0, 0, 255]),
        ..Default::default()
    };
    let bold = SpanStyle {
        bold: Some(true),
        ..Default::default()
    };
    let raised = SpanStyle {
        vert_align: Some(VertAlign::Superscript),
        ..Default::default()
    };
    let heading = |text: &str, by_hand: &[(u32, u32, &SpanStyle)]| {
        let spans = by_hand.iter().map(|&(start, end, style)| StyleRun {
            start,
            end,
            style: style.clone(),
        });
        Block::Paragraph(Paragraph {
            text: text.into(),
            style_id: Some("Heading1".into()),
            spans: spans.collect(),
            ..Default::default()
        })
    };
    let blocks = [
        heading("One word here", &[(4, 8, &italic)]),
        heading("All of it", &[(0, 9, &italic)]),
        heading(
            "Red bold high",
            &[(0, 3, &red), (4, 8, &bold), (9, 13, &raised)],
        ),
    ];
    for code in [r#"TOC \o "1-3""#, r#"TOC \o "1-3" \h \z \u"#] {
        let shown = listed(code, &blocks);
        assert_eq!(
            texts(&shown),
            ["One word here\t1", "All of it\t2", "Red bold high\t3"]
        );
        for entry in &shown {
            for run in &entry.spans {
                let s = &run.style;
                let by_hand = (s.italic, s.bold, s.color, s.vert_align);
                assert_eq!(by_hand, (None, None, None, None), "{code}: {}", entry.text);
            }
        }
    }
}
