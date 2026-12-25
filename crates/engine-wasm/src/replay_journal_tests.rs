//! Issues #708 / #712 — crash recovery replays the event log WITHOUT
//! layout (no layout config, no font), so a session's journal must not
//! depend on it.
//!
//! Every test drives a LIVE engine the way the worker does (each logged
//! command is journalled through [`Engine::journal_entry_for`], the ONE
//! decision `bridge::CommandMeta::journal` classifies), then replays that
//! journal through `Command::Recover` with NO base snapshot — the replay
//! starts from the cold engine and rebuilds everything from the tail —
//! and compares the recovered engine with the live one. A raw journal (the
//! commands as sent, what the worker logged before #708) is the negative
//! control: its pointer commands answer `NotReady` on replay, the caret
//! stays put, and the recovery now SAYS so (`layout_dependent_commands`).

use super::*;
use bridge::HeaderFooterArea;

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

/// A live engine plus its event log, journalled like the worker does.
pub(super) struct Session {
    pub(super) e: Engine,
    /// What the worker logs since #708.
    pub(super) journal: Vec<Command>,
    /// The commands as sent (what it logged before).
    raw: Vec<Command>,
}

impl Session {
    pub(super) fn new(e: Engine) -> Self {
        Session {
            e,
            journal: Vec::new(),
            raw: Vec::new(),
        }
    }

    /// Apply `cmd` live, then journal it (the reply goes out first in the
    /// worker; nothing else reaches the engine in between).
    pub(super) fn run(&mut self, cmd: Command) -> Event {
        let evt = apply(&mut self.e, cmd.clone());
        if cmd.meta().logged {
            let ok = !matches!(evt, Event::Error { .. });
            self.journal.push(self.e.journal_entry_for(&cmd, ok));
            self.raw.push(cmd);
        }
        evt
    }

    fn text(&self) -> String {
        self.e.undo.current().to_plain_text()
    }
}

/// The replay counters of an `Event::Recovered`:
/// `(applied, refused, layout_dependent, skipped)`.
pub(super) fn counts(evt: &Event) -> (u32, u32, u32, u32) {
    match evt {
        Event::Recovered {
            applied_commands,
            refused_commands,
            layout_dependent_commands,
            skipped_commands,
            ..
        } => (
            *applied_commands,
            *refused_commands,
            *layout_dependent_commands,
            *skipped_commands,
        ),
        other => panic!("expected Recovered, got {other:?}"),
    }
}

/// What a recovery must reproduce, part by part (the parts the fuzz
/// invariant `state_fingerprint_for_fuzzing` hashes, available without the
/// `fuzz-native` feature — this module also compiles for wasm32).
type StateParts = [Vec<u8>; 5];

const STATE_PARTS: [&str; 5] = [
    "document",
    "selection",
    "active story",
    "document name",
    "undo depth",
];

pub(super) fn state_parts(e: &Engine) -> StateParts {
    fn enc<T: ::serde::Serialize>(v: &T) -> Vec<u8> {
        engine::snapshot::encode(v).expect("plain data encodes")
    }
    [
        enc(e.undo.current()),
        enc(&e.selection),
        enc(&e.active_story),
        enc(&e.document_name),
        e.undo.depth().to_le_bytes().to_vec(),
    ]
}

/// Recover a cold engine from `tail` alone (no base snapshot).
fn recover(tail: &[Command]) -> (Engine, Event) {
    let mut b = tests::test_engine_with_doc(DocumentTree::from_text("stale engine"));
    let evt = apply(
        &mut b,
        Command::Recover {
            snapshot: Vec::new(),
            log_tail: tail.to_vec(),
            renderer_downgrade: None,
            package: None,
        },
    );
    (b, evt)
}

fn open_text(text: &str) -> Command {
    Command::OpenDocument {
        bytes: text.as_bytes().to_vec(),
        format: DocFormat::PlainText,
        name: Some("replay.txt".to_string()),
        defaults: None,
        limits: None,
        password: None,
    }
}

fn type_text(text: &str) -> Command {
    Command::InsertText {
        at: None,
        text: text.to_string(),
    }
}

/// The document-absolute device-px point of the caret slot at `offset` of
/// the paragraph at `path` (page 0 of a one-page document: page-local and
/// document coordinates coincide), on the middle of its line.
pub(super) fn point_at(e: &Engine, path: &BridgeBlockPath, offset: u32) -> BridgePoint {
    let geom = e.document_geometry().expect("live layout");
    let line = geom
        .iter()
        .find(|l| &l.path == path && l.start_byte <= offset && offset <= l.end_byte)
        .unwrap_or_else(|| panic!("no line holds {path:?} @ {offset}"));
    let slot = line
        .slots
        .iter()
        .find(|s| s.byte == offset)
        .unwrap_or_else(|| panic!("no caret slot at {offset}"));
    BridgePoint {
        x: slot.x,
        y: line.y_top + line.height / 2.0,
    }
}

fn top(idx: u32) -> BridgeBlockPath {
    BridgeBlockPath::top(idx)
}

/// The first byte of every non-empty line's ink at `path` (its leftmost
/// slot), to address a click into a table cell.
fn cell_point(e: &Engine, path: &BridgeBlockPath) -> BridgePoint {
    let geom = e.document_geometry().expect("live layout");
    let line = geom
        .iter()
        .find(|l| &l.path == path)
        .unwrap_or_else(|| panic!("no line for {path:?}"));
    BridgePoint {
        x: line.hit_left + line.hit_width / 2.0,
        y: line.y_top + line.height / 2.0,
    }
}

/// Issue #708, the issue's sequence: a click before `BBBB`, then typing.
/// The live text is `AAAA XBBBB`; the journal replays it exactly with no
/// layout and no snapshot, and reports a clean recovery. The raw journal
/// (the click as a pixel point) replays the `X` at the stale caret
/// (`XAAAA BBBB`) and is reported as layout-dependent — never silently.
fn click_then_type(e: Engine) {
    let mut s = Session::new(e);
    assert!(matches!(
        s.run(open_text("AAAA BBBB")),
        Event::DocumentLoaded { .. }
    ));
    let at = point_at(&s.e, &top(0), 5);
    assert!(matches!(
        s.run(Command::PlaceCaretAtPoint { page: 0, at }),
        Event::SelectionChanged { .. }
    ));
    s.run(type_text("X"));
    assert_eq!(s.text(), "AAAA XBBBB", "the live session");
    assert!(
        matches!(s.journal[1], Command::RestoreSelection { .. }),
        "the click is journalled resolved: {:?}",
        s.journal[1]
    );

    let (b, evt) = recover(&s.journal);
    assert_eq!(
        b.undo.current().to_plain_text(),
        "AAAA XBBBB",
        "the typed text lands at the clicked position"
    );
    assert_eq!(counts(&evt), (3, 0, 0, 0), "a clean recovery: {evt:?}");
    assert!(
        b.selection == s.e.selection,
        "the caret is where it was live"
    );

    /* Negative control: the pre-#708 journal. */
    let (b, evt) = recover(&s.raw);
    assert_eq!(b.undo.current().to_plain_text(), "XAAAA BBBB");
    assert_eq!(
        counts(&evt),
        (2, 0, 1, 0),
        "the raw click needed the layout and the recovery says so: {evt:?}"
    );
}

/// The space behind a double-clicked word stays when somebody types over it
/// (`Engine::word_selection`): after a recovery too, from the journal and from
/// a snapshot made between the click and the key.
#[test]
fn a_double_clicked_word_typed_over_replays_with_its_space() {
    let doc = DocumentTree::from_text("one two three");
    let mut s = Session::new(tests::test_engine_with_doc(doc));
    s.run(open_text("one two three"));
    let at = point_at(&s.e, &top(0), 6);
    s.run(Command::SelectWordAt { at });
    let base = Command::Snapshot {
        seq: None,
        detach_package: None,
        known_package_hash: None,
        detach_parts: None,
    };
    let Event::Snapshot { bytes, .. } = apply(&mut s.e, base) else {
        panic!("a snapshot");
    };
    s.run(type_text("X"));
    assert_eq!(s.text(), "one X three", "the live session");
    let (b, _) = recover(&s.journal);
    assert_eq!(
        b.undo.current().to_plain_text(),
        "one X three",
        "the journal"
    );
    let (b, _) = recover_from(&bytes, &s.journal[2..]);
    assert_eq!(
        b.undo.current().to_plain_text(),
        "one X three",
        "a snapshot"
    );
}

/// Issue #850 — a "Go to page" resolves the page against the layout, so it
/// is journalled as the caret it left, not as a page number: typing after
/// the jump replays on that page, also when the jump left a header, and a
/// refused jump replays as nothing.
#[test]
fn go_to_page_replays_at_the_position_it_resolved() {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    let lines: Vec<String> = (1..=400).map(|i| format!("Line {i}")).collect();
    s.run(open_text(&lines.join("\n")));
    assert!(matches!(
        s.run(Command::GoToPage { page: 5 }),
        Event::SelectionChanged { .. }
    ));
    let on_page_5 = s.e.selection.clone().expect("a selection").caret;
    s.run(type_text("X"));
    s.run(Command::EnterHeaderFooter {
        page: 0,
        area: HeaderFooterArea::Header,
        slot: None,
    });
    s.run(type_text("head"));
    assert!(matches!(
        s.run(Command::GoToPage { page: 9_999 }),
        Event::Error { .. }
    ));
    s.run(type_text("er"));
    s.run(Command::GoToPage { page: 2 });
    s.run(type_text("Y"));
    let row = |caret: &BridgeLogicalPos| match caret.path.steps.first() {
        Some(BridgePathStep::Block { idx }) => *idx as usize,
        other => panic!("a body block, not {other:?}"),
    };
    let on_page_2 = s.e.selection.clone().expect("a selection").caret;
    let mut live: Vec<String> = lines.clone();
    live[row(&on_page_5)].insert(0, 'X');
    live[row(&on_page_2)].insert(0, 'Y');
    assert_eq!(s.text(), live.join("\n"));
    assert!(
        s.journal
            .iter()
            .all(|c| !matches!(c, Command::GoToPage { .. })),
        "never journalled as a page number"
    );

    let (b, evt) = recover(&s.journal);
    let replayed = counts(&evt);
    assert_eq!(replayed.2, 0, "nothing needed the layout: {evt:?}");
    assert_eq!(replayed.0 as usize, s.journal.len(), "{evt:?}");
    assert_eq!(state_parts(&b), state_parts(&s.e), "{STATE_PARTS:?}");
}

#[test]
fn click_then_type_replays_at_the_clicked_position() {
    click_then_type(tests::test_engine_with_doc(DocumentTree::from_text("")));
}

/// Issue #708 — the same through the fuzz-native surface the fuzzers and
/// `tools/corpus-native` drive (the shell's boot layout config).
#[cfg(feature = "fuzz-native")]
#[test]
fn fuzz_native_click_then_type_recovers_without_a_snapshot() {
    click_then_type(Engine::new_headless(DocumentTree::from_text("")));
}

/// Issue #708 — every journalled-resolved command, in one session, against
/// the recovery of every prefix of its journal: after each step, the
/// recovered document, selection, active story, document name and undo
/// depth equal the live ones ([`state_parts`]), and every
/// replayed command counts as applied — no layout-dependent, refused or
/// skipped one.
#[test]
fn every_resolved_selection_move_replays_exactly_without_layout() {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    let mut fingerprints: Vec<StateParts> = Vec::new();
    let mut step = |s: &mut Session, cmd: Command| {
        let evt = s.run(cmd.clone());
        assert!(
            !matches!(evt, Event::Error { .. }),
            "live {}: {evt:?}",
            cmd.kind().name()
        );
        if cmd.meta().logged {
            fingerprints.push(state_parts(&s.e));
        }
    };
    step(
        &mut s,
        open_text("alpha beta gamma\nsecond line here\nthird"),
    );
    /* A double-click on `beta` (SelectWordAt) and typing over it. */
    let at = point_at(&s.e, &top(0), 7);
    step(&mut s, Command::SelectWordAt { at });
    step(&mut s, type_text("BETA "));
    /* A click, then Shift+click (drag end) and Delete. */
    let at = point_at(&s.e, &top(1), 0);
    step(&mut s, Command::PlaceCaretAtPoint { page: 0, at });
    let at = point_at(&s.e, &top(1), 7);
    step(&mut s, Command::ExtendSelectionToPoint { page: 0, at });
    step(
        &mut s,
        Command::DeleteAtCaret {
            forward: true,
            by_word: false,
        },
    );
    /* Arrow Down / End / Up (line geometry), then typing. */
    step(
        &mut s,
        Command::MoveCaret {
            direction: MoveDirection::Down,
            extend: false,
        },
    );
    step(
        &mut s,
        Command::MoveCaret {
            direction: MoveDirection::LineEnd,
            extend: false,
        },
    );
    step(&mut s, type_text("!"));
    step(
        &mut s,
        Command::MoveCaret {
            direction: MoveDirection::Up,
            extend: true,
        },
    );
    step(
        &mut s,
        Command::MoveCaret {
            direction: MoveDirection::Right,
            extend: false,
        },
    );
    step(&mut s, type_text("?"));
    /* A triple-click (the press of SelectUnitsInPage by paragraphs) and a
    size over it: the #489 mark selection rides the journal, so the
    replayed size reaches the paragraph mark too. */
    let at = point_at(&s.e, &top(0), 2);
    step(
        &mut s,
        Command::SelectUnitsInPage {
            page: 0,
            from: at,
            to: at,
            unit: SelectionUnit::Paragraph,
        },
    );
    step(
        &mut s,
        Command::ApplyFormatting {
            range: None,
            attrs: TextAttrsPatch {
                bold: None,
                italic: None,
                underline: None,
                strike: None,
                font_family: None,
                font_size: Some(30.0),
                color: None,
                bg_color: None,
                script: None,
                language: None,
                caps: None,
                small_caps: None,
                font_slot: None,
                effects: None,
            },
        },
    );
    let at = point_at(&s.e, &top(2), 1);
    step(&mut s, Command::SelectParagraphAt { at });
    step(&mut s, type_text("3rd"));
    /* A table and a quadruple-click on a cell (SelectCellAt). */
    step(
        &mut s,
        Command::InsertTable {
            at: top(1),
            rows: 2,
            cols: 2,
        },
    );
    let cell = BridgeBlockPath {
        steps: vec![
            BridgePathStep::Block { idx: 1 },
            BridgePathStep::Cell { row: 1, col: 1 },
            BridgePathStep::Block { idx: 0 },
        ],
    };
    let at = cell_point(&s.e, &cell);
    step(&mut s, Command::PlaceCaretAtPoint { page: 0, at });
    step(&mut s, type_text("cell"));
    step(&mut s, Command::SelectCellAt { at });
    step(&mut s, type_text("CELL"));
    /* A header band the document does not have: the entry MATERIALIZES it
    (one undo step), typing lands in it, Esc leaves it. */
    step(
        &mut s,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    step(&mut s, type_text("Header text"));
    step(&mut s, Command::ExitHeaderFooter);
    /* A footnote: the insert enters the note, typing lands in it. */
    let at = point_at(&s.e, &top(0), 3);
    step(&mut s, Command::PlaceCaretAtPoint { page: 0, at });
    let caret = s.e.selection.as_ref().unwrap().caret.clone();
    step(&mut s, Command::InsertFootnote { at: Some(caret) });
    step(&mut s, type_text("note"));
    step(&mut s, Command::ExitHeaderFooter);
    /* History lines up: the undo steps the replay pushed are the live ones. */
    step(&mut s, Command::Undo);
    step(&mut s, Command::Undo);

    let doc = s.e.undo.current();
    assert!(
        doc.to_plain_text().contains("BETA gamma") && doc.to_plain_text().contains("CELL"),
        "{:?}",
        doc.to_plain_text()
    );
    assert!(
        doc.headers.values().any(|blocks| blocks
            .iter()
            .any(|b| matches!(b, engine::Block::Paragraph(p) if p.text == "Header text"))),
        "the materialized header holds the typed text"
    );
    for (i, row) in s.journal.iter().enumerate() {
        assert!(
            row.meta().journal != bridge::JournalForm::Resolved
                || matches!(row, Command::EnterHeaderFooter { slot: Some(_), .. }),
            "row {i} is journalled resolved, never as sent: {row:?}"
        );
    }
    for k in 1..=s.journal.len() {
        let (b, evt) = recover(&s.journal[..k]);
        let live = &fingerprints[k - 1];
        let got = state_parts(&b);
        for (part, name) in STATE_PARTS.iter().enumerate() {
            assert!(
                got[part] == live[part],
                "after {} (journal row {k}): the recovered {name} differs",
                s.raw[k - 1].kind().name()
            );
        }
        assert_eq!(
            counts(&evt),
            (k as u32, 0, 0, 0),
            "after {}: every replayed command applies",
            s.raw[k - 1].kind().name()
        );
    }
}

/// Issue #708 — a band entry is journalled with the band it resolved, so
/// the replay enters the SAME slot as the live entry: a title-page section
/// whose first page shows the First header.
#[test]
fn a_band_entry_journals_the_slot_it_resolved() {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    s.run(open_text("body"));
    s.run(Command::SetTitlePage {
        enabled: true,
        slot: None,
    });
    let evt = s.run(Command::EnterHeaderFooter {
        page: 0,
        area: HeaderFooterArea::Header,
        slot: None,
    });
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    let Some(Command::EnterHeaderFooter {
        page: 0,
        area: HeaderFooterArea::Header,
        slot: Some(slot),
    }) = s.journal.last()
    else {
        panic!("journalled {:?}", s.journal.last());
    };
    assert_eq!(slot.role, bridge::BridgeHfRole::First);
    s.run(type_text("first page"));
    let (b, evt) = recover(&s.journal);
    assert_eq!(counts(&evt), (4, 0, 0, 0), "{evt:?}");
    assert!(b.active_story == s.e.active_story);
    assert!(
        state_parts(&b) == state_parts(&s.e),
        "the recovered engine equals the live one"
    );
}

/// Issues #750 / #1118 — in an open header the two switches go to the band
/// its page shows from then on, and make it when there is none: the journal
/// says which, so the replay makes the same part and the same steps, and what
/// is typed next stands in it.
#[test]
fn a_header_switch_journals_the_band_it_went_to() {
    for area in [HeaderFooterArea::Header, HeaderFooterArea::Footer] {
        for title in [true, false] {
            let switch = |enabled| {
                if title {
                    Command::SetTitlePage {
                        enabled,
                        slot: None,
                    }
                } else {
                    Command::SetEvenOddHeaders {
                        enabled,
                        slot: None,
                    }
                }
            };
            let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
            s.run(open_text("one\u{000C}\ntwo"));
            s.run(Command::EnterHeaderFooter {
                page: u32::from(!title),
                area,
                slot: None,
            });
            s.run(type_text("every page"));
            s.run(switch(true));
            let kind = if title {
                bridge::BridgeHfRole::First
            } else {
                bridge::BridgeHfRole::Even
            };
            assert!(
                matches!(
                    s.journal.last(),
                    Some(
                        Command::SetTitlePage { slot: Some(slot), .. }
                        | Command::SetEvenOddHeaders { slot: Some(slot), .. }
                    ) if slot.role == kind
                ),
                "journalled {:?}",
                s.journal.last()
            );
            s.run(type_text("this kind"));
            for cmd in [
                Command::Undo,
                Command::Undo,
                Command::Redo,
                Command::Redo,
                switch(false),
                type_text("again "),
                switch(true),
            ] {
                s.run(cmd);
            }
            for n in 1..=s.journal.len() {
                let (b, evt) = recover(&s.journal[..n]);
                assert_eq!(counts(&evt), (n as u32, 0, 0, 0), "{evt:?}");
                if n == s.journal.len() {
                    assert!(
                        state_parts(&b) == state_parts(&s.e),
                        "{area:?}, title page {title}: the recovered engine equals the live one"
                    );
                }
            }
            /* As it was sent, it needs the page: the recovery says so. */
            let (_, evt) = recover(&s.raw);
            assert!(counts(&evt).2 > 0, "{evt:?}");
        }
    }
}

/// From the text the switches read no page: nothing to say.
#[test]
fn a_header_switch_from_the_text_journals_no_band() {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    s.run(open_text("body"));
    s.run(Command::SetTitlePage {
        enabled: true,
        slot: None,
    });
    assert!(matches!(
        s.journal.last(),
        Some(Command::SetTitlePage {
            enabled: true,
            slot: None
        })
    ));
    s.run(Command::SetEvenOddHeaders {
        enabled: true,
        slot: None,
    });
    let (b, evt) = recover(&s.journal);
    assert_eq!(counts(&evt), (3, 0, 0, 0), "{evt:?}");
    assert!(state_parts(&b) == state_parts(&s.e));
}

/// Issue #1050 — a page number goes to the kind of page the caret stands on,
/// which only the layout knows: the journal keeps the answer.
#[test]
fn page_numbers_journal_the_kind_of_page() {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    s.run(open_text("body"));
    s.run(Command::SetTitlePage {
        enabled: true,
        slot: None,
    });
    s.run(Command::InsertPageNumbers {
        area: HeaderFooterArea::Footer,
        place: bridge::PageNumberPlace::Center,
        with_count: true,
        role: None,
    });
    let Some(Command::InsertPageNumbers { role, .. }) = s.journal.last() else {
        panic!("journalled {:?}", s.journal.last());
    };
    assert_eq!(*role, Some(bridge::BridgeHfRole::First));
    s.run(Command::SetPageNumbering {
        format: "upperRoman".into(),
        start_at: Some(2),
        chapter: Some(bridge::CaptionChapter {
            level: 2,
            separator: bridge::ChapterSeparator::EnDash,
        }),
    });
    let (b, evt) = recover(&s.journal);
    assert_eq!(counts(&evt), (4, 0, 0, 0), "{evt:?}");
    assert!(state_parts(&b) == state_parts(&s.e), "the same document");
    /* As it was sent, it needs the page: the recovery says so. */
    let (_, evt) = recover(&s.raw);
    assert_eq!(counts(&evt).2, 1, "{evt:?}");
}

/// Issue #1113 — page setup in an open header is for the section of its
/// page, which a replay knows from the entry, and Undo keeps the header.
#[test]
fn page_setup_in_a_header_replays_without_layout() {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    s.run(open_text("one\ntwo"));
    s.run(Command::InsertSectionBreak {
        at: Some(bpos_top(1, 0)),
        kind: Default::default(),
    });
    s.run(Command::EnterHeaderFooter {
        page: 1,
        area: HeaderFooterArea::Header,
        slot: None,
    });
    s.run(type_text("Head"));
    let turn = Command::SetPageOrientation {
        at: None,
        orientation: BridgePageOrientation::Landscape,
    };
    for cmd in [turn.clone(), Command::Undo, turn, type_text("!")] {
        let evt = s.run(cmd);
        assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    }
    let turned = s.e.undo.current().effective_sections();
    let turned: Vec<bool> = turned
        .iter()
        .map(|s| s.geometry.width > s.geometry.height)
        .collect();
    assert_eq!(turned, [false, true]);
    let (b, evt) = recover(&s.journal);
    assert_eq!(counts(&evt), (8, 0, 0, 0), "{evt:?}");
    assert!(state_parts(&b) == state_parts(&s.e), "the same document");
}

/// Issue #708 — a refused resolved command is journalled as the (unchanged)
/// session, so its replay is a faithful no-op instead of a `NotReady`
/// that would read as a lost click.
#[test]
fn a_refused_band_entry_journals_the_unchanged_session() {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    s.run(open_text("body"));
    let evt = s.run(Command::EnterHeaderFooter {
        page: 0,
        area: HeaderFooterArea::Footnote,
        slot: None,
    });
    assert!(matches!(evt, Event::Error { .. }), "{evt:?}");
    assert!(matches!(
        s.journal.last(),
        Some(Command::RestoreSelection { .. })
    ));
    let (b, evt) = recover(&s.journal);
    assert_eq!(counts(&evt), (2, 0, 0, 0), "{evt:?}");
    assert!(
        state_parts(&b) == state_parts(&s.e),
        "the recovered engine equals the live one"
    );
}

/// Issue #708 — a logged command whose EFFECT reads the page layout (a
/// table of contents' page numbers) cannot be replayed exactly: the
/// recovery counts it, so the shell shows a degraded recovery instead of
/// a silently different document.
#[test]
fn a_layout_reading_edit_is_reported_as_layout_dependent() {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    s.run(open_text("intro\nbody"));
    s.run(Command::InsertToc {
        at: Some(bpos_top(0, 0)),
        switches: bridge::TocSwitches::default(),
    });
    let (_, evt) = recover(&s.journal);
    assert_eq!(counts(&evt), (1, 0, 1, 0), "{evt:?}");
}

/// Issue #712 — `applied_commands` counts only commands that took effect;
/// a deterministic refusal the live session got too is `skipped`.
#[test]
fn a_refused_logged_command_is_not_counted_as_applied() {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    s.run(open_text("body"));
    /* A note from inside a note is refused live (InStory) and logged. */
    s.run(Command::InsertFootnote {
        at: Some(bpos_top(0, 4)),
    });
    let evt = s.run(Command::InsertFootnote {
        at: Some(bpos_top(0, 0)),
    });
    assert!(matches!(evt, Event::Error { .. }), "{evt:?}");
    s.run(type_text("n"));
    let (b, evt) = recover(&s.journal);
    assert_eq!(counts(&evt), (3, 0, 0, 1), "{evt:?}");
    assert!(
        state_parts(&b) == state_parts(&s.e),
        "the recovered engine equals the live one"
    );
}

/// Issue #708 — F9 (`UpdateFields`) reads the page layout only for PAGE /
/// NUMPAGES fields: a document whose fields read no page number replays
/// its update exactly; one with a PAGE field is reported as
/// layout-dependent (its page number is not recomputed by the replay).
#[test]
fn field_updates_need_the_layout_only_for_page_numbers() {
    let date = |s: &mut Session| {
        s.run(Command::SetRenderDate {
            year: 2026,
            month: 12,
            day: 23,
            hour: Some(15),
            minute: Some(25),
            second: None,
            utc_offset: None,
        });
    };
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    s.run(open_text("dated "));
    date(&mut s);
    s.run(Command::InsertField {
        at: Some(bpos_top(0, 6)),
        kind: bridge::FieldKind::Date,
    });
    date(&mut s);
    s.run(Command::UpdateFields);
    let (b, evt) = recover(&s.journal);
    assert_eq!(counts(&evt), (5, 0, 0, 0), "{evt:?}");
    assert!(
        state_parts(&b) == state_parts(&s.e),
        "the recovered engine equals the live one"
    );

    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    s.run(open_text("page "));
    s.run(Command::InsertField {
        at: Some(bpos_top(0, 5)),
        kind: bridge::FieldKind::Page,
    });
    s.run(Command::UpdateFields);
    let (_, evt) = recover(&s.journal);
    let (applied, refused, layout_dependent, skipped) = counts(&evt);
    assert_eq!((refused, skipped), (0, 0), "{evt:?}");
    assert!(layout_dependent >= 1, "the F9 over a PAGE field: {evt:?}");
    assert_eq!(applied + layout_dependent, 3);
}

/// Issues #708 / #663 — a click while an IME composition is open: the
/// composition's origin (#663 `CompositionOrigin`, where the commit lands)
/// is COMPOSITION state, captured by the replayed `BeginComposition` from
/// the replayed selection; the click's journal entry (`RestoreSelection`)
/// carries only the selection session and leaves the open composition
/// alone, exactly as the live `PlaceCaretAtPoint` does. The commit after
/// the click replays where it landed live.
#[test]
fn a_click_during_a_composition_replays_its_commit_at_the_origin() {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    s.run(open_text("AAAA BBBB"));
    let at = point_at(&s.e, &top(0), 2);
    s.run(Command::PlaceCaretAtPoint { page: 0, at });
    s.run(Command::BeginComposition { at: None });
    s.run(Command::UpdateComposition {
        text: "ka".to_string(),
        target_range: None,
    });
    let at = point_at(&s.e, &top(0), 7);
    s.run(Command::PlaceCaretAtPoint { page: 0, at });
    s.run(Command::EndComposition { commit: true });
    s.run(type_text("Z"));
    let live = s.text();
    assert!(live.contains("ka"), "{live:?}");
    let (b, evt) = recover(&s.journal);
    assert_eq!(b.undo.current().to_plain_text(), live);
    assert_eq!(counts(&evt).2, 0, "nothing layout-dependent: {evt:?}");
    assert!(
        state_parts(&b) == state_parts(&s.e),
        "the recovered engine equals the live one"
    );
}

/// Issues #708 / #664 — the Tab key is journalled as sent (`TabKey`): the
/// engine resolves it against the selection, which the journal replays
/// faithfully, into a cell step (`NextCell` / `PrevCell`, logical; Tab past
/// the last cell appends a row), a list level change or a tab character —
/// none of which reads the layout. The replay equals the live session.
#[test]
fn the_tab_key_replays_exactly_without_layout() {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    s.run(open_text("intro\noutro"));
    s.run(Command::InsertTable {
        at: top(1),
        rows: 1,
        cols: 2,
    });
    let cell = BridgeBlockPath {
        steps: vec![
            BridgePathStep::Block { idx: 1 },
            BridgePathStep::Cell { row: 0, col: 0 },
            BridgePathStep::Block { idx: 0 },
        ],
    };
    let at = cell_point(&s.e, &cell);
    s.run(Command::PlaceCaretAtPoint { page: 0, at });
    s.run(type_text("a"));
    for (shift, text) in [(false, "b"), (false, "c"), (true, "B")] {
        let evt = s.run(Command::TabKey { shift });
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
        s.run(type_text(text));
    }
    let at = point_at(&s.e, &top(0), 5);
    s.run(Command::PlaceCaretAtPoint { page: 0, at });
    s.run(Command::TabKey { shift: false });
    s.run(type_text("!"));
    let live = s.text();
    assert!(live.contains("intro\t!"), "{live:?}");
    let (b, evt) = recover(&s.journal);
    assert_eq!(b.undo.current().to_plain_text(), live);
    let (applied, refused, layout_dependent, skipped) = counts(&evt);
    assert_eq!(
        (refused, layout_dependent, skipped),
        (0, 0, 0),
        "a clean replay: {evt:?}"
    );
    assert_eq!(applied as usize, s.journal.len());
    assert!(
        state_parts(&b) == state_parts(&s.e),
        "the recovered engine equals the live one"
    );
}

/// Issues #846 / #149 — making, following and removing a link reads the model
/// and the selection, never the layout: the commands are journalled as sent
/// and replay to the live session, the caret pages away included.
#[test]
fn link_commands_replay_exactly_without_layout() {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    let lines: Vec<String> = (0..400).map(|i| format!("line {i}")).collect();
    s.run(open_text(&lines.join("\n")));
    let heading = bridge::DocumentPlace::Heading { path: top(390) };
    let at = |offset| BridgeLogicalPos {
        path: top(2),
        offset,
    };
    for cmd in [
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: at(0),
                end: at(4),
            },
            caret: at(4),
        },
        Command::SetLink {
            target: Some(bridge::LinkAddress::Place {
                place: heading.clone(),
            }),
            text: None,
        },
        type_text("s"),
        Command::GoToPlace {
            place: heading,
            select: false,
        },
        type_text("there "),
        Command::SetLink {
            target: Some(bridge::LinkAddress::Url {
                url: "https://example.com".into(),
            }),
            text: Some("site".into()),
        },
        Command::RemoveLink,
    ] {
        let evt = s.run(cmd.clone());
        assert!(!matches!(evt, Event::Error { .. }), "{cmd:?}: {evt:?}");
    }
    let live = s.text();
    assert!(live.contains("lines 2\n"), "typed beside the link");
    assert!(live.contains("there siteline 390"), "typed at the place");
    let (b, evt) = recover(&s.journal);
    let (applied, refused, layout_dependent, skipped) = counts(&evt);
    assert_eq!((refused, layout_dependent, skipped), (0, 0, 0), "{evt:?}");
    assert_eq!(applied as usize, s.journal.len());
    assert_eq!(b.undo.current().to_plain_text(), live);
    assert!(state_parts(&b) == state_parts(&s.e));
}

/// Issues #708 / #728 — a click that SWITCHES the edited story while an IME
/// composition is open (here: into a text box, then back to the body)
/// commits the composition into its own story first, as one undo step, and
/// the trailing `EndComposition` is inert. The click is journalled as a
/// `RestoreSelection` in another story, which replays the same switch rule:
/// the recovered document, selection, story and undo depth equal the live
/// ones.
#[test]
fn a_story_switching_click_during_a_composition_replays_the_flush() {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    s.run(open_text("Alpha body text"));
    s.run(Command::InsertTextBox {
        at: Some(bpos_top(0, 5)),
        width_emu: 1_371_600,
        height_emu: 685_800,
    });
    s.run(Command::ExitHeaderFooter);
    let at = point_at(&s.e, &top(0), 2);
    s.run(Command::PlaceCaretAtPoint { page: 0, at });
    s.run(Command::BeginComposition { at: None });
    s.run(Command::UpdateComposition {
        text: "日本".to_string(),
        target_range: None,
    });
    let rect = {
        let _ = s.e.document_geometry().expect("layout");
        let snap_cell = s.e.layout_snapshot.borrow();
        let snap = snap_cell.as_ref().expect("snapshot");
        let f = snap.pages[0]
            .floats
            .iter()
            .find(|f| f.text_box.is_some())
            .expect("a text box on page 0");
        (f.origin.x, f.origin.y, f.size.width, f.size.height)
    };
    let inside = BridgePoint {
        x: rect.0 + rect.2 / 2.0,
        y: rect.1 + rect.3 / 3.0,
    };
    s.run(Command::PlaceCaretAtPoint {
        page: 0,
        at: inside,
    });
    assert!(s.e.story_active(), "the click entered the box");
    /* Issue #1418 — the browser's own end of it is still to come, and a
    snapshot does not say that the word is in the document already: behind one
    these two rows would commit it in the box as well. */
    assert!(s.e.composing(), "no snapshot now");
    s.run(Command::UpdateComposition {
        text: "日本語".to_string(),
        target_range: None,
    });
    s.run(Command::EndComposition { commit: true });
    assert!(!s.e.composing());
    s.run(type_text("box"));
    s.run(Command::ExitHeaderFooter);
    s.run(type_text("!"));
    let live = s.text();
    assert!(live.contains("日本"), "{live:?}");
    let (b, evt) = recover(&s.journal);
    assert_eq!(b.undo.current().to_plain_text(), live);
    assert_eq!(counts(&evt).2, 0, "nothing layout-dependent: {evt:?}");
    assert!(
        state_parts(&b) == state_parts(&s.e),
        "the recovered engine equals the live one"
    );
}

/// Issues #708 / #615 — a Shift+click that leaves a table snaps the
/// selection to whole rows and keeps the ends the user PLACED; the next
/// extension moves from them. That extension may be replayed as sent
/// (`ExtendSelection`), so the journalled session of the Shift+click
/// carries the placed ends: back inside the anchor's cell, the replayed
/// extension selects from the placed anchor, as the live one did, not
/// from the row edge the selection snapped to.
#[test]
fn the_placed_ends_of_a_row_snapped_selection_ride_the_journal() {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    s.run(open_text("intro\noutro"));
    s.run(Command::InsertTable {
        at: top(1),
        rows: 1,
        cols: 2,
    });
    let cell = BridgeBlockPath {
        steps: vec![
            BridgePathStep::Block { idx: 1 },
            BridgePathStep::Cell { row: 0, col: 0 },
            BridgePathStep::Block { idx: 0 },
        ],
    };
    let at = cell_point(&s.e, &cell);
    s.run(Command::PlaceCaretAtPoint { page: 0, at });
    s.run(type_text("abcdef"));
    let at = point_at(&s.e, &cell, 2);
    s.run(Command::PlaceCaretAtPoint { page: 0, at });
    let outro = point_at(&s.e, &top(2), 3);
    s.run(Command::ExtendSelectionToPoint { page: 0, at: outro });
    let sel = s.e.selection.clone().unwrap();
    assert!(
        sel.anchor.offset != 2 || sel.anchor.path != cell,
        "the anchor snapped to the row's edge"
    );
    assert!(s.e.live_placed_ends().is_some(), "the placed ends are kept");
    s.run(Command::ExtendSelection {
        to: BridgeLogicalPos {
            path: cell.clone(),
            offset: 4,
        },
        modifier: bridge::SelectionModifier::Shift,
    });
    s.run(type_text("Z"));
    let live = s.text();
    assert!(live.contains("abZef"), "{live:?}");
    let (b, evt) = recover(&s.journal);
    assert_eq!(b.undo.current().to_plain_text(), live);
    assert_eq!(counts(&evt).2, 0, "nothing layout-dependent: {evt:?}");
    assert!(
        state_parts(&b) == state_parts(&s.e),
        "the recovered engine equals the live one"
    );
}

/// Issues #708 / #745 — `MoveCaret { NextCell }` in a table's last cell
/// APPENDS a row and lands in it. A cell step reads no layout, so it is
/// journalled as sent (a `RestoreSelection` would lose the row): the
/// replay appends the same row, and the text typed in it lands there.
/// `PrevCell` back is journalled as sent too.
#[test]
fn a_cell_step_that_appends_a_row_is_journalled_as_sent() {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    s.run(open_text("intro\noutro"));
    s.run(Command::InsertTable {
        at: top(1),
        rows: 1,
        cols: 1,
    });
    let cell = BridgeBlockPath {
        steps: vec![
            BridgePathStep::Block { idx: 1 },
            BridgePathStep::Cell { row: 0, col: 0 },
            BridgePathStep::Block { idx: 0 },
        ],
    };
    let at = cell_point(&s.e, &cell);
    s.run(Command::PlaceCaretAtPoint { page: 0, at });
    s.run(type_text("a"));
    let rows = |e: &Engine| match &e.undo.current().blocks[1] {
        engine::Block::Table(t) => t.rows.len(),
        _ => panic!("block 1 is the table"),
    };
    let next = Command::MoveCaret {
        direction: MoveDirection::NextCell,
        extend: false,
    };
    s.run(next.clone());
    assert_eq!(rows(&s.e), 2, "NextCell in the last cell appended a row");
    assert!(
        matches!(
            s.journal.last(),
            Some(Command::MoveCaret {
                direction: MoveDirection::NextCell,
                ..
            })
        ),
        "journalled as sent: {:?}",
        s.journal.last()
    );
    s.run(type_text("b"));
    s.run(Command::MoveCaret {
        direction: MoveDirection::PrevCell,
        extend: false,
    });
    assert!(matches!(
        s.journal.last(),
        Some(Command::MoveCaret {
            direction: MoveDirection::PrevCell,
            ..
        })
    ));
    s.run(type_text("c"));
    let live = s.text();
    let (b, evt) = recover(&s.journal);
    assert_eq!(rows(&b), 2, "the replay appended the same row");
    assert_eq!(b.undo.current().to_plain_text(), live);
    assert_eq!(counts(&evt), (s.journal.len() as u32, 0, 0, 0), "{evt:?}");
    assert!(
        state_parts(&b) == state_parts(&s.e),
        "the recovered engine equals the live one"
    );
}

/// Issue #1354 — an Undo of a step in front of an open text box leaves the box
/// without a layout too: the typing after it is recovered to where the step was
/// made. (Issue #787: that step moves the paragraph the box is anchored in, and
/// the typing went into another box.)
#[test]
fn an_undo_in_front_of_the_open_text_box_replays_into_the_text() {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    let host = text_box_history_tests::long_host();
    s.run(open_text(&format!("alpha\nbeta\n{host}\nsecond")));
    for (block, says) in [(2, "one"), (3, "two")] {
        s.run(Command::InsertTextBox {
            at: Some(bpos_top(block, 0)),
            width_emu: 914_400,
            height_emu: 685_800,
        });
        s.run(type_text(says));
        s.run(Command::ExitHeaderFooter);
    }
    s.run(Command::SetSelection {
        range: BridgeLogicalRange {
            start: bpos_top(0, 2),
            end: bpos_top(0, 2),
        },
        caret: bpos_top(0, 2),
    });
    s.run(Command::SplitParagraph { at: None });
    let (page, at) = text_box_history_tests::point_in_box(&s.e, 0);
    s.run(Command::PlaceCaretAtPoint { page, at });
    assert!(s.e.story_active(), "the first box is open");
    s.run(Command::Undo);
    s.run(type_text("X"));
    let text = s.e.undo.current().to_plain_text();
    assert!(text.starts_with("alXpha\nbeta"), "{text}");

    let (cold, evt) = recover(&s.journal);
    assert_eq!(counts(&evt), (s.journal.len() as u32, 0, 0, 0));
    for (part, (live, replayed)) in STATE_PARTS
        .iter()
        .zip(state_parts(&s.e).iter().zip(&state_parts(&cold)))
    {
        assert_eq!(live, replayed, "{part}");
    }
}

/// Recover a cold engine from the snapshot `base` and the rows behind it.
pub(super) fn recover_from(base: &[u8], tail: &[Command]) -> (Engine, Event) {
    let mut b = tests::test_engine_with_doc(DocumentTree::from_text("stale engine"));
    let evt = apply(
        &mut b,
        Command::Recover {
            snapshot: base.to_vec(),
            log_tail: tail.to_vec(),
            renderer_downgrade: None,
            package: None,
        },
    );
    (b, evt)
}

/// Issue #1427 — the snapshot of a long document holds its last step or two:
/// an Undo that went behind them live takes nothing back in the replay, and
/// what it had brought back is gone. It is counted, so an older base is tried
/// (`recovery-plan.ts`), whose longer tail makes the step again.
#[test]
fn an_undo_behind_the_steps_of_the_base_is_counted() {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    s.run(open_text(&["line"; 1_300].join("\n")));
    let older = s.e.snapshot_bytes().expect("the older snapshot");
    let behind_older = s.journal.len();
    s.run(Command::DeleteRange {
        range: BridgeLogicalRange {
            start: bpos_top(3, 0),
            end: bpos_top(9, 0),
        },
    });
    let newest = s.e.snapshot_bytes().expect("the newest snapshot");
    let behind_newest = s.journal.len();
    let deleted = s.text();
    s.run(Command::Undo);
    let whole = s.text();
    assert_ne!(deleted, whole);

    let (cold, evt) = recover_from(&newest, &s.journal[behind_newest..]);
    assert_eq!(counts(&evt), (0, 0, 1, 0), "{evt:?}");
    assert_eq!(cold.undo.current().to_plain_text(), deleted);

    let (cold, evt) = recover_from(&older, &s.journal[behind_older..]);
    assert_eq!(counts(&evt), (2, 0, 0, 0), "{evt:?}");
    assert_eq!(cold.undo.current().to_plain_text(), whole);
}

/// Issue #1427 — typing and deleting that go on behind the base belong to the
/// step they began in, and no pause ends it: live one Undo took back all of it,
/// the replay from that base has only the rest. That is counted too; the older
/// base has the whole step.
#[test]
fn an_undo_of_a_step_the_base_cuts_in_two_is_counted() {
    let erase = || Command::DeleteAtCaret {
        forward: true,
        by_word: false,
    };
    for (first, rest) in [(type_text("ab"), type_text("cd")), (erase(), erase())] {
        let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
        s.run(open_text(&["line"; 1_300].join("\n")));
        let whole = s.text();
        let older = s.e.snapshot_bytes().expect("the older snapshot");
        let behind_older = s.journal.len();
        s.run(first);
        let half = s.text();
        assert_ne!(half, whole);
        let newest = s.e.snapshot_bytes().expect("the newest snapshot");
        let behind_newest = s.journal.len();
        s.run(rest);
        s.run(Command::Undo);
        assert_eq!(s.text(), whole, "one step");

        let (cold, evt) = recover_from(&newest, &s.journal[behind_newest..]);
        assert_eq!(cold.undo.current().to_plain_text(), half);
        assert_eq!(counts(&evt), (1, 0, 1, 0), "{evt:?}");

        let (cold, evt) = recover_from(&older, &s.journal[behind_older..]);
        assert_eq!(cold.undo.current().to_plain_text(), whole);
        assert_eq!(counts(&evt), (3, 0, 0, 0), "{evt:?}");
    }
}

/// `count` lines, and a step of its own in each of the first `steps`.
fn long_session(count: usize, steps: u32) -> Session {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    s.run(open_text(&vec!["line"; count].join("\n")));
    for line in 0..steps {
        s.run(caret_at(line, 4));
        s.run(type_text("!"));
    }
    assert_eq!(s.e.undo.depth(), steps + 1);
    s
}

fn caret_at(line: u32, offset: u32) -> Command {
    let at = || bpos_top(line, offset);
    Command::SetSelection {
        range: BridgeLogicalRange {
            start: at(),
            end: at(),
        },
        caret: at(),
    }
}

/// [`state_parts`] but the depth of the history, which a base cuts.
fn shown_state(e: &Engine) -> Vec<Vec<u8>> {
    let mut parts = state_parts(e).to_vec();
    assert_eq!(parts.pop(), Some(e.undo.depth().to_le_bytes().to_vec()));
    parts
}

/// Issue #1428 — a run of Ctrl+Z leads out of the history the base holds, and
/// Ctrl+Y as often leads back into it. Wherever the journal ends the replay
/// stands where the live session did, or says that it does not.
#[test]
fn a_way_out_of_the_base_and_back_loses_nothing() {
    let mut s = long_session(1_000, 6);
    let base = s.e.snapshot_bytes().expect("a snapshot");
    assert_eq!(s.e.snapshot_undo_window(), (1, 0));
    let behind = s.journal.len();
    let mut live = vec![shown_state(&s.e)];
    for step in 0..10 {
        s.run(if step < 5 {
            Command::Undo
        } else {
            Command::Redo
        });
        live.push(shown_state(&s.e));
    }
    for (rows, live) in live.iter().enumerate() {
        let (cold, evt) = recover_from(&base, &s.journal[behind..behind + rows]);
        let outside = (2..=8).contains(&rows);
        let lost = if outside { rows as u32 - 1 } else { 0 };
        let applied = rows as u32 - lost;
        assert_eq!(counts(&evt), (applied, 0, lost, 0), "{rows} rows");
        assert_eq!(shown_state(&cold) == *live, !outside, "{rows} rows");
    }
}

/// Issues #1428 / #1354 — the way out of the base leads into the story the step
/// was made in, and the way back ends there, though the base holds no step at
/// all.
#[test]
fn the_way_back_into_the_base_ends_where_the_step_was_made() {
    let mut s = long_session(2_600, 1);
    s.run(Command::EnterHeaderFooter {
        page: 0,
        area: HeaderFooterArea::Header,
        slot: None,
    });
    s.run(type_text("head"));
    s.run(Command::ExitHeaderFooter);
    s.run(caret_at(3, 2));
    let base = s.e.snapshot_bytes().expect("a snapshot");
    assert_eq!(s.e.snapshot_undo_window(), (0, 0));
    let behind = s.journal.len();
    let back_and_forth = |s: &mut Session, between: &[Command]| {
        s.run(Command::Undo);
        assert!(s.e.story_active(), "the header is open");
        between.iter().for_each(|cmd| drop(s.run(cmd.clone())));
        s.run(Command::Redo);
        assert!(s.e.story_active());
        assert_eq!(s.e.selection.as_ref().expect("a caret").caret.offset, 4);
        let (cold, evt) = recover_from(&base, &s.journal[behind..]);
        let applied = (s.journal.len() - behind) as u32;
        assert_eq!(counts(&evt), (applied, 0, 0, 0), "{evt:?}");
        assert!(shown_state(&cold) == shown_state(&s.e), "{between:?}");
    };
    back_and_forth(&mut s, &[]);
    back_and_forth(&mut s, &[Command::ExitHeaderFooter, caret_at(5, 1)]);
}

/// Issue #1428 — a base that was taken after a run of Ctrl+Z holds the next
/// step or two that Ctrl+Y brings back. Those behind them are counted; the base
/// in front of the steps has them all.
#[test]
fn a_redo_beyond_the_steps_of_the_base_is_counted() {
    let mut s = long_session(1_000, 0);
    let older = s.e.snapshot_bytes().expect("the older snapshot");
    let behind_older = s.journal.len();
    for line in 0..6 {
        s.run(caret_at(line, 4));
        s.run(type_text("!"));
    }
    (0..6).for_each(|_| drop(s.run(Command::Undo)));
    let newest = s.e.snapshot_bytes().expect("the newest snapshot");
    assert_eq!(s.e.snapshot_undo_window(), (0, 2));
    let behind_newest = s.journal.len();
    (0..4).for_each(|_| drop(s.run(Command::Redo)));

    let (_, evt) = recover_from(&newest, &s.journal[behind_newest..]);
    assert_eq!(counts(&evt), (2, 0, 2, 0), "{evt:?}");
    let (cold, evt) = recover_from(&older, &s.journal[behind_older..]);
    assert_eq!(counts(&evt), (22, 0, 0, 0), "{evt:?}");
    assert!(shown_state(&cold) == shown_state(&s.e));
}

/// Issue #1428 — who came back from a base can take back no more than it
/// holds. A Ctrl+Z that found nothing there is no step for the next replay.
#[test]
fn a_step_that_was_none_is_journalled_as_none() {
    let base = long_session(1_000, 3).e.snapshot_bytes();
    let base = base.expect("a snapshot");
    let (cold, _) = recover_from(&base, &[]);
    let mut s = Session::new(cold);
    let undo = Command::Undo;
    for cmd in [undo.clone(), undo.clone(), undo, Command::Redo] {
        s.run(cmd);
    }
    let (again, evt) = recover_from(&base, &s.journal);
    assert_eq!(counts(&evt), (4, 0, 0, 0), "{evt:?}");
    assert!(shown_state(&again) == shown_state(&s.e));
}

/// Issue #1427 — Ctrl+Z with nothing to take back is journalled too. Where
/// the base holds every step there was, it is no loss and nobody is told.
#[test]
fn an_undo_with_nothing_to_take_back_is_no_loss() {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    s.run(open_text("line"));
    let base = s.e.snapshot_bytes().expect("a snapshot");
    let behind = s.journal.len();
    s.run(Command::Undo);
    let (_, evt) = recover_from(&base, &s.journal[behind..]);
    let (_, refused, layout_dependent, _) = counts(&evt);
    assert_eq!((refused, layout_dependent), (0, 0), "{evt:?}");
}

/// Issue #1418 — a snapshot taken while a word is composed does not hold it,
/// and behind that base its end commits nothing. So the engine says that one
/// is open (the worker waits), and from the base in front of it the rows make
/// the word again.
#[test]
fn a_word_is_made_again_from_the_base_in_front_of_its_composition() {
    let mut s = Session::new(tests::test_engine_with_doc(DocumentTree::from_text("")));
    s.run(open_text("line "));
    let before = s.e.snapshot_bytes().expect("a snapshot");
    let behind = s.journal.len();
    assert!(!s.e.composing());
    s.run(Command::BeginComposition { at: None });
    s.run(Command::UpdateComposition {
        text: "ka".to_string(),
        target_range: None,
    });
    assert!(s.e.composing(), "no snapshot now");
    s.run(Command::EndComposition { commit: true });
    assert!(!s.e.composing());
    let live = s.text();
    assert!(live.contains("ka"), "{live:?}");
    let (cold, _) = recover_from(&before, &s.journal[behind..]);
    assert_eq!(cold.undo.current().to_plain_text(), live);
}
