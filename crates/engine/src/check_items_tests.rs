use super::*;
use crate::numbering::ListSynthesisKind::{Bullet, Number};
use crate::{Block, BlockPath, DocumentTree, LogicalPos, StyleRun};

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn para(d: &DocumentTree, i: u32) -> &Paragraph {
    d.paragraph_at_path(&BlockPath::top(i))
        .expect("a paragraph")
}

fn strike() -> SpanStyle {
    SpanStyle {
        strike: Some(true),
        ..SpanStyle::default()
    }
}

/// A list as Word writes a checklist: its items, and which are ticked.
fn list(items: &[(&str, bool)]) -> DocumentTree {
    let texts = items.iter().map(|(text, _)| text.to_string());
    let last = items.len() as u32 - 1;
    let made =
        DocumentTree::from_paragraphs(texts).toggle_list_on_range(at(0, 0), at(last, 0), Bullet);
    let blocks = made.blocks.iter().zip(items).map(|(block, (_, ticked))| {
        let mut p = block.as_paragraph().expect("an item").clone();
        if *ticked {
            let (start, end, style) = (0, p.text.len() as u32, strike());
            p.spans = vec![StyleRun { start, end, style }];
            p.spans.retain(|run| run.end > 0);
            p.mark_style = Some(Box::new(strike()));
        }
        Block::Paragraph(p)
    });
    let mut doc = DocumentTree::from_blocks(blocks);
    let mut numbering = (*made.numbering).clone();
    let lists = numbering.abstract_nums.values_mut();
    for level in lists.flat_map(|list| &mut list.levels) {
        level.lvl_text = "\u{F0A8}".into();
        level.marker_font = Some("Wingdings".into());
    }
    doc.numbering = numbering.into();
    doc
}

/// What a reader sees in front of each paragraph.
fn boxes(d: &DocumentTree) -> Vec<&str> {
    let hidden = d.hidden_text();
    let paragraphs = d.blocks.iter().filter_map(|b| b.as_paragraph());
    paragraphs.map(|p| hidden.marker(p).unwrap_or("")).collect()
}

#[test]
fn only_that_sign_of_that_font_is_a_box_to_tick() {
    let with = |text: &str, font: Option<&str>, num_fmt| {
        LvlDef {
            num_fmt,
            lvl_text: text.into(),
            marker_font: font.map(str::to_owned),
            ..LvlDef::default()
        }
        .is_check_box()
    };
    assert!(with("\u{F0A8}", Some("Wingdings"), NumFmt::Bullet));
    assert!(with("\u{A8}", Some("wingdings"), NumFmt::Bullet));
    for (text, font) in [
        ("\u{F0A8}", Some("Symbol")),
        ("\u{F0A8}", None),
        ("\u{F0A8}\u{F0A8}", Some("Wingdings")),
        ("\u{F0FE}", Some("Wingdings")),
        ("☐", Some("Wingdings")),
        ("", Some("Wingdings")),
    ] {
        assert!(!with(text, font, NumFmt::Bullet), "{text:?} in {font:?}");
    }
    assert!(!with("\u{F0A8}", Some("Wingdings"), NumFmt::Decimal));
}

#[test]
fn a_struck_item_is_a_ticked_one() {
    let d = list(&[("First", true), ("Second", false), ("", true)]);
    assert_eq!(boxes(&d), ["☑", "☐", "☑"]);
    let first = d.hidden_text().tick_box(para(&d, 0));
    assert_eq!(first, Some(true));
    /* Struck words of an item do not tick it. */
    let some = d.apply_style(at(1, 0), at(1, 3), strike());
    assert_eq!(boxes(&some), ["☑", "☐", "☑"]);
}

/// Word: behind a ticked item Enter begins one with an empty box and plain
/// text.
#[test]
fn enter_begins_an_item_nobody_has_done() {
    let d = list(&[("First", true)]);
    let next = d.split_paragraph(at(0, 5));
    assert_eq!(boxes(&next), ["☑", "☐"]);
    let mark = para(&next, 1).mark_style.as_deref();
    assert!(mark.is_none_or(|m| m.strike.is_none()));

    let above = d.split_paragraph(at(0, 0));
    assert_eq!(boxes(&above), ["☐", "☑"]);
    assert_eq!(para(&above, 1).text, "First");

    let halves = d.split_paragraph(at(0, 2));
    assert_eq!(boxes(&halves), ["☑", "☑"]);
}

/// The strike-through of another list goes through its number, as before; the
/// box of a checklist has the tick for it.
#[test]
fn a_struck_number_stays_a_struck_number() {
    let look = |d: &DocumentTree| {
        let mut p = para(d, 0).clone();
        p.mark_style = Some(Box::new(strike()));
        let level = d.numbering.level_of(&p);
        let base = SpanStyle::default();
        d.style_cascade().marker_style(&base, &p, level).strike
    };
    let numbers = DocumentTree::from_text("a").toggle_list_on_range(at(0, 0), at(0, 0), Number);
    assert_eq!(look(&numbers), Some(true));
    assert_eq!(look(&list(&[("a", true)])), None);
}

#[test]
fn a_text_file_says_which_items_are_done() {
    let d = list(&[("First", true), ("Second", false)]);
    assert_eq!(d.to_plain_text_file(), "☑\tFirst\n☐\tSecond");
}
