//! Issues #1214 / #1143 — the two commands of the Paragraph dialog: what it
//! reads, that a change touches what it names and nothing else, "off"
//! against a style that says "on", every place text can stand, review mode,
//! protection, and pages that a chain of held paragraphs cannot hold.

use super::*;
use crate::review_record_tests::{A4, caret, check, done, letter, open, p, parts, save, track};
use crate::story_tab_tests::apply;
use bridge::{
    Alignment as Side, HeaderFooterArea, LineDistance, ParagraphPropertiesPatch as Patch,
    ParagraphSetting as Setting, ParagraphValues as Values,
};
use format_docx::test_fixtures::{self as fixtures, docx_with_styles};

/// `Loud` switches everything on; `Calm` is based on it.
const STYLES: &str = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
     <w:name w:val=\"Normal\"/></w:style>\
     <w:style w:type=\"paragraph\" w:styleId=\"Loud\"><w:name w:val=\"Loud\"/>\
     <w:basedOn w:val=\"Normal\"/><w:pPr><w:keepNext/><w:keepLines/><w:pageBreakBefore/>\
     <w:widowControl w:val=\"0\"/><w:suppressLineNumbers/><w:suppressAutoHyphens/>\
     <w:spacing w:before=\"240\" w:after=\"120\" w:line=\"400\" w:lineRule=\"exact\"/>\
     <w:ind w:left=\"720\" w:hanging=\"360\"/><w:contextualSpacing/><w:jc w:val=\"center\"/>\
     <w:outlineLvl w:val=\"1\"/></w:pPr></w:style>\
     <w:style w:type=\"paragraph\" w:styleId=\"Calm\"><w:name w:val=\"Calm\"/>\
     <w:basedOn w:val=\"Loud\"/><w:pPr><w:pageBreakBefore w:val=\"0\"/></w:pPr></w:style>";

fn styled(style: &str, more: &str, text: &str) -> String {
    format!(
        "<w:p><w:pPr><w:pStyle w:val=\"{style}\"/>{more}</w:pPr>\
         <w:r><w:t>{text}</w:t></w:r></w:p>"
    )
}

fn set(set: Values) -> Command {
    let from_style = Vec::new();
    change(Patch { set, from_style })
}

fn change(patch: Patch) -> Command {
    Command::SetParagraphProperties { range: None, patch }
}

fn read(e: &mut Engine) -> (Values, Values) {
    match apply(e, Command::GetParagraphProperties) {
        Event::ParagraphProperties { values, style } => (values, style),
        other => panic!("{other:?}"),
    }
}

fn select(e: &mut Engine, from: BridgeLogicalPos, to: BridgeLogicalPos) {
    let range = BridgeLogicalRange {
        start: from,
        end: to.clone(),
    };
    done(apply(e, Command::SetSelection { range, caret: to }));
}

fn select_blocks(e: &mut Engine, from: u32, to: u32) {
    select(e, bpos_top(from, 0), bpos_top(to, 1));
}

fn part(e: &mut Engine, name: &str) -> String {
    parts(&save(e)).remove(name).expect("the part")
}

fn pages(e: &Engine) -> usize {
    e.build_pages(1.0, false, None).expect("layout").0.len()
}

/// Every box of the dialog, each to something no plain paragraph has.
fn everything() -> Values {
    Values {
        align: Some(Side::Justify),
        direction: Some(Direction::Rtl),
        outline_level: Some(3),
        start_pt: Some(36.0),
        end_pt: Some(18.0),
        left_pt: None,
        right_pt: None,
        first_line_pt: Some(-18.0),
        before_pt: Some(6.0),
        after_pt: Some(12.0),
        line: Some(LineDistance::Exactly { pt: 20.0 }),
        contextual_spacing: Some(true),
        widow_control: Some(false),
        keep_next: Some(true),
        keep_lines: Some(true),
        page_break_before: Some(true),
        suppress_line_numbers: Some(true),
        suppress_hyphens: Some(true),
    }
}

/// ... and what they read as then.
fn all_shown() -> Values {
    Values {
        left_pt: Some(18.0),
        right_pt: Some(36.0),
        ..everything()
    }
}

/// ... and each back to what an ordinary paragraph shows.
fn nothing() -> Values {
    Values {
        align: Some(Side::Left),
        direction: Some(Direction::Ltr),
        outline_level: Some(0),
        start_pt: Some(0.0),
        end_pt: Some(0.0),
        left_pt: None,
        right_pt: None,
        first_line_pt: Some(0.0),
        before_pt: Some(0.0),
        after_pt: Some(0.0),
        line: Some(LineDistance::Multiple { lines: 1.0 }),
        contextual_spacing: Some(false),
        widow_control: Some(true),
        keep_next: Some(false),
        keep_lines: Some(false),
        page_break_before: Some(false),
        suppress_line_numbers: Some(false),
        suppress_hyphens: Some(false),
    }
}

#[test]
fn the_dialog_reads_what_it_set_and_a_field_is_absent_where_they_differ() {
    let mut e = open(&letter());
    select_blocks(&mut e, 0, 2);
    let (before, style) = read(&mut e);
    assert_eq!(before.align, None, "the middle one is centred");
    assert_eq!(style.align, Some(Side::Left));
    assert_eq!(before.keep_next, Some(false));
    assert_eq!(before.widow_control, Some(true));

    let steps = e.undo.depth();
    done(apply(&mut e, set(everything())));
    assert_eq!(e.undo.depth(), steps + 1, "one step for all of it");
    assert_eq!(read(&mut e), (all_shown(), style.clone()));
    done(apply(&mut e, set(everything())));
    assert_eq!(e.undo.depth(), steps + 1, "nothing left to do");
    done(apply(&mut e, change(Patch::default())));
    assert_eq!(e.undo.depth(), steps + 1, "nothing asked for");

    let saved = save(&mut e);
    let mut again = open(&saved);
    select_blocks(&mut again, 0, 2);
    assert_eq!(read(&mut again), (all_shown(), style.clone()));
    assert_eq!(parts(&save(&mut again)), parts(&saved));

    done(apply(&mut e, Command::Undo));
    select_blocks(&mut e, 0, 2);
    assert_eq!(read(&mut e), (before, style));
    assert_eq!(parts(&save(&mut e)), parts(&save(&mut open(&letter()))));
}

/// One field: that one changes, in each paragraph from what it had.
#[test]
fn what_is_not_named_stays_as_it_is() {
    let mut e = open(&letter());
    select_blocks(&mut e, 0, 2);
    let keep = Values {
        keep_next: Some(true),
        ..Values::default()
    };
    done(apply(&mut e, set(keep)));
    let xml = part(&mut e, "word/document.xml");
    assert_eq!(xml.matches("<w:keepNext/>").count(), 3, "{xml}");
    assert!(
        xml.contains("<w:pPr><w:keepNext/><w:jc w:val=\"center\"/></w:pPr>"),
        "{xml}"
    );
    assert_eq!(xml.matches("<w:pPr>").count(), 3);
    assert_eq!(xml.matches("<w:jc ").count(), 1);
}

/// "Off" is written where the style says "on" and nowhere else; giving the
/// value up brings the style's back, and the file as it was.
#[test]
fn off_wins_over_the_style_and_can_be_taken_back() {
    let body = styled("Loud", "", "one") + &styled("Normal", "", "two");
    let mut e = open(&docx_with_styles(&body, STYLES));
    let before = part(&mut e, "word/document.xml");
    caret(&mut e, 0, 0);
    let (shown, style) = read(&mut e);
    assert_eq!(shown, style, "nothing of its own");
    assert_eq!(shown.page_break_before, Some(true));
    assert_eq!(shown.outline_level, Some(2));
    assert_eq!(shown.first_line_pt, Some(-18.0));
    assert_eq!(shown.line, Some(LineDistance::Exactly { pt: 20.0 }));

    select_blocks(&mut e, 0, 1);
    done(apply(&mut e, set(nothing())));
    caret(&mut e, 0, 0);
    let (off, still) = read(&mut e);
    assert_eq!(still, style);
    assert_eq!(
        off,
        Values {
            left_pt: Some(0.0),
            right_pt: Some(0.0),
            ..nothing()
        }
    );
    let xml = part(&mut e, "word/document.xml");
    for element in [
        "<w:keepNext w:val=\"0\"/>",
        "<w:keepLines w:val=\"0\"/>",
        "<w:pageBreakBefore w:val=\"0\"/>",
        "<w:widowControl/>",
        "<w:suppressLineNumbers w:val=\"0\"/>",
        "<w:suppressAutoHyphens w:val=\"0\"/>",
        "<w:contextualSpacing w:val=\"0\"/>",
        "<w:outlineLvl w:val=\"9\"/>",
    ] {
        assert_eq!(xml.matches(element).count(), 1, "{element}: {xml}");
    }
    let mut again = open(&save(&mut e));
    caret(&mut again, 0, 0);
    assert_eq!(read(&mut again).0, off);

    use Setting as S;
    let from_style = vec![
        S::Align,
        S::Direction,
        S::OutlineLevel,
        S::StartIndent,
        S::EndIndent,
        S::FirstLine,
        S::SpaceBefore,
        S::SpaceAfter,
        S::LineDistance,
        S::ContextualSpacing,
        S::WidowControl,
        S::KeepNext,
        S::KeepLines,
        S::PageBreakBefore,
        S::SuppressLineNumbers,
        S::SuppressHyphens,
    ];
    let set = Values::default();
    done(apply(&mut e, change(Patch { set, from_style })));
    assert_eq!(read(&mut e).0, style);
    assert_eq!(part(&mut e, "word/document.xml"), before);
}

/// Issue #1143: a paragraph, or a style, can say that it starts no page.
#[test]
fn a_page_break_before_can_be_switched_off() {
    let second = |more: &str, style: &str| {
        let body = p("one") + &styled(style, more, "two");
        open(&docx_with_styles(&body, STYLES))
    };
    assert_eq!(pages(&second("", "Loud")), 2);
    assert_eq!(
        pages(&second("<w:pageBreakBefore w:val=\"0\"/>", "Loud")),
        1
    );
    assert_eq!(pages(&second("", "Calm")), 1, "the style's own word");
    assert_eq!(pages(&second("<w:pageBreakBefore/>", "Calm")), 2);
    /* An edit beside it keeps the element. */
    let mut e = second("<w:pageBreakBefore w:val=\"0\"/>", "Loud");
    caret(&mut e, 1, 3);
    let text = Command::InsertText {
        at: None,
        text: "!".into(),
    };
    done(apply(&mut e, text));
    let xml = part(&mut e, "word/document.xml");
    assert!(xml.contains("<w:pageBreakBefore w:val=\"0\"/>"), "{xml}");
    assert_eq!(pages(&e), 1);
}

fn breaks_before() -> Command {
    set(Values {
        start_pt: Some(36.0),
        line: Some(LineDistance::AtLeast { pt: 30.0 }),
        keep_next: Some(true),
        suppress_hyphens: Some(true),
        ..Values::default()
    })
}

/// The commands act where the caret is: a header, a note, a text box, a cell
/// rectangle; and read back there.
#[test]
fn every_story_and_a_cell_rectangle_take_them() {
    let enter: [(&str, Command); 3] = [
        (
            "word/header",
            Command::EnterHeaderFooter {
                page: 0,
                area: HeaderFooterArea::Header,
                slot: None,
            },
        ),
        ("word/footnotes.xml", Command::InsertFootnote { at: None }),
        (
            "word/document.xml",
            Command::InsertTextBox {
                at: None,
                width_emu: 1_828_800,
                height_emu: 914_400,
            },
        ),
    ];
    for (name, command) in enter {
        let mut e = open(&letter());
        caret(&mut e, 0, 4);
        done(apply(&mut e, command));
        assert!(e.story_active(), "{name}");
        done(apply(&mut e, breaks_before()));
        let (shown, _) = read(&mut e);
        assert_eq!(shown.start_pt, Some(36.0), "{name}");
        assert_eq!(shown.line, Some(LineDistance::AtLeast { pt: 30.0 }));
        assert_eq!(
            (shown.keep_next, shown.suppress_hyphens),
            (Some(true), Some(true))
        );
        let saved = parts(&save(&mut e));
        let xml: String = (saved.iter())
            .filter(|(part, _)| part.starts_with(name))
            .map(|(_, xml)| xml.as_str())
            .collect();
        assert_eq!(xml.matches("<w:keepNext/>").count(), 1, "{name}: {xml}");
        assert_eq!(xml.matches("<w:suppressAutoHyphens/>").count(), 1, "{name}");
        done(apply(&mut e, Command::Undo));
        assert_eq!(read(&mut e).0.keep_next, Some(false), "{name}");
    }

    let cell = |text: &str| {
        format!(
            "<w:tc><w:tcPr><w:tcW w:w=\"2000\" w:type=\"dxa\"/></w:tcPr>{}</w:tc>",
            p(text)
        )
    };
    let row = |a: &str, b: &str| format!("<w:tr>{}{}</w:tr>", cell(a), cell(b));
    let table = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"2000\"/><w:gridCol w:w=\"2000\"/></w:tblGrid>{}{}</w:tbl>{}",
        row("a", "b"),
        row("c", "d"),
        p("after")
    );
    let mut e = open(&fixtures::settings_docx(&table, A4, "", ""));
    let in_cell = |row, col| BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 0 },
                BridgePathStep::Cell { row, col },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset: 0,
    };
    select(&mut e, in_cell(0, 1), in_cell(1, 1));
    done(apply(&mut e, breaks_before()));
    let kept = |e: &Engine| -> Vec<bool> {
        let cells = [(0, 0), (0, 1), (1, 0), (1, 1)];
        let path = |(row, col)| bridge_to_engine_path(in_cell(row, col).path);
        let doc = e.undo.current();
        let paths: Vec<_> = cells.into_iter().map(path).collect();
        doc.paragraph_settings(&paths)
            .map(|s| s.keep_next)
            .collect()
    };
    assert_eq!(
        kept(&e),
        [false, true, false, true],
        "the column, not the row"
    );
}

/// Reject takes back what the dialog changed, Accept keeps it: over plain
/// paragraphs, over one that a style fills, and in a header.
#[test]
fn review_mode_records_every_setting() {
    for values in [everything(), breaks_only(), outline_only()] {
        check(&letter(), &|e| {
            select_blocks(e, 0, 2);
            done(apply(e, set(values.clone())));
        });
    }
    let body = styled("Loud", "", "one") + &styled("Calm", "<w:keepNext/>", "two");
    let source = docx_with_styles(&body, STYLES);
    check(&source, &|e| {
        select_blocks(e, 0, 1);
        done(apply(e, set(nothing())));
    });
    check(&source, &|e| {
        caret(e, 1, 0);
        let set = Values::default();
        let from_style = vec![Setting::KeepNext];
        /* It says what its style says: nothing to see, so nothing to do. */
        done(apply(e, change(Patch { set, from_style })));
        done(apply(e, breaks_before()));
    });
    let source = fixtures::page_margins_docx(1440, 1440, 2, 0);
    check(&source, &|e| {
        let (page, slot) = (0, None);
        let area = HeaderFooterArea::Header;
        done(apply(e, Command::EnterHeaderFooter { page, area, slot }));
        caret(e, 0, 0);
        done(apply(e, set(everything())));
    });
}

fn breaks_only() -> Values {
    Values {
        page_break_before: Some(true),
        widow_control: Some(false),
        ..Values::default()
    }
}

fn outline_only() -> Values {
    Values {
        outline_level: Some(9),
        contextual_spacing: Some(true),
        ..Values::default()
    }
}

/// The change says what it was in the review pane, and goes when the
/// paragraph is as it was.
#[test]
fn a_change_taken_back_by_hand_leaves_no_record() {
    let mut e = open(&letter());
    track(&mut e, true);
    caret(&mut e, 0, 0);
    done(apply(&mut e, set(breaks_only())));
    assert_eq!(e.undo.stored().revision_entries().len(), 1);
    let back = Values {
        page_break_before: Some(false),
        widow_control: Some(true),
        ..Values::default()
    };
    done(apply(&mut e, set(back)));
    assert_eq!(e.undo.stored().revision_entries().len(), 0);
}

/// Protection answers as it does to the ribbon's spacing boxes, whatever it
/// allows; reading is always free.
#[test]
fn protection_treats_them_like_the_spacing_boxes() {
    for mode in ["readOnly", "comments", "trackedChanges", "forms"] {
        let xml = format!("<w:documentProtection w:edit=\"{mode}\" w:enforcement=\"1\"/>");
        let source = fixtures::protected_docx(&p("text"), &xml);
        let refused = |command: Command| {
            let mut e = open(&source);
            caret(&mut e, 0, 1);
            let step = e.undo.depth();
            let evt = apply(&mut e, command);
            let refused = matches!(
                evt,
                Event::Error {
                    kind: Some(bridge::ErrorKind::Protected),
                    ..
                }
            );
            assert!(!refused || e.undo.depth() == step, "{mode}");
            refused
        };
        let boxes = Command::SetParagraphSpacing {
            range: None,
            before_pt: Some(12.0),
            after_pt: None,
        };
        assert_eq!(refused(breaks_before()), refused(boxes), "{mode}");
        assert!(!refused(Command::GetParagraphProperties), "{mode}");
    }
}

/// "Keep with next" over more paragraphs than a page holds, and "Keep lines
/// together" on one longer than a page: the pages come, and soon.
#[test]
fn held_paragraphs_longer_than_a_page_still_lay_out() {
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let long = "word ".repeat(2_000);
        let body: String = (0..300).map(|i| p(&format!("line {i}"))).collect();
        let mut e = open(&fixtures::settings_docx(&(body + &p(&long)), A4, "", ""));
        select_blocks(&mut e, 0, 300);
        let hold = Values {
            keep_next: Some(true),
            keep_lines: Some(true),
            ..Values::default()
        };
        done(apply(&mut e, set(hold)));
        let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
        let lines: usize = (pages.iter())
            .flat_map(|page| page.blocks.iter())
            .map(|b| b.as_paragraph().map_or(0, |p| p.lines.len()))
            .sum();
        tell.send((pages.len(), lines)).ok();
    });
    let limit = std::time::Duration::from_secs(120);
    let (pages, lines) = told.recv_timeout(limit).expect("the layout ends");
    assert!((8..=20).contains(&pages), "{pages} pages");
    assert!(lines > 400, "no line is lost: {lines}");
}

/// Issue #503: what Word's dialog does not take is refused, by name.
#[test]
fn a_measure_out_of_range_is_refused_and_changes_nothing() {
    let ordinary = Values::default;
    let bad = [
        (
            "set.start_pt",
            Values {
                start_pt: Some(1585.0),
                ..ordinary()
            },
        ),
        (
            "set.end_pt",
            Values {
                end_pt: Some(-1585.0),
                ..ordinary()
            },
        ),
        (
            "set.left_pt",
            Values {
                left_pt: Some(1e9),
                ..ordinary()
            },
        ),
        (
            "set.right_pt",
            Values {
                right_pt: Some(-1e9),
                ..ordinary()
            },
        ),
        (
            "set.first_line_pt",
            Values {
                first_line_pt: Some(1600.0),
                ..ordinary()
            },
        ),
        (
            "set.before_pt",
            Values {
                before_pt: Some(-1.0),
                ..ordinary()
            },
        ),
        (
            "set.after_pt",
            Values {
                after_pt: Some(1585.0),
                ..ordinary()
            },
        ),
        (
            "set.line",
            Values {
                line: Some(LineDistance::Exactly { pt: 0.0 }),
                ..ordinary()
            },
        ),
        (
            "set.line",
            Values {
                line: Some(LineDistance::AtLeast { pt: 1585.0 }),
                ..ordinary()
            },
        ),
        (
            "set.line",
            Values {
                line: Some(LineDistance::Multiple { lines: 0.0 }),
                ..ordinary()
            },
        ),
        (
            "set.line",
            Values {
                line: Some(LineDistance::Multiple { lines: 133.0 }),
                ..ordinary()
            },
        ),
        (
            "set.outline_level",
            Values {
                outline_level: Some(10),
                ..ordinary()
            },
        ),
    ];
    let mut e = open(&letter());
    let step = e.undo.depth();
    for (field, values) in bad {
        let evt = apply(&mut e, set(values));
        let Event::Error { kind, message, .. } = &evt else {
            panic!("{field}: {evt:?}");
        };
        assert_eq!(*kind, Some(bridge::ErrorKind::OutOfRange), "{message}");
        assert!(message.contains(field), "{message}");
        assert_eq!(e.undo.depth(), step);
    }
    let nan = Values {
        left_pt: Some(f32::NAN),
        ..ordinary()
    };
    let evt = apply(&mut e, set(nan));
    assert!(matches!(evt, Event::Error { .. }), "{evt:?}");
}
