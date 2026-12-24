//! Issue #1123 — the switch of a `PAGE` or `NUMPAGES` field says how the
//! number is written, over what the section says.

use super::*;

/// What `code` shows on page 11 of 12, in a section that counts in small
/// Roman numbers.
fn on_page_11(code: &str) -> Option<String> {
    let mut env = FieldEnv::default().with_page(Some((11, "xi".into())), Some(12));
    env.language = DateLanguage::English;
    let field = Field {
        start: 0,
        end: 1,
        instruction: code.into(),
        span: None,
        source: None,
    };
    field.evaluate_in(&env)
}

#[test]
fn a_switch_says_how_a_page_number_is_written() {
    for (switches, page, count) in [
        ("", "xi", "12"),
        (r"\* MERGEFORMAT", "xi", "12"),
        (r"\* CHARFORMAT", "xi", "12"),
        (r"\* Arabic \* MERGEFORMAT", "11", "12"),
        (r"\* ROMAN", "XI", "XII"),
        (r"\* Roman", "XI", "XII"),
        (r"\* roman \* MERGEFORMAT", "xi", "xii"),
        (r"\*roman", "xi", "xii"),
        (r"\* ALPHABETIC", "K", "L"),
        (r"\* alphabetic", "k", "l"),
        (r"\* Ordinal", "11th", "12th"),
        (r"\* Hex", "B", "C"),
        (r"\* ArabicAbjad", "ك", "ل"),
        (r"\* ArabicAlpha", "ز", "س"),
        (r"\* ArabicDash", "- 11 -", "- 12 -"),
        (r"\# 0", "11", "12"),
        (r#"\# "000" \* MERGEFORMAT"#, "011", "012"),
    ] {
        let said = ["PAGE", "NUMPAGES"].map(|kind| on_page_11(&format!("{kind} {switches}")));
        assert_eq!(said, [Some(page.into()), Some(count.into())], "{switches}");
    }
}

/// What the file stores stands: a wrong spelling is worse than an old one.
#[test]
fn a_way_we_do_not_have_leaves_the_stored_result() {
    let long = format!(r"\# {}", "0".repeat(300));
    for switches in [
        r"\* CardText",
        r"\* Upper",
        r"\* roman \* Nonsense",
        r##"\# "#,##0""##,
        r"\#",
        &long,
    ] {
        assert_eq!(on_page_11(&format!("PAGE {switches}")), None, "{switches}");
    }
}

#[test]
fn a_caption_counts_with_leading_zeros() {
    let mut p = Paragraph {
        text: "Figure 7".into(),
        ..Default::default()
    };
    p.fields.push(Field {
        start: 7,
        end: 8,
        instruction: r##"SEQ Figure \# "00""##.into(),
        span: None,
        source: None,
    });
    let doc = DocumentTree::from_blocks(vec![Block::Paragraph(p)]);
    let doc = doc.renumber_sequences(None).expect("a new number");
    assert_eq!(doc.nth_paragraph(0).expect("the caption").text, "Figure 01");
}
