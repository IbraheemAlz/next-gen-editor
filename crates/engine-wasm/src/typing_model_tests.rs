//! Typing, deleting and selecting at random in Latin, Arabic and mixed text,
//! as fast as keys can be: after every key the text and the caret are what a
//! plain list of lines says they must be, the way back (Undo) and forth (Redo)
//! goes through the very same texts, and the file saved at the end reads as
//! the page does.

use super::nav_cursor_tests::engine_with;
use super::story_tab_tests::apply;
use super::varied_documents::Rng;
use super::*;
use engine::Block;
use unicode_segmentation::UnicodeSegmentation;

/// A place in the text: the paragraph and the byte.
type At = (usize, usize);

#[derive(Clone, Debug, PartialEq)]
struct Model {
    lines: Vec<String>,
    anchor: At,
    caret: At,
    /// The table cell the lines are in.
    cell: Vec<BridgePathStep>,
}

impl Model {
    fn ends(&self) -> (At, At) {
        (self.anchor.min(self.caret), self.anchor.max(self.caret))
    }

    fn pos(&self, (n, at): At) -> BridgeLogicalPos {
        let mut steps = self.cell.clone();
        steps.push(BridgePathStep::Block { idx: n as u32 });
        BridgeLogicalPos {
            path: BridgeBlockPath { steps },
            offset: at as u32,
        }
    }

    fn select(&self) -> Command {
        let (start, end) = self.ends();
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: self.pos(start),
                end: self.pos(end),
            },
            caret: self.pos(self.caret),
        }
    }

    /// `text` in the place of what is selected, the caret behind it.
    fn put(&mut self, text: &str) {
        let (from, to) = self.ends();
        let head = self.lines[from.0][..from.1].to_string();
        let tail = self.lines[to.0][to.1..].to_string();
        let mut new: Vec<String> = text.split('\n').map(str::to_string).collect();
        new[0].insert_str(0, &head);
        let last = new.len() - 1;
        self.caret = (from.0 + last, new[last].len());
        self.anchor = self.caret;
        new[last].push_str(&tail);
        self.lines.splice(from.0..=to.0, new);
    }

    /// The key Backspace or Delete, letter by letter.
    fn delete(&mut self, forward: bool) {
        if self.anchor == self.caret {
            let (n, at) = self.caret;
            let line = &self.lines[n];
            if !forward && at > 0 && at == number_of_a_note(line) {
                return;
            }
            let other = if forward {
                match line[at..].graphemes(true).next() {
                    Some(letter) => (n, at + letter.len()),
                    None if n + 1 < self.lines.len() => (n + 1, 0),
                    None => return,
                }
            } else {
                match line[..at].graphemes(true).next_back() {
                    Some(letter) => {
                        let last = letter.chars().next_back().expect("a letter");
                        /* A picture of several, or an object, goes with the signs
                        on it. */
                        let one = letter.contains('\u{200d}') || letter.starts_with('\u{fffc}');
                        let alone = is_mark(last) && (!one || last == '\u{200c}');
                        let alone = alone && letter.chars().count() > 1;
                        let gone = if alone { last.len_utf8() } else { letter.len() };
                        (n, (at - gone).max(number_of_a_note(line)))
                    }
                    None if n > 0 => (n - 1, self.lines[n - 1].len()),
                    None => return,
                }
            };
            self.anchor = other;
        }
        self.put("");
    }
}

/// A sign written over or under the letter in front of it, or one between two
/// letters that keeps them apart.
fn is_mark(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{64b}'..='\u{65f}' | '\u{670}' | '\u{200c}')
}

/// What the engine holds, unless the caret has left `cell`.
fn seen(e: &Engine, cell: &[BridgePathStep]) -> Option<Model> {
    let at_of = |p: &BridgeLogicalPos| match p.path.steps.strip_prefix(cell)? {
        [BridgePathStep::Block { idx }] => Some((*idx as usize, p.offset as usize)),
        _ => None,
    };
    let line = |b: &Block| b.as_paragraph().map(|p| p.text.to_string());
    let lines = e.with_selection_doc(|doc| match *cell {
        [
            BridgePathStep::Block { idx },
            BridgePathStep::Cell { row, col },
        ] => {
            let table = doc.blocks[idx as usize].as_table()?;
            let cell = &table.rows[row as usize].cells[col as usize];
            cell.blocks.iter().map(line).collect::<Option<Vec<_>>>()
        }
        _ => doc.blocks.iter().map(line).collect(),
    });
    let sel = e.selection.as_ref()?;
    Some(Model {
        lines: lines?,
        anchor: at_of(&sel.anchor)?,
        caret: at_of(&sel.caret)?,
        cell: cell.to_vec(),
    })
}

fn place(rng: &mut Rng, lines: &[String]) -> At {
    let n = rng.below(lines.len());
    let stops: Vec<usize> = lines[n].grapheme_indices(true).map(|(i, _)| i).collect();
    let stop = rng.below(stops.len() + 1);
    let at = stops.get(stop).copied().unwrap_or(lines[n].len());
    (n, at.max(number_of_a_note(&lines[n])))
}

/// How long the number is that a note begins with.
fn number_of_a_note(line: &str) -> usize {
    match line.starts_with('\u{fffc}') {
        true => '\u{fffc}'.len_utf8(),
        false => 0,
    }
}

/// What must be there after a step.
enum After {
    Exactly(Model),
    /// The text and nothing about the caret.
    Text(Vec<String>),
    /// All of the text but one stretch that touches the caret, in front of it
    /// or behind it, within a paragraph or its end.
    WithoutWord {
        forward: bool,
    },
}

impl After {
    fn fault(&self, before: &Model, now: &Model) -> Option<String> {
        match self {
            Self::Exactly(m) if now.lines != m.lines => {
                Some(format!("the text must be {:?}", m.lines))
            }
            Self::Exactly(m) if (now.anchor, now.caret) != (m.anchor, m.caret) => {
                Some(format!("the caret must be at {:?} {:?}", m.anchor, m.caret))
            }
            Self::Text(lines) if now.lines != *lines => Some(format!("the text must be {lines:?}")),
            Self::WithoutWord { forward } if !without_word(before, now, *forward) => {
                Some("more or less than a word went".to_string())
            }
            _ => None,
        }
    }
}

fn without_word(before: &Model, now: &Model, forward: bool) -> bool {
    let (n, at) = before.caret;
    let edge = match forward {
        true => at == before.lines[n].len(),
        false => at == number_of_a_note(&before.lines[n]),
    };
    if edge || before.anchor != before.caret {
        let mut m = before.clone();
        m.delete(forward);
        return m == *now;
    }
    let (old, new) = (&before.lines[n], &now.lines[n]);
    let gone = old.len() as i64 - new.len() as i64;
    let kept = match forward {
        true => gone > 0 && new[..at] == old[..at] && old[at..].ends_with(&new[at..]),
        false => {
            let left = at as i64 - gone;
            let stays = gone > 0 && left >= 0 && old[at..] == new[left as usize..];
            stays && old.starts_with(&new[..left as usize]) && now.caret == (n, left as usize)
        }
    };
    let others = |m: &Model| {
        let mut lines = m.lines.clone();
        lines.remove(n);
        lines
    };
    kept && others(before) == others(now) && now.anchor == now.caret
}

const TYPED: [&str; 34] = [
    "a",
    "b",
    "word",
    " ",
    " ",
    "A big one ",
    "ك",
    "ب",
    "كتاب",
    "المدينة ",
    "لا",
    "\u{64e}",
    "\u{651}\u{64f}",
    "1",
    "23",
    "٤",
    "٥٦",
    ".",
    "،",
    "(",
    ")",
    "«",
    "»",
    "\"",
    "%",
    "-",
    "/",
    "\t",
    "e\u{301}",
    "\u{301}",
    "ـ",
    "\u{200c}",
    "👩\u{200d}👧",
    "!",
];

fn something(rng: &mut Rng, m: &Model) -> (Command, After) {
    use MoveDirection as D;
    let mut next = m.clone();
    let cmd = match rng.below(24) {
        0..=8 => {
            let text = *rng.pick(&TYPED);
            next.put(text);
            Command::InsertText {
                at: None,
                text: text.to_string(),
            }
        }
        9 | 10 => {
            next.put("\n");
            Command::SplitParagraph { at: None }
        }
        11..=13 => {
            let forward = rng.chance(40);
            next.delete(forward);
            Command::DeleteAtCaret {
                forward,
                by_word: false,
            }
        }
        14 => {
            let text = *rng.pick(&["pasted", "two\nlines", "\nسطر\n", "نص ملصوق", "x\n\ny"]);
            next.put(text);
            Command::PastePlain { text: text.into() }
        }
        15..=18 => {
            next.caret = place(rng, &m.lines);
            next.anchor = match rng.chance(55) {
                true => next.caret,
                false => place(rng, &m.lines),
            };
            next.select()
        }
        _ => {
            let direction = *rng.pick(&[
                D::Left,
                D::Right,
                D::Left,
                D::Right,
                D::Up,
                D::Down,
                D::WordLeft,
                D::WordRight,
                D::LineHome,
                D::LineEnd,
                D::DocHome,
                D::DocEnd,
                D::ParagraphUp,
                D::ParagraphDown,
            ]);
            let extend = rng.chance(40);
            let cmd = Command::MoveCaret { direction, extend };
            return (cmd, After::Text(m.lines.clone()));
        }
    };
    (cmd, After::Exactly(next))
}

/// Whole words, formatting, lists, what an input method composes, a copy.
fn something_more(e: &mut Engine, rng: &mut Rng, m: &Model) -> (Vec<Command>, After) {
    let same = After::Text(m.lines.clone());
    let outdents = |e: &Engine, n: usize| {
        let path = bridge_to_engine_path(m.pos((n, 0)).path);
        e.with_selection_doc(|doc| doc.backspace_outdents_at(&path))
    };
    let item = |e: &Engine| {
        let path = bridge_to_engine_path(m.pos(m.caret).path);
        e.with_selection_doc(|doc| {
            let p = doc.paragraph_at_path(&path).expect("a paragraph");
            p.list_item.is_some()
        })
    };
    let collapsed = m.anchor == m.caret;
    match rng.below(16) {
        0 | 1 => {
            let forward = rng.chance(50);
            if collapsed && !forward && m.caret.1 == 0 && outdents(e, m.caret.0) {
                return (Vec::new(), same);
            }
            let cmd = Command::DeleteAtCaret {
                forward,
                by_word: true,
            };
            (vec![cmd], After::WithoutWord { forward })
        }
        2 => {
            let attr = *rng.pick(&[
                bridge::FormattingToggle::Bold,
                bridge::FormattingToggle::Italic,
                bridge::FormattingToggle::Caps,
                bridge::FormattingToggle::Superscript,
            ]);
            let cmd = Command::ToggleFormatting {
                attr,
                underline_style: None,
            };
            (vec![cmd], After::Exactly(m.clone()))
        }
        3 => {
            let direction = *rng.pick(&[bridge::Direction::Rtl, bridge::Direction::Ltr]);
            let cmd = Command::SetParagraphDirection {
                range: None,
                direction,
            };
            (vec![cmd], After::Exactly(m.clone()))
        }
        4 => {
            let kind = *rng.pick(&[bridge::ListKind::Bullet, bridge::ListKind::Number]);
            (vec![Command::ToggleList { range: None, kind }], same)
        }
        5 | 6 => {
            let show = |text: &str| Command::UpdateComposition {
                text: text.to_string(),
                target_range: None,
            };
            let commit = rng.chance(70);
            let mut next = m.clone();
            if commit {
                next.put("كتا");
            }
            let cmds = vec![
                Command::BeginComposition { at: None },
                show("ك"),
                show("كت"),
                show("كتا"),
                Command::EndComposition { commit },
            ];
            let after = match commit {
                true => After::Exactly(next),
                false => same,
            };
            (cmds, after)
        }
        7 | 8 if !collapsed => {
            /* What is selected, copied and pasted at another place. */
            let reply = apply(e, Command::GetSelectionAsClipboard { include_docx: None });
            let Event::ClipboardPayload { plain, html, .. } = reply else {
                panic!("{reply:?}");
            };
            let (from, to) = m.ends();
            let mut held = Model {
                lines: m.lines[from.0..=to.0].to_vec(),
                anchor: (0, 0),
                caret: (0, 0),
                cell: Vec::new(),
            };
            held.anchor = (to.0 - from.0, to.1);
            held.caret = (to.0 - from.0, held.lines[to.0 - from.0].len());
            held.put("");
            (held.anchor, held.caret) = ((0, 0), (0, from.1));
            held.put("");
            let mut next = m.clone();
            next.caret = place(rng, &m.lines);
            next.anchor = next.caret;
            let there = next.select();
            next.put(&held.lines.join("\n"));
            let paste = match rng.chance(50) {
                true => Command::PastePlain { text: plain },
                false => Command::PasteHtml {
                    html,
                    media: Vec::new(),
                },
            };
            (vec![there, paste], After::Text(next.lines))
        }
        _ => {
            let (cmd, after) = something(rng, m);
            let back = matches!(cmd, Command::DeleteAtCaret { forward: false, .. });
            let enter = matches!(cmd, Command::SplitParagraph { .. });
            let start = collapsed && m.caret.1 == 0;
            let empty = m.lines[m.caret.0].is_empty();
            let leaves = (back && outdents(e, m.caret.0)) || (enter && empty && item(e));
            match start && leaves {
                true => (vec![cmd], same),
                false => (vec![cmd], after),
            }
        }
    }
}

/// `SEEDS=2000 FROM=100` takes that many from there on, `SEED=7` this one.
fn seeds() -> std::ops::Range<u64> {
    let number = |name| {
        std::env::var(name)
            .ok()
            .and_then(|n: String| n.parse().ok())
    };
    let from = number("SEED").or(number("FROM")).unwrap_or(1);
    let many = match number("SEED") {
        Some(_) => 1,
        None => number("SEEDS").unwrap_or(40),
    };
    from..from + many
}

const BEGINNINGS: [&str; 4] = [
    "",
    "The quick brown fox (12) jumps\nover it",
    "كتب المدير «تقريرا» من 3 صفحات\nثم أرسله",
    "مرحبا Hello يا World 2026\n\nنعم, yes",
];

fn undo_steps(e: &Engine) -> usize {
    e.undo.history_window(usize::MAX, usize::MAX).1
}

/// `cmd` so many `times`, from one of `texts` to a later one of them: the text
/// at the end.
fn way<'t>(
    e: &mut Engine,
    cmd: Command,
    (times, cell): (usize, &[BridgePathStep]),
    mut texts: impl Iterator<Item = &'t Vec<String>>,
) -> Result<Vec<String>, String> {
    let mut last = Vec::new();
    for n in 0..times {
        let reply = apply(e, cmd.clone());
        let Event::SelectionChanged { .. } = reply else {
            return Err(format!("{cmd:?}: {reply:?}"));
        };
        let Some(now) = seen(e, cell) else {
            return Err(format!("{cmd:?} {n}: the caret is at {:?}", e.selection));
        };
        if n > 0 && now.lines != last && !texts.any(|t| *t == now.lines) {
            return Err(format!("{cmd:?} from {last:?}\nto {:?}", now.lines));
        }
        last = now.lines;
    }
    Ok(last)
}

/// The file reads as the page does; `times` Undo lead back through `texts` to
/// the first one, as many Redo to the last one.
fn afterwards(
    e: &mut Engine,
    place: Place,
    (times, cell): (usize, &[BridgePathStep]),
    texts: &[Vec<String>],
) -> Result<(), String> {
    let end = texts.last().expect("a text").clone();
    if let Place::Body = place {
        let file = format_docx::save_docx(e.undo.current()).map_err(|e| format!("{e:?}"))?;
        let read = format_docx::read_docx(&file).map_err(|e| format!("{e:?}"))?;
        let line = |b: &Block| b.as_paragraph().map(|p| p.text.to_string());
        let of_file: Vec<_> = read.document.blocks.iter().filter_map(line).collect();
        if of_file != end {
            return Err(format!("the file: {of_file:?}\nthe page: {end:?}"));
        }
    }
    if times == 0 {
        return Ok(());
    }
    let first = way(e, Command::Undo, (times, cell), texts.iter().rev())?;
    if first != texts[0] {
        return Err(format!("Undo ends at {first:?}, not at {:?}", texts[0]));
    }
    let last = way(e, Command::Redo, (times, cell), texts.iter())?;
    if last != end {
        return Err(format!("Redo ends at {last:?}, not at {end:?}"));
    }
    Ok(())
}

/// Where the text is.
#[derive(Clone, Copy, Debug)]
enum Place {
    Body,
    Cell,
    Header,
    Note,
    TextBox,
}

/// An engine with the caret in a new, empty `place`, and the cell it is.
fn engine_in(place: Place) -> (Engine, Vec<BridgePathStep>) {
    let body = match place {
        Place::Body => "",
        _ => "one\ntwo",
    };
    let mut e = engine_with(document(body));
    /* Not the first table of a document that begins with it: Enter in front of
    its text makes room above it. */
    let caret = bpos_top(u32::from(matches!(place, Place::Cell)), 0);
    let range = BridgeLogicalRange {
        start: caret.clone(),
        end: caret.clone(),
    };
    let ok = |e: &mut Engine, cmd: Command| {
        let reply = apply(e, cmd);
        assert!(
            !matches!(reply, Event::Error { .. }),
            "{place:?}: {reply:?}"
        );
    };
    ok(&mut e, Command::SetSelection { range, caret });
    let mut cell = Vec::new();
    match place {
        Place::Body => {}
        Place::Cell => {
            ok(&mut e, Command::InsertTableAtCaret { rows: 2, cols: 2 });
            let at = e
                .selection
                .as_ref()
                .expect("a caret")
                .caret
                .path
                .steps
                .clone();
            cell = at[..2].to_vec();
        }
        Place::Header => {
            let area = bridge::HeaderFooterArea::Header;
            let enter = Command::EnterHeaderFooter {
                page: 0,
                area,
                slot: None,
            };
            ok(&mut e, enter);
        }
        Place::Note => ok(&mut e, Command::InsertFootnote { at: None }),
        Place::TextBox => {
            let cmd = Command::InsertTextBox {
                at: None,
                width_emu: 2_900_000,
                height_emu: 900_000,
            };
            ok(&mut e, cmd);
        }
    }
    (e, cell)
}

/// A paragraph for each line, as if it had been typed.
fn document(text: &str) -> DocumentTree {
    let mut lines = text.split('\n').map(seeded_document);
    let mut doc = lines.next().expect("a line");
    for line in lines {
        doc.blocks.push_back(line.blocks[0].clone());
    }
    doc
}

type Step = fn(&mut Engine, &mut Rng, &Model) -> (Vec<Command>, After);

/// Sixty steps of `step` in `place` for every seed.
fn walks(place: Place, step: Step) {
    let mut wrong = Vec::new();
    'seeds: for seed in seeds() {
        let mut rng = Rng::new(seed);
        let (mut e, cell) = engine_in(place);
        let start = seen(&e, &cell).expect("a caret");
        let text = *rng.pick(&BEGINNINGS);
        apply(&mut e, Command::PastePlain { text: text.into() });
        let mut before = seen(&e, &cell).expect("a caret");
        let first = undo_steps(&e);
        let mut made = vec![format!("{place:?} {start:?}: {:?}", before.lines)];
        let mut texts = vec![before.lines.clone()];
        for _ in 0..60 {
            let steps = undo_steps(&e);
            let (cmds, after) = step(&mut e, &mut rng, &before);
            let mut refused = None;
            for cmd in &cmds {
                if let Event::Error { message, .. } = apply(&mut e, cmd.clone()) {
                    refused = Some(format!("refused: {message}"));
                }
            }
            let Some(now) = seen(&e, &cell) else {
                /* An arrow led out of the cell. */
                made.push(format!("{cmds:?} -> {:?}", e.selection));
                let left = matches!(cmds[..], [Command::MoveCaret { .. }]);
                if left && !cell.is_empty() && undo_steps(&e) == steps {
                    apply(&mut e, before.select());
                    before = seen(&e, &cell).expect("a caret");
                    continue;
                }
                let from = made.len().saturating_sub(3);
                let last = made[from..].join("\n");
                wrong.push(format!("seed {seed}: gone from its place\n{last}"));
                continue 'seeds;
            };
            made.push(format!("{cmds:?} -> {now:?}"));
            let puts = |cmd: &Command| {
                !matches!(
                    cmd,
                    Command::DeleteAtCaret { .. }
                        | Command::MoveCaret { .. }
                        | Command::SetSelection { .. }
                )
            };
            let idle = now.lines == before.lines && undo_steps(&e) != steps;
            let idle = idle && !cmds.iter().any(puts) && !matches!(after, After::Text(_));
            let idle = idle.then(|| "a step to undo, and nothing changed".to_string());
            let broken = e.check_invariants_for_fuzzing().err();
            if texts.last() != Some(&now.lines) {
                texts.push(now.lines.clone());
            }
            let fault = after.fault(&before, &now);
            if let Some(fault) = refused.or(fault).or(broken).or(idle) {
                let from = made.len().saturating_sub(3);
                wrong.push(format!("seed {seed}: {fault}\n{}", made[from..].join("\n")));
                continue 'seeds;
            }
            before = now;
            /* Nor does a key of the test go in front of a note's number. */
            let own = |(n, at): At| (n, at.max(number_of_a_note(&before.lines[n])));
            let ends = (own(before.anchor), own(before.caret));
            if ends != (before.anchor, before.caret) {
                (before.anchor, before.caret) = ends;
                apply(&mut e, before.select());
            }
        }
        let times = undo_steps(&e) - first;
        if let Err(fault) = afterwards(&mut e, place, (times, &cell), &texts) {
            wrong.push(format!("seed {seed}: {fault}"));
        }
    }
    let some = &wrong[..wrong.len().min(8)];
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), some.join("\n\n"));
}

fn letters(_: &mut Engine, rng: &mut Rng, m: &Model) -> (Vec<Command>, After) {
    let (cmd, after) = something(rng, m);
    (vec![cmd], after)
}

#[test]
fn keys_do_what_a_list_of_lines_says() {
    walks(Place::Body, letters);
}

#[test]
fn words_lists_and_copies_do_what_a_list_of_lines_says() {
    walks(Place::Body, something_more);
}

#[test]
fn keys_in_a_cell_do_what_a_list_of_lines_says() {
    walks(Place::Cell, something_more);
}

#[test]
fn keys_in_a_header_do_what_a_list_of_lines_says() {
    walks(Place::Header, something_more);
}

#[test]
fn keys_in_a_note_do_what_a_list_of_lines_says() {
    walks(Place::Note, something_more);
}

#[test]
fn keys_in_a_text_box_do_what_a_list_of_lines_says() {
    walks(Place::TextBox, something_more);
}
