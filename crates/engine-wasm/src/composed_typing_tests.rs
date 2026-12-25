//! Issue #1230 — a letter from a dead key or an input method is typed like any
//! other. Two people write the same: one has a key for every letter, the other
//! composes some of them. After every key both have the same document, the same
//! caret and as many steps to undo; then every step goes back and comes again,
//! and what is typed then lands in the same place. A recovery from the event
//! log makes the same steps.

use super::floating_steps_tests::content;
use super::formula_tests::with_fonts;
use super::story_tab_tests::engine_with;
use super::undo_story_tests::{ok, p, put_caret, type_text};
use super::*;
use bridge::HeaderFooterArea as Area;
use format_docx::test_fixtures::{content_controls_docx, form_fields_docx};

#[derive(Clone)]
enum Key {
    /// Letters with a key of their own, one after the other.
    Letters(&'static str),
    /// A composed text, by what the browser shows until it is there.
    Composed(&'static [&'static str]),
    /// A composition that comes to nothing.
    GivenUp(&'static [&'static str]),
    /// Something else in the middle of a composition (a click): the browser
    /// says behind it that the composition is over.
    Left(&'static [&'static str], Command),
    Do(Command),
}

use Key::{Composed, Do, GivenUp, Left, Letters};

const E: Key = Composed(&["´", "é"]);

fn show(text: &str) -> Command {
    Command::UpdateComposition {
        text: text.into(),
        target_range: None,
    }
}

fn begin() -> Command {
    Command::BeginComposition { at: None }
}

fn end(commit: bool) -> Command {
    Command::EndComposition { commit }
}

fn letters(text: &str) -> Vec<Command> {
    text.chars().map(|c| type_text(&c.to_string())).collect()
}

impl Key {
    /// Whoever has a key for every letter.
    fn typed(&self) -> Vec<Command> {
        match self {
            Letters(text) => letters(text),
            Composed(texts) => vec![type_text(texts[texts.len() - 1])],
            GivenUp(_) => Vec::new(),
            Left(texts, cmd) => vec![type_text(texts[texts.len() - 1]), cmd.clone()],
            Do(cmd) => vec![cmd.clone()],
        }
    }

    /// And whoever has none, as the browser's events reach the engine.
    fn composed(&self) -> Vec<Command> {
        let (texts, meanwhile, commit) = match self {
            Letters(_) | Do(_) => return self.typed(),
            Composed(texts) => (texts, None, true),
            /* The shell says an end with nothing in it, others say no. */
            GivenUp(texts) => (texts, None, texts.last() == Some(&"")),
            Left(texts, cmd) => (texts, Some(cmd.clone()), true),
        };
        let mut cmds = vec![begin()];
        cmds.extend(texts.iter().map(|text| show(text)));
        cmds.extend(meanwhile);
        cmds.push(end(commit));
        cmds
    }
}

/// Everything a person sees or meets with the next key.
#[derive(PartialEq)]
struct Now {
    document: Vec<u8>,
    steps: u32,
    story: StoryTarget,
    selection: Option<(BridgeLogicalPos, BridgeLogicalPos)>,
    waiting: Option<(BridgeLogicalPos, BridgeLogicalPos)>,
    armed: bool,
}

fn now(e: &Engine) -> Now {
    let ends = |s: &SelectionState| (s.anchor.clone(), s.caret.clone());
    Now {
        document: content(e),
        steps: e.undo.depth(),
        story: e.active_story.clone(),
        selection: e.selection.as_ref().map(ends),
        waiting: e.stashed_body_selection.as_ref().map(ends),
        armed: e.pending_format.is_some(),
    }
}

#[track_caller]
fn same(typed: &Engine, composed: &Engine, what: &str) {
    let (a, b) = (now(typed), now(composed));
    assert_eq!(a.steps, b.steps, "{what}: steps");
    let text = |e: &Engine| e.selection_doc().to_plain_text();
    assert_eq!(text(typed), text(composed), "{what}: text");
    assert_eq!(a.selection, b.selection, "{what}: caret");
    assert_eq!(a.waiting, b.waiting, "{what}: caret of the text behind");
    assert!(a.story == b.story, "{what}: story");
    assert_eq!(a.armed, b.armed, "{what}: formatting switched on");
    assert!(a.document == b.document, "{what}: document");
}

struct Writer {
    e: Engine,
    journal: Vec<Command>,
    /// How many of `journal` a snapshot holds.
    snapshots: Vec<(usize, Vec<u8>)>,
}

impl Writer {
    fn new(e: Engine) -> Self {
        let bytes = e.snapshot_bytes().expect("a snapshot");
        Self {
            e,
            journal: Vec::new(),
            snapshots: vec![(0, bytes)],
        }
    }

    fn send(&mut self, cmds: Vec<Command>) {
        for cmd in cmds {
            ok(&mut self.e, cmd.clone());
            self.journal.push(self.e.journal_entry_for(&cmd, true));
        }
    }

    /// The worker takes none while a word is being composed.
    fn take_snapshot(&mut self) {
        assert!(!self.e.composing());
        let bytes = self.e.snapshot_bytes().expect("a snapshot");
        self.snapshots.push((self.journal.len(), bytes));
    }

    /// What a crash now leaves, from every snapshot there is.
    fn recovered(&self) -> Vec<Engine> {
        let back = |(held, snapshot): &(usize, Vec<u8>)| {
            recovered(&self.e, snapshot.clone(), self.journal[*held..].to_vec())
        };
        self.snapshots.iter().map(back).collect()
    }
}

/// The engine that takes the place of `lost`; the page gives it its faces.
fn recovered(lost: &Engine, snapshot: Vec<u8>, log_tail: Vec<Command>) -> Engine {
    let mut e = engine_with(DocumentTree::from_text("stale"));
    let recover = Command::Recover {
        snapshot,
        log_tail,
        renderer_downgrade: None,
        package: None,
    };
    ok(&mut e, recover);
    e.fonts = lost.fonts.clone();
    e
}

/// Take every step back and do it again, side by side, and type then.
#[track_caller]
fn there_and_back(typed: &mut Engine, composed: &mut Engine, what: &str) {
    for (cmd, name) in [(Command::Undo, "undone"), (Command::Redo, "redone")] {
        for step in 1..=typed.undo.depth() {
            ok(typed, cmd.clone());
            ok(composed, cmd.clone());
            same(typed, composed, &format!("{what}, {name} {step}"));
        }
    }
    let half = typed.undo.depth() / 2;
    for _ in 0..half {
        ok(typed, Command::Undo);
        ok(composed, Command::Undo);
    }
    let more = [Composed(&["n", "ñ"]), Letters("o")];
    for key in more {
        for cmd in key.typed() {
            ok(typed, cmd);
        }
        for cmd in key.composed() {
            ok(composed, cmd);
        }
    }
    same(typed, composed, &format!("{what}, typed on"));
}

#[track_caller]
fn compare(place: &str, engines: impl Fn() -> Engine, way: &[Command], script: &str, keys: &[Key]) {
    compare_when(&[false, true], place, engines, way, script, keys);
}

/// [`compare`], with what is typed recorded or not.
#[track_caller]
fn compare_when(
    recorded: &[bool],
    place: &str,
    engines: impl Fn() -> Engine,
    way: &[Command],
    script: &str,
    keys: &[Key],
) {
    for &tracked in recorded {
        /* In a protected form nothing is recorded. */
        if tracked && engines().undo.current().settings.protection.is_some() {
            continue;
        }
        let what = format!("{place}, {script}, recorded: {tracked}");
        let (mut typed, mut composed) = (Writer::new(engines()), Writer::new(engines()));
        for writer in [&mut typed, &mut composed] {
            writer.send(way.to_vec());
            if tracked {
                writer.send(vec![Command::ToggleTrackChanges { enabled: true }]);
            }
        }
        for (i, key) in keys.iter().enumerate() {
            typed.send(key.typed());
            composed.send(key.composed());
            same(&typed.e, &composed.e, &format!("{what}, key {i}"));
            if i == 1 {
                typed.take_snapshot();
                composed.take_snapshot();
            }
        }
        for back in composed.recovered() {
            same(&typed.e, &back, &format!("{what}, recovered"));
            let [mut a] = <[Engine; 1]>::try_from(typed.recovered().split_off(1))
                .unwrap_or_else(|_| panic!("one snapshot in the middle"));
            let mut b = back;
            there_and_back(&mut a, &mut b, &format!("{what}, recovered"));
        }
        there_and_back(&mut typed.e, &mut composed.e, &what);
    }
}

fn enter(area: Area) -> Command {
    Command::EnterHeaderFooter {
        page: 0,
        area,
        slot: None,
    }
}

fn select(from: (u32, u32), to: (u32, u32)) -> Command {
    let caret = bpos_top(to.0, to.1);
    let range = BridgeLogicalRange {
        start: bpos_top(from.0, from.1),
        end: caret.clone(),
    };
    Command::SetSelection { range, caret }
}

fn text_box() -> Command {
    Command::InsertTextBox {
        at: None,
        width_emu: 1_371_600,
        height_emu: 685_800,
    }
}

fn table() -> Command {
    Command::InsertTable {
        at: BridgeBlockPath::top(1),
        rows: 2,
        cols: 2,
    }
}

fn lines() -> DocumentTree {
    DocumentTree::from_blocks(vec![p("Base"), p("second line"), p("the last")])
}

fn arabic() -> DocumentTree {
    let mut line = p("نص عربي هنا");
    if let engine::Block::Paragraph(p) = &mut line {
        p.props.direction = Some(engine::TextDirection::Rtl);
        p.direct_overrides.direction = Some(engine::TextDirection::Rtl);
    }
    DocumentTree::from_blocks(vec![line, p("second line"), p("the last")])
}

fn bold() -> Command {
    Command::ApplyFormatting {
        range: None,
        attrs: bridge::TextAttrsPatch {
            bold: Some(true),
            ..Default::default()
        },
    }
}

fn opened(bytes: Vec<u8>) -> Engine {
    let mut e = with_fonts(engine_with(DocumentTree::from_text("")));
    ok(&mut e, Command::LoadDocx { bytes });
    e
}

/// Where somebody writes: a document, and the way there.
type Place = (&'static str, fn() -> Engine, Vec<Command>);

fn places() -> Vec<Place> {
    fn plain() -> Engine {
        with_fonts(engine_with(lines()))
    }
    fn from_the_right() -> Engine {
        with_fonts(engine_with(arabic()))
    }
    let area = |area| vec![put_caret(1, 6), enter(area)];
    vec![
        ("the end of a line", plain, vec![put_caret(0, 4)]),
        ("the middle of a word", plain, vec![put_caret(1, 3)]),
        ("the start", plain, vec![put_caret(0, 0)]),
        (
            "right to left, inside",
            from_the_right,
            vec![put_caret(0, 4)],
        ),
        ("right to left, end", from_the_right, vec![put_caret(0, 20)]),
        ("over a word", plain, vec![select((0, 1), (0, 4))]),
        (
            "over a word, backwards",
            plain,
            vec![select((0, 4), (0, 1))],
        ),
        ("over two lines", plain, vec![select((0, 2), (1, 3))]),
        ("a cell", plain, vec![table()]),
        ("a header", plain, area(Area::Header)),
        ("a footer", plain, area(Area::Footer)),
        (
            "a cell of a header",
            plain,
            vec![
                enter(Area::Header),
                Command::InsertTable {
                    at: BridgeBlockPath::top(0),
                    rows: 1,
                    cols: 2,
                },
            ],
        ),
        (
            "a footnote",
            plain,
            vec![put_caret(1, 6), Command::InsertFootnote { at: None }],
        ),
        (
            "an endnote",
            plain,
            vec![put_caret(1, 6), Command::InsertEndnote { at: None }],
        ),
        ("a text box", plain, vec![put_caret(1, 6), text_box()]),
        (
            "a list item",
            plain,
            vec![
                put_caret(1, 6),
                Command::ToggleList {
                    range: None,
                    kind: bridge::ListKind::Number,
                },
            ],
        ),
        ("in bold", plain, vec![put_caret(1, 6), bold()]),
        (
            "a formula",
            plain,
            vec![
                put_caret(1, 6),
                Command::InsertEquation {
                    linear: "x".into(),
                    replace: false,
                },
            ],
        ),
    ]
}

/// What people type. A click goes to the start of the line, which is in front
/// of everything that was typed.
fn scripts() -> Vec<(&'static str, Vec<Key>)> {
    let home = || Command::MoveCaret {
        direction: MoveDirection::LineHome,
        extend: false,
    };
    let backspace = || {
        Do(Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        })
    };
    vec![
        (
            "a sentence with accents",
            vec![Letters(" caf"), E, Letters(" est"), E, Letters(" ok")],
        ),
        ("an accent first", vec![E, Letters("t"), E]),
        (
            "given up",
            vec![
                Letters("ab"),
                GivenUp(&["´"]),
                Letters("c"),
                GivenUp(&["´", ""]),
                Letters("d"),
                backspace(),
                GivenUp(&["´"]),
                backspace(),
                E,
            ],
        ),
        (
            "words of an input method",
            vec![
                Composed(&["に", "にほ", "日本"]),
                Composed(&["ご", "語"]),
                Letters("!"),
                Do(Command::SplitParagraph { at: None }),
                Composed(&["ه", "هنا"]),
                Letters(" x"),
            ],
        ),
        (
            "a click",
            vec![
                Letters("ab"),
                Left(&["´", "é"], home()),
                Letters("c"),
                Left(&["´", "é"], home()),
                E,
            ],
        ),
        (
            "a view and a look",
            vec![
                Letters("ab"),
                Left(&["´", "é"], Command::RequestStats),
                Letters("c"),
                Left(&["´", "é"], Command::SetZoom { scale: 1.0 }),
                Letters("d"),
            ],
        ),
    ]
}

/// Whether everything is tried at `place`: at the end of a line and in
/// right-to-left text. Everywhere else it is a part, for all of it takes some
/// minutes: `NGE_COMPOSED_EVERYWHERE=1`.
fn everything_at(place: &str) -> bool {
    matches!(place, "the end of a line" | "right to left, inside")
        || std::env::var_os("NGE_COMPOSED_EVERYWHERE").is_some()
}

#[test]
fn a_composed_letter_is_typed_like_any_other() {
    let scripts = scripts();
    for (nth, (place, engine, way)) in places().into_iter().enumerate() {
        if everything_at(place) {
            for (script, keys) in &scripts {
                compare(place, engine, &way, script, keys);
            }
            continue;
        }
        for (more, tracked) in [(0, false), (3, true)] {
            let (script, keys) = &scripts[(nth + more) % scripts.len()];
            compare_when(&[tracked], place, engine, &way, script, keys);
        }
    }
}

/// A command that takes the caret into another story commits the composition on
/// the way: into its burst, in front of whatever step the command makes.
#[test]
fn a_story_that_is_left_or_entered_while_composing() {
    let words = |cmd: Command| vec![Letters("ab"), Left(&["´", "é"], cmd), Letters("c"), E];
    let first = |cmd: Command| vec![Left(&["´", "é"], cmd), E, Letters("c")];
    for (place, engine, way) in places() {
        let mut leave = vec![("the header is entered", enter(Area::Header))];
        let in_the_body = !matches!(
            place,
            "a header"
                | "a footer"
                | "a cell of a header"
                | "a footnote"
                | "an endnote"
                | "a text box"
        );
        if place == "a header" || place == "a cell of a header" {
            leave.clear();
        }
        /* A formula is left behind it, whatever is put in. */
        if in_the_body && place != "a formula" {
            leave.extend([
                ("a footnote is made", Command::InsertFootnote { at: None }),
                ("an endnote is made", Command::InsertEndnote { at: None }),
                ("a text box is made", text_box()),
            ]);
        } else if !in_the_body {
            leave.push(("the story is left", Command::ExitHeaderFooter));
        }
        for (nth, (script, cmd)) in leave.into_iter().enumerate() {
            let (words, first) = (words(cmd.clone()), first(cmd));
            if everything_at(place) {
                compare(place, engine, &way, script, &words);
                compare(place, engine, &way, script, &first);
                continue;
            }
            let (keys, tracked) = [(&words, false), (&first, true)][nth % 2];
            compare_when(&[tracked], place, engine, &way, script, keys);
        }
    }
}

/// What a content control asks for goes with the first letter, a protected form
/// takes what is typed into its field, and an address becomes a link in a step
/// of its own.
#[test]
fn where_a_letter_does_more_than_stand_there() {
    let scripts = scripts();
    let named = |name: &str| {
        let found = scripts.iter().find(|(script, _)| *script == name);
        found.expect("a script").1.clone()
    };
    let plain = || opened(content_controls_docx(""));
    let doc = plain().undo.current().clone();
    let mut prompts = 0;
    for (i, block) in doc.blocks.iter().enumerate() {
        let Some(line) = block.as_paragraph() else {
            continue;
        };
        for (at, _) in line.text.char_indices() {
            let way = [put_caret(i as u32, at as u32)];
            let mut e = plain();
            ok(&mut e, way[0].clone());
            let sel = e.selection.clone().expect("a selection");
            let depth = e.undo.depth();
            let typable = !matches!(
                super::story_tab_tests::apply(&mut e, type_text("a")),
                Event::Error { .. }
            );
            /* A prompt is one object: the caret in it selects it whole. */
            if sel.is_caret() || !typable || e.undo.depth() == depth {
                continue;
            }
            prompts += 1;
            let what = format!("the prompt in line {i}, at {at}");
            for script in ["an accent first", "a click", "given up"] {
                compare(&what, plain, &way, script, &named(script));
            }
            break;
        }
    }
    assert!(prompts >= 2, "{prompts}");

    const FORMS: &str = "<w:documentProtection w:edit=\"forms\" w:enforcement=\"1\"/>";
    let form = || opened(form_fields_docx(FORMS));
    let way = [put_caret(4, 6)];
    for (script, keys) in [
        ("an accent first", vec![E, Letters("t"), E]),
        ("two and one", vec![Letters("ab"), E, Letters("c")]),
    ] {
        compare("a form field", form, &way, script, &keys);
    }

    let plain = || with_fonts(engine_with(lines()));
    let keys = [
        Letters(" see www.caf"),
        E,
        Letters(".com and"),
        E,
        Letters(" x"),
    ];
    compare("the text", plain, &[put_caret(1, 6)], "an address", &keys);
}

/// Behind a selected picture, in a selected shape and in a selected text box:
/// what comes to nothing leaves no step behind, in the middle of the undone
/// ones neither.
#[test]
fn on_a_selected_object() {
    let objects: [(&str, Command); 2] = [
        (
            "a shape",
            Command::InsertShape {
                at: None,
                shape: bridge::ShapePreset::Rectangle,
                width_emu: 1_371_600,
                height_emu: 685_800,
            },
        ),
        ("a text box", text_box()),
    ];
    let plain = || with_fonts(engine_with(lines()));
    for (what, insert) in objects {
        let way = |tracked| {
            let track = Command::ToggleTrackChanges { enabled: tracked };
            let mut way = vec![put_caret(1, 6), track, insert.clone()];
            if what == "a text box" {
                way.push(Command::StepOut);
            }
            way
        };
        let mut e = plain();
        for cmd in way(false) {
            ok(&mut e, cmd);
        }
        assert!(e.object_is_selected(), "{what}");
        for keys in [
            vec![E, Letters("ab"), E],
            vec![Composed(&["に", "日本"]), Letters("!")],
            vec![Left(&["´", "é"], Command::ExitHeaderFooter), Letters("ab")],
        ] {
            compare(what, plain, &way(false), "typed on", &keys);
        }

        for tracked in [false, true] {
            for texts in [&["´"][..], &["´", ""][..], &[][..]] {
                let mut e = plain();
                for cmd in way(tracked) {
                    ok(&mut e, cmd);
                }
                ok(&mut e, type_text("gone"));
                for _ in 0..2 {
                    ok(&mut e, Command::Undo);
                }
                if what == "a text box" {
                    ok(&mut e, Command::Redo);
                    ok(&mut e, Command::StepOut);
                }
                let mut e = match e.object_is_selected() {
                    true => e,
                    false => panic!("{what}, tracked {tracked}: {:?}", e.selection),
                };
                let (before, can_redo) = (now(&e), e.undo.can_redo());
                let mut journal = vec![begin()];
                journal.extend(texts.iter().map(|t| show(t)));
                journal.push(end(texts.last() == Some(&"")));
                let snapshot = e.snapshot_bytes().expect("a snapshot");
                for cmd in &journal {
                    ok(&mut e, cmd.clone());
                }
                let mut back = recovered(&e, snapshot, journal);
                for (e, how) in [(&mut e, "live"), (&mut back, "recovered")] {
                    let what = format!("{what}, {texts:?}, recorded: {tracked}, {how}");
                    let after = now(e);
                    assert!(after.document == before.document, "{what}: the document");
                    assert_eq!(after.steps, before.steps, "{what}: steps");
                    assert_eq!(e.undo.can_redo(), can_redo, "{what}: what was undone");
                    ok(e, type_text("A"));
                    let text = e.selection_doc().to_plain_text();
                    assert!(text.contains('A') && e.story_active(), "{what}: {text}");
                }
            }
        }
    }
}

/// A click that ends a composition has ended the typing: Undo takes the letter
/// back with the word it was written in, and Redo shows the word, not the place
/// of the click.
#[test]
fn a_composition_left_by_a_click_belongs_to_its_word() {
    let mut e = with_fonts(engine_with(lines()));
    ok(&mut e, put_caret(0, 4));
    let steps = e.undo.depth();
    let composed = [begin(), show("´"), show("é"), put_caret(1, 0), end(true)];
    for cmd in letters(" caf").into_iter().chain(composed) {
        ok(&mut e, cmd);
    }
    let at = |e: &Engine| e.selection.as_ref().map(|s| s.caret.clone());
    let text = |e: &Engine, i| e.undo.current().paragraph_text(i).map(str::to_string);
    assert_eq!(text(&e, 0).as_deref(), Some("Base café"));
    assert_eq!(at(&e), Some(bpos_top(1, 0)), "the click counts");
    assert_eq!(e.undo.depth(), steps + 1);
    ok(&mut e, type_text("x"));
    assert_eq!(e.undo.depth(), steps + 2, "another place, another step");
    for _ in 0..2 {
        ok(&mut e, Command::Undo);
    }
    assert_eq!(text(&e, 0).as_deref(), Some("Base"));
    assert_eq!(at(&e), Some(bpos_top(0, 4)));
    ok(&mut e, Command::Redo);
    assert_eq!(text(&e, 0).as_deref(), Some("Base café"));
    let behind = "Base café".len() as u32;
    assert_eq!(at(&e), Some(bpos_top(0, behind)), "behind what came back");
}

/// The engine stops in the middle of a composition. The browser goes on with it:
/// what it says then is typed into the word it stands in.
#[test]
fn a_crash_in_the_middle_of_a_composition() {
    for (place, engine, way) in places() {
        let mut typed = Writer::new(engine());
        typed.send(way.clone());
        let mut composed = Writer::new(engine());
        composed.send(way);
        typed.send(letters("ab"));
        composed.send(letters("ab"));
        composed.take_snapshot();
        composed.send(vec![begin(), show("´")]);
        typed.send(vec![type_text("é"), type_text("c")]);
        for mut back in composed.recovered() {
            assert!(!back.composing(), "{place}");
            for cmd in [show("é"), end(true), type_text("c")] {
                ok(&mut back, cmd);
            }
            same(&typed.e, &back, place);
            ok(&mut back, Command::Undo);
            let mut again = Writer::new(engine());
            again.send(typed.journal.clone());
            again.send(vec![Command::Undo]);
            same(&again.e, &back, &format!("{place}, undone"));
        }
    }
}

/// Ctrl+Z behind a dead key (Chrome on Linux asks for an Undo then, and says
/// nothing about the composition): in a run of typing the accent goes with the
/// run, on its own it is what there was to take back. Issue #673: it never
/// stays on the page.
#[test]
fn undo_in_the_middle_of_a_composition() {
    for (place, engine, way) in places() {
        for tracked in [false, true] {
            let what = |step: &str| format!("{place}, recorded: {tracked}, {step}");
            let mut plain = Writer::new(engine());
            plain.send(way.clone());
            plain.send(vec![Command::ToggleTrackChanges { enabled: tracked }]);
            let mut dead = Writer::new(engine());
            dead.send(plain.journal.clone());

            /* On its own: the accent, and nothing else. */
            let accent = [begin(), show("´")];
            dead.send([&accent[..], &[Command::Undo]].concat());
            assert!(!dead.e.composing());
            same(&plain.e, &dead.e, &what("an accent alone"));
            /* The browser may say more about it, or that it is over. */
            dead.send(vec![end(true)]);
            same(&plain.e, &dead.e, &what("and its end"));

            plain.send(letters("ab"));
            dead.send(letters("ab"));
            dead.send([&accent[..], &[Command::Undo, end(false)]].concat());
            plain.send(vec![Command::Undo]);
            same(&plain.e, &dead.e, &what("in a run"));
            for back in dead.recovered() {
                same(&plain.e, &back, &what("recovered"));
            }

            /* Redo brings the run back, without the accent. */
            dead.send([&accent[..], &[Command::Redo]].concat());
            plain.send(vec![Command::Redo]);
            same(&plain.e, &dead.e, &what("redone"));
            for writer in [&mut plain, &mut dead] {
                writer.send(vec![type_text("c")]);
            }
            same(&plain.e, &dead.e, &what("typed on"));

            /* And where it has nothing to bring back. */
            dead.send([&accent[..], &[Command::Redo, end(true)]].concat());
            plain.send(vec![Command::Redo]);
            same(&plain.e, &dead.e, &what("nothing redone"));
            for back in dead.recovered() {
                same(&plain.e, &back, &what("recovered at the end"));
            }
        }
    }
}

/// Leaving a locked control for another story commits nothing into it.
#[test]
fn a_locked_control_takes_nothing_on_the_way_out() {
    let mut e = opened(content_controls_docx(""));
    let doc = e.undo.current().clone();
    let mut locked = 0;
    for (i, block) in doc.blocks.iter().enumerate() {
        let Some(line) = block.as_paragraph() else {
            continue;
        };
        for (at, _) in line.text.char_indices() {
            ok(&mut e, put_caret(i as u32, at as u32));
            let before = content(&e);
            let refused = super::story_tab_tests::apply(&mut e, type_text("a"));
            if !matches!(refused, Event::Error { .. }) {
                if content(&e) != before {
                    ok(&mut e, Command::Undo);
                }
                continue;
            }
            locked += 1;
            for cmd in [begin(), show("é"), enter(Area::Header), end(true)] {
                ok(&mut e, cmd);
            }
            ok(&mut e, Command::ExitHeaderFooter);
            let text = |doc: &DocumentTree| doc.to_plain_text();
            assert_eq!(text(e.undo.current()), text(&doc), "line {i}, at {at}");
        }
    }
    assert!(locked > 0);
}
