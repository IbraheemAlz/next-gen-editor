//! Issue #1083 — the form of a Word 97-2003 `.doc` in the editor: its fields
//! are filled in, the text around them is protected, and the saved `.docx` is
//! the same form.

use super::*;
use format_doc::test_builder::forms::{First, data, field, plain};
use format_doc::test_builder::{DocSpec, Para, build};

const BOX: usize = 0;
const LIST: usize = 1;
const NAME: usize = 2;
const AROUND: usize = 3;

/// Behind "Agree: " and "Region: ".
const BOX_AT: usize = 7;
const LIST_AT: usize = 8;

fn old_form() -> Vec<u8> {
    let texts = [""; 3];
    let tick = data(1, [0, 0], "Agree", First::State(0), texts, &[]);
    let list = ["North", "South"];
    let list = data(2, [0, 0], "Region", First::State(0), texts, &list);
    let name = data(0, [10, 0], "Name", First::Text(""), texts, &[]);
    let line = |label: &str, code: &str, at: usize, result: &str| {
        let mut runs = vec![plain(label)];
        runs.extend(field(code, at, result));
        Para::new(runs, Vec::new())
    };
    let mut spec = DocSpec::new(vec![
        line("Agree: ", "FORMCHECKBOX", 0, ""),
        line("Region: ", "FORMDROPDOWN", tick.len(), ""),
        line("Name: ", "FORMTEXT", tick.len() + list.len(), "nobody"),
        Para::plain("Around it"),
    ]);
    spec.data = [tick, list, name].concat();
    /* `fProtEnabled`: only the fields of the form can be filled in. */
    spec.dop = vec![0; 84];
    spec.dop[4..8].copy_from_slice(&(1u32 << 25).to_le_bytes());
    build(&spec)
}

/// What the arrow key steps onto from `at`.
fn field_at(e: &mut Engine, line: usize, at: usize) -> Kind {
    place(e, line, at);
    let right = Command::MoveCaret {
        direction: MoveDirection::Right,
        extend: false,
    };
    control(&apply(e, right)).kind
}

#[test]
fn the_form_of_an_old_doc_is_filled_in_and_saved() {
    let mut e = open_docx(old_form());
    let checked = Some(true);
    set(&mut e, BOX, BOX_AT, ControlValue::Check { checked });
    set(&mut e, LIST, LIST_AT, ControlValue::Item { index: 1 });
    apply(&mut e, Command::TabKey { shift: false });
    type_text(&mut e, "Ann");
    assert_eq!(text(&e, NAME), "Name: Ann");

    let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
        panic!("it saves");
    };
    for mut e in [e, open_docx(bytes)] {
        let tick = field_at(&mut e, BOX, BOX_AT);
        assert_eq!(tick, Kind::CheckBox { checked: true });
        match field_at(&mut e, LIST, LIST_AT) {
            Kind::DropDownList { items, selected } => {
                assert_eq!((items.len(), selected), (2, Some(1)));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(text(&e, NAME), "Name: Ann");
        place(&mut e, AROUND, 3);
        let typed = type_text(&mut e, "x");
        assert_eq!(refusal(&typed), Some(ErrorKind::Protected));
        assert_eq!(text(&e, AROUND), "Around it");
    }
}
