//! Issue #902 — Ctrl+Space at a caret: the text typed next starts from
//! nothing ([`TypingFormat`]), where a style patch could only set values.

use crate::*;

fn bold() -> SpanStyle {
    SpanStyle {
        bold: Some(true),
        char_style: Some("Strong".into()),
        lang: Some(Box::new(Lang {
            val: Some("en-GB".into()),
            ..Default::default()
        })),
        ..Default::default()
    }
}

/// `one` in bold, in a character style, in British English.
fn doc() -> DocumentTree {
    let mut d = DocumentTree::from_text("one");
    let p = d.blocks[0].as_paragraph_mut().unwrap();
    *p = p.set_style(0, 3, bold());
    d
}

fn at(offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(0), offset)
}

fn plain() -> TypingFormat {
    let mut armed = TypingFormat::default();
    armed.arm_plain();
    armed
}

fn typed(d: &DocumentTree, armed: &TypingFormat) -> SpanStyle {
    let d = d.insert_text(at(3), "X");
    let d = d.with_typing_format(&at(3), 4, armed);
    let p = d.nth_paragraph(0).unwrap();
    assert_eq!(p.text, "oneX");
    assert_eq!(p.style_at(0), bold(), "the text beside it is left alone");
    p.style_at(3)
}

#[test]
fn plain_text_holds_the_language_only() {
    let british = SpanStyle {
        lang: bold().lang,
        ..Default::default()
    };
    assert_eq!(typed(&doc(), &plain()), british);
    /* What is armed afterwards goes over nothing. */
    let mut armed = plain();
    armed.arm(SpanStyle {
        italic: Some(true),
        ..Default::default()
    });
    let italic = SpanStyle {
        italic: Some(true),
        ..british
    };
    assert_eq!(typed(&doc(), &armed), italic);
    /* Without it, it goes over the text beside the caret. */
    armed.plain = false;
    assert_eq!(typed(&doc(), &armed), bold().merged_with(armed.patch));
}

/// Clearing keeps the highlight; the rest of what was armed goes.
#[test]
fn a_highlight_armed_before_stays() {
    let yellow = Some([255, 255, 0, 255]);
    let mut armed = TypingFormat::from(SpanStyle {
        bg_color: yellow,
        underline: Some(UnderlineStyle::Single),
        char_style: Some("Emphasis".into()),
        ..Default::default()
    });
    armed.arm_plain();
    let own = typed(&doc(), &armed);
    assert_eq!(own.bg_color, yellow);
    assert_eq!(
        (own.underline, own.char_style, own.bold),
        (None, None, None)
    );
}

/// A paragraph whose style hides its text: what is typed there shows
/// (issue #857), so the plain text has to say so.
#[test]
fn plain_text_in_a_hiding_style_shows() {
    let mut d = doc();
    let hides = ParagraphStyle {
        run: SpanStyle {
            vanish: Some(true),
            ..Default::default()
        },
        ..Default::default()
    };
    d.styles.insert("Hides".into(), hides);
    let p = d.blocks[0].as_paragraph_mut().unwrap();
    p.style_id = Some("Hides".into());
    let shown = d.insert_text(at(3), "X");
    let shown = shown.with_typing_format(&at(3), 4, &plain());
    let own = shown.nth_paragraph(0).unwrap().style_at(3);
    assert_eq!((own.vanish, own.bold), (Some(false), None));
}

/// A snapshot written before #902 holds the bare patch, and one with nothing
/// but a patch is written as it always was.
#[test]
fn a_patch_is_stored_as_it_always_was() {
    let patch = SpanStyle {
        font_size: Some(14.0),
        color: Some([1, 2, 3, 255]),
        raw_font_family: Some("Cairo".into()),
        grab_bag: Some(Box::new(GrabBag {
            fragments: vec![b"<w:kern w:val=\"2\"/>".to_vec()],
        })),
        ..bold()
    };
    let old = snapshot::encode(&Some(patch.clone())).unwrap();
    let armed = Some(TypingFormat::from(patch.clone()));
    assert_eq!(snapshot::encode(&armed).unwrap(), old);
    let read = snapshot::decode::<Option<TypingFormat>>(&old).unwrap();
    assert_eq!(read.payload, armed);

    let armed = Some(TypingFormat { plain: true, patch });
    let bytes = snapshot::encode(&armed).unwrap();
    let read = snapshot::decode::<Option<TypingFormat>>(&bytes).unwrap();
    assert_eq!(read.payload, armed);
}
