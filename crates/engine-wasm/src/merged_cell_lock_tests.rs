//! Issue #1385 — a cell merged over rows is one cell, whichever of its rows a
//! command names: the lock around it, in it or around one of its rows holds.

use super::control_lock_tests::{
    ID, at, brief, lock, name_of, on_table, open, p, refusal, saved, sdt, sdt_bytes, select, send,
    table_commands_leave_the_lock, tbl, tc, tr,
};
use super::*;
use bridge::ErrorKind;
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// `cell` as the first of the rows it is merged over.
fn first(cell: &str) -> String {
    cell.replacen("</w:tcPr>", "<w:vMerge w:val=\"restart\"/></w:tcPr>", 1)
}

/// What a merged cell has in the rows below its first one.
fn rest() -> String {
    tc("<w:p/>").replacen("</w:tcPr>", "<w:vMerge/></w:tcPr>", 1)
}

/// Three rows of three cells between two paragraphs, the second cell of the
/// rows 1 and 2 (from 0) one merged cell, and a control at `place`.
fn body(place: &str) -> String {
    let cells = |r: u32| [0, 1, 2].map(|c| tc(&p(&format!("cell {r}{c}")))).to_vec();
    let mut rows = [0, 1, 2].map(cells);
    let fixed = match place {
        "text" => format!("<w:p>{}</w:p>", sdt(ID, "<w:r><w:t>fixed</w:t></w:r>")),
        "paragraph" => sdt(ID, &p("fixed")) + &p("free"),
        _ => p("fixed"),
    };
    rows[1][1] = first(&tc(&fixed));
    rows[2][1] = rest();
    match place {
        "cell" => rows[1][1] = sdt(ID, &rows[1][1]),
        "rest" => rows[2][1] = sdt(ID, &rows[2][1]),
        _ => {}
    }
    let mut rows = rows.map(|r| tr(&r)).to_vec();
    match place {
        "first row" => rows[1] = sdt(ID, &rows[1]),
        "last row" => rows[2] = sdt(ID, &rows[2]),
        _ => {}
    }
    p("above") + &tbl(3, &rows) + &p("below")
}

/// The ones of the issue, each about the second row of the merged cell alone.
#[test]
fn a_locked_merged_cell_is_not_changed_through_its_second_row() {
    let border = json!({"style": "Double", "size_eighth_pt": 8, "color": null});
    let t = json!({"steps": [{"kind": "BLOCK", "idx": 1}]});
    let one = |more: Value| {
        let mut cmd = json!({"table_path": t, "row": 2, "col": 1});
        let (Value::Object(cmd), Value::Object(more)) = (&mut cmd, more) else {
            unreachable!()
        };
        cmd.extend(more);
        Value::Object(cmd.clone())
    };
    let cells = |more: Value| {
        let mut cells = json!({"from_row": 2, "to_row": 2, "from_col": 1, "to_col": 2});
        let (Value::Object(cells), Value::Object(more)) = (&mut cells, more) else {
            unreachable!()
        };
        cells.extend(more);
        json!({"type": "SET_TABLE_PROPERTIES", "table_path": t, "patch": {"cells": cells}})
    };
    let cmds = [
        one(json!({"type": "SPLIT_CELL"})),
        one(json!({"type": "SET_CELL_SHADING", "color": {"r": 200, "g": 0, "b": 0, "a": 255}})),
        one(
            json!({"type": "SET_CELL_BORDERS", "borders": {"top": border, "left": border,
                   "bottom": border, "right": border}}),
        ),
        cells(json!({"vertical": "Center"})),
        cells(json!({"fill": {"kind": "COLOR", "color": {"r": 200, "g": 0, "b": 0, "a": 255}}})),
        cells(json!({"horizontal": "Center"})),
    ];
    let mut e = open(&body("cell"));
    lock(&mut e, ID, "contentLocked");
    let before = saved(&mut e);
    assert!(sdt_bytes(&before, ID).is_some_and(|x| x.contains("fixed")));
    for cmd in &cmds {
        let evt = send(&mut e, cmd);
        let what = format!("{cmd}: {}", brief(&evt));
        assert_eq!(
            refusal(&evt),
            Some(ErrorKind::ControlContentLocked),
            "{what}"
        );
        assert_eq!(saved(&mut e), before, "{what}");
    }
    /* Without the lock each of them does something: none is refused for
    another reason. */
    let mut e = open(&body("cell"));
    let before = saved(&mut e);
    for cmd in &cmds {
        let evt = send(&mut e, cmd);
        assert_eq!(refusal(&evt), None, "{cmd}: {}", brief(&evt));
        assert_ne!(saved(&mut e), before, "{cmd}");
        apply_undo(&mut e);
        assert_eq!(saved(&mut e), before, "{cmd}");
    }
}

fn apply_undo(e: &mut Engine) {
    let evt = send(e, &json!({"type": "UNDO"}));
    assert_eq!(refusal(&evt), None, "{}", brief(&evt));
}

/// Every table command at every cell, wherever the lock stands: refused with
/// nothing changed, or done with the control and its text untouched, or the
/// control goes with its text.
#[test]
fn no_table_command_changes_a_locked_part_of_a_merged_cell() {
    let all: BTreeSet<String> = on_table(1, 0, 0).iter().map(name_of).collect();
    for place in ["text", "paragraph", "cell", "rest", "first row", "last row"] {
        let mut done = table_commands_leave_the_lock(place, &body(place));
        if place == "text" {
            /* Not a gate that refuses everything: beside a lock in the cell
            each works, but for Sort, which takes no table with merged cells. */
            assert!(done.insert("SortTable".into()));
            assert_eq!(done, all);
        }
    }
}

/// A row beside the merged cell goes, the first of it too: the cell lives on
/// in the next row, with the control around it and with the lock.
#[test]
fn the_control_around_a_merged_cell_stays_when_its_first_row_goes() {
    for (place, val) in [
        ("cell", ""),
        ("cell", "contentLocked"),
        ("cell", "sdtLocked"),
        ("text", "sdtLocked"),
    ] {
        let mut e = open(&body(place));
        if !val.is_empty() {
            lock(&mut e, ID, val);
        }
        let before = saved(&mut e);
        select(&mut e, at(1, Some((1, 0)), 2, 2));
        let evt = send(
            &mut e,
            &json!({"type": "DELETE_TABLE_SELECTION", "axis": "Rows"}),
        );
        let what = format!("{val} around the {place}: {}", brief(&evt));
        assert_eq!(refusal(&evt), None, "{what}");
        let after = saved(&mut e);
        assert_eq!(after.matches("<w:tr>").count(), 2, "{what}");
        let kept = sdt_bytes(&after, ID).expect("the control");
        assert!(kept.contains("fixed"), "{what}: {kept}");
        assert_eq!(after.matches("<w:sdt>").count(), 1, "{what}");
        assert_eq!(after.matches("</w:sdt>").count(), 1, "{what}");
        /* It still says who may write into it. */
        select(&mut e, at(1, Some((1, 1)), 2, 2));
        let typed = send(
            &mut e,
            &json!({"type": "INSERT_TEXT", "at": null, "text": "x"}),
        );
        let locked = refusal(&typed) == Some(ErrorKind::ControlContentLocked);
        assert_eq!(locked, val == "contentLocked", "{what}: {}", brief(&typed));
        if !locked {
            apply_undo(&mut e);
        }
        apply_undo(&mut e);
        assert_eq!(saved(&mut e), before, "{what}");
    }
}

/// A locked row under the first row of a merged cell would take that cell over.
#[test]
fn a_locked_row_takes_over_no_merged_cell() {
    for place in ["rest", "last row"] {
        let mut e = open(&body(place));
        lock(&mut e, ID, "contentLocked");
        let before = saved(&mut e);
        select(&mut e, at(1, Some((1, 0)), 2, 2));
        let evt = send(
            &mut e,
            &json!({"type": "DELETE_TABLE_SELECTION", "axis": "Rows"}),
        );
        assert_eq!(
            refusal(&evt),
            Some(ErrorKind::ControlContentLocked),
            "{place}: {}",
            brief(&evt)
        );
        assert_eq!(saved(&mut e), before, "{place}");
    }
}

/// In a group everything is fixed but the free controls: a merged cell that
/// begins in the fixed part is not changed through the free row under it.
#[test]
fn a_free_row_in_a_group_frees_no_merged_cell_above_it() {
    let table = body("last row");
    let table = table
        .strip_prefix(p("above").as_str())
        .and_then(|t| t.strip_suffix(p("below").as_str()))
        .expect("the table");
    let group = format!(
        "<w:sdt><w:sdtPr><w:id w:val=\"8\"/><w:group/></w:sdtPr><w:sdtContent>{table}\
         </w:sdtContent></w:sdt>"
    );
    let mut e = open(&(p("above") + &group + &p("below")));
    let before = saved(&mut e);
    let fill = |row: u32, col: u32| {
        json!({"type": "SET_CELL_SHADING", "table_path": {"steps": [{"kind": "BLOCK", "idx": 1}]},
               "row": row, "col": col, "color": {"r": 200, "g": 0, "b": 0, "a": 255}})
    };
    for (row, col, free) in [(2, 0, true), (2, 1, false), (1, 1, false), (1, 0, false)] {
        let evt = send(&mut e, &fill(row, col));
        let what = format!("{row} {col}: {}", brief(&evt));
        if free {
            assert_eq!(refusal(&evt), None, "{what}");
            apply_undo(&mut e);
        } else {
            assert_eq!(
                refusal(&evt),
                Some(ErrorKind::ControlContentLocked),
                "{what}"
            );
        }
        assert_eq!(saved(&mut e), before, "{what}");
    }
}
