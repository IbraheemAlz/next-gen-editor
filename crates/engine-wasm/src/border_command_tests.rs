//! Issues #657 / #824 — paragraph borders as Word's "Borders and Shading"
//! has them: every line style, the distance from the text, the line between
//! two paragraphs, and edges the command is not about.

use super::*;
use crate::review_record_tests::{caret, check, done, open, p, parts, save};
use crate::story_tab_tests::apply;
use bridge::{BorderEdges, BridgeBorderStroke, BridgeBorderStyle, HeaderFooterArea};

/// Lines our own tools never drew: a thick one with a shadow, a wave, a
/// picture border.
const ODD: &str = "<w:pBdr>\
     <w:top w:val=\"thick\" w:sz=\"24\" w:space=\"10\" w:color=\"FF0000\" w:shadow=\"1\"/>\
     <w:left w:val=\"wave\" w:sz=\"6\" w:color=\"0000FF\"/>\
     <w:bottom w:val=\"apples\" w:sz=\"12\" w:space=\"1\" w:color=\"auto\"/></w:pBdr>";

fn boxed(borders: &str, text: &str) -> String {
    format!("<w:p><w:pPr>{borders}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
}

fn letter(body: &str) -> Vec<u8> {
    format_docx::test_fixtures::package_with_styles(body, "", "")
}

fn line(style: BridgeBorderStyle, size_eighth_pt: u16) -> Option<BridgeBorderStroke> {
    Some(BridgeBorderStroke {
        style,
        size_eighth_pt,
        ..Default::default()
    })
}

/// Selects paragraphs `from ..= to` and answers what the selection shows.
fn select(e: &mut Engine, from: u32, to: u32) -> Event {
    let (start, end) = (bpos_top(from, 0), bpos_top(to, 1));
    let range = BridgeLogicalRange {
        start: start.clone(),
        end: end.clone(),
    };
    match from == to {
        true => apply(
            e,
            Command::SetSelection {
                range: BridgeLogicalRange {
                    start: start.clone(),
                    end: start.clone(),
                },
                caret: start,
            },
        ),
        false => apply(e, Command::SetSelection { range, caret: end }),
    }
}

fn shown(evt: Event) -> (BridgeCellBorders, Option<BorderEdges>) {
    match evt {
        Event::SelectionChanged {
            paragraph_borders,
            paragraph_borders_mixed,
            ..
        } => (
            paragraph_borders.unwrap_or_default(),
            paragraph_borders_mixed,
        ),
        other => panic!("{other:?}"),
    }
}

fn borders(borders: BridgeCellBorders, edges: Option<BorderEdges>) -> Command {
    Command::SetParagraphBorders {
        range: None,
        borders,
        edges,
    }
}

fn document(e: &mut Engine) -> String {
    parts(&save(e))["word/document.xml"].clone()
}

#[test]
fn a_line_the_tools_never_drew_is_shown_and_stays() {
    let source = letter(&format!("{}{}", boxed(ODD, "one"), p("two")));
    let mut e = open(&source);
    let before = document(&mut e);
    let (seen, mixed) = shown(select(&mut e, 0, 0));
    let of = |s: &Option<BridgeBorderStroke>| {
        let s = s.as_ref().expect("a line");
        (s.style, s.size_eighth_pt, s.space_pt)
    };
    assert_eq!(of(&seen.top), (BridgeBorderStyle::Thick, 24, Some(10)));
    assert_eq!(of(&seen.left), (BridgeBorderStyle::Wave, 6, Some(0)));
    assert_eq!(of(&seen.bottom), (BridgeBorderStyle::Art, 12, Some(1)));
    assert!(seen.right.is_none() && seen.between.is_none() && mixed.is_none());

    /* What was read, sent back: nothing to do. */
    let steps = e.undo.revision();
    done(apply(&mut e, borders(seen.clone(), None)));
    assert_eq!(e.undo.revision(), steps);
    assert_eq!(document(&mut e), before);

    /* One edge more, whatever the command says of the others. */
    let edges = Some(BorderEdges {
        right: true,
        ..Default::default()
    });
    let only = BridgeCellBorders {
        right: line(BridgeBorderStyle::DoubleWave, 6),
        ..Default::default()
    };
    for (borders_sent, edges) in [
        (only.clone(), edges),
        (
            BridgeCellBorders {
                right: only.right.clone(),
                ..seen
            },
            None,
        ),
    ] {
        done(apply(&mut e, borders(borders_sent, edges)));
        let right = "<w:right w:val=\"doubleWave\" w:sz=\"6\" w:space=\"4\"/>";
        let want = before.replace("</w:pBdr>", &format!("{right}</w:pBdr>"));
        assert_eq!(document(&mut e), want);
        apply(&mut e, Command::Undo);
    }
    /* Every edge off, the picture border too. */
    let all = BorderEdges {
        top: true,
        left: true,
        bottom: true,
        right: true,
        between: true,
    };
    done(apply(&mut e, borders(Default::default(), Some(all))));
    assert!(!document(&mut e).contains("pBdr"));
}

#[test]
fn the_distance_from_the_text_is_set_and_saved() {
    let mut e = open(&letter(&format!("{}{}", p("one"), p("two"))));
    let caret_y = |evt: Event| match evt {
        Event::SelectionChanged { caret, .. } => caret.y,
        other => panic!("{other:?}"),
    };
    let bare = caret_y(select(&mut e, 0, 0));
    let top = |space_pt| BridgeCellBorders {
        top: Some(BridgeBorderStroke {
            size_eighth_pt: 8,
            space_pt,
            ..Default::default()
        }),
        ..Default::default()
    };
    /* A new line: Word's 1 pt and the line itself. */
    let near = caret_y(apply(&mut e, borders(top(None), None)));
    assert!((near - bare - 2.0).abs() < 0.01, "{bare} {near}");
    let far = caret_y(apply(&mut e, borders(top(Some(10)), None)));
    assert!((far - near - 9.0).abs() < 0.01, "{near} {far}");
    assert!(document(&mut e).contains("w:space=\"10\""));
    let (seen, _) = shown(select(&mut e, 0, 0));
    assert_eq!(seen.top.expect("a line").space_pt, Some(10));
    /* A command that does not name it leaves it; the same again is no step. */
    let steps = e.undo.revision();
    done(apply(&mut e, borders(top(None), None)));
    done(apply(&mut e, borders(top(Some(10)), None)));
    assert_eq!(e.undo.revision(), steps);
    /* Word takes no more than 31 pt. */
    let evt = apply(&mut e, borders(top(Some(32)), None));
    let Event::Error { kind, message, .. } = evt else {
        panic!("{evt:?}")
    };
    assert_eq!(kind, Some(bridge::ErrorKind::OutOfRange));
    assert!(message.contains("borders.top.space_pt 32"), "{message}");
    assert_eq!(e.undo.revision(), steps);
}

#[test]
fn a_line_between_paragraphs_is_set_shown_and_saved() {
    let body = ["one", "two", "three"].map(p).concat();
    let mut e = open(&letter(&body));
    select(&mut e, 0, 2);
    let rule = BridgeCellBorders {
        between: line(BridgeBorderStyle::Single, 8),
        ..Default::default()
    };
    /* Named by the edge set or by being there. */
    let edges = Some(BorderEdges {
        between: true,
        ..Default::default()
    });
    for edges in [edges, None] {
        let (seen, mixed) = shown(apply(&mut e, borders(rule.clone(), edges)));
        assert_eq!(seen.between.expect("a line").space_pt, Some(1));
        assert!(seen.top.is_none() && mixed.is_none());
        let xml = document(&mut e);
        let between = "<w:between w:val=\"single\" w:sz=\"8\" w:space=\"1\"/>";
        assert_eq!(xml.matches(between).count(), 3, "{xml}");
        apply(&mut e, Command::Undo);
    }
    /* A box around them does not touch it. */
    apply(&mut e, borders(rule, edges));
    let side = line(BridgeBorderStyle::Single, 4);
    let around = BridgeCellBorders {
        top: side.clone(),
        left: side.clone(),
        bottom: side.clone(),
        right: side,
        ..BridgeCellBorders::default()
    };
    let (seen, _) = shown(apply(&mut e, borders(around, None)));
    assert!(seen.between.is_some() && seen.top.is_some());
    done(apply(&mut e, borders(BridgeCellBorders::default(), edges)));
    let xml = document(&mut e);
    assert!(!xml.contains("w:between") && xml.contains("w:top "));
}

#[test]
fn paragraphs_that_differ_keep_what_the_command_is_not_about() {
    let thin = "<w:pBdr><w:bottom w:val=\"dotted\" w:sz=\"4\" w:color=\"00FF00\"/></w:pBdr>";
    let source = letter(&format!("{}{}", boxed(ODD, "one"), boxed(thin, "two")));
    let mut e = open(&source);
    let (_, mixed) = shown(select(&mut e, 0, 1));
    let differ = BorderEdges {
        top: true,
        left: true,
        bottom: true,
        ..Default::default()
    };
    assert_eq!(mixed, Some(differ));
    let before = document(&mut e);
    let edges = BorderEdges {
        right: true,
        ..Default::default()
    };
    let right = BridgeCellBorders {
        right: line(BridgeBorderStyle::Triple, 12),
        ..Default::default()
    };
    let (_, mixed) = shown(apply(&mut e, borders(right, Some(edges))));
    assert_eq!(mixed, Some(differ), "the right one they share");
    let right = "<w:right w:val=\"triple\" w:sz=\"12\" w:space=\"4\"/>";
    let want = before.replace("</w:pBdr>", &format!("{right}</w:pBdr>"));
    assert_eq!(document(&mut e), want);
}

#[test]
fn one_line_at_two_distances_is_one_line() {
    let near = "<w:pBdr><w:top w:val=\"single\" w:sz=\"8\" w:space=\"2\"/></w:pBdr>";
    let source = letter(&format!("{}{}", boxed(ODD, "one"), boxed(near, "two")));
    let mut e = open(&source);
    select(&mut e, 0, 1);
    let top = |pen: Option<u16>| {
        let mut top = line(BridgeBorderStyle::Double, 6);
        top.as_mut().expect("a line").space_pt = pen;
        let edges = BorderEdges {
            top: true,
            ..Default::default()
        };
        let to = BridgeCellBorders {
            top,
            ..Default::default()
        };
        borders(to, Some(edges))
    };
    /* A line without a distance: each paragraph keeps its own. */
    let (seen, mixed) = shown(apply(&mut e, top(None)));
    assert!(!mixed.expect("the other edges").top);
    let line = seen.top.expect("a line");
    assert_eq!(
        (line.style, line.space_pt),
        (BridgeBorderStyle::Double, None)
    );
    let xml = document(&mut e);
    for space in [10, 2] {
        let edge = format!("<w:top w:val=\"double\" w:sz=\"6\" w:space=\"{space}\"");
        assert_eq!(xml.matches(&edge).count(), 1, "{edge} in {xml}");
    }
    /* What was read, sent back, changes neither. */
    let steps = e.undo.revision();
    done(apply(&mut e, top(line.space_pt)));
    assert_eq!(e.undo.revision(), steps);

    let (seen, _) = shown(apply(&mut e, top(Some(5))));
    assert_eq!(seen.top.expect("a line").space_pt, Some(5));
}

#[test]
fn border_changes_are_recorded_and_taken_back() {
    let source = letter(&format!("{}{}{}", boxed(ODD, "one"), p("two"), p("three")));
    let one = |edges: BorderEdges, to: BridgeCellBorders| {
        check(&source, &|e| {
            select(e, 0, 1);
            done(apply(e, borders(to.clone(), Some(edges))));
        });
    };
    let far = Some(BridgeBorderStroke {
        style: BridgeBorderStyle::ThinThickSmallGap,
        size_eighth_pt: 24,
        space_pt: Some(20),
        color: None,
        shadow: None,
    });
    one(
        BorderEdges {
            top: true,
            between: true,
            ..Default::default()
        },
        BridgeCellBorders {
            top: far.clone(),
            between: far,
            ..Default::default()
        },
    );
    one(
        BorderEdges {
            top: true,
            left: true,
            ..Default::default()
        },
        BridgeCellBorders::default(),
    );
}

/// A header, a note and a text box have paragraphs like the body.
#[test]
fn every_story_takes_them() {
    let edit = || {
        borders(
            BridgeCellBorders {
                top: line(BridgeBorderStyle::DotDash, 8),
                between: line(BridgeBorderStyle::Single, 4),
                ..Default::default()
            },
            None,
        )
    };
    let source = format_docx::test_fixtures::page_margins_docx(1440, 1440, 2, 0);
    let into_header = |e: &mut Engine| {
        let (page, area, slot) = (0, HeaderFooterArea::Header, None);
        done(apply(e, Command::EnterHeaderFooter { page, area, slot }));
    };
    let into_note = |e: &mut Engine| {
        let at = caret(e, 0, 0);
        done(apply(e, Command::InsertFootnote { at: Some(at) }));
    };
    let into_box = |e: &mut Engine| {
        caret(e, 0, 0);
        let (width_emu, height_emu) = (1_828_800, 914_400);
        done(apply(
            e,
            Command::InsertTextBox {
                at: None,
                width_emu,
                height_emu,
            },
        ));
    };
    type Enter = fn(&mut Engine);
    let stories: [(&str, Enter); 3] = [
        ("word/header", into_header),
        ("word/footnotes", into_note),
        ("word/document", into_box),
    ];
    for (part, enter) in stories {
        let mut e = open(&source);
        enter(&mut e);
        assert!(e.story_active(), "{part}");
        let (seen, _) = shown(apply(&mut e, edit()));
        assert_eq!(
            seen.top.expect("a line").style,
            BridgeBorderStyle::DotDash,
            "{part}"
        );
        apply(&mut e, Command::ExitHeaderFooter);
        let saved = parts(&save(&mut e));
        let line = saved
            .iter()
            .any(|(name, xml)| name.starts_with(part) && xml.contains("w:val=\"dotDash\""));
        assert!(line, "{part}");
    }
    check(&source, &|e| {
        into_header(e);
        done(apply(e, edit()));
    });
}

/// A cell's edge of a style the picker never drew stays when another one is
/// set from what the engine reported.
#[test]
fn a_cell_keeps_the_edges_it_was_shown_with() {
    let tcpr = "<w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/><w:tcBorders>\
         <w:top w:val=\"thinThickLargeGap\" w:sz=\"24\" w:space=\"0\" w:color=\"auto\"/>\
         <w:bottom w:val=\"apples\" w:sz=\"12\" w:space=\"0\" w:color=\"auto\"/>\
         </w:tcBorders></w:tcPr>";
    let body = format!(
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"3000\"/></w:tblGrid>\
         <w:tr><w:tc>{tcpr}{}</w:tc></w:tr></w:tbl>{}",
        p("cell"),
        p("end")
    );
    let mut e = open(&letter(&body));
    let at = BridgeLogicalPos {
        path: bridge::BlockPath {
            steps: vec![
                bridge::PathStep::Block { idx: 0 },
                bridge::PathStep::Cell { row: 0, col: 0 },
                bridge::PathStep::Block { idx: 0 },
            ],
        },
        offset: 0,
    };
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    let evt = apply(&mut e, Command::SetSelection { range, caret: at });
    let Event::SelectionChanged {
        cell_properties: Some(cell),
        ..
    } = evt
    else {
        panic!("{evt:?}")
    };
    let top = cell.borders.top.clone().expect("a line");
    assert_eq!(top.style, BridgeBorderStyle::ThinThickLargeGap);
    done(apply(
        &mut e,
        Command::SetCellBorders {
            table_path: bridge::BlockPath::top(0),
            row: 0,
            col: 0,
            borders: BridgeCellBorders {
                right: line(BridgeBorderStyle::Inset, 8),
                ..cell.borders
            },
        },
    ));
    let xml = document(&mut e);
    for edge in [
        "<w:top w:val=\"thinThickLargeGap\" w:sz=\"24\"",
        "<w:bottom w:val=\"apples\" w:sz=\"12\"",
        "<w:right w:val=\"inset\" w:sz=\"8\"",
    ] {
        assert!(xml.contains(edge), "{edge}: {xml}");
    }
}
