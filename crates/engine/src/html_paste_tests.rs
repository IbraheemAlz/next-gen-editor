//! Issues #781 / #749 — HTML that other word processors put on the
//! clipboard, read through the rich-paste parser (`engine::html`).
//!
//! The fixtures are built here from the SHAPE each application writes (the
//! issue texts describe it); nothing is copied from a real clipboard.
//!
//! - #781: Word for the web writes a full computed-style dump on every
//!   run: `background: rgba(0, 0, 0, 0)` (transparent — it used to paste as
//!   an opaque BLACK highlight), `font-size: 29.3333px` (CSS px — it used
//!   to be read as 29.3 POINTS) and `font-family: WordVisi_MSFontService,
//!   Aptos, …` (a web-font alias — it used to become the run's font).
//! - #749: Word (desktop) writes a list as `<p class=MsoListParagraph…
//!   style='mso-list:l0 level1 lfo1'>` paragraphs, the marker as text
//!   inside `<![if !supportLists]>…<![endif]>`, and the list kinds in the
//!   `<style>` sheet (`@list l0:level1 { mso-level-number-format: bullet }`).

use crate::html::{HtmlTarget, from_html, from_html_blocks_into};
use crate::numbering::NumFmt;
use crate::{Block, DocumentTree, FontFamily, Paragraph};

/// The run style of the first character of the first pasted paragraph.
fn first_style(html: &str) -> crate::SpanStyle {
    let parsed = from_html(html);
    assert!(!parsed.is_empty(), "nothing parsed from {html}");
    parsed[0].style_at(0)
}

/// A run of Word for the web's clipboard HTML: the outer `TextRun` span
/// carries the computed style dump, the inner one the text.
fn word_web_run(text: &str) -> String {
    format!(
        "<html><body><!--StartFragment--><span class=\"TextRun SCXW1 BCX0\" lang=\"EN-US\" \
         style=\"-webkit-user-drag: none; -webkit-tap-highlight-color: transparent; margin: 0px; \
         padding: 0px; user-select: text; font-variant-ligatures: none !important; \
         font-size: 29.3333px; line-height: 36px; font-family: WordVisi_MSFontService, Aptos, \
         Aptos_EmbeddedFont, Aptos_MSFontService, sans-serif; font-weight: 700; \
         background: rgba(0, 0, 0, 0); color: rgb(0, 0, 0);\" data-contrast=\"auto\">\
         <span class=\"NormalTextRun SCXW1 BCX0\" style=\"-webkit-user-drag: none; \
         margin: 0px; padding: 0px; user-select: text; background-color: inherit;\">{text}</span>\
         </span><!--EndFragment--></body></html>"
    )
}

#[test]
fn word_for_the_web_run_pastes_bold_readable_at_its_point_size_in_its_real_font() {
    let parsed = from_html(&word_web_run("heavy"));
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].text, "heavy");
    let st = parsed[0].style_at(0);
    assert_eq!(st.bold, Some(true));
    /* Transparent: no highlight at all (it was an opaque black box). */
    assert_eq!(st.bg_color, None, "rgba(0, 0, 0, 0) paints nothing");
    /* 29.3333 CSS px = 22 pt (it was 29.3 pt). */
    /* The computed `29.3333px` is rounded to the 22 pt it stands for. */
    assert_eq!(st.font_size, Some(22.0), "29.3333px is 22pt");
    /* The first REAL family (it was `WordVisi_MSFontService`). */
    assert_eq!(
        st.font_family.as_ref().map(FontFamily::display_name),
        Some("Aptos")
    );
    assert_eq!(st.color, Some([0, 0, 0, 255]));
}

#[test]
fn a_colour_with_no_alpha_paints_nothing_and_a_translucent_one_is_composited_on_white() {
    let bg = |css: &str| {
        first_style(&format!("<p><span style=\"background:{css}\">x</span></p>")).bg_color
    };
    for none in [
        "rgba(0, 0, 0, 0)",
        "rgba(255,0,0,0.0)",
        "rgb(0 0 0 / 0%)",
        "transparent",
        "TRANSPARENT",
        "#0000",
        "#ff000000",
        "inherit",
    ] {
        assert_eq!(bg(none), None, "{none:?}");
    }
    assert_eq!(bg("rgba(0, 0, 0, 1)"), Some([0, 0, 0, 255]));
    assert_eq!(bg("rgb(0 128 255)"), Some([0, 128, 255, 255]));
    assert_eq!(bg("rgb(100%, 0%, 0%)"), Some([255, 0, 0, 255]));
    /* Half-transparent black over the white page is mid grey. */
    assert_eq!(bg("rgba(0, 0, 0, 0.5)"), Some([128, 128, 128, 255]));
    assert_eq!(bg("rgb(0 0 0 / 50%)"), Some([128, 128, 128, 255]));
    assert_eq!(bg("#ff000080"), Some([255, 127, 127, 255]));
    /* Word's own highlight colours are CSS named colours. */
    assert_eq!(bg("yellow"), Some([255, 255, 0, 255]));
    /* The `background` shorthand: its colour token. */
    assert_eq!(
        bg("rgba(0, 0, 0, 0) none repeat scroll 0% 0%"),
        None,
        "a transparent shorthand"
    );
    assert_eq!(bg("lime none repeat scroll 0% 0%"), Some([0, 255, 0, 255]));
    /* Text colour too. */
    let color =
        |css: &str| first_style(&format!("<p><span style=\"color:{css}\">x</span></p>")).color;
    assert_eq!(color("rgba(0, 0, 0, 0)"), None);
    assert_eq!(color("windowtext"), None);
    assert_eq!(color("red"), Some([255, 0, 0, 255]));
}

#[test]
fn css_font_sizes_are_read_in_points_whatever_the_unit() {
    let size = |css: &str| {
        first_style(&format!("<p><span style=\"font-size:{css}\">x</span></p>")).font_size
    };
    /* Word desktop writes points; browsers and Word for the web px. */
    assert_eq!(size("11.0pt"), Some(11.0));
    assert_eq!(size("16px"), Some(12.0));
    assert_eq!(size("1pc"), Some(12.0));
    assert_eq!(size("0.5in"), Some(36.0));
    assert_eq!(size("12pt !important"), Some(12.0));
    /* Relative sizes and keywords say nothing the model can hold. */
    for none in ["1.5em", "120%", "medium", "12", "2rem", "1vmin"] {
        assert_eq!(size(none), None, "{none:?}");
    }
}

#[test]
fn word_web_font_aliases_and_generic_families_are_never_a_run_font() {
    let family = |css: &str| {
        first_style(&format!(
            "<p><span style=\"font-family:{css}\">x</span></p>"
        ))
        .font_family
        .map(|f| f.display_name().to_string())
    };
    assert_eq!(
        family("WordVisi_MSFontService, Aptos"),
        Some("Aptos".into())
    );
    /* An alias stands for its base family. */
    assert_eq!(
        family("WordVisi_MSFontService, Calibri_EmbeddedFont, Calibri_MSFontService, sans-serif"),
        Some("Calibri".into())
    );
    assert_eq!(
        family("'Times New Roman', serif"),
        Some("Times New Roman".into())
    );
    assert_eq!(family("sans-serif"), None);
    assert_eq!(family("WordVisi_MSFontService, monospace"), None);
}

/// Our own clipboard writes a size in points and reads it back unchanged
/// (it used to write `font-size:Npx` for N points).
#[test]
fn our_own_clipboard_round_trips_a_font_size() {
    let mut p = from_html("<p>sized</p>").remove(0);
    p.spans.push(crate::StyleRun {
        start: 0,
        end: 5,
        style: crate::SpanStyle {
            font_size: Some(10.5),
            ..Default::default()
        },
    });
    let html = crate::html::to_html(std::slice::from_ref(&p));
    assert!(html.contains("font-size:10.5pt"), "{html}");
    assert_eq!(from_html(&html)[0].style_at(0).font_size, Some(10.5));
}

/* ---- #749: Word's mso-list paragraphs --------------------------------- */

/// Word (desktop) clipboard HTML: a two-level bulleted list (`l0`) and a
/// numbered list (`l1`), with a plain paragraph between them.
fn word_lists_html() -> String {
    let marker = |text: &str| {
        format!(
            "<![if !supportLists]><span style='font-family:Symbol;mso-fareast-font-family:Symbol'>\
             <span style='mso-list:Ignore'>{text}<span style='font:7.0pt \"Times New Roman\"'>\
             &nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp; </span></span></span><![endif]>"
        )
    };
    format!(
        "<html xmlns:o=\"urn:schemas-microsoft-com:office:office\">\n<head>\n\
         <meta name=ProgId content=Word.Document>\n<style>\n<!--\n\
         p.MsoListParagraph, li.MsoListParagraph, div.MsoListParagraph\n\
         \t{{margin-top:0in; margin-left:.5in; mso-add-space:auto;}}\n\
         /* List Definitions */\n\
         @list l0\n\t{{mso-list-id:1203052880; mso-list-type:hybrid;}}\n\
         @list l0:level1\n\t{{mso-level-number-format:bullet; mso-level-text:\\F0B7;\n\
         \tmso-level-tab-stop:none; text-indent:-.25in; font-family:Symbol;}}\n\
         @list l0:level2\n\t{{mso-level-number-format:bullet; mso-level-text:o;\n\
         \tfont-family:\"Courier New\";}}\n\
         @list l1\n\t{{mso-list-id:5551212;}}\n\
         @list l1:level1\n\t{{mso-level-tab-stop:none; mso-level-number-position:left;\n\
         \ttext-indent:-.25in;}}\n\
         -->\n</style>\n</head>\n<body lang=EN-US style='tab-interval:.5in'>\n\
         <!--StartFragment-->\n\
         <p class=MsoListParagraphCxSpFirst style='text-indent:-.25in;mso-list:l0 level1 lfo1'>{}one<o:p></o:p></p>\n\
         <p class=MsoListParagraphCxSpMiddle style='margin-left:1.0in;mso-add-space:auto;\n\
         text-indent:-.25in;mso-list:l0 level2 lfo1'>{}two<o:p></o:p></p>\n\
         <p class=MsoNormal>plain</p>\n\
         <p class=MsoListParagraphCxSpLast style='text-indent:-.25in;mso-list:l1 level1 lfo2'>{}three<o:p></o:p></p>\n\
         <p class=MsoListParagraph style='text-indent:-.25in;mso-list:l1 level1 lfo2'>\
         <!--[if !supportLists]--><span style='mso-list:Ignore'>2.<span>&nbsp;&nbsp; </span></span>\
         <!--[endif]-->four</p>\n\
         <!--EndFragment-->\n</body>\n</html>",
        marker("\u{00B7}"),
        marker("o"),
        marker("1."),
    )
}

/// Paste `html` into an empty document: the paragraphs and the numbering
/// the adoption leaves the document with.
fn paste_into_empty(html: &str) -> (Vec<Paragraph>, crate::numbering::NumberingDefinitions) {
    let doc = DocumentTree::from_blocks(Vec::new());
    let mut target = HtmlTarget::new(&doc);
    let blocks = from_html_blocks_into(html, &mut target);
    let adopted = target.finish();
    let paras = blocks
        .into_iter()
        .map(|b| match b {
            Block::Paragraph(p) => p,
            Block::Table(_) => panic!("no table in this fixture"),
        })
        .collect();
    let numbering = adopted.numbering.unwrap_or_default();
    (paras, std::sync::Arc::unwrap_or_clone(numbering))
}

#[test]
fn a_list_copied_from_word_pastes_as_list_items_at_their_levels_and_kinds() {
    let (paras, numbering) = paste_into_empty(&word_lists_html());
    let texts: Vec<&str> = paras.iter().map(|p| p.text.as_str()).collect();
    /* No marker text ("·", "o", "1.", the padding): the engine draws the
    markers from the numbering. */
    assert_eq!(texts, ["one", "two", "plain", "three", "four"]);
    let item = |i: usize| paras[i].list_item;
    let kind = |i: usize| {
        let li = item(i).expect("a list item");
        numbering
            .level_for(li.num_id, li.ilvl)
            .map(|lvl| matches!(lvl.num_fmt, NumFmt::Bullet))
            .expect("the item's level is defined")
    };
    let one = item(0).expect("one is a list item");
    let two = item(1).expect("two is a list item");
    assert_eq!(one.ilvl, 0);
    assert_eq!(two.ilvl, 1, "level2 is the second level");
    assert_eq!(one.num_id, two.num_id, "one list (l0, lfo1)");
    assert!(kind(0) && kind(1), "l0's levels are bullets");
    assert_eq!(item(2), None, "a plain paragraph between the lists");
    let three = item(3).expect("three is a list item");
    let four = item(4).expect("four is a list item");
    assert_eq!(three.ilvl, 0);
    assert_eq!(three.num_id, four.num_id, "one list (l1, lfo2)");
    assert_ne!(three.num_id, one.num_id, "another list");
    assert!(!kind(3), "l1 declares no number format: decimal");
}

#[test]
fn word_list_marker_spans_without_the_conditional_are_dropped_too() {
    /* Some Word versions write the marker in a `mso-list:Ignore` span
    with no conditional around it (the picture bullet too). */
    let html = "<style>@list l3:level1 {mso-level-number-format:bullet;}</style>\
        <p style='mso-list:l3 level1 lfo4'><span style='mso-list:Ignore'>\
        <img src=\"file:///C:/x/image001.png\"><span>&nbsp; </span></span>item</p>";
    let (paras, numbering) = paste_into_empty(html);
    assert_eq!(paras.len(), 1);
    assert_eq!(paras[0].text, "item", "no marker text, no picture bullet");
    assert!(paras[0].inline_objects.is_empty());
    let li = paras[0].list_item.expect("a list item");
    assert!(matches!(
        numbering.level_for(li.num_id, li.ilvl).map(|l| &l.num_fmt),
        Some(NumFmt::Bullet)
    ));
}

/// A linked picture stays one: alone in its link (a logo on a web page), and
/// in the middle of the link's text, which is still ONE link.
#[test]
fn a_link_keeps_the_picture_in_it() {
    let pasted = |text: &str, link: (u32, u32)| {
        let at = text.find('\u{FFFC}').expect("a picture") as u32;
        let copied = Paragraph {
            text: text.into(),
            inline_objects: vec![crate::InlineObject {
                at,
                kind: crate::InlineKind::Image {
                    rel_id: "rId5".into(),
                    width_emu: 914_400,
                    height_emu: 457_200,
                    media_key: None,
                    framing: Default::default(),
                },
                anchor: None,
                source_xml: None,
                drawing: None,
                look: None,
            }],
            hyperlinks: vec![crate::Hyperlink {
                start: link.0,
                end: link.1,
                target: "https://a.example/".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let html = crate::html::to_html_blocks(&[Block::Paragraph(copied)]);
        let back = crate::html::from_html_blocks(&html);
        let p = back[0].as_paragraph().expect("a paragraph");
        assert_eq!(p.text, text, "{html}");
        assert_eq!(p.inline_objects.len(), 1, "{html}");
        let links = p.links();
        links
            .iter()
            .map(|l| (l.start, l.end, l.address.clone()))
            .collect::<Vec<_>>()
    };
    let to = "https://a.example/".to_string();
    assert_eq!(pasted("a\u{FFFC}b", (1, 4)), [(1, 4, to.clone())]);
    assert_eq!(pasted("see \u{FFFC} here", (0, 12)), [(0, 12, to)]);
    let unsafe_link = "<p><a href=\"javascript:x\"><img data-rel-id=\"rId5\"></a></p>";
    let p = &from_html(unsafe_link)[0];
    assert_eq!((p.inline_objects.len(), p.hyperlinks.len()), (1, 0));
}

#[test]
fn other_conditionals_keep_their_content() {
    /* `<![if !vml]>` holds Word's fallback `<img>` for a picture: content. */
    let parsed = from_html("<p>a<![if !vml]><b>b</b><![endif]>c</p>");
    assert_eq!(parsed[0].text, "abc");
}

/// A `<` in hand-written markup that opens no tag is text; it used to take
/// everything up to the next `>` with it, and the rest of the file when
/// there was none.
#[test]
fn a_less_than_sign_in_the_text_is_text() {
    let texts =
        |html: &str| -> Vec<String> { from_html(html).into_iter().map(|p| p.text).collect() };
    let two = texts("<p>if a < b and <b>b</b> > c</p><p>x <3 y</p>");
    assert_eq!(two, ["if a < b and b > c", "x <3 y"]);
    assert_eq!(texts("<p>a < b"), ["a < b"]);
}
