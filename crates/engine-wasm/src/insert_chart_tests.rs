//! Issue #947 - Insert > Chart: a new chart goes in wherever a picture does,
//! in one undo step, recorded in review mode, and is from then on a chart like
//! one a file brought: its numbers are changed, saved, copied and replayed.

use super::picture_command_tests::send;
use super::picture_wrap_tests::saved;
use super::review_record_tests as review;
use super::story_tab_tests::engine_with;
use super::text_box_object_tests::{
    at, boxed, content, depth, objects, ok, opened, para, select, with_box,
};
use super::*;
use bridge::{
    ChartData, ChartKind, ChartLegendPlace, ChartSeriesData, ErrorKind, HeaderFooterArea as Area,
    ImageRect,
};

/// Word's own size of a new chart.
const SIZE: (i64, i64) = (5_486_400, 3_200_400);

const KINDS: [ChartKind; 6] = [
    ChartKind::Column,
    ChartKind::Bar,
    ChartKind::Line,
    ChartKind::Area,
    ChartKind::Pie,
    ChartKind::Doughnut,
];

fn series(name: &str, values: [f64; 2]) -> ChartSeriesData {
    ChartSeriesData {
        name: name.into(),
        values: values.map(Some).to_vec(),
        source: None,
    }
}

fn data(kind: ChartKind) -> ChartData {
    ChartData {
        kind: Some(kind),
        title: Some("Sales & more".into()),
        legend: Some(ChartLegendPlace::Bottom),
        labels: false,
        categories: vec!["North".into(), "\u{627}\u{644}\u{634}\u{631}\u{642}".into()],
        series: vec![series("Goal", [4.3, 2.5]), series("Done", [2.4, -4.4])],
    }
}

fn insert(kind: ChartKind) -> Command {
    Command::InsertChart { data: data(kind) }
}

fn cell() -> EngineBlockPath {
    use engine::PathStep as S;
    EngineBlockPath {
        steps: vec![S::Block(1), S::Cell { row: 0, col: 1 }, S::Block(0)],
    }
}

/// "some text", a table of two columns, a text box in the last paragraph, a
/// header.
fn document() -> DocumentTree {
    let doc = DocumentTree::from_blocks(["some text", "tail"].map(para));
    let doc = doc.insert_table(EngineBlockPath::top(1), 1, 2);
    let mut doc = with_box(&doc, at(2, 0), vec![para("in the box")]);
    doc.headers.insert("h1".into(), vec![para("Header")]);
    doc.body_section.header_refs.default = Some("h1".into());
    doc
}

const PLACES: [&str; 5] = ["body", "cell", "header", "box", "note"];

/// The caret in `place`; the commands it took.
fn go(e: &mut Engine, place: &str) -> Vec<Command> {
    let caret = |path: EngineBlockPath, offset: u32| {
        let at = BridgeLogicalPos {
            path: engine_to_bridge_path(path),
            offset,
        };
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: at.clone(),
                end: at.clone(),
            },
            caret: at,
        }
    };
    let way = match place {
        "cell" => vec![caret(cell(), 0)],
        "header" => vec![
            Command::EnterHeaderFooter {
                page: 0,
                area: Area::Header,
                slot: None,
            },
            caret(EngineBlockPath::top(0), 4),
        ],
        "box" => {
            let im = boxed(e, &EngineBlockPath::top(2), 0);
            vec![select(&im), Command::StepIn]
        }
        "note" => vec![
            caret(EngineBlockPath::top(0), 4),
            Command::InsertFootnote { at: None },
        ],
        _ => vec![caret(EngineBlockPath::top(0), 4)],
    };
    for cmd in &way {
        ok(e, cmd.clone());
    }
    way
}

/// The part or the note of `place` open again: its objects are listed only
/// while it is edited.
fn again(e: &mut Engine, place: &str) {
    if place == "header" {
        go(e, place);
    }
    if place == "note" {
        let note = e.undo.current().note_references()[0].anchor;
        let root = engine::StoryRoot::Note(note.kind, note.id as i32);
        let entry = e.story_entry(&engine::StoryRef::of(root));
        e.enter_story(entry.expect("the note").expect("a way in"));
    }
}

/// The one chart that is shown.
fn chart(e: &mut Engine) -> ImageRect {
    let mut all: Vec<ImageRect> = objects(e).into_iter().filter(|im| im.chart).collect();
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

fn told(e: &mut Engine, im: &ImageRect) -> ChartData {
    let get = Command::GetChart {
        path: im.path.clone(),
        at: im.at,
        story: im.story.clone(),
    };
    match ok(e, get) {
        Event::ChartData { data, locked } => {
            assert!(!locked, "its numbers can be changed");
            data.expect("a chart")
        }
        other => panic!("{other:?}"),
    }
}

/// `data` as the engine tells it back: every series has its place.
fn placed(mut data: ChartData) -> ChartData {
    for (i, s) in data.series.iter_mut().enumerate() {
        s.source = Some(i as u32);
    }
    data
}

#[test]
fn a_chart_goes_in_with_one_step_and_is_selected() {
    for (i, place) in PLACES.into_iter().enumerate() {
        /* Every kind in the body, one of them in each other place. */
        for kind in KINDS.into_iter().skip(i).take(if i == 0 { 6 } else { 1 }) {
            let what = format!("{place}, {kind:?}");
            let mut e = engine_with(document());
            go(&mut e, place);
            let (doc, steps) = (content(&e), depth(&e));
            ok(&mut e, insert(kind));
            assert_eq!(depth(&e), steps + 1, "{what}");
            assert!(e.object_is_selected(), "{what}");
            let im = chart(&mut e);
            assert!(!im.floating && !im.text_box, "{what}: {im:?}");
            assert_eq!(told(&mut e, &im), placed(data(kind)), "{what}");
            let (w, h) = (im.width_emu, im.height_emu);
            match place {
                "cell" | "box" => {
                    assert!(w < SIZE.0 / 5 * 3, "{what}: it fits, {w}");
                    let wanted = SIZE.1 as f64 / SIZE.0 as f64;
                    assert!((h as f64 / w as f64 - wanted).abs() < 0.01, "{what}");
                }
                _ => assert_eq!((w, h), SIZE, "{what}"),
            }
            let node = format!("{:?}", e.build_a11y_nodes());
            if place == "body" {
                assert!(node.contains("chart: Sales & more"), "{what}: {node}");
            }

            /* The file opens as the page is. */
            let mut back = opened(saved(&mut e));
            again(&mut back, place);
            let there = chart(&mut back);
            let size = (there.width_emu, there.height_emu);
            assert_eq!(size, (w, h), "{what}");
            assert_eq!(told(&mut back, &there), placed(data(kind)), "{what}");

            let with_it = content(&e);
            ok(&mut e, Command::Undo);
            assert!(content(&e) == doc, "{what}: undo is exact");
            ok(&mut e, Command::Redo);
            assert!(content(&e) == with_it, "{what}: redo is exact");
            let im = chart(&mut e);
            assert_eq!(told(&mut e, &im), placed(data(kind)), "{what}");
        }
    }
}

/// "Edit data" goes on where the insert ended, before and after a save.
#[test]
fn its_numbers_are_changed_like_those_of_any_chart() {
    for place in PLACES {
        let mut e = engine_with(document());
        go(&mut e, place);
        ok(&mut e, insert(ChartKind::Column));
        let mut wanted = placed(data(ChartKind::Column));
        for value in [8.5, 9.25] {
            let im = chart(&mut e);
            wanted.series[1].values[0] = Some(value);
            wanted.categories[0] = format!("Now {value}");
            ok(
                &mut e,
                Command::SetChart {
                    path: im.path.clone(),
                    at: im.at,
                    data: wanted.clone(),
                    story: im.story.clone(),
                },
            );
            let im = chart(&mut e);
            assert_eq!(told(&mut e, &im), wanted, "{place}");
            e = opened(saved(&mut e));
            again(&mut e, place);
            let im = chart(&mut e);
            assert_eq!(told(&mut e, &im), wanted, "{place}, opened again");
        }
    }
}

/// It takes the place of what is selected; the next one stands behind it.
#[test]
fn a_selection_makes_room_for_it() {
    let mut e = engine_with(document());
    let before = content(&e);
    let (start, end) = (bpos_top(0, 0), bpos_top(0, 5));
    ok(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start,
                end: end.clone(),
            },
            caret: end,
        },
    );
    ok(&mut e, insert(ChartKind::Bar));
    let text = |e: &Engine| {
        let path = EngineBlockPath::top(0);
        let doc = e.undo.current();
        doc.paragraph_at_path(&path)
            .expect("a paragraph")
            .text
            .to_string()
    };
    /* The space behind the word stays, as when one types over it (#1046). */
    assert_eq!(text(&e), "\u{FFFC} text");
    ok(&mut e, insert(ChartKind::Pie));
    assert_eq!(text(&e), "\u{FFFC}\u{FFFC} text", "none replaces the other");
    let all = objects(&mut e);
    let charts: Vec<&ImageRect> = all.iter().filter(|im| im.chart).collect();
    let kinds: Vec<_> = charts.iter().map(|im| told(&mut e, im).kind).collect();
    assert_eq!(kinds, [Some(ChartKind::Bar), Some(ChartKind::Pie)]);
    ok(&mut e, Command::Undo);
    ok(&mut e, Command::Undo);
    assert!(content(&e) == before);
}

/// Rejected, nothing of it is in the file any more; accepted, it is the file
/// that never recorded it.
#[test]
fn review_mode_records_it() {
    review::check(&review::letter(), &|e| {
        review::caret(e, 1, 4);
        review::done(send(e, insert(ChartKind::Line)));
    });
    /* Over a selection what it replaces is struck. */
    review::check(&review::letter(), &|e| {
        let (start, end) = (bpos_top(0, 4), bpos_top(0, 9));
        ok(
            e,
            Command::SetSelection {
                range: BridgeLogicalRange {
                    start,
                    end: end.clone(),
                },
                caret: end,
            },
        );
        review::done(send(e, insert(ChartKind::Doughnut)));
    });
}

/// The journal makes the same document again.
#[test]
fn a_recovery_puts_it_in_again() {
    for place in PLACES {
        let mut live = engine_with(document());
        let snapshot = live.snapshot_bytes().expect("a snapshot");
        let mut log_tail = Vec::new();
        for cmd in go(&mut live, place) {
            log_tail.push(live.journal_entry_for(&cmd, true));
        }
        let cmd = insert(ChartKind::Area);
        ok(&mut live, cmd.clone());
        log_tail.push(live.journal_entry_for(&cmd, true));
        let recovered = |snapshot: Vec<u8>, log_tail: Vec<Command>| {
            let mut back = engine_with(DocumentTree::from_text("stale"));
            let recover = Command::Recover {
                snapshot,
                log_tail,
                renderer_downgrade: None,
                package: None,
            };
            ok(&mut back, recover);
            /* The shell loads the fonts again. */
            let mut fresh = engine_with(DocumentTree::new());
            std::mem::swap(&mut back.fonts, &mut fresh.fonts);
            back
        };
        let mut back = recovered(snapshot, log_tail);
        assert!(content(&back) == content(&live), "{place}");
        let im = chart(&mut back);
        assert_eq!(told(&mut back, &im), placed(data(ChartKind::Area)));
        /* And a snapshot with the chart in it holds its numbers. */
        let snapshot = live.snapshot_bytes().expect("a snapshot");
        let mut back = recovered(snapshot, Vec::new());
        again(&mut back, place);
        let im = chart(&mut back);
        assert_eq!(told(&mut back, &im), placed(data(ChartKind::Area)));
    }
}

/// A copy pasted into another document has its numbers there.
#[test]
fn a_new_chart_is_copied_with_its_numbers() {
    let mut e = engine_with(document());
    go(&mut e, "body");
    ok(&mut e, insert(ChartKind::Pie));
    let copy = Command::GetSelectionAsClipboard {
        include_docx: Some(false),
    };
    let Event::ClipboardPayload { html, own_html, .. } = ok(&mut e, copy) else {
        panic!("a clipboard");
    };
    let html = own_html.unwrap_or(html);
    let mut other = engine_with(DocumentTree::from_text("elsewhere"));
    ok(
        &mut other,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    let im = chart(&mut other);
    assert_eq!(told(&mut other, &im), placed(data(ChartKind::Pie)));
    let mut again = opened(saved(&mut other));
    let im = chart(&mut again);
    assert_eq!(told(&mut again, &im), placed(data(ChartKind::Pie)));
}

/// A document without any paragraph gets one for it.
#[test]
fn an_empty_document_takes_one() {
    let mut e = engine_with(DocumentTree::from_blocks([]));
    go(&mut e, "body");
    ok(&mut e, insert(ChartKind::Column));
    let im = chart(&mut e);
    assert_eq!(told(&mut e, &im), placed(data(ChartKind::Column)));
}

/// What cannot be is refused in words, and nothing changes.
#[test]
fn refusals_leave_the_document_alone() {
    let refused = |change: &dyn Fn(&mut ChartData), want: ErrorKind| {
        let mut e = engine_with(document());
        let here = go(&mut e, "body");
        ok(&mut e, here[0].clone());
        let (doc, steps) = (content(&e), depth(&e));
        let mut wanted = data(ChartKind::Column);
        change(&mut wanted);
        let evt = send(&mut e, Command::InsertChart { data: wanted });
        assert!(
            matches!(&evt, Event::Error { kind: Some(kind), .. } if *kind == want),
            "{evt:?}"
        );
        assert_eq!(depth(&e), steps);
        assert!(content(&e) == doc && !e.object_is_selected());
    };
    refused(&|d| d.series.clear(), ErrorKind::OutOfRange);
    refused(&|d| d.categories.clear(), ErrorKind::OutOfRange);
    refused(
        &|d| d.series = vec![series("One", [1.0, 2.0]); 300],
        ErrorKind::OutOfRange,
    );
    refused(
        &|d| d.series[0].values[1] = Some(f64::NAN),
        ErrorKind::InvalidArgument,
    );
    refused(
        &|d| d.title = Some("a\u{FFFF}b".into()),
        ErrorKind::InvalidArgument,
    );
}
