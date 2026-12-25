//! Issue #1045 — the lock of a content control against EVERY command that
//! changes something: a typed refusal, nothing changed, and the control's bytes
//! in the file as they were. The commands are listed by hand, but a command of
//! `bridge::meta` that is missing here fails
//! [`every_command_that_changes_something_is_tried`].

use super::*;
use bridge::{CommandKind, ErrorKind, Reach};
use format_docx::test_fixtures::docx_with_body;
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    block_on(e.apply(cmd))
}

pub(super) fn command(v: &Value) -> Command {
    serde_json::from_value(v.clone()).unwrap_or_else(|why| panic!("{v}: {why}"))
}

pub(super) fn send(e: &mut Engine, v: &Value) -> Event {
    apply(e, command(v))
}

pub(super) fn refusal(evt: &Event) -> Option<ErrorKind> {
    match evt {
        Event::Error { kind, .. } => *kind,
        _ => None,
    }
}

fn locked(evt: &Event) -> bool {
    matches!(
        refusal(evt),
        Some(ErrorKind::ControlContentLocked | ErrorKind::ControlLocked)
    )
}

/// An answer for a failure message.
pub(super) fn brief(evt: &Event) -> String {
    match evt {
        Event::Error { kind, message, .. } => format!("{kind:?} ({message})"),
        Event::SelectionChanged { .. } => "done".into(),
        other => format!("{other:?}"),
    }
}

pub(super) fn open(body: &str) -> Engine {
    opened(docx_with_body(body))
}

fn opened(bytes: Vec<u8>) -> Engine {
    static FONT: std::sync::LazyLock<Arc<LoadedFont>> = std::sync::LazyLock::new(|| {
        let face = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
        Arc::new(LoadedFont::parse("test-latin".to_string(), face).expect("parse test font"))
    });
    let mut e = assemble_engine(None, None);
    e.fonts.insert("test-latin".to_string(), Arc::clone(&FONT));
    e.layout_cfg = Some(RenderConfig {
        font_id: "test-latin".to_string(),
        base_direction: ShapingDirection::Ltr,
        px_size: 16.0,
        line_height: 26.0,
        alignment: Alignment::Start,
        scale: 1.0,
        base_scale: 1.0,
        zoom: 1.0,
    });
    let opened = apply(
        &mut e,
        Command::OpenDocument {
            bytes,
            format: DocFormat::Docx,
            name: None,
            defaults: None,
            limits: None,
            password: None,
        },
    );
    assert!(matches!(opened, Event::DocumentLoaded { .. }), "{opened:?}");
    e
}

pub(super) fn saved(e: &mut Engine) -> String {
    let Event::DocumentSaved { bytes, .. } = apply(e, Command::SaveDocx) else {
        panic!("save");
    };
    format_docx::check_part_xml_well_formed(&bytes, "word/document.xml").expect("well formed");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let mut out = String::new();
    std::io::Read::read_to_string(
        &mut zip.by_name("word/document.xml").expect("part"),
        &mut out,
    )
    .expect("utf-8");
    out
}

/// The whole `<w:sdt>` with `id`, the controls in it included.
pub(super) fn sdt_bytes(xml: &str, id: u32) -> Option<String> {
    let at = xml.find(&format!("<w:id w:val=\"{id}\"/>"))?;
    let from = xml[..at].rfind("<w:sdt>").expect("its start");
    let mut depth = 0;
    let mut i = from;
    loop {
        let rest = &xml[i..];
        let close = rest.find("</w:sdt>").expect("its end");
        match rest.find("<w:sdt>").filter(|open| *open < close) {
            Some(open) => {
                depth += 1;
                i += open + "<w:sdt>".len();
            }
            None => {
                depth -= 1;
                i += close + "</w:sdt>".len();
                if depth == 0 {
                    return Some(xml[from..i].to_string());
                }
            }
        }
    }
}

/* ------------------------------ the document ----------------------------- */

pub(super) fn p(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

/// A control without a lock; [`lock`] gives it one.
pub(super) fn sdt(id: u32, content: &str) -> String {
    format!(
        "<w:sdt><w:sdtPr><w:id w:val=\"{id}\"/></w:sdtPr><w:sdtContent>{content}</w:sdtContent></w:sdt>"
    )
}

pub(super) fn tc(content: &str) -> String {
    format!("<w:tc><w:tcPr><w:tcW w:w=\"2000\" w:type=\"dxa\"/></w:tcPr>{content}</w:tc>")
}

pub(super) fn tr(cells: &[String]) -> String {
    format!("<w:tr>{}</w:tr>", cells.concat())
}

pub(super) fn tbl(cols: usize, rows: &[String]) -> String {
    format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>{}</w:tblGrid>{}</w:tbl>",
        "<w:gridCol w:w=\"2000\"/>".repeat(cols),
        rows.concat()
    )
}

const RUN: u32 = 1;
const BLOCK: u32 = 2;
const ROW: u32 = 3;
const CELL: u32 = 4;
const TABLE: u32 = 5;

/// Free text, a control inside a line, one around two paragraphs, a table with
/// a control around its second row and one around a cell of its third, and a
/// table inside a control.
fn body() -> String {
    let cells = |r: u32| [0, 1, 2].map(|c| tc(&p(&format!("cell {r}{c}")))).to_vec();
    let mut last = cells(2);
    last[1] = sdt(CELL, &last[1]);
    [
        p("Free text"),
        format!(
            "<w:p><w:r><w:t xml:space=\"preserve\">Name: </w:t></w:r>{}\
             <w:r><w:t xml:space=\"preserve\"> behind</w:t></w:r></w:p>",
            sdt(RUN, "<w:r><w:t>Fixed words</w:t></w:r>")
        ),
        sdt(BLOCK, &(p("First fixed line") + &p("Second fixed line"))),
        p("Between"),
        tbl(3, &[tr(&cells(0)), sdt(ROW, &tr(&cells(1))), tr(&last)]),
        p("Below"),
        sdt(TABLE, &tbl(3, &[tr(&cells(0)), tr(&cells(1))])),
        p("The end"),
    ]
    .concat()
}

/// Where a selection is made: the paragraph, and the bytes of it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Place {
    block: u32,
    cell: Option<(u32, u32)>,
    from: u32,
    to: u32,
}

pub(super) const fn at(block: u32, cell: Option<(u32, u32)>, from: u32, to: u32) -> Place {
    Place {
        block,
        cell,
        from,
        to,
    }
}

const FREE: Place = at(0, None, 2, 6);
/// One place in the content of every control, with the control's id.
const FIXED: [(u32, Place); 5] = [
    (RUN, at(1, None, 7, 10)),
    (BLOCK, at(2, None, 2, 6)),
    (ROW, at(5, Some((1, 1)), 1, 4)),
    (CELL, at(5, Some((2, 1)), 1, 4)),
    (TABLE, at(7, Some((0, 1)), 1, 4)),
];

impl Place {
    fn path(self) -> BridgeBlockPath {
        let mut steps = vec![BridgePathStep::Block { idx: self.block }];
        if let Some((row, col)) = self.cell {
            steps.push(BridgePathStep::Cell { row, col });
            steps.push(BridgePathStep::Block { idx: 0 });
        }
        BridgeBlockPath { steps }
    }

    fn pos(self, offset: u32) -> BridgeLogicalPos {
        BridgeLogicalPos {
            path: self.path(),
            offset,
        }
    }

    fn range(self) -> BridgeLogicalRange {
        BridgeLogicalRange {
            start: self.pos(self.from),
            end: self.pos(self.to),
        }
    }

    fn caret(self) -> Self {
        Self {
            to: self.from,
            ..self
        }
    }
}

pub(super) fn select(e: &mut Engine, at: Place) {
    let evt = apply(
        e,
        Command::SetSelection {
            range: at.range(),
            caret: at.pos(at.to),
        },
    );
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
}

pub(super) fn lock(e: &mut Engine, id: u32, val: &str) {
    let doc = e.undo.current().clone();
    let mut all = doc.content_controls().into_iter();
    let c = all
        .find(|c| c.control.id == Some(i64::from(id)))
        .expect("the control");
    let lock = format!("<w:lock w:val=\"{val}\"/></w:sdtPr>");
    let new = doc.with_control_bytes(&c, |xml| {
        let xml = String::from_utf8(xml.to_vec()).expect("utf-8");
        Some(xml.replacen("</w:sdtPr>", &lock, 1).into_bytes())
    });
    e.undo.push(new.expect("locked"));
}

/// The document with every paragraph the places are in a numbered item, the
/// format of the first one copied, and every control's content locked.
fn form() -> Engine {
    let mut e = open(&body());
    for (_, at) in FIXED {
        select(&mut e, at);
        let evt = send(&mut e, &json!({"type": "TOGGLE_LIST", "kind": "Number"}));
        assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    }
    select(&mut e, FREE);
    send(
        &mut e,
        &json!({"type": "TOGGLE_FORMATTING", "attr": "Bold"}),
    );
    send(&mut e, &json!({"type": "ADD_BOOKMARK", "name": "Place"}));
    send(&mut e, &json!({"type": "COPY_FORMATTING"}));
    for (id, _) in FIXED {
        lock(&mut e, id, "contentLocked");
    }
    e
}

/* ------------------------------ the commands ----------------------------- */

const RED: &str = r#"{"r": 200, "g": 0, "b": 0, "a": 255}"#;

fn red() -> Value {
    serde_json::from_str(RED).expect("a colour")
}

fn attrs(patch: Value) -> Value {
    let Value::Object(mut out) =
        serde_json::to_value(bridge::TextAttrsPatch::default()).expect("a patch")
    else {
        panic!("an object");
    };
    let Value::Object(patch) = patch else {
        panic!("an object");
    };
    out.extend(patch);
    Value::Object(out)
}

/// The look of the selected characters.
fn on_characters() -> Vec<Value> {
    vec![
        json!({"type": "TOGGLE_FORMATTING", "attr": "Italic"}),
        json!({"type": "APPLY_FORMATTING", "range": null, "attrs": attrs(json!({"font_size": 20.0}))}),
        json!({"type": "APPLY_FORMATTING", "range": null, "attrs": attrs(json!({"color": red()}))}),
        json!({"type": "APPLY_FORMATTING_PATCHES", "patches": [
            attrs(json!({"font_size": 20.0, "font_slot": "Latin"})),
            attrs(json!({"font_size": 22.0, "font_slot": "ComplexScript"}))]}),
        json!({"type": "SET_TEXT_THEME_COLOR", "color": {"slot": "Accent1", "shade": 0}}),
        json!({"type": "APPLY_CHARACTER_STYLE", "range": null, "style_id": "Strong"}),
        json!({"type": "CHANGE_CASE", "to": "Upper"}),
        json!({"type": "FORMAT_SELECTION", "op": "FontLarger"}),
        json!({"type": "FORMAT_SELECTION", "op": "FontPointDown"}),
        json!({"type": "CLEAR_FORMATTING", "scope": "Character"}),
        json!({"type": "NEW_STYLE", "name": "Own words", "kind": "Character"}),
        json!({"type": "UPDATE_STYLE", "style_id": "Strong"}),
    ]
}

/// The paragraphs the selection is in.
fn on_paragraphs(at: Place) -> Vec<Value> {
    let border = json!({"style": "Single", "size_eighth_pt": 8, "color": null});
    let mut out = vec![
        json!({"type": "SET_PARAGRAPH_ALIGN", "align": "Center"}),
        json!({"type": "SET_PARAGRAPH_DIRECTION", "direction": "Rtl"}),
        json!({"type": "SET_PARAGRAPH_INDENT", "start_pt": 36.0}),
        json!({"type": "SET_LINE_SPACING", "multiplier": 2.0}),
        json!({"type": "SET_PARAGRAPH_SPACING", "before_pt": 12.0}),
        json!({"type": "SET_PARAGRAPH_SHADING", "color": red()}),
        json!({"type": "SET_PARAGRAPH_BORDERS", "borders": {
            "top": border, "left": null, "bottom": null, "right": null}}),
        json!({"type": "SET_TAB_STOPS", "stops": [
            {"position_pt": 72.0, "kind": "Left", "leader": null}]}),
        json!({"type": "APPLY_STYLE", "range": null, "style_id": "Heading1"}),
        json!({"type": "NEW_STYLE", "name": "Own lines", "kind": "Paragraph"}),
        json!({"type": "UPDATE_STYLE", "style_id": "Heading1"}),
        json!({"type": "TOGGLE_LIST", "kind": "Bullet"}),
        json!({"type": "TOGGLE_LIST", "kind": "Off"}),
        json!({"type": "SET_LIST_FORMAT", "format": {"type": "BULLET", "text": "*"}}),
        json!({"type": "CHANGE_LIST_LEVEL", "delta": 1}),
        json!({"type": "SHIFT_LIST_INDENT", "delta": 1}),
        json!({"type": "SHIFT_LIST_INDENT", "at": at.pos(at.from), "delta": 1}),
        json!({"type": "SET_LIST_NUMBERING", "mode": "Restart"}),
        json!({"type": "CLEAR_FORMATTING", "scope": "All"}),
        json!({"type": "CLEAR_FORMATTING", "scope": "Paragraph"}),
        json!({"type": "PASTE_FORMATTING"}),
        json!({"type": "FORMAT_SELECTION", "op": "AlignCenter"}),
        json!({"type": "FORMAT_SELECTION", "op": "IndentMore"}),
        json!({"type": "FORMAT_SELECTION", "op": "BulletList"}),
        json!({"type": "FORMAT_SELECTION", "op": "SpacingDouble"}),
        json!({"type": "SORT_PARAGRAPHS", "keys": [{"kind": "Text", "descending": true}],
               "separator": {"kind": "PARAGRAPH"}, "header": false}),
        json!({"type": "MOVE_PARAGRAPHS", "up": true}),
        json!({"type": "MOVE_PARAGRAPHS", "up": false}),
        json!({"type": "SET_PARAGRAPH_PROPERTIES",
               "patch": {"set": {"outline_level": 2}, "from_style": []}}),
        json!({"type": "CONVERT_TEXT_TO_TABLE", "separator": {"kind": "COMMA"}, "columns": 2}),
    ];
    if at.cell.is_none() {
        out.push(json!({"type": "SUPPRESS_LINE_NUMBERS", "suppress": true}));
    }
    /* The same with the range named. */
    let named = json!({"type": "SET_PARAGRAPH_ALIGN", "align": "End", "range": at.range()});
    out.push(named);
    out
}

/// What is typed, deleted, pasted.
fn on_text(at: Place) -> Vec<Value> {
    let mut out = vec![
        json!({"type": "INSERT_TEXT", "at": null, "text": "x"}),
        json!({"type": "SPLIT_PARAGRAPH", "at": null}),
        json!({"type": "DELETE_AT_CARET", "forward": true, "by_word": false}),
        json!({"type": "DELETE_AT_CARET", "forward": false, "by_word": true}),
        json!({"type": "PASTE_PLAIN", "text": "one\ntwo"}),
        json!({"type": "PASTE_HTML", "html": "<p>one</p><p>two</p>"}),
        json!({"type": "DELETE_RANGE", "range": at.range()}),
        json!({"type": "REPLACE_RANGE", "range": at.range(), "text": "x"}),
    ];
    if at.cell.is_none() {
        out.push(json!({"type": "TAB_KEY", "shift": false}));
    }
    out
}

/// Text goes along with the mouse (#1239) only where some is selected.
fn dropped(to: BridgeLogicalPos, copy: bool) -> Value {
    json!({"type": "DROP_SELECTION", "page": 0, "at": {"x": 0, "y": 0}, "copy": copy, "to": to})
}

fn picture() -> Value {
    serde_json::to_value(Command::InsertImage {
        at: None,
        image: BridgeImageBlob {
            mime: "image/png".into(),
            bytes: vec![0x89, b'P', b'N', b'G'],
            width: 4,
            height: 4,
        },
        fit: bridge::ImageFit::Original,
        more: Vec::new(),
        pasted: false,
    })
    .expect("a command")
}

/// What is put in at the selection.
fn put_in(at: Place) -> Vec<Value> {
    let link = json!({"type": "URL", "url": "https://example.com"});
    let mut out = vec![
        json!({"type": "INSERT_HORIZONTAL_LINE"}),
        json!({"type": "INSERT_TEXT_WRAPPING_BREAK"}),
        json!({"type": "INSERT_EQUATION", "linear": "x", "replace": false}),
        json!({"type": "INSERT_FIELD", "kind": "Page"}),
        json!({"type": "INSERT_TABLE_AT_CARET", "rows": 2, "cols": 2}),
        json!({"type": "INSERT_SHAPE", "shape": "ellipse", "width_emu": 914400, "height_emu": 457200}),
        json!({"type": "INSERT_CHART", "data": {"kind": "line", "labels": false, "categories": ["A", "B"],
               "series": [{"name": "S", "values": [1.0, 2.0]}]}}),
        json!({"type": "INSERT_REFERENCE", "bookmark": "Place", "content": "Text", "link": true}),
        json!({"type": "SET_LINK", "target": link, "text": null}),
        picture(),
    ];
    if at.cell.is_none() {
        let caption = json!({
            "type": "INSERT_CAPTION", "label": "Figure", "text": "", "number": "Arabic",
            "above": false, "without_label": false, "picture": null
        });
        let figures =
            json!({"type": "INSERT_TABLE_OF_FIGURES", "label": "Figure", "with_number": true});
        let switches = serde_json::to_value(bridge::TocSwitches::default()).expect("switches");
        out.extend([
            json!({"type": "INSERT_PAGE_BREAK"}),
            json!({"type": "INSERT_SECTION_BREAK", "kind": "NextPage"}),
            json!({"type": "INSERT_COLUMN_BREAK"}),
            json!({"type": "INSERT_FOOTNOTE"}),
            json!({"type": "INSERT_ENDNOTE"}),
            json!({"type": "INSERT_TEXT_BOX", "width_emu": 914400, "height_emu": 457200}),
            json!({"type": "INSERT_TOC", "switches": switches}),
            caption,
            figures,
        ]);
    }
    out
}

/// Every command on the table at `block`, about its row `row` and its grid
/// column `col`; a few of them ask the selection where they are.
pub(super) fn on_table(block: u32, row: u32, col: u32) -> Vec<Value> {
    let table = Place {
        block,
        cell: None,
        from: 0,
        to: 0,
    }
    .path();
    let t = serde_json::to_value(&table).expect("a path");
    let border = json!({"style": "Double", "size_eighth_pt": 8, "color": null});
    let borders = json!({"top": border, "left": border, "bottom": border, "right": border});
    let patch =
        |patch: Value| json!({"type": "SET_TABLE_PROPERTIES", "table_path": t, "patch": patch});
    let (next_row, next_col) = ((row + 1).min(2), (col + 1).min(2));
    let mut out = vec![
        json!({"type": "DELETE_TABLE", "path": t}),
        json!({"type": "DELETE_ROW", "table_path": t, "row": row}),
        json!({"type": "DELETE_COLUMN", "table_path": t, "col": col}),
        json!({"type": "DELETE_TABLE_SELECTION", "axis": "Rows"}),
        json!({"type": "DELETE_TABLE_SELECTION", "axis": "Columns"}),
        json!({"type": "CONVERT_TABLE_TO_TEXT", "separator": {"kind": "TAB"}}),
        json!({"type": "SPLIT_TABLE"}),
        json!({"type": "MERGE_CELLS", "table_path": t, "from_row": row, "from_col": col,
               "to_row": row, "to_col": next_col}),
        json!({"type": "MERGE_CELLS", "table_path": t, "from_row": row, "from_col": col,
               "to_row": next_row, "to_col": col}),
        json!({"type": "SPLIT_CELL", "table_path": t, "row": row, "col": col}),
        json!({"type": "SPLIT_CELLS", "table_path": t, "from_row": row, "from_col": col,
               "to_row": row, "to_col": col, "columns": 2, "rows": 1}),
        json!({"type": "SPLIT_CELLS", "table_path": t, "from_row": row, "from_col": col,
               "to_row": next_row, "to_col": col, "columns": 1, "rows": 2}),
        json!({"type": "SET_CELL_SHADING", "table_path": t, "row": row, "col": col, "color": red()}),
        json!({"type": "SET_CELL_BORDERS", "table_path": t, "row": row, "col": col, "borders": borders}),
        json!({"type": "APPLY_TABLE_STYLE", "table_path": t, "style_id": "TableGrid"}),
        json!({"type": "DISTRIBUTE_TABLE", "table_path": t, "axis": "Rows", "from": row, "to": next_row}),
        json!({"type": "DISTRIBUTE_TABLE", "table_path": t, "axis": "Columns", "from": col, "to": next_col}),
        json!({"type": "AUTO_FIT_TABLE", "table_path": t, "mode": "Window"}),
        json!({"type": "MOVE_TABLE_LINE", "table_path": t, "line": {"kind": "BEHIND_COLUMN", "col": col},
               "by": 200, "measured": [2000, 2000, 2000]}),
        json!({"type": "MOVE_TABLE_LINE", "table_path": t, "line": {"kind": "UNDER_ROW", "row": row},
               "by": 200, "measured": [400]}),
        json!({"type": "SORT_TABLE", "table_path": t, "from": row, "to": next_row, "header": false,
               "keys": [{"column": col, "kind": "Text", "descending": true}]}),
        patch(json!({"alignment": "Center"})),
        patch(json!({"bidi_visual": true})),
        patch(json!({"indent_pt": 20.0})),
        patch(json!({"width": {"kind": "POINTS", "points": 200.0}})),
        patch(json!({"rows": {"from": row, "to": row, "header": true}})),
        patch(
            json!({"rows": {"from": row, "to": next_row, "height": {"kind": "AT_LEAST", "points": 40.0}}}),
        ),
        patch(
            json!({"columns": {"from": col, "to": col, "width": {"kind": "POINTS", "points": 50.0}}}),
        ),
        patch(
            json!({"cells": {"from_row": row, "to_row": row, "from_col": col, "to_col": next_col,
                               "vertical": "Center"}}),
        ),
        patch(
            json!({"cells": {"from_row": row, "to_row": next_row, "from_col": col, "to_col": col,
                               "vertical": "Bottom", "horizontal": "Center"}}),
        ),
    ];
    for side in ["Before", "After"] {
        out.push(json!({"type": "INSERT_ROW", "table_path": t, "row": row, "side": side}));
        out.push(json!({"type": "INSERT_COLUMN", "table_path": t, "col": col, "side": side}));
    }
    out
}

/// What a change of a picture at `at` can be.
fn on_picture(at: Place) -> Vec<Value> {
    let path = serde_json::to_value(at.path()).expect("a path");
    let framing = serde_json::to_value(bridge::PictureFraming {
        rotation: 5_400_000,
        ..Default::default()
    })
    .expect("a framing");
    let another_picture = json!({
        "bytes": format_pdf::test_images::png_rgba(2, 2, &[9; 16]),
        "mime": "image/png",
        "width": 2,
        "height": 2,
    });
    vec![
        json!({"type": "RESIZE_IMAGE", "path": path, "at": at.from, "width_emu": 99999, "height_emu": 99999}),
        json!({"type": "MOVE_IMAGE", "path": path, "at": at.from, "offset_h_emu": 9, "offset_v_emu": 9}),
        json!({"type": "SET_IMAGE_WRAP", "path": path, "at": at.from, "wrap": "square"}),
        json!({"type": "SET_IMAGE_FRAMING", "path": path, "at": at.from, "framing": framing}),
        json!({"type": "SET_IMAGE_ALT_TEXT", "path": path, "at": at.from, "text": "A picture"}),
        json!({"type": "REPLACE_PICTURE", "path": path, "at": at.from, "image": another_picture}),
        json!({"type": "SET_SHAPE_LOOK", "path": path, "at": at.from, "look": {"fill": {"kind": "none"}}}),
        json!({"type": "SET_CHART", "path": path, "at": at.from, "data": {"categories": [], "series": []}}),
    ]
}

/// Every command, with the selection it needs around `at`.
fn everything(at: Place) -> Vec<(Place, Value)> {
    let caret = at.caret();
    let mut out: Vec<(Place, Value)> = Vec::new();
    let mut with = |place: Place, cmds: Vec<Value>| {
        out.extend(cmds.into_iter().map(|c| (place, c)));
    };
    with(at, on_characters());
    with(at, on_paragraphs(at));
    with(caret, on_paragraphs(at));
    with(at, on_text(at));
    with(at, vec![dropped(FREE.pos(0), false)]);
    with(caret, on_text(at));
    with(at, put_in(at));
    with(caret, put_in(at));
    out
}

/// A command that is not tried here is a hole nobody sees.
#[test]
fn every_command_that_changes_something_is_tried() {
    let mut tried: BTreeSet<String> = BTreeSet::new();
    let mut add = |cmds: Vec<Value>| {
        tried.extend(cmds.iter().map(|c| command(c).kind().name().to_string()));
    };
    add(everything(FREE).into_iter().map(|(_, c)| c).collect());
    add(on_table(0, 0, 0));
    add(on_picture(FREE));
    /* Tried in tests of their own. */
    for own in [
        CommandKind::EndComposition,
        CommandKind::SetControlValue,
        CommandKind::SetFieldInstruction,
        CommandKind::RemoveLink,
        CommandKind::InsertTable,
        CommandKind::SetDropCap,
        CommandKind::SetEquationLayout,
    ] {
        tried.insert(own.name().to_string());
    }
    let missing: Vec<&str> = CommandKind::ALL
        .iter()
        .filter(|k| !matches!(k.meta().reach, Reach::Outside | Reach::Matches))
        .filter(|k| !matches!(k.meta().status, bridge::CommandStatus::Stub { .. }))
        .map(|k| k.name())
        .filter(|name| !tried.contains(*name))
        .collect();
    assert_eq!(missing, Vec::<&str>::new());
}

/// Inside a line, around paragraphs, around a row, a cell and a table: no
/// command changes what a control holds fixed.
#[test]
fn locked_content_is_changed_by_no_command() {
    let mut wrong = Vec::new();
    for (id, at) in FIXED {
        let mut e = form();
        let source = saved(&mut e);
        let step = e.undo.current_step();
        for (place, cmd) in everything(at) {
            select(&mut e, place);
            let evt = send(&mut e, &cmd);
            if !locked(&evt) || e.undo.current_step() != step {
                let to = place.to;
                wrong.push(format!("control {id} up to {to}: {cmd}: {}", brief(&evt)));
                e = form();
            }
        }
        assert_eq!(saved(&mut e), source, "control {id}");
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Nor does text from beside it come in with the mouse.
#[test]
fn no_text_is_dropped_into_locked_content() {
    let mut e = form();
    let source = saved(&mut e);
    for (id, at) in FIXED {
        for copy in [false, true] {
            select(&mut e, FREE);
            let evt = send(&mut e, &dropped(at.pos(at.to), copy));
            assert!(locked(&evt), "control {id}: {}", brief(&evt));
            assert_eq!(saved(&mut e), source, "control {id}");
        }
    }
}

/// The same commands beside the controls do what they do, and the controls stay
/// as they are.
#[test]
fn beside_the_controls_everything_works() {
    let mut e = form();
    let before = saved(&mut e);
    let mut wrong = Vec::new();
    for (place, cmd) in everything(FREE) {
        select(&mut e, place);
        let step = e.undo.current_step();
        let evt = send(&mut e, &cmd);
        if locked(&evt) {
            wrong.push(format!("up to {}: {cmd}: {}", place.to, brief(&evt)));
        }
        let after = saved(&mut e);
        for (id, _) in FIXED {
            assert_eq!(sdt_bytes(&after, id), sdt_bytes(&before, id), "{cmd}");
        }
        if e.undo.current_step() != step {
            apply(&mut e, Command::ExitHeaderFooter);
            apply(&mut e, Command::Undo);
        }
        assert_eq!(saved(&mut e), before, "{cmd} taken back");
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// An equation in locked content (#898) can be looked at, with the caret in it
/// or not; one beside it is changed.
#[test]
fn an_equation_in_locked_content_stays_as_it_is() {
    use format_docx::test_fixtures::formulas as omml;
    let x = omml::inline(&omml::run("x"));
    let body = format!(
        "<w:p><w:sdt><w:sdtPr><w:id w:val=\"7\"/><w:lock w:val=\"contentLocked\"/></w:sdtPr>\
         <w:sdtContent>{x}</w:sdtContent></w:sdt><w:r><w:t>ab</w:t></w:r>{x}</w:p>"
    );
    let mut e = opened(omml::docx_with_formulas(&body));
    let before = saved(&mut e);
    let len = OBJECT_LEN as u32;
    let changes = [
        json!({"type": "SET_EQUATION_LAYOUT", "display": true, "align": "Left"}),
        json!({"type": "INSERT_EQUATION", "linear": "y", "replace": true}),
        json!({"type": "INSERT_TEXT", "at": null, "text": "y"}),
        json!({"type": "DELETE_AT_CARET", "forward": false, "by_word": false}),
    ];
    let right = json!({"type": "MOVE_CARET", "direction": "Right", "extend": false});
    for (from, held) in [(0, true), (len + 2, false)] {
        for inside in [false, true] {
            for cmd in &changes {
                select(&mut e, at(0, None, from, from + len));
                if inside {
                    select(&mut e, at(0, None, from, from));
                    send(&mut e, &right);
                    assert!(e.equation_caret().is_some());
                }
                let step = e.undo.current_step();
                let evt = send(&mut e, cmd);
                assert_eq!(locked(&evt), held, "{cmd} {inside}: {}", brief(&evt));
                if e.undo.current_step() != step {
                    apply(&mut e, Command::Undo);
                }
                assert_eq!(saved(&mut e), before, "{cmd} {inside}");
            }
        }
    }
}

/// The paragraph around a control inside a line is not the control's.
#[test]
fn the_line_around_a_control_can_be_aligned_from_outside_it() {
    let mut e = form();
    let source = saved(&mut e);
    let before = sdt_bytes(&source, RUN);
    let mut wrong = Vec::new();
    /* The last one stands in front of the control's first word. */
    let caret = |offset| at(1, None, offset, offset);
    for place in [at(1, None, 0, 4), caret(2), at(1, None, 18, 20), caret(6)] {
        for cmd in on_paragraphs(place) {
            select(&mut e, place);
            let step = e.undo.current_step();
            let evt = send(&mut e, &cmd);
            /* Clearing (#905) and painting are about the word at the caret too. */
            let of_the_word = cmd["scope"] == "All" || cmd["type"] == "PASTE_FORMATTING";
            /* A style takes over the formatting of all text of its paragraph. */
            let of_the_line =
                ["NEW_STYLE", "UPDATE_STYLE"].contains(&cmd["type"].as_str().unwrap());
            if locked(&evt) != (of_the_line || place.from == 6 && of_the_word) {
                wrong.push(format!("{place:?}: {cmd}: {}", brief(&evt)));
            }
            assert_eq!(sdt_bytes(&saved(&mut e), RUN), before, "{cmd}");
            if e.undo.current_step() != step {
                apply(&mut e, Command::Undo);
            }
            assert_eq!(saved(&mut e), source, "{cmd} taken back");
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The control of [`table_commands_leave_the_lock`].
pub(super) const ID: u32 = 7;

/// The kind of a command of these lists.
pub(super) fn name_of(cmd: &Value) -> String {
    command(cmd).kind().name().to_string()
}

/// Every table command at every cell of the 3 x 3 table behind the first
/// paragraph of `body`, whose control [`ID`] stands around the `place`, under
/// each of the locks: refused with nothing changed, or done with the control
/// untouched, or done with the control gone as a whole, which its lock has to
/// allow. The names of the commands that were done.
pub(super) fn table_commands_leave_the_lock(place: &str, body: &str) -> BTreeSet<String> {
    /* A locked merged cell whose first row goes says in the next one how many
    rows it is over. */
    let content = |xml: String| match place {
        "cell" => xml.replace("<w:vMerge w:val=\"restart\"/>", ""),
        _ => xml,
    };
    let mut allowed = BTreeSet::new();
    for val in ["contentLocked", "sdtLocked", "sdtContentLocked"] {
        let mut e = open(body);
        lock(&mut e, ID, val);
        let before = saved(&mut e);
        let old = sdt_bytes(&before, ID).map(content);
        let all = (0..9).flat_map(|i| {
            let (row, col) = (i / 3, i % 3);
            let cmds = on_table(1, row, col).into_iter();
            cmds.map(move |cmd| (at(1, Some((row, col)), 0, 0), cmd))
        });
        for (cell, cmd) in all {
            select(&mut e, cell);
            let (step, seq) = (e.undo.current_step(), e.mutation_seq);
            let evt = send(&mut e, &cmd);
            let what = format!("{val} around the {place}: {cmd}: {}", brief(&evt));
            if matches!(evt, Event::Error { .. }) {
                assert_eq!(
                    (e.undo.current_step(), e.mutation_seq),
                    (step, seq),
                    "{what}"
                );
                continue;
            }
            let now = saved(&mut e);
            match sdt_bytes(&now, ID).map(content) {
                None => {
                    assert_eq!(val, "contentLocked", "went although locked: {what}");
                    /* Its text goes with it, unless all cells of the table do. */
                    let held = old.as_ref().is_some_and(|old| old.contains("fixed"));
                    let left = now.contains("fixed") && now.contains("<w:tbl>");
                    assert!(!(held && left), "the text lost its lock: {what}");
                }
                /* Its content is free, the control stays. */
                Some(_) if val == "sdtLocked" => {}
                new => assert_eq!(new, old, "{what}"),
            }
            allowed.insert(name_of(&cmd));
            if e.undo.current_step() != step {
                apply(&mut e, Command::Undo);
            }
        }
        assert_eq!(saved(&mut e), before, "{val} around the {place}");
    }
    allowed
}

#[test]
fn a_table_command_leaves_a_locked_control_alone_or_takes_it_whole() {
    let cells = |r: u32| [0, 1, 2].map(|c| tc(&p(&format!("cell {r}{c}")))).to_vec();
    let table = |place: &str| -> String {
        let mut rows = [0, 1, 2].map(cells);
        match place {
            "text" => {
                let run = sdt(ID, "<w:r><w:t>fixed</w:t></w:r>");
                rows[1][1] = tc(&format!("<w:p>{run}</w:p>"));
            }
            "paragraph" => rows[1][1] = tc(&(sdt(ID, &p("fixed")) + &p("free"))),
            "cell" => rows[1][1] = sdt(ID, &rows[1][1]),
            _ => {}
        }
        let mut rows = rows.map(|r| tr(&r)).to_vec();
        match place {
            "row" => rows[1] = sdt(ID, &rows[1]),
            "rows" => {
                let both = rows[1].clone() + &rows[2];
                rows.truncate(1);
                rows.push(sdt(ID, &both));
            }
            _ => {}
        }
        let table = tbl(3, &rows);
        p("above")
            + &if place == "table" {
                sdt(ID, &table)
            } else {
                table
            }
            + &p("below")
    };
    let all: BTreeSet<String> = on_table(1, 0, 0).iter().map(name_of).collect();
    for place in ["text", "paragraph", "cell", "row", "rows", "table"] {
        let done = table_commands_leave_the_lock(place, &table(place));
        /* Not a gate that refuses everything: beside the control each works. */
        let mut names = all.clone();
        match place {
            "text" => {}
            "paragraph" => {
                /* Its cell would become a part of a line, and cut the control. */
                names.remove("ConvertTableToText");
            }
            _ => continue,
        }
        assert_eq!(done, names, "around the {place}");
    }
}

/// Issue #1355 — a split is refused for what it changes only. Beside a locked
/// cell a merged one gets its own columns back; a new line through the locked
/// cell or a row more beside it is refused.
#[test]
fn a_split_leaves_a_locked_cell_beside_it_alone() {
    const ID: u32 = 7;
    let wide = tc(&p("wide")).replacen("</w:tcPr>", "<w:gridSpan w:val=\"2\"/></w:tcPr>", 1);
    let rows = [
        tr(&[wide, tc(&p("c"))]),
        tr(&[sdt(ID, &tc(&p("fixed"))), tc(&p("b")), tc(&p("c"))]),
    ];
    let mut e = open(&(tbl(3, &rows) + &p("below")));
    lock(&mut e, ID, "contentLocked");
    let before = saved(&mut e);
    let old = sdt_bytes(&before, ID);
    assert!(old.is_some());
    for (at, columns, rows, works) in [
        ((0, 0), 2, 1, true),
        ((0, 0), 1, 2, true),
        ((0, 0), 3, 1, false),
        ((0, 2), 2, 1, true),
        ((1, 1), 2, 1, true),
        ((1, 1), 1, 2, false),
        ((1, 0), 2, 1, false),
    ] {
        let cmd = json!({"type": "SPLIT_CELLS", "table_path": {"steps": [{"kind": "BLOCK", "idx": 0}]},
            "from_row": at.0, "from_col": at.1, "to_row": at.0, "to_col": at.1,
            "columns": columns, "rows": rows});
        let evt = send(&mut e, &cmd);
        if works {
            assert_eq!(refusal(&evt), None, "{cmd}: {}", brief(&evt));
            let now = saved(&mut e);
            assert_ne!(now, before, "{cmd}");
            assert_eq!(sdt_bytes(&now, ID), old, "{cmd}");
            apply(&mut e, Command::Undo);
        } else {
            assert_eq!(
                refusal(&evt),
                Some(ErrorKind::ControlContentLocked),
                "{cmd}: {}",
                brief(&evt)
            );
        }
        assert_eq!(saved(&mut e), before, "{cmd}");
    }
}

/// Tab in the last cell adds a row, the last one like it.
#[test]
fn tab_adds_no_row_to_a_locked_table() {
    let mut e = form();
    let source = saved(&mut e);
    select(&mut e, at(7, Some((1, 2)), 2, 2));
    let tab = json!({"type": "TAB_KEY", "shift": false});
    let evt = send(&mut e, &tab);
    assert_eq!(refusal(&evt), Some(ErrorKind::ControlContentLocked));
    assert_eq!(saved(&mut e), source);
    /* Between its cells it moves. */
    select(&mut e, at(7, Some((0, 0)), 2, 2));
    assert!(matches!(send(&mut e, &tab), Event::SelectionChanged { .. }));
    /* The other table has a free last row. */
    select(&mut e, at(5, Some((2, 2)), 2, 2));
    let evt = send(&mut e, &tab);
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    let after = saved(&mut e);
    assert_eq!(
        after.matches("<w:tr>").count(),
        source.matches("<w:tr>").count() + 1
    );
    for (id, _) in FIXED {
        assert_eq!(sdt_bytes(&after, id), sdt_bytes(&source, id), "{id}");
    }
}

/// Backspace that deletes nothing still changes the paragraph: it leaves the
/// list, or loses its indent.
#[test]
fn backspace_takes_no_locked_paragraph_out_of_its_list() {
    for (id, place) in FIXED {
        if id == RUN {
            continue;
        }
        let mut e = form();
        let source = saved(&mut e);
        select(
            &mut e,
            Place {
                from: 0,
                to: 0,
                ..place
            },
        );
        let evt = send(
            &mut e,
            &json!({"type": "DELETE_AT_CARET", "forward": false, "by_word": false}),
        );
        assert!(locked(&evt), "{id}: {evt:?}");
        assert_eq!(saved(&mut e), source, "{id}");
    }
}

/// Select All reaches the locked text among everything else.
#[test]
fn formatting_the_whole_document_stops_at_a_lock() {
    let mut e = form();
    let source = saved(&mut e);
    apply(&mut e, Command::SelectAll);
    for cmd in on_characters().into_iter().chain([
        json!({"type": "SET_PARAGRAPH_ALIGN", "align": "Center"}),
        json!({"type": "FORMAT_SELECTION", "op": "AlignCenter"}),
        json!({"type": "TOGGLE_LIST", "kind": "Bullet"}),
    ]) {
        let evt = send(&mut e, &cmd);
        assert_eq!(
            refusal(&evt),
            Some(ErrorKind::ControlContentLocked),
            "{cmd} answered {evt:?}"
        );
    }
    assert_eq!(saved(&mut e), source);
}

/// A picture in locked content keeps its size, place, wrap, look and words.
#[test]
fn a_picture_in_locked_content_is_not_changed() {
    for (id, at) in FIXED {
        let mut e = open(&body());
        for place in [FREE, at] {
            select(&mut e, place.caret());
            let evt = send(&mut e, &picture());
            assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
        }
        lock(&mut e, id, "contentLocked");
        let source = saved(&mut e);
        for cmd in on_picture(at) {
            let evt = send(&mut e, &cmd);
            assert_eq!(
                refusal(&evt),
                Some(ErrorKind::ControlContentLocked),
                "{id}: {cmd} answered {evt:?}"
            );
        }
        assert_eq!(saved(&mut e), source, "{id}");
        for cmd in on_picture(FREE) {
            let evt = send(&mut e, &cmd);
            assert!(!locked(&evt), "{id}: {cmd} answered {evt:?}");
        }
        let after = saved(&mut e);
        assert_ne!(after, source, "{id}");
        /* The number of its file aside: it moves up when that of a picture in
        front of it goes. */
        let kept = |xml: &str| {
            let control = sdt_bytes(xml, id).expect("the control");
            let (before, file) = control.split_once("r:embed=\"").expect("the picture");
            let (_, behind) = file.split_once('"').expect("its file");
            format!("{before}{behind}")
        };
        assert_eq!(kept(&after), kept(&source), "{id}");
    }
}

/// The text of a box that stands in locked content belongs to it.
#[test]
fn a_text_box_in_locked_content_is_locked_with_it() {
    let mut e = open(&body());
    let at = FIXED[1].1;
    select(&mut e, at.caret());
    let evt = send(
        &mut e,
        &json!({"type": "INSERT_TEXT_BOX", "width_emu": 1828800, "height_emu": 914400}),
    );
    let Event::SelectionChanged {
        editing_story: Some(_),
        ..
    } = evt
    else {
        panic!("the caret is not in the box: {evt:?}");
    };
    send(
        &mut e,
        &json!({"type": "INSERT_TEXT", "at": null, "text": "in the box"}),
    );
    lock(&mut e, BLOCK, "contentLocked");
    let source = saved(&mut e);
    for cmd in [
        json!({"type": "INSERT_TEXT", "at": null, "text": "x"}),
        json!({"type": "DELETE_AT_CARET", "forward": false, "by_word": false}),
        json!({"type": "SET_PARAGRAPH_ALIGN", "align": "Center"}),
        json!({"type": "INSERT_TABLE_AT_CARET", "rows": 1, "cols": 1}),
        json!({"type": "INSERT_FIELD", "kind": "Page"}),
    ] {
        let evt = send(&mut e, &cmd);
        assert_eq!(
            refusal(&evt),
            Some(ErrorKind::ControlContentLocked),
            "{cmd} answered {evt:?}"
        );
    }
    assert_eq!(saved(&mut e), source);
}

/// A control in locked content is locked with it, whatever its own lock says:
/// its value stays, and the page is told so.
#[test]
fn a_control_inside_locked_content_keeps_its_value() {
    let boxes = "<w:sdt><w:sdtPr><w:id w:val=\"8\"/>\
        <w14:checkbox xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\">\
        <w14:checked w14:val=\"0\"/></w14:checkbox></w:sdtPr>\
        <w:sdtContent><w:r><w:t>\u{2610}</w:t></w:r></w:sdtContent></w:sdt>";
    let line = format!("<w:p><w:r><w:t xml:space=\"preserve\">Box </w:t></w:r>{boxes}</w:p>");
    let mut e = open(&(p("above") + &sdt(9, &line) + &p("below")));
    let place = at(1, None, 5, 5);
    let tick = json!({"type": "SET_CONTROL_VALUE", "at": place.pos(5),
                      "value": {"type": "CHECK", "checked": true}});
    let state = |e: &mut Engine| {
        select(e, at(0, None, 0, 0));
        let evt = apply(
            e,
            Command::SetSelection {
                range: place.range(),
                caret: place.pos(5),
            },
        );
        let Event::SelectionChanged {
            control: Some(c), ..
        } = evt
        else {
            panic!("no control in {evt:?}");
        };
        (c.content_locked, c.table_locked)
    };
    assert_eq!(state(&mut e), (false, false));
    lock(&mut e, 9, "contentLocked");
    assert_eq!(state(&mut e), (true, false));
    let source = saved(&mut e);
    let evt = send(&mut e, &tick);
    assert_eq!(
        refusal(&evt),
        Some(ErrorKind::ControlContentLocked),
        "{evt:?}"
    );
    assert_eq!(saved(&mut e), source);
    /* Free again, it is ticked. */
    apply(&mut e, Command::Undo);
    let evt = send(&mut e, &tick);
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
}

/// The page is told whether the table around the caret is locked too.
#[test]
fn the_state_says_whether_the_table_is_locked() {
    let mut e = form();
    let mut state = |place: Place| {
        let evt = apply(
            &mut e,
            Command::SetSelection {
                range: place.caret().range(),
                caret: place.pos(place.from),
            },
        );
        let Event::SelectionChanged {
            control: Some(c), ..
        } = evt
        else {
            panic!("no control at {place:?}: {evt:?}");
        };
        (c.content_locked, c.table_locked)
    };
    for (id, place) in FIXED {
        assert_eq!(state(place), (true, id == TABLE), "{id}");
    }
}

/// A link in locked content is neither changed nor taken off.
#[test]
fn a_link_in_locked_content_stays() {
    let mut e = open(&body());
    let place = FIXED[1].1;
    select(&mut e, place);
    let link = json!({"type": "SET_LINK", "target": {"type": "URL", "url": "https://example.com"}, "text": null});
    let evt = send(&mut e, &link);
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    lock(&mut e, BLOCK, "contentLocked");
    let source = saved(&mut e);
    for cmd in [json!({"type": "REMOVE_LINK"}), link] {
        select(&mut e, place.caret());
        let evt = send(&mut e, &cmd);
        assert_eq!(
            refusal(&evt),
            Some(ErrorKind::ControlContentLocked),
            "{cmd} answered {evt:?}"
        );
    }
    assert_eq!(saved(&mut e), source);
}

/// A drop cap takes the first letter of a paragraph into one of its own.
#[test]
fn a_drop_cap_takes_no_locked_letter() {
    let first = sdt(8, "<w:r><w:t>Letter</w:t></w:r>");
    let line = format!("<w:p>{first}<w:r><w:t> and more of it</w:t></w:r></w:p>");
    let mut e = open(&(body() + &line));
    for id in [RUN, BLOCK, 8] {
        lock(&mut e, id, "contentLocked");
    }
    let source = saved(&mut e);
    let cap = json!({"type": "SET_DROP_CAP", "drop_cap": {
        "kind": "Dropped", "lines": 3, "distance_pt": 0.0, "font_family": null}});
    for place in [FIXED[0].1, FIXED[1].1] {
        select(&mut e, place);
        let evt = send(&mut e, &cap);
        assert!(locked(&evt), "{place:?}: {evt:?}");
    }
    /* A letter in a control is no letter for a drop cap, locked or not. */
    for place in [at(9, None, 2, 2), at(9, None, 12, 12)] {
        select(&mut e, place);
        let evt = send(&mut e, &cap);
        assert!(matches!(evt, Event::Error { .. }), "{place:?}: {evt:?}");
    }
    assert_eq!(saved(&mut e), source);
    /* A free letter goes, the control behind it stays. */
    select(&mut e, at(1, None, 1, 1));
    let evt = send(&mut e, &cap);
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    let after = saved(&mut e);
    assert_ne!(after, source);
    assert_eq!(sdt_bytes(&after, RUN), sdt_bytes(&source, RUN));
}

/// Insert Table with the caret in a control puts the table into it, before its
/// first line and behind its last one too, and Reject All takes it out again.
#[test]
fn a_table_put_in_at_the_edge_of_a_control_stays_in_it() {
    let plain = sdt(9, &p("plain")).replace("</w:sdtPr>", "<w:text/></w:sdtPr>");
    let both = sdt(8, &(p("one") + &p("two")));
    let cells = tbl(1, &[tr(&[tc(&(both.clone() + &p("under it")))])]);
    let body =
        p("above") + &both.replace("\"8\"", "\"7\"") + &p("below") + &cells + &plain + &p("end");
    /* The control, the caret, and the blocks of the control afterwards. */
    let cell = |block: u32, offset: u32| BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 4 },
                BridgePathStep::Cell { row: 0, col: 0 },
                BridgePathStep::Block { idx: block },
            ],
        },
        offset,
    };
    let top = |block: u32, offset: u32| at(block, None, offset, offset).pos(offset);
    let content = |xml: &str, id: u32| {
        let sdt = sdt_bytes(xml, id).expect("the control");
        let mut found: Vec<(usize, &str)> = ["one", "two", "plain", "<w:tbl>"]
            .into_iter()
            .filter_map(|what| Some((sdt.find(what)?, what)))
            .collect();
        found.sort_unstable();
        found.into_iter().map(|(_, what)| what).collect::<Vec<_>>()
    };
    for (id, caret, expected) in [
        (7, top(1, 0), ["<w:tbl>", "one", "two"].as_slice()),
        (7, top(1, 3), &["one", "<w:tbl>", "two"]),
        (7, top(2, 0), &["one", "<w:tbl>", "two"]),
        (7, top(2, 3), &["one", "two", "<w:tbl>"]),
        (8, cell(0, 0), &["<w:tbl>", "one", "two"]),
        (8, cell(1, 3), &["one", "two", "<w:tbl>"]),
        /* Text alone can be in this one: the table goes beside it. */
        (9, top(5, 0), &["plain"]),
        (9, top(5, 5), &["plain"]),
    ] {
        for review in [false, true] {
            let mut e = open(&body);
            let before = saved(&mut e);
            apply(&mut e, Command::ToggleTrackChanges { enabled: review });
            let range = BridgeLogicalRange {
                start: caret.clone(),
                end: caret.clone(),
            };
            apply(
                &mut e,
                Command::SetSelection {
                    range,
                    caret: caret.clone(),
                },
            );
            let evt = send(
                &mut e,
                &json!({"type": "INSERT_TABLE_AT_CARET", "rows": 1, "cols": 1}),
            );
            assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
            let xml = saved(&mut e);
            let what = format!("control {id}, caret {caret:?}, review {review}");
            assert_eq!(content(&xml, id), expected, "{what}: {xml}");
            assert_eq!(
                xml.matches("<w:tbl>").count(),
                before.matches("<w:tbl>").count() + 1,
                "{what}"
            );
            if review {
                let rejected = e.undo.current().resolve_all_revisions(false);
                e.undo.push(rejected);
                assert_eq!(saved(&mut e), before, "{what}: rejected");
            }
        }
    }
}

/// Insert Table at a place between two blocks: between two of a locked control
/// it is refused, in front of the control and behind it it is not.
#[test]
fn a_table_put_between_two_locked_paragraphs_is_refused() {
    let body = p("above") + &sdt(BLOCK, &(p("one") + &p("two"))) + &p("below");
    for (idx, stays) in [(0, false), (1, false), (2, true), (3, false), (4, false)] {
        let mut e = open(&body);
        lock(&mut e, BLOCK, "contentLocked");
        let before = saved(&mut e);
        /* Where the caret is does not count. */
        select(&mut e, at(if stays { 0 } else { 1 }, None, 1, 1));
        let evt = send(
            &mut e,
            &json!({"type": "INSERT_TABLE", "rows": 1, "cols": 1,
                    "at": {"steps": [{"kind": "BLOCK", "idx": idx}]}}),
        );
        assert_eq!(locked(&evt), stays, "{idx}: {}", brief(&evt));
        let after = saved(&mut e);
        assert_eq!(after == before, stays, "{idx}");
        assert_eq!(sdt_bytes(&after, BLOCK), sdt_bytes(&before, BLOCK), "{idx}");
    }
}

/// What an input method composed in locked content is not put there, and the
/// answer says why.
#[test]
fn a_composition_in_locked_content_ends_with_nothing() {
    for (id, place) in FIXED {
        let mut e = form();
        let before = saved(&mut e);
        let caret = place.caret();
        select(&mut e, caret);
        let at = serde_json::to_value(caret.pos(caret.from)).unwrap();
        for cmd in [
            json!({"type": "BEGIN_COMPOSITION", "at": at}),
            json!({"type": "UPDATE_COMPOSITION", "text": "\u{645}"}),
        ] {
            send(&mut e, &cmd);
        }
        let evt = send(&mut e, &json!({"type": "END_COMPOSITION", "commit": true}));
        assert!(locked(&evt), "control {id}: {}", brief(&evt));
        assert!(e.composition.is_none(), "control {id}");
        assert_eq!(saved(&mut e), before, "control {id}");
    }
}

/// The code of a field in locked content stays as it is.
#[test]
fn a_field_in_locked_content_keeps_its_code() {
    let field = r#"<w:p><w:r><w:t>Page </w:t></w:r><w:fldSimple w:instr=" PAGE "><w:r><w:t>1</w:t></w:r></w:fldSimple></w:p>"#;
    let set = |at: u32| {
        json!({"type": "SET_FIELD_INSTRUCTION", "instruction": "NUMPAGES",
               "at": {"path": {"steps": [{"kind": "BLOCK", "idx": at}]}, "offset": 5}})
    };
    let mut e = open(&(sdt(BLOCK, field) + field));
    lock(&mut e, BLOCK, "contentLocked");
    let before = saved(&mut e);
    let evt = send(&mut e, &set(0));
    assert!(locked(&evt), "{}", brief(&evt));
    assert_eq!(saved(&mut e), before);
    let evt = send(&mut e, &set(1));
    assert!(!matches!(evt, Event::Error { .. }), "{}", brief(&evt));
    let after = saved(&mut e);
    assert_eq!(sdt_bytes(&after, BLOCK), sdt_bytes(&before, BLOCK));
    assert!(after.contains("NUMPAGES"), "{after}");
}
