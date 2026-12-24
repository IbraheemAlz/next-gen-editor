//! Issue #1085 — a copied paragraph keeps its indents, gaps, line height,
//! borders and tab stops, and the look of a style the target does not know.

use crate::html::{HtmlAdoption, HtmlTarget, from_html_blocks_into, to_clipboard_html};
use crate::{
    Alignment, Block, BorderStroke, BorderStyle, CellBorders, DocumentTree, Indent, LineHeight,
    ParaProperties, Paragraph, ParagraphStyle, SpanStyle, TabKind, TabLeader, TabStop,
    TextDirection,
};

fn paste(html: &str, doc: &DocumentTree) -> (Vec<Paragraph>, HtmlAdoption) {
    let mut target = HtmlTarget::new(doc);
    let blocks = from_html_blocks_into(html, &mut target);
    let paras = blocks.iter().filter_map(|b| b.as_paragraph().cloned());
    (paras.collect(), target.finish())
}

fn plain(text: &str) -> Paragraph {
    Paragraph {
        text: text.into(),
        ..Paragraph::default()
    }
}

/// `p` in `source`, its look derived as the document has it.
fn cascaded(mut p: Paragraph, source: &DocumentTree) -> Paragraph {
    source
        .style_cascade()
        .recompute(&mut p, &source.style_defaults);
    p
}

fn copied(p: &Paragraph, source: &DocumentTree) -> String {
    to_clipboard_html(&[Block::Paragraph(p.clone())], source).html
}

fn line(size: u16, space: u16) -> Option<BorderStroke> {
    Some(BorderStroke {
        style: BorderStyle::Single,
        size_eighth_pt: size,
        color: Some([0xc0, 0, 0, 0xff]),
        space_pt: Some(space),
        ..BorderStroke::default()
    })
}

fn stop(position_pt: f32, kind: TabKind, leader: TabLeader) -> TabStop {
    TabStop {
        position_pt,
        kind,
        leader,
    }
}

/// Everything a paragraph can have of its own.
fn formatted() -> ParaProperties {
    let mut indent = Indent::default();
    indent.set_start(567);
    indent.set_end(284);
    indent.set_hanging(283);
    let mut p = ParaProperties {
        alignment: Some(Alignment::Justify),
        indent,
        line_height: Some(LineHeight::Exact { twips: 313 }),
        keep_next: Some(true),
        keep_lines: Some(true),
        page_break_before: Some(true),
        borders: Some(CellBorders {
            top: line(6, 1),
            left: line(12, 4),
            bottom: Some(BorderStroke {
                style: BorderStyle::from_token("wave"),
                ..line(6, 3).unwrap()
            }),
            right: None,
            inside_h: line(4, 2),
            ..CellBorders::default()
        }),
        shading: Some([0xff, 0xf2, 0xcc, 0xff]),
        tab_stops: vec![
            stop(85.05, TabKind::Center, TabLeader::None),
            stop(453.5, TabKind::Right, TabLeader::Dot),
        ],
        contextual_spacing: Some(true),
        widow_control: Some(false),
        outline_level: Some(2),
        ..ParaProperties::default()
    };
    p.set_space_before(125);
    p.set_space_after(0);
    p
}

#[test]
fn a_paragraphs_own_look_comes_back_value_by_value() {
    let doc = DocumentTree::new_document();
    for direction in [None, Some(TextDirection::Rtl)] {
        let own = ParaProperties {
            direction,
            ..formatted()
        };
        let p = Paragraph {
            direct_overrides: own.clone(),
            ..plain("text")
        };
        let p = cascaded(p, &doc);
        let (back, adopted) = paste(&copied(&p, &doc), &doc);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].direct_overrides, own);
        assert_eq!(back[0].props, p.props);
        assert!(adopted.styled.is_none());
    }
}

/// Another program reads CSS: the sides are the page's there.
#[test]
fn everyone_else_reads_it_as_css() {
    let doc = DocumentTree::new_document();
    let p = |direction| {
        let p = Paragraph {
            direct_overrides: ParaProperties {
                direction,
                ..formatted()
            },
            ..plain("text")
        };
        copied(&cascaded(p, &doc), &doc)
    };
    let left = p(None);
    for css in [
        "text-align:justify;",
        "margin-left:28.35pt;",
        "margin-right:14.2pt;",
        "text-indent:-14.15pt;",
        "margin-top:6.25pt;",
        "margin-bottom:0pt;",
        "line-height:15.65pt;mso-line-height-rule:exactly;",
        "border-top:1px solid #c00000;",
        "border-left:2px solid #c00000;",
        "mso-border-bottom-alt:1px wave #c00000;",
        "padding:1pt 0pt 3pt 4pt;",
        "mso-border-between:",
        "background-color:#fff2cc;",
        "page-break-after:avoid;page-break-inside:avoid;page-break-before:always;",
        "mso-add-space:auto;mso-pagination:lines-together;mso-outline-level:3;",
        "tab-stops:center 85.05pt right dotted 453.5pt;",
    ] {
        assert!(left.contains(css), "{css}\n{left}");
    }
    let right = p(Some(TextDirection::Rtl));
    for css in ["margin-right:28.35pt;", "margin-left:14.2pt;"] {
        assert!(right.contains(css), "{css}\n{right}");
    }
    /* What the document gives every paragraph, too. */
    let html = copied(&cascaded(plain("x"), &doc), &doc);
    let look = "style=\"margin-top:0pt;margin-bottom:8pt;line-height:115.8333%;\"";
    assert!(
        html.starts_with(&format!("<p {look} data-nge-own=\"\">")),
        "{html}"
    );
}

/// A document with a style of its own, `Warning`.
fn with_a_style() -> (DocumentTree, Paragraph) {
    let mut doc = DocumentTree::new_document();
    let mut para = ParaProperties {
        alignment: Some(Alignment::Center),
        borders: Some(CellBorders {
            left: line(24, 4),
            ..CellBorders::default()
        }),
        tab_stops: vec![stop(72.0, TabKind::Left, TabLeader::None)],
        ..ParaProperties::default()
    };
    para.indent.set_start(720);
    para.set_space_after(240);
    para.page_break_before = Some(true);
    let style = ParagraphStyle {
        id: "Warning".into(),
        name: "Warning".into(),
        based_on: Some("Normal".into()),
        para,
        run: SpanStyle {
            italic: Some(true),
            italic_cs: Some(true),
            color: Some([0xc0, 0, 0, 0xff]),
            ..SpanStyle::default()
        },
        ..ParagraphStyle::default()
    };
    doc.styles.insert("Warning".into(), style);
    let mut own = ParaProperties {
        page_break_before: Some(false),
        ..ParaProperties::default()
    };
    own.set_space_before(60);
    let p = Paragraph {
        style_id: Some("Warning".into()),
        direct_overrides: own,
        ..plain("Mind the gap")
    };
    let p = cascaded(p, &doc);
    (doc, p)
}

#[test]
fn a_style_the_target_knows_says_the_rest_there() {
    let (doc, p) = with_a_style();
    let html = copied(&p, &doc);
    let (same, _) = paste(&html, &doc);
    assert_eq!(same[0].style_id, p.style_id);
    assert_eq!(same[0].props, p.props);
    assert_eq!(same[0].direct_overrides, p.direct_overrides);
    assert!(same[0].spans.is_empty());
    /* The same style looks different there: it is that document's. */
    let mut other = doc.clone();
    other.styles.get_mut("Warning").unwrap().para = ParaProperties::default();
    let (there, _) = paste(&html, &other);
    assert_eq!(there[0].direct_overrides, p.direct_overrides);
    assert!(there[0].spans.is_empty());
    /* By its name, whatever its id. */
    let mut style = other.styles.remove("Warning").unwrap();
    style.id = "a7".into();
    other.styles.insert("a7".into(), style);
    let (named, _) = paste(&html, &other);
    assert_eq!(named[0].style_id.as_deref(), Some("a7"));
    assert_eq!(named[0].direct_overrides, p.direct_overrides);
}

#[test]
fn a_style_the_target_does_not_know_leaves_its_look() {
    let (doc, p) = with_a_style();
    let (back, adopted) = paste(&copied(&p, &doc), &DocumentTree::new_document());
    let back = &back[0];
    assert_eq!(back.style_id, None);
    assert!(adopted.styled.is_none());
    let mut looks = back.props.clone();
    looks.list_item = p.props.list_item;
    assert_eq!(looks, p.props, "it looks as it did");
    /* Only what its own document gave it beyond the default. */
    assert_eq!(back.direct_overrides.line_height, None);
    let run = back.style_at(0);
    assert_eq!(run.italic, Some(true));
    assert_eq!(run.color, Some([0xc0, 0, 0, 0xff]));
    assert_eq!((run.font_size, run.font_family), (None, None));
}

/// Word's own styles come along by name.
#[test]
fn a_built_in_style_comes_along() {
    let source = DocumentTree::new_document();
    let (source, id) = source.with_style_for("Quote");
    let p = Paragraph {
        style_id: Some(id),
        ..plain("Said")
    };
    let p = cascaded(p, &source);
    let (back, adopted) = paste(&copied(&p, &source), &DocumentTree::new_document());
    assert_eq!(back[0].style_id.as_deref(), Some("Quote"));
    assert_eq!(back[0].direct_overrides, ParaProperties::default());
    assert!(back[0].spans.is_empty());
    let styled = adopted.styled.expect("the style is new there");
    assert_eq!(styled.styles["Quote"].para, source.styles["Quote"].para);
    assert_eq!(back[0].props, p.props);
    /* A document in another language has its heading under another id. */
    let mut arabic = DocumentTree::new_document();
    let mut heading = source.with_style_for("Heading1").0.styles["Heading1"].clone();
    heading.id = "1".into();
    arabic.styles.insert("1".into(), heading);
    let title = Paragraph {
        style_id: Some("1".into()),
        ..plain("\u{645}\u{642}\u{62f}\u{645}\u{629}")
    };
    let title = cascaded(title, &arabic);
    let html = copied(&title, &arabic);
    let (back, adopted) = paste(&html, &DocumentTree::new_document());
    assert_eq!(back[0].style_id.as_deref(), Some("Heading1"));
    assert!(adopted.styled.unwrap().styles.contains_key("Heading1"));
    assert!(back[0].spans.is_empty());
}

/// An unknown heading is still one.
#[test]
fn an_unknown_heading_stays_a_heading() {
    let (mut doc, mut p) = with_a_style();
    doc.styles.get_mut("Warning").unwrap().para.outline_level = Some(1);
    p = cascaded(p, &doc);
    let html = copied(&p, &doc);
    assert!(html.starts_with("<h2 "), "{html}");
    let (back, _) = paste(&html, &DocumentTree::new_document());
    assert_eq!(back[0].style_id.as_deref(), Some("Heading2"));
    assert_eq!(back[0].props.alignment, Some(Alignment::Center));
    assert_eq!(back[0].props.spacing, p.props.spacing);
    assert_eq!(back[0].style_at(0).color, Some([0xc0, 0, 0, 0xff]));
}

/// Items keep the indents of their list; what goes on top comes along.
#[test]
fn list_items_stand_where_their_list_puts_them() {
    let mut doc = DocumentTree::new_document();
    let bullets = doc
        .numbering_mut()
        .start_new_list(crate::numbering::ListSynthesisKind::Bullet);
    let item = |own: ParaProperties| {
        let mut p = Paragraph {
            direct_overrides: own,
            ..plain("item")
        };
        let list = Some(crate::ListItem {
            num_id: bullets,
            ilvl: 0,
        });
        let cascade = doc.style_cascade();
        cascade.recompute(&mut p, &doc.style_defaults);
        cascade.bind_list(&mut p, &doc.style_defaults, list);
        p
    };
    let mut close = ParaProperties::default();
    close.set_space_after(0);
    let html = to_clipboard_html(
        &[item(close.clone()), item(formatted())].map(Block::Paragraph),
        &doc,
    )
    .html;
    let (back, _) = paste(&html, &doc);
    assert_eq!(back[0].props.gaps_twips(false).after_twips, 0);
    assert_eq!(back[0].direct_overrides.indent, Indent::default());
    assert_eq!(back[1].direct_overrides.indent, formatted().indent);
    assert_eq!(back[1].direct_overrides.tab_stops, formatted().tab_stops);
    assert!(back.iter().all(|p| p.list_item.is_some()));
}

/// Word on the desktop, as it spells a paragraph.
#[test]
fn word_says_it_in_css() {
    let doc = DocumentTree::new_document();
    let page = |style: &str| {
        format!(
            "<html xmlns:o=\"urn:schemas-microsoft-com:office:office\"><head><style>\
             p.MsoNormal {{margin-top:0in;margin-right:0in;margin-bottom:8.0pt;\
             margin-left:0in;line-height:115%;}}</style></head><body><!--StartFragment-->\
             <p class=MsoNormal style='{style}'>text<o:p></o:p></p><!--EndFragment--></body>"
        )
    };
    let read = |style: &str| paste(&page(style), &doc).0[0].direct_overrides.clone();
    /* 115 % is what is left of the 1.158 lines of a new document. */
    assert_eq!(read(""), ParaProperties::default());
    let p = read(
        "margin-top:12.0pt;margin-right:14.2pt;margin-bottom:0in;margin-left:1.0in;\
         text-indent:-.5in;line-height:15.0pt;mso-line-height-rule:exactly;\
         tab-stops:center 225.65pt right dotted 451.3pt;page-break-after:avoid;\
         border:none;border-bottom:solid #C00000 1.0pt;mso-border-bottom-alt:solid #C00000 .75pt;\
         padding:0in;mso-padding-alt:0in 0in 1.0pt 0in",
    );
    let mut indent = Indent::default();
    indent.set_start(1440);
    indent.set_end(284);
    indent.set_hanging(720);
    assert_eq!(p.indent, indent);
    assert_eq!((p.spacing.before_twips, p.spacing.after_twips), (240, 0));
    assert!(p.spacing_zero.after);
    assert_eq!(p.line_height, Some(LineHeight::Exact { twips: 300 }));
    assert_eq!(p.keep_next, Some(true));
    let borders = p.borders.expect("a line below");
    assert_eq!(
        borders,
        CellBorders {
            bottom: line(6, 1),
            ..CellBorders::default()
        }
    );
    assert_eq!(
        p.tab_stops,
        [
            stop(225.65, TabKind::Center, TabLeader::None),
            stop(451.3, TabKind::Right, TabLeader::Dot)
        ]
    );
    /* Double spacing, single spacing, an automatic gap. */
    let auto = |twips| Some(LineHeight::Auto { twips });
    assert_eq!(read("line-height:200%").line_height, auto(480));
    assert_eq!(read("line-height:normal").line_height, auto(240));
    let web = read("mso-margin-top-alt:auto;mso-margin-bottom-alt:auto");
    assert_eq!(web.auto_spacing.before, Some(true));
    assert_eq!(web.auto_spacing.after, Some(true));
}

/// The sides are the page's: a right-to-left paragraph begins at the right.
#[test]
fn margins_of_right_to_left_paragraphs_are_read_from_the_right() {
    let doc = DocumentTree::new_document();
    let html = "<p class=MsoNormal dir=RTL style='margin-right:36.0pt;margin-left:18.0pt;\
                text-indent:18.0pt'>\u{646}\u{635}</p>";
    let own = paste(html, &doc).0[0].direct_overrides.clone();
    assert_eq!(own.direction, Some(TextDirection::Rtl));
    let i = own.indent;
    assert_eq!(
        (i.start_twips, i.end_twips, i.first_line_twips),
        (720, 360, 360)
    );
}

/// Word puts a `<div>` with the borders around bordered paragraphs, with
/// what is further in than the borders on the paragraphs.
#[test]
fn words_border_box_is_the_paragraphs() {
    let doc = DocumentTree::new_document();
    let html = "<div style='mso-element:para-border-div;border:solid windowtext 1.0pt;\
                mso-border-alt:solid windowtext .5pt;padding:1.0pt 4.0pt 1.0pt 4.0pt;\
                margin-left:.5in;margin-right:0in'><p class=MsoNormal style='margin-left:0in;\
                border:none;mso-border-alt:solid windowtext .5pt;padding:0in;\
                mso-padding-alt:1.0pt 4.0pt 1.0pt 4.0pt'>boxed</p></div><p class=MsoNormal>next</p>";
    let (back, _) = paste(html, &doc);
    assert_eq!(back[0].direct_overrides.indent.start_twips, 720);
    let borders = back[0].props.borders.clone().expect("a box");
    let space = |edge: &Option<BorderStroke>| edge.as_ref().map(|l| (l.size_eighth_pt, l.space_pt));
    assert_eq!(space(&borders.top), Some((4, Some(1))));
    assert_eq!(space(&borders.left), Some((4, Some(4))));
    assert_eq!(back[1].props.borders, None);
    assert_eq!(back[1].direct_overrides.indent, Indent::default());
}

#[test]
fn google_docs_counts_its_lines_from_one_and_a_fifth() {
    let doc = DocumentTree::new_document();
    let html = "<b style=\"font-weight:normal;\" id=\"docs-internal-guid-1\"><p dir=\"ltr\" \
                style=\"line-height:2.4;margin-left:36pt;text-indent:18pt;margin-top:0pt;\
                margin-bottom:10pt;\"><span>text</span></p><p dir=\"ltr\" \
                style=\"line-height:1.38;margin-top:0pt;margin-bottom:8pt;\">as here</p></b>";
    let (back, _) = paste(html, &doc);
    let own = &back[0].direct_overrides;
    assert_eq!(own.line_height, Some(LineHeight::Auto { twips: 480 }));
    assert_eq!(
        (own.indent.start_twips, own.indent.first_line_twips),
        (720, 360)
    );
    assert_eq!(
        (own.spacing.before_twips, own.spacing.after_twips),
        (0, 200)
    );
    assert_eq!(back[1].direct_overrides.line_height, None);
    assert_eq!(back[1].direct_overrides.spacing, crate::Spacing::default());
}

/// Word for the web says how high the lines are beside the text.
#[test]
fn word_for_the_web_keeps_the_line_height_beside_the_text() {
    let doc = DocumentTree::new_document();
    let html = "<div class=\"OutlineElement Ltr SCXW1 BCX0\" style=\"margin: 0px;\"><p \
                class=\"Paragraph SCXW1 BCX0\" style=\"margin: 0px 0px 16px 48px; text-indent: \
                -24px;\"><span class=\"TextRun SCXW1 BCX0\">text</span><span class=\"EOP SCXW1 \
                BCX0\" data-ccp-props=\"{&quot;201341983&quot;:0,&quot;335559739&quot;:240,\
                &quot;335559740&quot;:360}\">&nbsp;</span></p></div>";
    let (back, _) = paste(html, &doc);
    assert_eq!(back[0].text, "text");
    let own = &back[0].direct_overrides;
    assert_eq!(own.line_height, Some(LineHeight::Auto { twips: 360 }));
    assert_eq!(
        (own.indent.start_twips, own.indent.hanging_twips),
        (720, 360)
    );
    assert_eq!(own.spacing.after_twips, 240);
}

/// A page's gaps and line height are the page's; what one paragraph stands
/// out by is its own.
#[test]
fn a_web_page_keeps_its_layout_to_itself() {
    let doc = DocumentTree::new_document();
    let html = "<div style=\"margin-left:200px;line-height:1.9\"><p style=\"margin:1em 0 24px;\
                line-height:28px;text-indent:0px\">plain</p><blockquote style=\"margin:0 0 16px \
                40px;border-left:4px solid #dfe2e5;padding:0 16px\"><p>quoted</p></blockquote>\
                <h2 style=\"margin:-8px;border-bottom:1px solid #eee\">Title</h2></div>";
    let (back, _) = paste(html, &doc);
    assert_eq!(back[0].direct_overrides, ParaProperties::default());
    let quote = &back[1].direct_overrides;
    assert_eq!(quote.indent.start_twips, 600);
    let left = quote
        .borders
        .as_ref()
        .and_then(|b| b.left.as_ref())
        .unwrap();
    assert_eq!((left.size_eighth_pt, left.space_pt), (24, Some(12)));
    let title = &back[2].direct_overrides;
    assert_eq!(title.indent, Indent::default());
    assert!(title.borders.as_ref().is_some_and(|b| b.bottom.is_some()));
}

/// Clipboard text is anyone's.
#[test]
fn hostile_values_are_held_to_words_bounds() {
    let doc = DocumentTree::new_document();
    let tabs: String = (0..500).map(|i| format!("{i}pt ")).collect();
    let html = format!(
        "<p class=MsoNormal style='margin-left:-99999in;text-indent:1e99pt;margin-top:-5pt;\
         line-height:nan%;tab-stops:{tabs}'>a</p><p data-nge-own=\"start:99999999;before:-7;\
         line:exact 0;tabs:nan left none,1e30 left none,5 left none;top:nope 1 #fff 1;\
         auto-before:2;first:-2147483648\">b</p>"
    );
    let (back, _) = paste(&html, &doc);
    for p in &back {
        let own = &p.direct_overrides;
        assert!(own.indent.start_twips.abs() <= 31_680, "{own:?}");
        assert!(own.indent.hanging_twips <= 31_680, "{own:?}");
        assert!(own.spacing.before_twips >= 0, "{own:?}");
        assert!(own.tab_stops.len() <= 64, "{own:?}");
        assert!(own.tab_stops.iter().all(|t| t.position_pt.is_finite()));
        assert_eq!(own.borders, None);
    }
    assert_eq!(back[0].direct_overrides.line_height, None);
}

/// A tab stop of the target's style that the paragraph does not have is
/// switched off: Word adds the two lists.
#[test]
fn stops_of_the_targets_style_are_cleared() {
    let (doc, _) = with_a_style();
    let html = "<p class=MsoNormal data-nge-style=Warning style='tab-stops:2.0in'>a</p>";
    let own = paste(html, &doc).0[0].direct_overrides.clone();
    assert_eq!(
        own.tab_stops,
        [
            stop(72.0, TabKind::Clear, TabLeader::None),
            stop(144.0, TabKind::Left, TabLeader::None)
        ]
    );
}
