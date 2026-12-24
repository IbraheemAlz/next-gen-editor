//! Issue #964 — a command that names no place acts at the engine's own caret
//! or selection: right behind a click, over selected text, and again when the
//! event log is replayed without layout.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::{
    BridgeBorderStroke, BridgeBorderStyle, BridgeDropCap, BridgePageMargins, DropCapKind,
    FieldKind, ImageBlob, LineNumberingPatch, ListKind, ListNumbering, PageBorderPages,
    PageBordersPatch, PageOrientation, PageSetupScope, TocSwitches,
};

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

/// Two sections (the first ends with "Beta one", the second opens with an
/// empty paragraph), a numbered list, a paragraph that starts with a field.
fn document() -> DocumentTree {
    let blocks = [
        "Alpha one",
        "Beta one",
        "Gamma one",
        "Epsilon one",
        "item a",
        "item b",
        " Delta one",
        "Omega one",
    ];
    let mut doc = DocumentTree::from_paragraphs(blocks.map(str::to_owned));
    let at = |b: u32, o: u32| engine::LogicalPos::new(EngineBlockPath::top(b), o);
    doc = doc.toggle_list_on_range(
        at(4, 0),
        at(5, 6),
        engine::numbering::ListSynthesisKind::Number,
    );
    doc = doc.insert_field_at(at(6, 0), "AUTHOR", "You");
    doc.insert_section_break_at(at(1, 8), engine::SectionType::Continuous)
}

/// The block each command is aimed at: another one than the caret's, where
/// the command has something to change.
const TEXT: u32 = 3;
const ITEM: u32 = 6;
const FIELD: u32 = 7;

type Build = Box<dyn Fn(Option<BridgeLogicalPos>, Option<BridgeLogicalRange>) -> Command>;

fn picture() -> ImageBlob {
    ImageBlob {
        bytes: vec![1, 2, 3, 4],
        mime: "image/png".into(),
        width: 8,
        height: 8,
    }
}

fn under_line() -> BridgeCellBorders {
    BridgeCellBorders {
        bottom: Some(BridgeBorderStroke {
            style: BridgeBorderStyle::Single,
            size_eighth_pt: 8,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn tab_stop() -> bridge::BridgeTabStop {
    bridge::BridgeTabStop {
        position_pt: 90.0,
        kind: bridge::BridgeTabKind::Left,
        leader: None,
    }
}

/// Every command whose place is optional.
fn commands() -> Vec<(u32, Build)> {
    let mut out: Vec<(u32, Build)> = Vec::new();
    macro_rules! at {
        ($block:expr, $name:ident { $($field:ident: $value:expr),* }) => {
            out.push(($block, Box::new(|at, _| Command::$name { at, $($field: $value),* })));
        };
    }
    macro_rules! over {
        ($block:expr, $name:ident { $($field:ident: $value:expr),* }) => {
            out.push(($block, Box::new(|_, range| Command::$name { range, $($field: $value),* })));
        };
    }
    let margins = BridgePageMargins {
        top_pt: Some(40.0),
        right_pt: Some(40.0),
        bottom_pt: Some(40.0),
        left_pt: Some(40.0),
    };
    at!(
        TEXT,
        InsertImage {
            image: picture(),
            fit: bridge::ImageFit::Original,
            more: Vec::new(),
            pasted: false
        }
    );
    at!(TEXT, InsertPageBreak {});
    at!(
        TEXT,
        InsertSectionBreak {
            kind: bridge::SectionBreakKind::NextPage
        }
    );
    at!(
        TEXT,
        InsertField {
            kind: FieldKind::Author
        }
    );
    at!(TEXT, InsertFootnote {});
    at!(TEXT, InsertEndnote {});
    at!(
        TEXT,
        InsertTextBox {
            width_emu: 914_400,
            height_emu: 914_400
        }
    );
    at!(
        TEXT,
        InsertToc {
            switches: TocSwitches::default()
        }
    );
    at!(
        FIELD,
        SetFieldInstruction {
            instruction: "TITLE".into()
        }
    );
    at!(
        TEXT,
        SetColumns {
            count: 2,
            gutter_pt: 36.0,
            cols: Vec::new(),
            separator: None
        }
    );
    at!(
        TEXT,
        SetPageMargins {
            top_pt: 40.0,
            right_pt: 40.0,
            bottom_pt: 40.0,
            left_pt: 40.0
        }
    );
    at!(
        TEXT,
        SetPageOrientation {
            orientation: PageOrientation::Landscape
        }
    );
    at!(
        TEXT,
        SetSectionDirection {
            direction: Direction::Rtl
        }
    );
    out.push((
        TEXT,
        Box::new(move |at, _| Command::SetPageSetup {
            at,
            apply_to: PageSetupScope::Selection,
            paper: None,
            orientation: None,
            direction: None,
            margins: Some(margins),
            mirror_margins: None,
            vertical_alignment: None,
        }),
    ));
    at!(
        TEXT,
        SetPageBorders {
            borders: PageBordersPatch {
                size_eighth_pt: Some(8),
                ..Default::default()
            },
            pages: PageBorderPages::ThisSection
        }
    );
    at!(
        TEXT,
        SetLineNumbering {
            numbering: Some(LineNumberingPatch::default())
        }
    );
    at!(
        TEXT,
        SetDropCap {
            drop_cap: BridgeDropCap {
                kind: DropCapKind::Dropped,
                lines: 3,
                ..Default::default()
            },
            measured: None
        }
    );
    at!(ITEM, ShiftListIndent { delta: 1 });
    at!(
        ITEM,
        SetListNumbering {
            mode: ListNumbering::Restart
        }
    );
    over!(
        TEXT,
        SetParagraphAlign {
            align: BridgeAlignment::Center
        }
    );
    over!(
        TEXT,
        SetParagraphDirection {
            direction: Direction::Rtl
        }
    );
    over!(
        TEXT,
        SetParagraphBorders {
            borders: under_line(),
            edges: None
        }
    );
    over!(TEXT, SuppressLineNumbers { suppress: true });
    over!(
        TEXT,
        ToggleList {
            kind: ListKind::Bullet
        }
    );
    over!(ITEM, ChangeListLevel { delta: 1 });
    over!(
        TEXT,
        SetParagraphIndent {
            start_pt: Some(36.0),
            end_pt: Some(0.0),
            first_line_pt: Some(0.0)
        }
    );
    over!(TEXT, SetLineSpacing { multiplier: 2.0 });
    over!(
        TEXT,
        SetParagraphSpacing {
            before_pt: Some(12.0),
            after_pt: None
        }
    );
    over!(
        TEXT,
        SetParagraphShading {
            color: Some(Color {
                r: 1,
                g: 2,
                b: 3,
                a: 255
            })
        }
    );
    over!(
        TEXT,
        SetTabStops {
            stops: vec![tab_stop()]
        }
    );
    over!(
        TEXT,
        InsertComment {
            text: "why".into(),
            author: "Reader".into()
        }
    );
    over!(
        TEXT,
        ApplyStyle {
            style_id: Some("Heading1".into())
        }
    );
    out
}

fn collapsed(at: &BridgeLogicalPos) -> BridgeLogicalRange {
    BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    }
}

fn select(start: (u32, u32), caret: (u32, u32)) -> Command {
    let (a, b) = (bpos_top(start.0, start.1), bpos_top(caret.0, caret.1));
    let (start, end) = ordered(a, b.clone());
    Command::SetSelection {
        range: BridgeLogicalRange { start, end },
        caret: b,
    }
}

type Ends = Option<(BridgeLogicalPos, BridgeLogicalPos)>;

/// What a command leaves: the file it would save, the selection, the story.
fn state(e: &Engine) -> (Vec<u8>, Ends, Option<engine::StoryRef>) {
    let ends = |s: &SelectionState| (s.anchor.clone(), s.caret.clone());
    (
        format_docx::save_docx(e.undo.current()).expect("a package"),
        e.selection.as_ref().map(ends),
        e.active_story.part(),
    )
}

/// A click on the first letter of `block` (page 0 of a one-page document).
fn click(e: &mut Engine, block: u32) -> Command {
    let geom = e.document_geometry().expect("layout");
    let path = BridgeBlockPath::top(block);
    let line = geom.iter().find(|l| l.path == path).expect("a line");
    Command::PlaceCaretAtPoint {
        page: 0,
        at: BridgePoint {
            x: line.slots[0].x,
            y: line.y_top + line.height / 2.0,
        },
    }
}

/// Run `steps` on `document()`, and the same from the event log alone.
fn session(steps: &[Command]) -> Engine {
    let mut live = engine_with(document());
    let snapshot = live.snapshot_bytes().expect("snapshot");
    let mut log_tail = Vec::new();
    for cmd in steps {
        ok(&mut live, cmd.clone());
        log_tail.push(live.journal_entry_for(cmd, true));
    }
    let mut back = engine_with(DocumentTree::from_text("stale"));
    let recover = Command::Recover {
        snapshot,
        log_tail,
        renderer_downgrade: None,
        package: None,
    };
    let evt = ok(&mut back, recover);
    assert!(state(&back) == state(&live), "{steps:?}: {evt:?}");
    live
}

/// The issue: a click, then the button. The command says no place and lands
/// where the click put the caret, not where the caret was.
#[test]
fn a_command_without_a_place_acts_where_the_click_put_the_caret() {
    let mut e = engine_with(document());
    let start = format_docx::save_docx(e.undo.current()).expect("a package");
    for (block, build) in commands() {
        let clicked = click(&mut e, block);
        let caret = bpos_top(block, 0);
        let elsewhere = select((0, 2), (0, 2));
        let mut range = collapsed(&caret);
        if matches!(build(None, None), Command::InsertComment { .. }) {
            /* On the word the caret touches: "Gamma" (issue #1229). */
            range.end.offset = 5;
        }
        let given = build(Some(caret), Some(range));
        let named = session(&[elsewhere.clone(), clicked.clone(), given.clone()]);
        let live = session(&[elsewhere, clicked, build(None, None)]);
        assert!(state(&live) == state(&named), "{given:?}");
        assert!(state(&live).0 != start, "{given:?} changed nothing");
    }
}

/// Over selected text: formatting reaches all of it, an insert goes behind
/// it, a section break in front, a drop cap into the caret's paragraph.
#[test]
fn a_command_without_a_place_acts_on_the_selection() {
    let at = |b: u32, o: u32| bpos_top(b, o);
    for backwards in [false, true] {
        let (from, to) = ((3, 2), (4, 3));
        let over = if backwards {
            select(to, from)
        } else {
            select(from, to)
        };
        for (_, build) in commands() {
            let range = BridgeLogicalRange {
                start: at(3, 2),
                end: at(4, 3),
            };
            let front = match build(None, None) {
                Command::InsertSectionBreak { .. } => true,
                Command::SetDropCap { .. } => backwards,
                _ => false,
            };
            let place = if front { at(3, 2) } else { at(4, 3) };
            let given = build(Some(place), Some(range));
            if matches!(given, Command::SetFieldInstruction { .. }) {
                continue;
            }
            let named = session(&[over.clone(), given.clone()]);
            let live = session(&[over.clone(), build(None, None)]);
            assert!(state(&live) == state(&named), "{backwards} {given:?}");
        }
    }
}

/// What one paragraph has is that of the paragraph the toolbar shows: a
/// selection that only ends at the start of the next one (issue #901).
#[test]
fn one_paragraph_commands_act_on_the_paragraph_shown() {
    for (block, build) in commands() {
        let one = matches!(
            build(None, None),
            Command::SetDropCap { .. }
                | Command::ShiftListIndent { .. }
                | Command::SetListNumbering { .. }
        );
        if !one {
            continue;
        }
        let line = select((block, 0), (block + 1, 0));
        let named = session(&[line.clone(), build(Some(bpos_top(block, 0)), None)]);
        let live = session(&[line, build(None, None)]);
        assert!(state(&live) == state(&named), "{:?}", build(None, None));
    }
}

/// Page setup changes every section the selection touches (issue #998),
/// whichever end the caret is; a caret's own section alone.
#[test]
fn page_setup_changes_the_sections_that_are_selected() {
    let landscape = Command::SetPageOrientation {
        at: None,
        orientation: PageOrientation::Landscape,
    };
    for (selected, first_turns) in [
        (select((0, 1), (4, 2)), true),
        (select((4, 2), (0, 1)), true),
        (select((4, 2), (4, 2)), false),
    ] {
        let mut e = session(&[selected, landscape.clone()]);
        let evt = ok(&mut e, select((0, 1), (0, 1)));
        let Event::SelectionChanged {
            section_geometry: Some(first),
            ..
        } = evt
        else {
            panic!("{evt:?}");
        };
        let turned = first.orientation == PageOrientation::Landscape;
        assert_eq!(turned, first_turns);
    }
}

/// Without a selection there is no place: a typed refusal that changes
/// nothing.
#[test]
fn without_a_selection_nothing_happens() {
    for (_, build) in commands() {
        let mut e = engine_with(document());
        e.selection = None;
        let before = state(&e);
        let evt = apply(&mut e, build(None, None));
        let Event::Error { kind, command, .. } = &evt else {
            panic!("{evt:?}");
        };
        assert_eq!(*kind, Some(bridge::ErrorKind::NoSelection), "{evt:?}");
        assert!(command.is_some(), "{evt:?}");
        assert!(state(&e) == before && !e.undo.can_undo(), "{evt:?}");
    }
}
