//! Issue #1205 — which fields are worked out, and the lock in Word's markup.
//! What a whole document makes of it: `engine-wasm/src/locked_field_tests.rs`.

use crate::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html};
use crate::{Block, DocumentTree, Field, FieldEnv, FieldSource, Paragraph};

fn field(start: u32, end: u32, code: &str, locked: bool) -> Field {
    Field {
        start,
        end,
        instruction: code.into(),
        span: None,
        source: FieldSource::of_lock(locked),
    }
}

fn paragraph(text: &str, fields: Vec<Field>) -> Paragraph {
    Paragraph {
        text: text.into(),
        fields,
        ..Paragraph::default()
    }
}

/// Every choice of locks over fields beside, inside and on top of each other.
#[test]
fn a_field_is_live_unless_it_is_locked_or_part_of_a_locked_one() {
    let places = [
        (0, 9),
        (0, 4),
        (1, 3),
        (4, 9),
        (5, 5),
        (5, 8),
        (9, 12),
        (10, 12),
    ];
    for locks in 0..1u32 << places.len() {
        let fields = places.iter().enumerate();
        let fields =
            fields.map(|(i, &(start, end))| field(start, end, "PAGE", locks >> i & 1 == 1));
        let p = paragraph("123456789012", fields.collect());
        let live: Vec<usize> = p.live_fields().map(|(i, _)| i).collect();
        let within = |f: &Field| {
            let mut locked = p.fields.iter().filter(|outer| outer.is_locked());
            locked.any(|outer| outer.start <= f.start && f.end <= outer.end)
        };
        let wanted = (0..p.fields.len()).filter(|&i| !within(&p.fields[i]));
        assert_eq!(live, wanted.collect::<Vec<_>>(), "{locks:b}");
    }
}

#[test]
fn a_locked_field_has_no_other_value_than_its_own() {
    let env = FieldEnv::default().with_page(Some((7, "7".into())), Some(9));
    assert_eq!(
        field(0, 1, "PAGE", false).evaluate_in(&env).as_deref(),
        Some("7")
    );
    assert_eq!(field(0, 1, "PAGE", true).evaluate_in(&env), None);
}

fn pasted(html: &str) -> Vec<Field> {
    let target = DocumentTree::from_text("");
    let blocks = from_html_blocks_into(html, &mut HtmlTarget::new(&target));
    let paragraphs = blocks.iter().filter_map(Block::as_paragraph);
    paragraphs.flat_map(|p| p.fields.clone()).collect()
}

#[test]
fn the_lock_is_spelled_as_word_spells_it() {
    let d = DocumentTree::from_blocks(vec![Block::Paragraph(paragraph(
        "12",
        vec![field(0, 1, "PAGE", true), field(1, 2, "PAGE", false)],
    ))]);
    let blocks: Vec<Block> = d.blocks.iter().cloned().collect();
    let html = to_clipboard_html(&blocks, &d).html;
    let css = "mso-field-code:&quot; PAGE &quot;";
    for (declared, result) in [
        (format!("{css};mso-field-lock:yes"), 1),
        (css.to_owned(), 2),
    ] {
        let span = format!("<span data-nge-field=\"PAGE\" style=\"{declared}\">{result}</span>");
        assert!(html.contains(&span), "{html}");
    }
    let locks = |html: &str| -> Vec<bool> { pasted(html).iter().map(Field::is_locked).collect() };
    assert_eq!(locks(&html), [true, false]);

    /* Word's comments around the result. */
    let word = |css: &str| {
        format!(
            "<p><!--[if supportFields]><span style='mso-element:field-begin{css}'></span> DATE \
             <span style='mso-element:field-separator'></span><![endif]-->1 January 2020\
             <!--[if supportFields]><span style='mso-element:field-end'></span><![endif]--></p>"
        )
    };
    assert_eq!(locks(&word(";mso-field-lock:yes")), [true]);
    assert_eq!(locks(&word(";mso-field-lock:no")), [false]);
    assert_eq!(locks(&word("")), [false]);
}
