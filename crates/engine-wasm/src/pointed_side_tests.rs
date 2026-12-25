//! A click, a drag and a step up or down in lines read both ways: the caret
//! stands where the mouse is, at the very places the arrows know
//! (`visual_walk`), and a drag over a number takes the number.

use super::nav_cursor_tests::{apply, engine_with};
use super::visual_walk_tests::{LINES, place, read_all, typed};
use super::*;

pub(super) fn engine_of(text: &str, rtl: bool) -> Engine {
    let mut e = engine_with(DocumentTree::from_text(""));
    typed(&mut e, text);
    read_all(&mut e, rtl);
    e
}

pub(super) fn lines(e: &mut Engine) -> Vec<LineGeom> {
    let geom = e.document_geometry().expect("the lines");
    geom.into_iter().filter(|l| !l.slots.is_empty()).collect()
}

pub(super) fn point(line: &LineGeom, x: f32) -> BridgePoint {
    let y = line.y_top + line.height / 2.0;
    BridgePoint { x, y }
}

pub(super) fn click(e: &mut Engine, at: BridgePoint) {
    apply(e, Command::PlaceCaretAtPoint { page: 0, at });
}

/// The text a drag from `from` to `to` selects in the first paragraph.
fn dragged(e: &mut Engine, text: &str, from: BridgePoint, to: BridgePoint) -> String {
    click(e, from);
    apply(e, Command::ExtendSelectionToPoint { page: 0, at: to });
    let sel = e.selection.clone().expect("a selection");
    let (start, end) = ordered(sel.anchor, sel.caret);
    text[start.offset as usize..end.offset as usize].to_string()
}

/// The places of the story in front that a click from their left or from their
/// right does not bring the caret to.
fn missed(e: &mut Engine, what: &str) -> Vec<String> {
    let mut wrong = Vec::new();
    for line in lines(e) {
        let stops = visual_walk::stops(&line);
        for (i, stop) in stops.iter().enumerate() {
            let sides = [i.checked_sub(1), Some(i + 1)].map(|n| stops.get(n?));
            for beside in sides.into_iter().flatten() {
                /* A third of the way to the next one. */
                let x = stop.x + (beside.x - stop.x) / 3.0;
                click(e, point(&line, x));
                let now = place(e);
                if (now.x - stop.x).abs() > 0.6 || now.at.offset != stop.byte {
                    wrong.push(format!("{what}, at {x:.1}: {now:?}, {stop:?}"));
                }
            }
        }
    }
    wrong
}

fn none(missed: Vec<String>) {
    let some = &missed[..missed.len().min(8)];
    assert!(missed.is_empty(), "{} clicks: {some:#?}", missed.len());
}

#[test]
fn the_caret_stands_where_the_mouse_is() {
    let each = [true, false].into_iter().flat_map(|rtl| {
        LINES.map(|text| missed(&mut engine_of(text, rtl), &format!("{text:?}, rtl {rtl}")))
    });
    none(each.flatten().collect());
}

/// Cells, a header, a note.
#[test]
fn in_every_home_of_text() {
    let mut all = Vec::new();
    for rtl in [true, false] {
        let mut e = engine_of("ابج 25 Word", rtl);
        apply(&mut e, Command::InsertTableAtCaret { rows: 2, cols: 2 });
        for text in ["سعر 25 ريال", "English كلمة", "هذا Word", "92.9%"] {
            typed(&mut e, text);
            let direction = MoveDirection::NextCell;
            apply(
                &mut e,
                Command::MoveCaret {
                    direction,
                    extend: false,
                },
            );
        }
        read_all(&mut e, rtl);
        all.extend(missed(&mut e, &format!("cells, rtl {rtl}")));

        for home in ["header", "note"] {
            let mut e = engine_with(DocumentTree::from_text("page"));
            apply(
                &mut e,
                match home {
                    "note" => Command::InsertFootnote {
                        at: Some(bpos_top(0, 4)),
                    },
                    _ => Command::EnterHeaderFooter {
                        page: 0,
                        area: bridge::HeaderFooterArea::Header,
                        slot: None,
                    },
                },
            );
            assert!(e.story_active());
            typed(&mut e, "سعر 25 ريال Word");
            read_all(&mut e, rtl);
            all.extend(missed(&mut e, &format!("{home}, rtl {rtl}")));
        }
    }
    none(all);
}

/// From its one edge to the other, from inside and from outside, both ways.
#[test]
fn a_drag_over_a_number_or_a_latin_word_takes_it() {
    for (text, rtl, word) in [
        ("سعر 25 ريال", true, "25"),
        ("عام 2026: استفاد", true, "2026"),
        ("كتب محمد Word أمس", true, "Word"),
        ("قال «Google» معا", true, "Google"),
        ("(منهم 6,830 طفلا)", true, "6,830"),
        ("the word سلام means", false, "سلام"),
    ] {
        let mut e = engine_of(text, rtl);
        let line = lines(&mut e).remove(0);
        let from = text.find(word).expect("the word") as u32;
        let its = from..from + word.len() as u32;
        let run = line
            .runs
            .iter()
            .find(|r| r.src_start >= its.start && r.src_end <= its.end);
        let xs = run.expect("a run of its own").slots.iter().map(|s| s.x);
        let (left, right) = (
            xs.clone().fold(f32::MAX, f32::min),
            xs.fold(f32::MIN, f32::max),
        );
        for by in [1.0, -1.0] {
            let (a, b) = (point(&line, left + by), point(&line, right - by));
            let taken = dragged(&mut e, text, a, b);
            assert_eq!(taken, word, "{text}: from the left, {by} px inside");
            let taken = dragged(&mut e, text, b, a);
            assert_eq!(taken, word, "{text}: from the right, {by} px inside");
        }
    }
}

/// Down and Up keep the column: they land at the place nearest to it.
#[test]
fn a_step_down_onto_a_number_stays_in_its_column() {
    let plain = "هذه سطر عربي كامل طويل جدا بلا أرقام";
    let mixed = "سعر 1234567 ريال و Microsoft Word ثم 2026";
    let mut e = engine_of(&format!("{plain}\n{mixed}\n{plain}"), true);
    let all = lines(&mut e);
    let near = |line: &LineGeom, x: f32| {
        let off = visual_walk::stops(line)
            .into_iter()
            .map(|s| (s.x - x).abs());
        off.fold(f32::MAX, f32::min)
    };
    for (from, direction) in [(0, MoveDirection::Down), (2, MoveDirection::Up)] {
        for stop in visual_walk::stops(&all[from]) {
            let from = point(&all[from], stop.x);
            click(&mut e, from);
            apply(
                &mut e,
                Command::MoveCaret {
                    direction,
                    extend: false,
                },
            );
            let now = place(&mut e);
            assert_eq!(now.line.path, all[1].path);
            let off = (now.x - from.x).abs();
            assert!(
                off <= near(&all[1], from.x) + 0.6,
                "from {:.1}: {now:?}",
                from.x
            );
        }
    }
}
