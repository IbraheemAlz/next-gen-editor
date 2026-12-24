//! Issue #1462 — whole lines pasted into a line: the copy ends with the mark of
//! its last paragraph, so the line they go into stands behind them as it was. An
//! empty Arabic line was left-to-right afterwards, an empty heading plain text.

use crate::*;

/// A right-to-left, centred paragraph whose text is typed bold.
fn arabic(text: &str) -> Paragraph {
    let own = ParaProperties {
        alignment: Some(Alignment::Center),
        direction: Some(TextDirection::Rtl),
        ..ParaProperties::default()
    };
    Paragraph {
        text: text.into(),
        props: own.clone(),
        direct_overrides: own,
        mark_style: Some(Box::new(SpanStyle {
            bold: Some(true),
            ..SpanStyle::default()
        })),
        ..Paragraph::default()
    }
}

fn plain(text: &str) -> Paragraph {
    Paragraph {
        text: text.into(),
        ..Paragraph::default()
    }
}

fn look(p: &Paragraph) -> (Option<TextDirection>, Option<Alignment>, bool) {
    let mark = p.mark_style.as_deref();
    let bold = mark.and_then(|m| m.bold) == Some(true);
    (p.props.direction, p.props.alignment, bold)
}

/// The paragraphs after `lines` and the mark of the last one went in behind
/// `at` bytes of `target`.
fn pasted(target: Paragraph, at: u32, lines: &[&str], reviewed: bool) -> Vec<Paragraph> {
    let mut doc = DocumentTree::from_text("");
    doc.blocks = [Block::Paragraph(target)].into_iter().collect();
    let mut blocks: Vec<Block> = lines.iter().map(|t| Block::Paragraph(plain(t))).collect();
    blocks.push(Block::Paragraph(plain("")));
    let at = LogicalPos::new(BlockPath::top(0), at);
    let (doc, caret) = match reviewed {
        true => doc.tracked_insert_rich_blocks(at, &blocks, "A", "2026-12-25T00:00:00Z"),
        false => doc.insert_rich_blocks(at, &blocks),
    };
    let last = blocks.len() as u32 - 1;
    assert_eq!(caret, LogicalPos::new(BlockPath::top(last), 0));
    let all = doc.blocks.iter().map(|b| b.as_paragraph().unwrap().clone());
    all.collect()
}

#[test]
fn an_empty_line_stays_what_it_is_behind_them() {
    for reviewed in [false, true] {
        let all = pasted(arabic(""), 0, &["one", "two"], reviewed);
        let texts: Vec<&str> = all.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["one", "two", ""]);
        assert_eq!(look(&all[2]), look(&arabic("")), "reviewed: {reviewed}");
        assert_eq!(look(&all[0]), look(&plain("one")));
        let change = all[2].mark_revisions.iter().map(|r| r.kind);
        assert_eq!(change.count(), 0, "nothing happened to it");
    }
}

/// At the end of a line the empty rest of it is that line too, in front of its
/// text all of it is.
#[test]
fn so_does_what_is_left_of_a_line_of_text() {
    let end = "نص".len() as u32;
    let all = pasted(arabic("نص"), end, &["one"], false);
    assert_eq!((all[0].text.as_str(), all[1].text.as_str()), ("نصone", ""));
    assert_eq!(look(&all[0]), look(&arabic("")));
    assert_eq!(look(&all[1]), look(&arabic("")));

    let all = pasted(arabic("نص"), 0, &["one"], false);
    assert_eq!((all[0].text.as_str(), all[1].text.as_str()), ("one", "نص"));
    assert_eq!(look(&all[1]), look(&arabic("")));
}
