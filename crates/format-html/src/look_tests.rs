//! Issue #1173 — an exported file looks like the document: its defaults, its
//! styles, its paragraphs. What a browser makes of the file is
//! `ts/e2e/html-export.spec.ts`'s part.

use crate::{to_html, to_html_fragment};
use engine::drawing::{Shape, ShapeFill, ShapeLine};
use engine::{
    Alignment, AutoSpacing, Block, BorderStroke, BorderStyle, CellBorders, DocumentTree,
    FloatAlign, FloatAnchor, FloatOffset, FontFamily, HPosition, Indent, InlineKind, InlineObject,
    Lang, LineHeight, ListItem, NoteStory, ParaProperties, Paragraph, ParagraphStyle, Spacing,
    SpanStyle, StyleRun, Table, TableCell, TableRow, TextBoxStory, TextDirection, UnderlineStyle,
    WrapKind,
};

fn style(id: &str, para: ParaProperties, run: SpanStyle) -> ParagraphStyle {
    ParagraphStyle {
        id: id.into(),
        name: id.into(),
        para,
        run,
        ..ParagraphStyle::default()
    }
}

fn family(name: &str) -> Option<FontFamily> {
    FontFamily::from_display_name(name)
}

/// 11 pt Calibri, 8 pt under a paragraph, 1.08 lines; a centred title of 28
/// pt, a grey quotation, a white heading on blue.
fn styled() -> DocumentTree {
    let mut doc = DocumentTree {
        style_run_defaults: SpanStyle {
            font_size: Some(11.0),
            font_size_cs: Some(14.0),
            font_family: family("Calibri"),
            font_family_cs: family("Traditional Arabic"),
            lang: Some(Box::new(Lang {
                val: Some("en-GB".into()),
                bidi: Some("ar-SA".into()),
                ..Lang::default()
            })),
            ..SpanStyle::default()
        },
        style_defaults: ParaProperties {
            spacing: Spacing {
                after_twips: 160,
                ..Spacing::default()
            },
            line_height: Some(LineHeight::Auto { twips: 259 }),
            ..ParaProperties::default()
        },
        ..DocumentTree::default()
    };
    let title = ParaProperties {
        alignment: Some(Alignment::Center),
        spacing: Spacing {
            before_twips: 240,
            after_twips: 60,
        },
        line_height: Some(LineHeight::Auto { twips: 240 }),
        ..ParaProperties::default()
    };
    let quote = ParaProperties {
        indent: Indent {
            start_twips: 720,
            end_twips: 360,
            ..Indent::default()
        },
        alignment: Some(Alignment::Justify),
        ..ParaProperties::default()
    };
    let banner = ParaProperties {
        shading: Some([0x1f, 0x38, 0x64, 0xff]),
        ..ParaProperties::default()
    };
    let sized = |pt: f32| SpanStyle {
        font_size: Some(pt),
        font_size_cs: Some(pt),
        ..SpanStyle::default()
    };
    for style in [
        style("Title", title, sized(28.0)),
        style(
            "Quote",
            quote,
            SpanStyle {
                italic: Some(true),
                color: Some([0x40, 0x40, 0x40, 0xff]),
                ..SpanStyle::default()
            },
        ),
        style(
            "Banner",
            banner,
            SpanStyle {
                bold: Some(true),
                underline: Some(UnderlineStyle::Single),
                ..SpanStyle::default()
            },
        ),
    ] {
        doc.styles.insert(style.id.clone(), style);
    }
    doc
}

/// A paragraph of `doc` in `style` with its own `direct` formatting.
fn para(doc: &DocumentTree, style: &str, text: &str, direct: ParaProperties) -> Paragraph {
    let mut p = Paragraph {
        text: text.into(),
        style_id: (!style.is_empty()).then(|| style.into()),
        direct_overrides: direct,
        ..Paragraph::default()
    };
    doc.style_cascade().recompute(&mut p, &doc.style_defaults);
    p
}

fn plain(doc: &DocumentTree, text: &str) -> Paragraph {
    para(doc, "", text, ParaProperties::default())
}

fn with(mut doc: DocumentTree, blocks: Vec<Paragraph>) -> DocumentTree {
    doc.blocks = blocks.into_iter().map(Block::Paragraph).collect();
    doc
}

/// The CSS of the element `text` opens.
fn css_of(html: &str, text: &str) -> String {
    let at = html
        .find(text)
        .unwrap_or_else(|| panic!("{text} in {html}"));
    let open = html[..at].rfind('<').expect("an element");
    let tag = &html[open..at];
    let Some((_, css)) = tag.split_once("style=\"") else {
        return String::new();
    };
    css[..css.find('"').expect("its end")].to_owned()
}

fn rule(html: &str, selectors: &str) -> String {
    let from = html.split_once(&format!("{selectors}{{"));
    let (_, rest) = from.unwrap_or_else(|| panic!("{selectors} in {html}"));
    rest[..rest.find('}').expect("its end")].to_owned()
}

fn line(space: u16) -> Option<BorderStroke> {
    Some(BorderStroke {
        style: BorderStyle::Single,
        size_eighth_pt: 8,
        color: Some([0xff, 0, 0, 0xff]),
        space_pt: Some(space),
        ..BorderStroke::default()
    })
}

fn boxed() -> ParaProperties {
    ParaProperties {
        borders: Some(CellBorders {
            top: line(1),
            right: line(4),
            bottom: line(1),
            left: line(4),
            ..CellBorders::default()
        }),
        ..ParaProperties::default()
    }
}

const PARAGRAPHS: &str = "p,.p,h1,h2,h3,h4,h5,h6,li";

#[test]
fn the_defaults_are_said_once_and_a_paragraph_says_what_differs() {
    let doc = styled();
    let one = plain(&doc, "one");
    let title = para(&doc, "Title", "A title", ParaProperties::default());
    let quote = para(&doc, "Quote", "A quotation", ParaProperties::default());
    let html = to_html(&with(doc, vec![title, one, quote]));
    assert!(html.starts_with("<!DOCTYPE html>\n<html lang=\"en-GB\" dir=\"ltr\"><head>"));
    let text = rule(&html, &format!("body,{PARAGRAPHS}"));
    assert!(
        text.contains("font-family:\"Calibri\",sans-serif;"),
        "{text}"
    );
    assert!(text.contains("font-size:11pt;"), "{text}");
    assert!(text.contains("color:windowtext;"), "{text}");
    let block = rule(&html, &format!("\n{PARAGRAPHS}"));
    assert!(block.contains("margin:0pt 0 8pt;"), "{block}");
    assert!(block.contains("line-height:1.32;"), "{block}");
    /* A4 between margins of an inch. */
    let page = rule(&html, "\nbody");
    assert!(page.starts_with("max-width:451"), "{page}");
    assert!(html.contains("<p>one</p>"), "{html}");

    let title = css_of(&html, "A title");
    for part in [
        "text-align:center;",
        "margin-top:12pt;",
        "margin-bottom:3pt;",
        "line-height:normal;",
        "font-size:28pt;",
    ] {
        assert!(title.contains(part), "{part} in {title}");
    }
    let quote = css_of(&html, "A quotation");
    assert_eq!(
        quote,
        "text-align:justify;margin-left:36pt;margin-right:18pt;color:#404040;font-style:italic;"
    );
}

#[test]
fn right_to_left_is_mirrored() {
    let mut doc = styled();
    doc.style_defaults.direction = Some(TextDirection::Rtl);
    let direct = ParaProperties {
        indent: Indent {
            start_twips: 720,
            ..Indent::default()
        },
        ..ParaProperties::default()
    };
    let mut p = para(&doc, "", "نص عربي", direct);
    p.spans = vec![StyleRun {
        start: 0,
        end: p.text.len() as u32,
        style: SpanStyle {
            rtl: Some(true),
            ..SpanStyle::default()
        },
    }];
    let left = ParaProperties {
        direction: Some(TextDirection::Ltr),
        ..ParaProperties::default()
    };
    let english = para(&doc, "", "English", left);
    let html = to_html(&with(doc, vec![p, english]));
    assert!(html.contains("<html lang=\"ar-SA\" dir=\"rtl\">"), "{html}");
    assert!(html.contains("<body dir=\"rtl\">"), "{html}");
    /* Its text is of the complex-script set: that is what the sheet says. */
    let text = rule(&html, &format!("body,{PARAGRAPHS}"));
    assert!(text.contains("font-size:14pt;"), "{text}");
    assert!(text.contains("\"Traditional Arabic\",serif"), "{text}");
    assert_eq!(css_of(&html, "نص"), "margin-right:36pt;", "{html}");
    /* And a paragraph of the other set says so, once. */
    let english = css_of(&html, "English");
    assert!(english.contains("font-size:11pt;"), "{english}");
    assert!(english.contains("Calibri"), "{english}");
}

#[test]
fn a_run_says_only_what_its_paragraph_does_not() {
    let doc = styled();
    let mut p = para(&doc, "Banner", "all bold not", ParaProperties::default());
    p.spans = vec![StyleRun {
        start: 9,
        end: 12,
        style: SpanStyle {
            bold: Some(false),
            underline: Some(UnderlineStyle::None),
            ..SpanStyle::default()
        },
    }];
    let html = to_html_fragment(&with(doc, vec![p]));
    /* White by itself on the dark ground, and that is the element's word. A
    line under the text is each run's: nothing could take it back. */
    let css = css_of(&html, "<u>all bold");
    assert!(css.contains("background-color:#1f3864;"), "{css}");
    assert!(css.contains("color:#ffffff;"), "{css}");
    assert!(css.contains("font-weight:bold;"), "{css}");
    assert!(!css.contains("underline"), "{css}");
    assert!(
        html.contains("<u>all bold </u><span style=\"font-weight:normal;\">not</span>"),
        "{html}"
    );
}

#[test]
fn text_no_higher_than_it_is() {
    let doc = styled();
    let mut p = plain(&doc, "small");
    p.spans = vec![StyleRun {
        start: 0,
        end: 5,
        style: SpanStyle {
            font_size: Some(6.0),
            ..SpanStyle::default()
        },
    }];
    /* Were the element of 11 pt, so would be its line. */
    let html = to_html_fragment(&with(doc, vec![p]));
    assert_eq!(html, "<p style=\"font-size:6pt;\">small</p>");
}

#[test]
fn lines_and_grounds_stand_outside_the_text_and_touching_boxes_are_one() {
    let doc = styled();
    let one = |text: &str| para(&doc, "", text, boxed());
    let html = to_html_fragment(&with(
        doc.clone(),
        vec![
            one("first"),
            one("second"),
            one("third"),
            plain(&doc, "after"),
        ],
    ));
    let first = css_of(&html, "first");
    /* 4 pt of room and 1 pt of line outside; the gap below lies inside. */
    for part in [
        "border-top:",
        "border-left:",
        "border-right:",
        "padding:1pt 4pt 8pt 4pt;",
        "margin-left:-5pt;",
        "margin-right:-5pt;",
        "margin-bottom:0pt;",
    ] {
        assert!(first.contains(part), "{part} in {first}");
    }
    assert!(!first.contains("border-bottom"), "{first}");
    let second = css_of(&html, "second");
    assert!(!second.contains("border-top") && !second.contains("border-bottom"));
    let third = css_of(&html, "third");
    assert!(!third.contains("border-top") && third.contains("border-bottom:"));
    assert!(third.contains("padding:0pt 4pt 1pt 4pt;"), "{third}");
    assert!(!third.contains("margin-bottom"), "{third}");
    assert_eq!(css_of(&html, "after"), "");

    /* Two grounds that touch: the upper one reaches down to the lower. */
    let shaded = |text: &str, color| {
        let direct = ParaProperties {
            shading: Some(color),
            ..ParaProperties::default()
        };
        para(&doc, "", text, direct)
    };
    let html = to_html_fragment(&with(
        doc.clone(),
        vec![
            shaded("grey", [0xee, 0xee, 0xee, 0xff]),
            shaded("blue", [0, 0, 0xff, 0xff]),
        ],
    ));
    let grey = css_of(&html, "grey");
    assert!(grey.contains("padding:0pt 1.5pt 8pt 1.5pt;"), "{grey}");
    assert!(grey.contains("margin-bottom:0pt;"), "{grey}");
    let blue = css_of(&html, "blue");
    assert!(blue.contains("padding:0pt 1.5pt 0pt 1.5pt;"), "{blue}");
    assert!(blue.contains("color:#ffffff;"), "{blue}");
}

#[test]
fn a_look_is_shown_in_a_cell_a_note_and_a_box() {
    let mut doc = styled();
    let object = |at, kind| InlineObject {
        at,
        kind,
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    };
    let title = |text: &str| Block::Paragraph(para(&doc, "Title", text, ParaProperties::default()));
    let mut host = para(
        &doc,
        "Title",
        "\u{fffc}see\u{fffc}",
        ParaProperties::default(),
    );
    let story = TextBoxStory {
        body: vec![title("in a box"), Block::Paragraph(plain(&doc, "small"))],
        ..TextBoxStory::default()
    };
    host.inline_objects = vec![
        object(
            0,
            InlineKind::TextBox {
                width_emu: 914_400,
                height_emu: 914_400,
                story: Box::new(story),
            },
        ),
        object(
            6,
            InlineKind::FootnoteRef {
                id: 2,
                custom_mark_follows: false,
            },
        ),
    ];
    let cell = TableCell {
        blocks: vec![title("in a cell")],
        ..TableCell::default()
    };
    let table = Table {
        rows: vec![TableRow {
            cells: vec![cell],
            ..TableRow::default()
        }]
        .into(),
        ..Table::default()
    };
    let note = NoteStory {
        body: vec![title("in a note")],
        ..NoteStory::default()
    };
    doc.footnote_stories.insert(2, note);
    doc.blocks = [Block::Paragraph(host), Block::Table(table)]
        .into_iter()
        .collect();
    let html = to_html(&doc);
    for text in ["in a box", "in a cell", "in a note"] {
        let css = css_of(&html, text);
        assert!(css.contains("text-align:center;"), "{text}: {css}");
        assert!(css.contains("font-size:28pt;"), "{text}: {css}");
    }
    /* What stands in the box starts from the document's look. */
    assert!(html.contains("<p>small</p>"), "{html}");
    /* L10: the paragraph around a box is no `<p>`, which would end at it. */
    let host = html.find("<div role=\"paragraph\" class=\"p\"");
    let see = html.find("see").expect("the text");
    let end = html[see..].find("</div>").expect("its end") + see;
    assert!(host.is_some_and(|at| at < see), "{html}");
    assert!(html[see..end].contains("doc-noteref"), "{html}");
}

#[test]
fn gaps_follow_the_pages_rules() {
    let mut doc = styled();
    let close = ParaProperties {
        contextual_spacing: Some(true),
        ..ParaProperties::default()
    };
    doc.styles
        .insert("Close".into(), style("Close", close, SpanStyle::default()));
    let one = |text: &str| para(&doc, "Close", text, ParaProperties::default());
    let html = to_html_fragment(&with(
        doc.clone(),
        vec![one("a"), one("b"), plain(&doc, "c")],
    ));
    assert_eq!(
        html,
        "<p style=\"margin-bottom:0pt;\">a</p><p>b</p><p>c</p>"
    );

    let direct = ParaProperties {
        auto_spacing: AutoSpacing {
            before: Some(true),
            after: Some(true),
        },
        ..ParaProperties::default()
    };
    let one = |text: &str| para(&doc, "", text, direct.clone());
    let html = to_html_fragment(&with(doc.clone(), vec![one("a"), one("b")]));
    assert_eq!(
        html,
        "<p style=\"margin-bottom:14pt;\">a</p>\
         <p style=\"margin-top:14pt;margin-bottom:14pt;\">b</p>",
        "none above the first"
    );
}

#[test]
fn an_item_stands_where_its_list_puts_it() {
    let at = |i: u32| engine::LogicalPos::new(engine::BlockPath::top(i), 0);
    let mut doc = with(DocumentTree::default(), Vec::new());
    doc.style_defaults.spacing.after_twips = 160;
    let lines = ["one", "two", "three"].map(|text| plain(&doc, text));
    let mut doc = with(doc, lines.to_vec())
        .toggle_list_on_range(at(0), at(2), engine::numbering::ListSynthesisKind::Number)
        .change_list_level_on_range(at(1), at(1), 1);
    for i in 0..3 {
        let Some(Block::Paragraph(p)) = doc.blocks.get_mut(i) else {
            panic!("an item");
        };
        /* The list's own style leaves none between items. */
        p.direct_overrides.contextual_spacing = Some(false);
        p.props.contextual_spacing = Some(false);
    }
    let start = |doc: &DocumentTree, i: usize| {
        let p = doc.blocks[i].as_paragraph().expect("an item");
        f64::from(p.shown_indent().start_twips) / 20.0
    };
    let (outer, inner) = (start(&doc, 0), start(&doc, 1));
    assert!(outer > 0.0 && inner > outer);
    let html = to_html_fragment(&doc);
    assert!(
        html.starts_with(&format!("<ol style=\"padding-inline-start:{outer}pt\">")),
        "{html}"
    );
    let deeper = format!(
        "<ol type=\"a\" style=\"padding-inline-start:{}pt\">",
        inner - outer
    );
    assert!(html.contains(&deeper), "{html}");
    /* The gap under "one" is between it and "two", which stands in it. */
    let one = css_of(&html, "one");
    assert!(one.ends_with(";margin-bottom:0pt;"), "{one}");
    assert!(css_of(&html, "two").contains("margin-top:8pt;"), "{html}");
    /* One that stands elsewhere than its list says so. */
    if let Some(Block::Paragraph(p)) = doc.blocks.get_mut(2) {
        p.direct_overrides.indent.set_start(1440);
        assert_eq!(p.list_item.map(|item: ListItem| item.ilvl), Some(0));
    }
    let html = to_html_fragment(&doc);
    let moved = format!("margin-left:{}pt;", 72.0 - outer);
    assert!(css_of(&html, "three").contains(&moved), "{html}");
}

#[test]
fn an_empty_line_is_one() {
    let doc = styled();
    let html = to_html_fragment(&with(doc.clone(), vec![plain(&doc, "")]));
    assert_eq!(html, "<p><br></p>");
    let back = engine::html::from_html_blocks(&html);
    assert_eq!(back.len(), 1);
    let p = back[0].as_paragraph().expect("a paragraph");
    assert_eq!(p.text, "", "and none more where the file is opened");
}

#[test]
fn nothing_a_document_names_leaves_the_sheet_or_an_attribute() {
    let mut doc = styled();
    let name = "x\"</style><script>alert(1)</script>";
    doc.style_run_defaults.font_family = family(name);
    let text = "</script></style>\"'";
    let mut p = plain(&doc, text);
    p.spans = vec![StyleRun {
        start: 0,
        end: 4,
        style: SpanStyle {
            font_family: family("y\"><script>alert(2)</script>"),
            ..SpanStyle::default()
        },
    }];
    let html = to_html(&with(doc, vec![p]));
    assert_eq!(html.matches("</style>").count(), 1, "{html}");
    assert!(!html.contains("<script"), "{html}");
    assert!(html.contains("\\3c script>alert(1)"), "{html}");
}

#[test]
fn a_file_holds_nothing_of_ours_and_nothing_of_words_paragraphs() {
    let doc = styled();
    let mut direct = boxed();
    direct.widow_control = Some(false);
    direct.outline_level = Some(3);
    direct.contextual_spacing = Some(true);
    direct.line_height = Some(LineHeight::Exact { twips: 300 });
    let mut p = para(&doc, "Quote", "text", direct);
    p.spans = vec![StyleRun {
        start: 0,
        end: 2,
        style: SpanStyle {
            char_style: Some("Strong".into()),
            bold: Some(true),
            ..SpanStyle::default()
        },
    }];
    let html = to_html(&with(doc, vec![p]));
    assert!(
        !html.contains("data-nge") && !html.contains("mso-"),
        "{html}"
    );
    assert!(html.contains("line-height:15pt;"), "{html}");
}

#[test]
fn the_page_has_its_colour() {
    let mut doc = styled();
    doc.settings.page_color = Some([0x10, 0x10, 0x10]);
    doc.settings.display_background = true;
    let one = plain(&doc, "one");
    let html = to_html(&with(doc, vec![one]));
    assert_eq!(rule(&html, "html"), "background-color:#101010");
    let text = rule(&html, &format!("body,{PARAGRAPHS}"));
    assert!(text.contains("color:#ffffff;"), "{text}");
    assert!(html.contains("<p>one</p>"), "{html}");
}

/// Issue #1089.
#[test]
fn a_picture_stands_beside_the_text_with_its_border() {
    let line = ShapeLine {
        width_emu: 19_050,
        paint: ShapeFill::Solid([0xC0, 0, 0, 255]),
        ..ShapeLine::default()
    };
    let look = Shape {
        line: Some(line),
        ..Shape::default()
    };
    let anchor = FloatAnchor {
        wrap: WrapKind::Square,
        position_h: HPosition {
            offset: FloatOffset::Align(FloatAlign::Right),
            ..HPosition::default()
        },
        dist_left_emu: 114_300,
        ..FloatAnchor::default()
    };
    let mut picture = InlineObject {
        at: 0,
        kind: InlineKind::Image {
            rel_id: "rId7".into(),
            width_emu: 95_250,
            height_emu: 95_250,
            media_key: None,
            framing: Default::default(),
        },
        anchor: Some(Box::new(anchor)),
        source_xml: None,
        drawing: None,
        look: Some(look.into()),
    };
    let exported = |picture: &InlineObject| {
        let paragraph = Paragraph {
            text: "\u{FFFC}text".into(),
            inline_objects: vec![picture.clone()],
            ..Paragraph::default()
        };
        to_html_fragment(&DocumentTree::from_blocks([Block::Paragraph(paragraph)]))
    };
    let html = exported(&picture);
    let css = "float:right;margin:0 0 0 9pt;border:2px solid #c00000";
    let whole = format!("<img alt=\"\" align=\"right\" style=\"{css}\" width=\"10\"");
    assert!(html.contains(&whole), "{html}");
    /* Turned, it is in a frame, and that stands there. */
    if let InlineKind::Image { framing, .. } = &mut picture.kind {
        framing.rotation = 5_400_000;
    }
    let html = exported(&picture);
    let frame = format!("<span style=\"display:inline-block;{css}\"><span ");
    assert!(html.contains(&frame), "{html}");
    assert!(html.contains("</span></span>text"), "{html}");
    assert!(!html.contains("data-nge"), "{html}");
    /* A text box is placed as a picture is; its line is its own. */
    let story = TextBoxStory {
        body: vec![Block::Paragraph(Paragraph::default())],
        ..TextBoxStory::default()
    };
    picture.look = None;
    picture.kind = InlineKind::TextBox {
        width_emu: 952_500,
        height_emu: 95_250,
        story: Box::new(story),
    };
    let html = exported(&picture);
    let place = "padding:4px;width:100px;float:right;margin:0 0 0 9pt\">";
    assert!(html.contains(place), "{html}");
}
