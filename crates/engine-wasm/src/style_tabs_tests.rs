//! Issue #1073 — a header typed as "left TAB middle TAB right" stands where
//! its style's stops are, and the ruler over such a paragraph changes what the
//! paragraph says, not the style.

use super::review_record_tests::{assert_same_package, caret, check, done, parts, save};
use super::tab_layout_tests::{Piece, SCALES, apply, body_paragraphs, engine_at, pieces, read};
use super::*;
use bridge::{
    BridgeTabKind as Kind, BridgeTabLeader as Leader, BridgeTabStop, HeaderFooterArea as Area,
};
use format_docx::test_fixtures::{HEADER_TABS_TEXT, STYLE_TABS, style_tab_stops_docx};

const CENTER: (Kind, i32) = (Kind::Center, 4680);
const RIGHT: (Kind, i32) = (Kind::Right, 9360);

/// The ruler's command: every stop the paragraph is to show.
fn ruler(stops: &[(Kind, i32)]) -> Command {
    let stops = stops.iter().map(|&(kind, twips)| BridgeTabStop {
        position_pt: twips as f32 / 20.0,
        kind,
        leader: None,
    });
    Command::SetTabStops {
        range: None,
        stops: stops.collect(),
    }
}

/// What the ruler shows, in twips.
fn shown(evt: &Event) -> Vec<(Kind, i32)> {
    let Event::SelectionChanged { tab_stops, .. } = evt else {
        panic!("{evt:?}");
    };
    let stops = tab_stops.iter();
    stops
        .map(|s| (s.kind, (s.position_pt * 20.0).round() as i32))
        .collect()
}

/// The first line of paragraph `i` of the page, cut at its tabs.
fn line(e: &Engine, i: usize, scale: f32) -> Vec<Piece> {
    let laid = body_paragraphs(e, scale);
    pieces(&laid[i], STYLE_TABS[i].2, scale).remove(0)
}

#[track_caller]
fn near(ours: f32, twips: f32) {
    assert!((ours - twips).abs() < 1.5, "{ours}, not {twips}");
}

/// Piece 1 is centred on `centre`, piece 2 ends at `end`.
#[track_caller]
fn centred_and_right(line: &[Piece], centre: f32, end: f32) {
    near((line[1].lo + line[1].hi) / 2.0, centre);
    near(line[2].hi, end);
}

#[test]
fn text_stands_at_the_stops_of_its_style() {
    for scale in SCALES {
        let e = engine_at(read(&style_tab_stops_docx()), scale);
        centred_and_right(&line(&e, 0, scale), 4680.0, 9360.0);
        /* Its own stop first; the style's centre one is cleared. */
        let own = line(&e, 1, scale);
        near(own[1].lo, 1000.0);
        near(own[2].hi, 9360.0);
        centred_and_right(&line(&e, 2, scale), 4680.0, 8000.0);
        /* Right to left: both count from the right margin. */
        centred_and_right(&line(&e, 3, scale), 4680.0, 9360.0);
        near(line(&e, 4, scale)[1].hi, 9350.0);
        centred_and_right(&line(&e, 5, scale), 4680.0, 9360.0);

        let (pages, ..) = e.build_pages(scale, true, None).expect("layout");
        let band = pages[0].header.as_ref().expect("the header");
        let header = band.blocks[0].as_paragraph().expect("its paragraph");
        let text = &pieces(header, HEADER_TABS_TEXT, scale)[0];
        centred_and_right(text, 4680.0, 9360.0);

        let mut tables = pages[0].blocks.iter().filter_map(|b| match b {
            LayoutBlock::Table(t) => Some(t),
            _ => None,
        });
        let cell = &tables.next().expect("the table").rows[0].cells[0];
        let inside = cell.content[0].as_paragraph().expect("its paragraph");
        let text = &pieces(inside, "a\tb", scale)[0];
        near((text[1].lo + text[1].hi) / 2.0, 4680.0);
    }
}

#[test]
fn the_ruler_changes_what_the_paragraph_says() {
    let mut e = engine_at(read(&style_tab_stops_docx()), 1.0);
    let before = parts(&save(&mut e));
    caret(&mut e, 0, 0);
    /* What it shows already: no undo step. */
    let same = apply(&mut e, ruler(&[CENTER, RIGHT]));
    assert_eq!(shown(&same), [CENTER, RIGHT]);
    assert!(!e.undo.can_undo());
    centred_and_right(&line(&e, 0, 1.0), 4680.0, 9360.0);

    /* One taken off: the text behind it goes to an automatic stop, and the
    line laid out before is not used again. */
    let one = apply(&mut e, ruler(&[CENTER]));
    assert_eq!(shown(&one), [CENTER]);
    let warm = line(&e, 0, 1.0);
    let cold = line(&engine_at(e.undo.current().clone(), 1.0), 0, 1.0);
    assert_eq!(warm, cold);
    near((warm[1].lo + warm[1].hi) / 2.0, 4680.0);
    near(warm[2].lo, 5040.0);

    let undone = apply(&mut e, Command::Undo);
    assert_eq!(shown(&undone), [CENTER, RIGHT]);
    assert!(!e.undo.can_undo(), "one step");
    centred_and_right(&line(&e, 0, 1.0), 4680.0, 9360.0);
    assert_same_package(&before, &parts(&save(&mut e)), "taken back");
}

/// The dots of a contents entry are its style's: a drag keeps them.
#[test]
fn a_stop_dragged_off_its_style_keeps_its_dots() {
    let mut e = engine_at(read(&style_tab_stops_docx()), 1.0);
    caret(&mut e, 4, 0);
    let evt = apply(&mut e, ruler(&[(Kind::Right, 9000)]));
    assert_eq!(shown(&evt), [(Kind::Right, 9000)]);
    let Event::SelectionChanged { tab_stops, .. } = evt else {
        unreachable!();
    };
    assert_eq!(tab_stops[0].leader, Some(Leader::Dot));
    near(line(&e, 4, 1.0)[1].hi, 9000.0);
}

/// The header itself: the ruler shows its style's stops there, and an edit is
/// saved in its part.
#[test]
fn the_ruler_works_in_the_header() {
    let mut e = engine_at(read(&style_tab_stops_docx()), 1.0);
    let before = parts(&save(&mut e));
    assert_eq!(shown(&apply(&mut e, ENTER_HEADER)), [CENTER, RIGHT]);
    let left = apply(&mut e, ruler(&[(Kind::Left, 3000), RIGHT]));
    assert_eq!(shown(&left), [(Kind::Left, 3000), RIGHT]);
    let after = parts(&save(&mut e));
    let own = "<w:tabs><w:tab w:val=\"left\" w:pos=\"3000\"/>\
               <w:tab w:val=\"clear\" w:pos=\"4680\"/></w:tabs>";
    let name = "word/header1.xml";
    assert!(after[name].contains(own), "{}", after[name]);
    for (part, xml) in before.iter().filter(|(part, _)| *part != name) {
        assert_eq!(xml, &after[part], "{part}");
    }
    apply(&mut e, Command::Undo);
    let undone = parts(&save(&mut e));
    assert!(!undone[name].contains("<w:tabs>"), "{}", undone[name]);
}

const ENTER_HEADER: Command = Command::EnterHeaderFooter {
    page: 0,
    area: Area::Header,
    slot: None,
};

/// With Track Changes on, Reject gives the style's stops back.
#[test]
fn a_change_of_the_stops_is_recorded() {
    let source = style_tab_stops_docx();
    for block in [0, 1, 4] {
        check(&source, &|e| {
            caret(e, block, 0);
            done(apply(e, ruler(&[(Kind::Left, 3000), RIGHT])));
        });
    }
}

/// Enter in such a paragraph gives another with the same stops, and a change
/// over several paragraphs gives each what it needs.
#[test]
fn every_paragraph_of_the_selection_shows_the_same_stops() {
    let mut e = engine_at(read(&style_tab_stops_docx()), 1.0);
    caret(&mut e, 1, 1);
    let split = apply(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(shown(&split), [(Kind::Left, 1000), RIGHT]);
    apply(&mut e, Command::Undo);
    let range = BridgeLogicalRange {
        start: bpos_top(0, 0),
        end: bpos_top(6, 1),
    };
    let caret = range.end.clone();
    apply(&mut e, Command::SetSelection { range, caret });
    apply(&mut e, ruler(&[CENTER]));
    let doc = e.undo.current().clone();
    for i in 0..STYLE_TABS.len() as u32 {
        let p = doc.nth_paragraph(i).expect("a paragraph");
        let stops: Vec<_> = engine::tab_stops::shown(&p.props.tab_stops).collect();
        assert_eq!(stops.len(), 1, "{i}");
        assert_eq!(stops[0].position_pt, 234.0, "{i}");
    }
    let own = |i: u32| {
        doc.nth_paragraph(i)
            .expect("one")
            .direct_overrides
            .tab_stops
            .len()
    };
    assert_eq!([0, 3, 6].map(own), [1, 1, 1], "a clear, a clear, the stop");
}
