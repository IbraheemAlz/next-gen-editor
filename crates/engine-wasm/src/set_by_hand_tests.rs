//! Issues #1143 / #1146 / #1199 — the table of `engine::direct_format`,
//! property by property, through the commands of the tools, with the file as
//! the witness. In a plain paragraph a property set and taken back leaves the
//! document as it was, in review mode too. Over a style that has it "off" is
//! written, holds when the file is opened again, and goes with the "on" that
//! says what the style says.

use super::review_record_tests::{assert_same_package, done, open, parts, save, track};
use super::*;
use crate::story_tab_tests::apply;
use bridge::{
    Alignment as Align, FormattingToggle as Toggle, LineDistance, ParagraphPropertiesPatch,
    ParagraphValues, TextEffectsPatch,
};
use format_docx::test_fixtures::docx_with_styles;

/// One property: how the file says that a paragraph (or text) has it and that
/// it has not, and what a person does for each.
pub(super) struct Row {
    pub(super) on: &'static str,
    pub(super) off: &'static str,
    pub(super) set: Command,
    pub(super) take_back: Command,
}

/// Where the property stands.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Of {
    Paragraph,
    Text,
}

const WORDS: &str = "some words";

/// Three paragraphs; the middle one says `own` for itself, in the style
/// "Loud", which says `style`, when there is one.
fn source(of: Of, style: Option<&str>, own: &str) -> Vec<u8> {
    let named = style.map_or("", |_| "<w:pStyle w:val=\"Loud\"/>");
    let (ppr, rpr) = match of {
        Of::Paragraph => (format!("{named}{own}"), String::new()),
        Of::Text => (named.to_string(), own.to_string()),
    };
    let element = |name: &str, inner: &str| match inner {
        "" => String::new(),
        inner => format!("<w:{name}>{inner}</w:{name}>"),
    };
    let around = |text: &str| format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>");
    let body = format!(
        "{}<w:p>{}<w:r>{}<w:t>{WORDS}</w:t></w:r></w:p>{}",
        around("before"),
        element("pPr", &ppr),
        element("rPr", &rpr),
        around("behind")
    );
    let says = match of {
        Of::Paragraph => element("pPr", style.unwrap_or_default()),
        Of::Text => element("rPr", style.unwrap_or_default()),
    };
    let fonts = "<w:rFonts w:ascii=\"Arial\" w:hAnsi=\"Arial\" w:cs=\"Arial\"/>";
    let styles = format!(
        "<w:docDefaults><w:rPrDefault><w:rPr>{fonts}<w:sz w:val=\"24\"/>\
         <w:szCs w:val=\"24\"/></w:rPr></w:rPrDefault></w:docDefaults>\
         <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
         <w:name w:val=\"Normal\"/></w:style>\
         <w:style w:type=\"paragraph\" w:styleId=\"Loud\"><w:name w:val=\"Loud\"/>\
         <w:basedOn w:val=\"Normal\"/>{says}</w:style>"
    );
    docx_with_styles(&body, &styles)
}

/// The file `bytes`, its middle paragraph selected.
fn opened(bytes: &[u8], review: bool) -> Engine {
    let mut e = open(bytes);
    select_words(&mut e);
    track(&mut e, review);
    e
}

fn select_words(e: &mut Engine) {
    let (start, end) = (bpos_top(1, 0), bpos_top(1, WORDS.len() as u32));
    let caret = end.clone();
    let range = BridgeLogicalRange { start, end };
    done(apply(e, Command::SetSelection { range, caret }));
}

fn body(file: &[u8]) -> String {
    parts(file)["word/document.xml"].clone()
}

/// Both halves of the module's rule, for one row.
fn check(of: Of, row: &Row, review: bool) {
    let what = format!("{} (review: {review})", row.on);
    let settings = |e: &mut Engine| {
        track(e, false);
        save(e)
    };
    let changes = |e: &Engine| e.undo.stored().revision_entries().len();

    let plain = source(of, None, "");
    let mut e = opened(&plain, review);
    done(apply(&mut e, row.set.clone()));
    assert_eq!(changes(&e), usize::from(review), "{what}: recorded");
    if !review {
        assert_eq!(
            body(&save(&mut e)),
            body(&source(of, None, row.on)),
            "{what}"
        );
    }
    done(apply(&mut e, row.take_back.clone()));
    assert_eq!(changes(&e), 0, "{what}: nothing left to decide");
    let left = settings(&mut e);
    assert_same_package(
        &parts(&plain),
        &parts(&left),
        &format!("{what}: taken back"),
    );

    let styled = source(of, Some(row.on), "");
    let mut e = opened(&styled, review);
    done(apply(&mut e, row.take_back.clone()));
    assert_eq!(changes(&e), usize::from(review), "{what}: off is recorded");
    if !review {
        let off = save(&mut e);
        assert_eq!(body(&off), body(&source(of, Some(row.on), row.off)));
        /* Off when it is opened again: "on" is a change there. */
        let mut again = opened(&off, false);
        done(apply(&mut again, row.set.clone()));
        assert_eq!(body(&save(&mut again)), body(&styled), "{what}: reopened");
    }
    done(apply(&mut e, row.set.clone()));
    assert_eq!(changes(&e), 0, "{what}: on again");
    let left = settings(&mut e);
    assert_same_package(&parts(&styled), &parts(&left), &format!("{what}: on again"));
}

pub(super) fn check_all(of: Of, rows: &[Row]) {
    let mut wrong = Vec::new();
    for row in rows {
        for review in [false, true] {
            let run = std::panic::AssertUnwindSafe(|| check(of, row, review));
            if let Err(why) = std::panic::catch_unwind(run) {
                let why = why.downcast_ref::<String>().cloned();
                wrong.push(why.unwrap_or_else(|| row.on.to_string()));
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n\n"));
}

fn dialog(set: ParagraphValues) -> Command {
    Command::SetParagraphProperties {
        range: None,
        patch: ParagraphPropertiesPatch {
            set,
            from_style: Vec::new(),
        },
    }
}

/// A row of a switch of the paragraph dialog.
fn switch(
    on: &'static str,
    off: &'static str,
    set: bool,
    values: fn(bool) -> ParagraphValues,
) -> Row {
    Row {
        on,
        off,
        set: dialog(values(set)),
        take_back: dialog(values(!set)),
    }
}

#[test]
fn the_switches_of_a_paragraph() {
    type V = ParagraphValues;
    let none = V::default;
    check_all(
        Of::Paragraph,
        &[
            switch(
                "<w:pageBreakBefore/>",
                "<w:pageBreakBefore w:val=\"0\"/>",
                true,
                |on| V {
                    page_break_before: Some(on),
                    ..V::default()
                },
            ),
            switch("<w:keepNext/>", "<w:keepNext w:val=\"0\"/>", true, |on| V {
                keep_next: Some(on),
                ..V::default()
            }),
            switch("<w:keepLines/>", "<w:keepLines w:val=\"0\"/>", true, |on| {
                V {
                    keep_lines: Some(on),
                    ..V::default()
                }
            }),
            /* On where nobody says anything: here "off" is the property. */
            switch(
                "<w:widowControl w:val=\"0\"/>",
                "<w:widowControl/>",
                false,
                |on| V {
                    widow_control: Some(on),
                    ..V::default()
                },
            ),
            switch(
                "<w:contextualSpacing/>",
                "<w:contextualSpacing w:val=\"0\"/>",
                true,
                |on| V {
                    contextual_spacing: Some(on),
                    ..V::default()
                },
            ),
            switch(
                "<w:suppressLineNumbers/>",
                "<w:suppressLineNumbers w:val=\"0\"/>",
                true,
                |on| V {
                    suppress_line_numbers: Some(on),
                    ..V::default()
                },
            ),
            switch(
                "<w:suppressAutoHyphens/>",
                "<w:suppressAutoHyphens w:val=\"0\"/>",
                true,
                |on| V {
                    suppress_hyphens: Some(on),
                    ..V::default()
                },
            ),
            Row {
                on: "<w:outlineLvl w:val=\"2\"/>",
                off: "<w:outlineLvl w:val=\"9\"/>",
                set: dialog(V {
                    outline_level: Some(3),
                    ..none()
                }),
                take_back: dialog(V {
                    outline_level: Some(0),
                    ..none()
                }),
            },
        ],
    );
}

#[test]
fn the_values_of_a_paragraph() {
    type V = ParagraphValues;
    let align = |align| Command::SetParagraphAlign { range: None, align };
    let indent = |start, first| Command::SetParagraphIndent {
        range: None,
        start_pt: start,
        end_pt: None,
        first_line_pt: first,
    };
    let gap = |before_pt, after_pt| Command::SetParagraphSpacing {
        range: None,
        before_pt,
        after_pt,
    };
    let lines = |multiplier| Command::SetLineSpacing {
        range: None,
        multiplier,
    };
    let key = |op| Command::FormatSelection { op };
    let rule = |line| {
        dialog(V {
            line: Some(line),
            ..V::default()
        })
    };
    use bridge::SelectionFormat as Key;
    check_all(
        Of::Paragraph,
        &[
            Row {
                on: "<w:jc w:val=\"center\"/>",
                off: "<w:jc w:val=\"left\"/>",
                set: align(Align::Center),
                take_back: align(Align::Left),
            },
            /* Ctrl+E twice (#813: Word for the web writes `left`; the page
            is the same, and a style chosen later reaches the line). */
            Row {
                on: "<w:jc w:val=\"center\"/>",
                off: "<w:jc w:val=\"left\"/>",
                set: key(Key::AlignCenter),
                take_back: key(Key::AlignLeft),
            },
            Row {
                on: "<w:ind w:left=\"720\"/>",
                off: "<w:ind w:left=\"0\"/>",
                set: indent(Some(36.0), None),
                take_back: indent(Some(0.0), None),
            },
            Row {
                on: "<w:ind w:left=\"720\"/>",
                off: "<w:ind w:left=\"0\"/>",
                set: key(Key::IndentMore),
                take_back: key(Key::IndentLess),
            },
            Row {
                on: "<w:ind w:firstLine=\"360\"/>",
                off: "<w:ind w:firstLine=\"0\"/>",
                set: indent(None, Some(18.0)),
                take_back: indent(None, Some(0.0)),
            },
            Row {
                on: "<w:spacing w:before=\"240\"/>",
                off: "<w:spacing w:before=\"0\"/>",
                set: gap(Some(12.0), None),
                take_back: gap(Some(0.0), None),
            },
            Row {
                on: "<w:spacing w:after=\"240\"/>",
                off: "<w:spacing w:after=\"0\"/>",
                set: gap(None, Some(12.0)),
                take_back: gap(None, Some(0.0)),
            },
            Row {
                on: "<w:spacing w:line=\"480\" w:lineRule=\"auto\"/>",
                off: "<w:spacing w:line=\"240\" w:lineRule=\"auto\"/>",
                set: lines(2.0),
                take_back: lines(1.0),
            },
            Row {
                on: "<w:spacing w:line=\"480\" w:lineRule=\"auto\"/>",
                off: "<w:spacing w:line=\"240\" w:lineRule=\"auto\"/>",
                set: key(Key::SpacingDouble),
                take_back: key(Key::SpacingSingle),
            },
            Row {
                on: "<w:spacing w:line=\"400\" w:lineRule=\"exact\"/>",
                off: "<w:spacing w:line=\"240\" w:lineRule=\"auto\"/>",
                set: rule(LineDistance::Exactly { pt: 20.0 }),
                take_back: rule(LineDistance::Multiple { lines: 1.0 }),
            },
        ],
    );
}

fn color(rgb: [u8; 3], a: u8) -> Option<bridge::Color> {
    let [r, g, b] = rgb;
    Some(bridge::Color { r, g, b, a })
}

#[test]
fn what_is_drawn_around_a_paragraph() {
    let shade = |color| Command::SetParagraphShading { range: None, color };
    let borders = |line: bool| Command::SetParagraphBorders {
        range: None,
        borders: bridge::BridgeCellBorders {
            top: line.then(|| bridge::BridgeBorderStroke {
                style: bridge::BridgeBorderStyle::Single,
                size_eighth_pt: 4,
                color: color([0, 0, 0], 255),
                space_pt: Some(1),
                shadow: None,
            }),
            ..Default::default()
        },
        edges: None,
    };
    let stops = |on: bool| Command::SetTabStops {
        range: None,
        stops: Vec::from_iter(on.then_some(bridge::BridgeTabStop {
            position_pt: 72.0,
            kind: bridge::BridgeTabKind::Center,
            leader: None,
        })),
    };
    check_all(
        Of::Paragraph,
        &[
            Row {
                on: "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FFE699\"/>",
                off: "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"auto\"/>",
                set: shade(color([0xFF, 0xE6, 0x99], 255)),
                take_back: shade(None),
            },
            Row {
                on: "<w:pBdr><w:top w:val=\"single\" w:sz=\"4\" w:space=\"1\" \
                     w:color=\"000000\"/></w:pBdr>",
                off: "<w:pBdr><w:top w:val=\"none\" w:sz=\"0\"/></w:pBdr>",
                set: borders(true),
                take_back: borders(false),
            },
            Row {
                on: "<w:tabs><w:tab w:val=\"center\" w:pos=\"1440\"/></w:tabs>",
                off: "<w:tabs><w:tab w:val=\"clear\" w:pos=\"1440\"/></w:tabs>",
                set: stops(true),
                take_back: stops(false),
            },
        ],
    );
}

pub(super) fn attrs(attrs: TextAttrsPatch) -> Command {
    Command::ApplyFormatting { range: None, attrs }
}

/// The toggles of the keys and the toolbar: the same command both times.
#[test]
fn the_toggles_of_text() {
    let toggle = |on, off, attr| {
        let command = Command::ToggleFormatting {
            attr,
            underline_style: None,
        };
        Row {
            on,
            off,
            set: command.clone(),
            take_back: command,
        }
    };
    check_all(
        Of::Text,
        &[
            toggle(
                "<w:b/><w:bCs/>",
                "<w:b w:val=\"0\"/><w:bCs w:val=\"0\"/>",
                Toggle::Bold,
            ),
            toggle(
                "<w:i/><w:iCs/>",
                "<w:i w:val=\"0\"/><w:iCs w:val=\"0\"/>",
                Toggle::Italic,
            ),
            toggle(
                "<w:u w:val=\"single\"/>",
                "<w:u w:val=\"none\"/>",
                Toggle::Underline,
            ),
            toggle("<w:strike/>", "<w:strike w:val=\"0\"/>", Toggle::Strike),
            toggle("<w:caps/>", "<w:caps w:val=\"0\"/>", Toggle::Caps),
            toggle(
                "<w:smallCaps/>",
                "<w:smallCaps w:val=\"0\"/>",
                Toggle::SmallCaps,
            ),
            toggle(
                "<w:vertAlign w:val=\"superscript\"/>",
                "<w:vertAlign w:val=\"baseline\"/>",
                Toggle::Superscript,
            ),
            toggle(
                "<w:vertAlign w:val=\"subscript\"/>",
                "<w:vertAlign w:val=\"baseline\"/>",
                Toggle::Subscript,
            ),
        ],
    );
}

#[test]
fn the_values_of_text() {
    type A = TextAttrsPatch;
    let effects = |effects| {
        attrs(A {
            effects: Some(effects),
            ..A::default()
        })
    };
    let hidden = |on| {
        effects(TextEffectsPatch {
            hidden: Some(on),
            ..Default::default()
        })
    };
    let spacing = |pt| {
        effects(TextEffectsPatch {
            spacing_pt: Some(pt),
            ..Default::default()
        })
    };
    let scale = |pct| {
        effects(TextEffectsPatch {
            scale_pct: Some(pct),
            ..Default::default()
        })
    };
    let position = |pt| {
        effects(TextEffectsPatch {
            position_pt: Some(pt),
            ..Default::default()
        })
    };
    let behind = |rgb, a| {
        attrs(A {
            bg_color: color(rgb, a),
            ..A::default()
        })
    };
    let ink = |rgb, a| {
        attrs(A {
            color: color(rgb, a),
            ..A::default()
        })
    };
    let size = |pt| {
        attrs(A {
            font_size: Some(pt),
            ..A::default()
        })
    };
    let family = |name: &str| {
        attrs(A {
            font_family: Some(name.into()),
            ..A::default()
        })
    };
    check_all(
        Of::Text,
        &[
            Row {
                on: "<w:vanish/>",
                off: "<w:vanish w:val=\"0\"/>",
                set: hidden(true),
                take_back: hidden(false),
            },
            Row {
                on: "<w:spacing w:val=\"40\"/>",
                off: "<w:spacing w:val=\"0\"/>",
                set: spacing(2.0),
                take_back: spacing(0.0),
            },
            Row {
                on: "<w:w w:val=\"150\"/>",
                off: "<w:w w:val=\"100\"/>",
                set: scale(150.0),
                take_back: scale(100.0),
            },
            Row {
                on: "<w:position w:val=\"6\"/>",
                off: "<w:position w:val=\"0\"/>",
                set: position(3.0),
                take_back: position(0.0),
            },
            Row {
                on: "<w:highlight w:val=\"yellow\"/>",
                off: "<w:highlight w:val=\"none\"/>",
                set: behind([255, 255, 0], 255),
                take_back: behind([0; 3], 0),
            },
            Row {
                on: "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FFE699\"/>",
                off: "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"auto\"/>",
                set: behind([0xFF, 0xE6, 0x99], 255),
                take_back: behind([0; 3], 0),
            },
            Row {
                on: "<w:color w:val=\"FF0000\"/>",
                off: "<w:color w:val=\"auto\"/>",
                set: ink([255, 0, 0], 255),
                take_back: ink([0; 3], 0),
            },
            Row {
                on: "<w:sz w:val=\"40\"/><w:szCs w:val=\"40\"/>",
                off: "<w:sz w:val=\"24\"/><w:szCs w:val=\"24\"/>",
                set: size(20.0),
                take_back: size(12.0),
            },
            Row {
                on: "<w:rFonts w:ascii=\"Georgia\" w:hAnsi=\"Georgia\" w:cs=\"Georgia\"/>",
                off: "<w:rFonts w:ascii=\"Arial\" w:hAnsi=\"Arial\" w:cs=\"Arial\"/>",
                set: family("georgia"),
                take_back: family("arial"),
            },
        ],
    );
}

fn toggled(attr: Toggle) -> Command {
    Command::ToggleFormatting {
        attr,
        underline_style: None,
    }
}

fn typed(e: &mut Engine, text: &str) {
    let text = text.to_string();
    done(apply(e, Command::InsertText { at: None, text }));
}

fn style(id: &str) -> Command {
    let style_id = Some(id.to_string());
    Command::ApplyStyle {
        range: None,
        style_id,
    }
}

/// The steps of issue #1199: a word in italics by the keys, then a style in
/// italics. Every word of the line is in it.
#[test]
fn a_style_reaches_text_typed_behind_a_word_in_italics() {
    for review in [false, true] {
        let mut e = open(&docx_with_styles("<w:p/>", ""));
        track(&mut e, review);
        super::review_record_tests::caret(&mut e, 0, 0);
        typed(&mut e, "He said ");
        done(apply(&mut e, toggled(Toggle::Italic)));
        typed(&mut e, "maybe");
        done(apply(&mut e, toggled(Toggle::Italic)));
        typed(&mut e, " and left.");
        let xml = body(&save(&mut e));
        assert_eq!(xml.matches("<w:i/>").count(), 1, "{xml}");
        assert!(!xml.contains("w:val=\"0\""), "{xml}");

        done(apply(&mut e, style("Quote")));
        let doc = e.undo.current();
        let para = doc.paragraph_at_path(&engine::BlockPath::top(0));
        let para = para.expect("the line");
        let looks = para.spans.iter().map(|span| {
            let path = engine::BlockPath::top(0);
            doc.resolve_text_style_at(&path, para.style_id.as_deref(), Some(&span.style))
        });
        assert!(looks.clone().count() > 0);
        assert!(looks.into_iter().all(|look| look.italic == Some(true)));
        let shown =
            doc.resolve_text_style_at(&engine::BlockPath::top(0), para.style_id.as_deref(), None);
        assert_eq!(shown.italic, Some(true), "text without a word of its own");
    }
}

/// Heading 1 and back to Normal, a list on and off: nothing names a style or a
/// list afterwards, and review mode has nothing to decide.
#[test]
fn a_style_and_a_list_leave_nothing_behind() {
    let list = |kind| Command::ToggleList { range: None, kind };
    use bridge::ListKind as List;
    let pairs = [
        [style("Heading1"), style("Normal")],
        [list(List::Bullet), list(List::Off)],
        [list(List::Number), list(List::Off)],
    ];
    for [set, take_back] in pairs {
        for review in [false, true] {
            let plain = source(Of::Paragraph, None, "");
            let mut e = opened(&plain, review);
            done(apply(&mut e, set.clone()));
            done(apply(&mut e, take_back.clone()));
            assert!(e.undo.stored().revision_entries().is_empty(), "{set:?}");
            track(&mut e, false);
            assert_eq!(body(&save(&mut e)), body(&plain), "{set:?}");
        }
    }
}

/// The header row of a styled table is bold and centred. What a person says
/// against that is written, and goes when they say it no more.
#[test]
fn the_style_of_a_table_counts_as_what_lies_beneath() {
    let styles = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
         <w:name w:val=\"Normal\"/></w:style>\
         <w:style w:type=\"table\" w:styleId=\"Report\"><w:name w:val=\"Report\"/>\
         <w:tblStylePr w:type=\"firstRow\"><w:pPr><w:jc w:val=\"center\"/>\
         <w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FFE699\"/></w:pPr>\
         <w:rPr><w:b/><w:bCs/></w:rPr></w:tblStylePr></w:style>";
    let table = |ppr: &str, rpr: &str| {
        let row = |ppr: &str, rpr: &str, text: &str| {
            format!(
                "<w:tr><w:tc><w:tcPr><w:tcW w:w=\"2000\" w:type=\"dxa\"/></w:tcPr>\
                 <w:p>{ppr}<w:r>{rpr}<w:t>{text}</w:t></w:r></w:p></w:tc></w:tr>"
            )
        };
        let body = format!(
            "<w:tbl><w:tblPr><w:tblStyle w:val=\"Report\"/><w:tblW w:w=\"0\" \
             w:type=\"auto\"/><w:tblLook w:val=\"0020\" w:firstRow=\"1\"/></w:tblPr>\
             <w:tblGrid><w:gridCol w:w=\"2000\"/></w:tblGrid>{}{}</w:tbl><w:p/>",
            row(ppr, rpr, "Head"),
            row("", "", "Text"),
        );
        docx_with_styles(&body, styles)
    };
    let align = |align| Command::SetParagraphAlign { range: None, align };
    let shade = |color| Command::SetParagraphShading { range: None, color };
    let cases = [
        (
            toggled(Toggle::Bold),
            toggled(Toggle::Bold),
            "",
            "<w:rPr><w:b w:val=\"0\"/><w:bCs w:val=\"0\"/></w:rPr>",
        ),
        (
            align(Align::Left),
            align(Align::Center),
            "<w:pPr><w:jc w:val=\"left\"/></w:pPr>",
            "",
        ),
        (
            shade(None),
            shade(color([0xFF, 0xE6, 0x99], 255)),
            "<w:pPr><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"auto\"/></w:pPr>",
            "",
        ),
    ];
    for (off, on, ppr, rpr) in cases {
        for review in [false, true] {
            let before = table("", "");
            let mut e = open(&before);
            track(&mut e, review);
            let cell = |offset| {
                let steps = vec![
                    BridgePathStep::Block { idx: 0 },
                    BridgePathStep::Cell { row: 0, col: 0 },
                    BridgePathStep::Block { idx: 0 },
                ];
                let path = BridgeBlockPath { steps };
                BridgeLogicalPos { path, offset }
            };
            let range = BridgeLogicalRange {
                start: cell(0),
                end: cell(4),
            };
            let caret = cell(4);
            done(apply(&mut e, Command::SetSelection { range, caret }));
            done(apply(&mut e, off.clone()));
            if !review {
                assert_eq!(body(&save(&mut e)), body(&table(ppr, rpr)), "{off:?}");
            }
            done(apply(&mut e, on.clone()));
            assert!(e.undo.stored().revision_entries().is_empty(), "{on:?}");
            track(&mut e, false);
            assert_eq!(body(&save(&mut e)), body(&before), "{on:?}");
        }
    }
}

fn turned(direction: bridge::Direction) -> Command {
    let range = None;
    Command::SetParagraphDirection { range, direction }
}

/// To the right and back. The marks on the text and on the line's end (#852)
/// come and go with the direction, and so do their records.
#[test]
fn the_direction_of_a_paragraph() {
    use bridge::Direction::{Ltr, Rtl};
    let changes = |e: &Engine| e.undo.stored().revision_entries().len();
    let plain = source(Of::Paragraph, None, "");
    let marked = "<w:rPr><w:rtl/></w:rPr>";
    let styled = source(Of::Paragraph, Some("<w:bidi/>"), marked);
    for review in [false, true] {
        for (file, away, back) in [(&plain, Rtl, Ltr), (&styled, Ltr, Rtl)] {
            let mut e = opened(file, review);
            done(apply(&mut e, turned(away)));
            assert_eq!(changes(&e) > 0, review, "{away:?}");
            if !review {
                let xml = body(&save(&mut e));
                assert!(xml.contains("<w:bidi"), "{xml}");
            }
            done(apply(&mut e, turned(back)));
            assert_eq!(changes(&e), 0, "{back:?} again (review: {review})");
            track(&mut e, false);
            let left = save(&mut e);
            assert_same_package(&parts(file), &parts(&left), &format!("{back:?} again"));
        }
    }
}

/// In a line without text the first letter decides the direction (#731), so
/// there "left to right" is said, and Arabic typed into it does not turn it.
#[test]
fn an_empty_line_keeps_the_direction_it_was_given() {
    let mut e = open(&docx_with_styles("<w:p/>", ""));
    super::review_record_tests::caret(&mut e, 0, 0);
    done(apply(&mut e, turned(bridge::Direction::Ltr)));
    typed(&mut e, "سلام");
    let xml = body(&save(&mut e));
    assert!(xml.contains("<w:bidi w:val=\"false\"/>"), "{xml}");
}

/// A line taken back from the middle to the start follows a style that is
/// chosen for it later.
#[test]
fn a_style_chosen_later_aligns_a_line_that_was_taken_back() {
    let mut e = open(&source(Of::Paragraph, Some("<w:jc w:val=\"right\"/>"), ""));
    super::review_record_tests::caret(&mut e, 0, 2);
    for align in [Align::Center, Align::Left] {
        done(apply(
            &mut e,
            Command::SetParagraphAlign { range: None, align },
        ));
    }
    done(apply(&mut e, style("Loud")));
    let para = e
        .undo
        .current()
        .paragraph_at_path(&engine::BlockPath::top(0));
    let align = para.expect("the line").props.alignment;
    assert_eq!(align, Some(engine::Alignment::End));
}
