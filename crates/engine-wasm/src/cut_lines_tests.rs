//! Issue #255 — nothing goes to the text a row of an exact height has no room
//! for, and on it the caret stays in sight.

use super::review_record_tests::{A4, open, p};
use super::story_tab_tests::apply;
use super::*;
use MoveDirection::{Down, Left, LineEnd, LineHome, PageDown, PageUp, Right, Up};
use format_docx::test_fixtures as fx;

fn row(height: u32, cells: &[String]) -> String {
    let cell = |inner: &String| {
        format!("<w:tc><w:tcPr><w:tcW w:w=\"4000\" w:type=\"dxa\"/></w:tcPr>{inner}</w:tc>")
    };
    let cells: String = cells.iter().map(cell).collect();
    format!(
        "<w:tr><w:trPr><w:trHeight w:val=\"{height}\" w:hRule=\"exact\"/></w:trPr>{cells}</w:tr>"
    )
}

fn table(rows: &str) -> String {
    format!(
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"4000\"/><w:gridCol w:w=\"4000\"/>\
         </w:tblGrid>{rows}</w:tbl>"
    )
}

fn lines(word: &str, n: u32) -> String {
    (0..n).map(|i| p(&format!("{word} {i}"))).collect()
}

/// A row 40 pt high with eight lines in its first cell, and text below it.
fn engine() -> Engine {
    let row = row(800, &[lines("cell", 8), p("beside")]);
    let body = format!("{}{}{}", p("above"), table(&row), lines("below", 12));
    open(&fx::settings_docx(&body, A4, "", ""))
}

fn text_at(e: &Engine, path: &BridgeBlockPath) -> String {
    let path = bridge_to_engine_path(path.clone());
    let doc = e.undo.current();
    doc.paragraph_at_path(&path).expect("text").text.clone()
}

fn caret(e: &Engine) -> BridgeLogicalPos {
    e.selection.as_ref().expect("a caret").caret.clone()
}

/// The caret's paragraph, and where it is drawn.
fn told(e: &Engine, evt: &Event) -> (String, BridgeRect) {
    match evt {
        Event::SelectionChanged { caret: at, .. } => (text_at(e, &caret(e).path), *at),
        other => panic!("no caret: {other:?}"),
    }
}

fn press(e: &mut Engine, direction: MoveDirection) -> (String, BridgeRect) {
    let extend = false;
    let evt = apply(e, Command::MoveCaret { direction, extend });
    told(e, &evt)
}

fn put(e: &mut Engine, path: &BridgeBlockPath, offset: u32) {
    let at = BridgeLogicalPos {
        path: path.clone(),
        offset,
    };
    e.store_selection(at.clone(), at, None);
    e.caret_line_hint = LineHint::default();
}

/// The lines whose paragraph says `word`: what shows, and what is cut away.
fn of(e: &Engine, word: &str) -> (Vec<LineGeom>, Vec<LineGeom>) {
    let all = e.document_geometry().expect("lines");
    let says = |l: &LineGeom| text_at(e, &l.path).starts_with(word);
    all.into_iter()
        .filter(says)
        .partition(|l| l.cut_by.is_none())
}

fn click(e: &mut Engine, x: f32, y: f32) -> String {
    let at = BridgePoint { x, y };
    let evt = apply(e, Command::PlaceCaretAtPoint { page: 0, at });
    told(e, &evt).0
}

#[test]
fn a_click_meets_what_is_seen_at_its_place() {
    let mut e = engine();
    let (shown, cut) = of(&e, "cell");
    assert!(
        shown.len() > 1 && cut.len() > 2,
        "{} of 8 show",
        shown.len()
    );
    for line in &cut {
        let y = line.y_top + line.height / 2.0;
        let met = click(&mut e, line.start_x + 1.0, y);
        assert!(met.starts_with("below"), "at {y}: {met}");
    }
    for line in &shown {
        let y = line.y_top + line.height / 2.0;
        assert_eq!(
            click(&mut e, line.start_x + 1.0, y),
            text_at(&e, &line.path)
        );
    }
    /* Down to the edge of the cell, the last line that shows. */
    let cell = shown[0].cells[0];
    let last = text_at(&e, &shown[shown.len() - 1].path);
    assert_eq!(click(&mut e, cell.x0 + 5.0, cell.y1 - 0.5), last);
}

#[test]
fn up_and_down_and_the_page_keys_pass_it_by() {
    let mut e = engine();
    let (shown, _) = of(&e, "cell");
    put(&mut e, &shown[0].path, 1);
    let texts: Vec<String> = shown.iter().map(|l| text_at(&e, &l.path)).collect();
    for text in &texts[1..] {
        assert_eq!(&press(&mut e, Down).0, text);
    }
    assert_eq!(press(&mut e, Down).0, "below 0");
    for text in texts.iter().rev() {
        assert_eq!(&press(&mut e, Up).0, text);
    }
    assert_eq!(press(&mut e, Up).0, "above");
    /* From every line, with a view of every height. */
    let starts: Vec<BridgeBlockPath> = e
        .document_geometry()
        .expect("lines")
        .iter()
        .map(|l| l.path.clone())
        .collect();
    for height in [15.0, 40.0, 70.0, 100.0] {
        e.lazy_layout.viewport_h = height;
        for (path, key) in starts.iter().flat_map(|p| [(p, PageDown), (p, PageUp)]) {
            put(&mut e, path, 0);
            press(&mut e, key);
            let at = caret(&e);
            let all = e.document_geometry().expect("lines");
            let line = all.iter().find(|l| l.path == at.path).expect("a line");
            assert!(line.cut_by.is_none(), "{height}: {}", text_at(&e, &at.path));
        }
    }
}

/// Right and typing reach the text; the caret is drawn at the end of the last
/// line that shows, and the keys go on from there.
#[test]
fn on_it_the_caret_stands_at_the_end_of_what_shows() {
    let mut e = engine();
    let (shown, cut) = of(&e, "cell");
    let last = shown.last().expect("a line");
    put(&mut e, &last.path, last.end_byte - 1);
    let (_, end) = press(&mut e, Right);
    let (text, drawn) = press(&mut e, Right);
    assert_eq!(text, text_at(&e, &cut[0].path), "into the text behind it");
    assert_eq!(drawn, end);
    let hidden = &cut[cut.len() - 1].path;
    let words = text_at(&e, &last.path);
    for (key, met) in [
        (Down, "below 0".to_string()),
        (Up, text_at(&e, &shown[shown.len() - 2].path)),
        (LineHome, words.clone()),
        (LineEnd, words),
    ] {
        put(&mut e, hidden, 2);
        assert_eq!(press(&mut e, key).0, met, "{key:?}");
    }
    put(&mut e, hidden, 0);
    let evt = apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "x".to_string(),
        },
    );
    assert_eq!(told(&e, &evt), ("xcell 7".to_string(), end));
}

#[test]
fn what_is_selected_of_it_is_not_marked_below_the_cell() {
    let mut e = engine();
    let (shown, cut) = of(&e, "cell");
    let cell = shown[0].cells[0];
    let ends = [&shown[0], &cut[cut.len() - 1]].map(|l| BridgeLogicalPos {
        path: l.path.clone(),
        offset: l.end_byte,
    });
    let [anchor, caret] = ends;
    e.store_selection(anchor, caret, None);
    let Event::SelectionChanged { rects, .. } = e.selection_changed() else {
        panic!("no selection");
    };
    assert_eq!(rects.len(), shown.len() - 1);
    for r in rects {
        assert!(r.y + r.h / 2.0 <= cell.y1, "{r:?} below {cell:?}");
    }
}

/// A row lower than its first line, and a table in the cell that is cut.
#[test]
fn every_cell_keeps_a_place_for_the_caret() {
    let low = row(100, &[lines("low", 3), p("beside")]);
    let inner = table(&format!(
        "{}{}",
        row(300, &[p("inner a"), p("inner b")]),
        row(300, &[p("inner c"), p("inner d")]).repeat(3)
    ));
    let host = row(500, &[format!("{inner}{}", p("after")), p("beside")]);
    let body = format!(
        "{}{}{}",
        p("above"),
        table(&format!("{low}{host}")),
        lines("below", 12)
    );
    let mut e = open(&fx::settings_docx(&body, A4, "", ""));
    let (shown, cut) = of(&e, "low");
    assert_eq!((shown.len(), cut.len()), (1, 2));
    let (_, cut) = of(&e, "inner");
    assert!(!cut.is_empty());
    let (_, after) = of(&e, "after");
    for line in cut.iter().chain(&after) {
        let y = line.y_top + line.height / 2.0;
        let met = click(&mut e, line.start_x + 1.0, y);
        let all = e.document_geometry().expect("lines");
        let at = caret(&e);
        let line = all.iter().find(|l| l.path == at.path).expect("a line");
        assert!(line.cut_by.is_none(), "at {y}: {met}");
        /* The caret put there itself is drawn inside the row. */
        put(&mut e, &at.path, 0);
    }
    for line in &cut {
        put(&mut e, &line.path, 0);
        let evt = e.selection_changed();
        let (_, drawn) = told(&e, &evt);
        assert!(drawn.y < line.y_top, "{drawn:?} on {}", line.y_top);
    }
}

/// Turned text (#1061) is cut at the side of its cell: no click meets the lines
/// behind that, and the arrow that goes from line to line leaves the cell after
/// the last one that shows.
#[test]
fn turned_lines_a_cell_has_no_room_for_are_passed_by() {
    for (way, next, beside) in [("btLr", Right, "right"), ("tbRl", Left, "left")] {
        let cell = |pr: &str, text: &str| {
            let pr = format!("<w:tcW w:w=\"800\" w:type=\"dxa\"/>{pr}");
            format!("<w:tc><w:tcPr>{pr}</w:tcPr>{}</w:tc>", p(text))
        };
        let turned = cell(
            &format!("<w:textDirection w:val=\"{way}\"/>"),
            &"turned words ".repeat(20),
        );
        let table = format!(
            "<w:tbl><w:tblPr><w:tblLayout w:type=\"fixed\"/></w:tblPr><w:tblGrid>{}</w:tblGrid>\
             <w:tr><w:trPr><w:trHeight w:val=\"1600\" w:hRule=\"exact\"/></w:trPr>\
             {}{turned}{}</w:tr></w:tbl>",
            "<w:gridCol w:w=\"800\"/>".repeat(3),
            cell("", "left"),
            cell("", "right"),
        );
        let body = format!("{}{table}{}", p("above"), p("below"));
        let mut e = open(&fx::settings_docx(&body, A4, "", ""));
        let (shown, cut) = of(&e, "turned");
        assert!(
            shown.len() >= 2 && !cut.is_empty(),
            "{way}: {} lines show, {} are cut away",
            shown.len(),
            cut.len()
        );
        let cell = shown[0].cells[0];
        let across = match way {
            "btLr" => [cell.x1 + 2.0, cell.x1 + 20.0],
            _ => [cell.x0 - 2.0, cell.x0 - 20.0],
        };
        for x in across {
            assert_eq!(click(&mut e, x, (cell.y0 + cell.y1) / 2.0), beside, "{way}");
        }
        /* From the start of a line, which is the very edge of the cell, and
        from inside it. */
        for into in [0, 3] {
            put(&mut e, &shown[0].path, shown[0].start_byte + into);
            for line in &shown[1..] {
                let (text, _) = press(&mut e, next);
                let at = caret(&e).offset;
                assert!(
                    text.starts_with("turned"),
                    "{way}: still in the cell, not {text}"
                );
                assert!(
                    (line.start_byte..=line.end_byte).contains(&at),
                    "{way}: {at}"
                );
            }
            assert_eq!(press(&mut e, next).0, beside, "{way} from {into}");
        }
    }
}
