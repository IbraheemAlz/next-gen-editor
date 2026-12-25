//! Issue #1322 — what the caret meets, said aloud.
//!
//! The keys go into an empty input field, so a screen reader finds nothing to
//! read there. With the reading on ([`Command::SetCaretReading`]) the engine
//! says it: ONE message per command ([`Event::Announcement`] with `spoken`
//! parts), what the command itself announces in front of it. Off, a command
//! costs a look at one `Option`.
//!
//! Said is what screen readers say in a text field: after Left / Right the
//! letter the caret stands in front of (the one it went over on a Mac), after
//! Ctrl + arrows the word, after Up / Down / Home / End the line, after Ctrl +
//! Up / Down the paragraph, with Shift what came into the selection or left
//! it, after Backspace / Delete what went. In front of it stand the places the
//! caret has entered or left since the last message ([`Place`]). Typed letters
//! are not said: a screen reader echoes the keys itself.
//!
//! Every message costs its own paragraph and line, never the document.
//!
//! What is read is the page: a date is today's, whatever is stored of it
//! (`Engine::near_as_shown`, issue #854), and the places are places in that.

use super::*;
use bridge::SpokenPart;
use engine::RevisionKind;

/// The longest stretch that is read out when it is selected or deleted, in
/// bytes; of a longer one the words are counted.
const READ_AT_MOST: u32 = 1000;
/// Blocks a stretch may span and still be looked at letter by letter.
const NEAR_BLOCKS: u32 = 20;

/// The reading, while it is on.
#[derive(Default)]
pub(super) struct Reading {
    /// Forward, what the caret went over is said, not what it stands at.
    passed: bool,
    /// Where the last message left the listener.
    place: Place,
    /// The message the worker has not fetched yet.
    said: Vec<SpokenPart>,
}

/// What a listener knows of the caret's place.
#[derive(Default)]
struct Place {
    story: Option<engine::StoryRef>,
    path: EngineBlockPath,
    heading: Option<u8>,
    item: Option<bridge::A11yListItem>,
    /// The cells the caret is in, outermost first: their table, row, column.
    cells: Vec<(EngineBlockPath, u32, u32)>,
    marks: Marks,
}

/// What the text at a place is besides text.
#[derive(Clone, Default, PartialEq)]
struct Marks {
    /// Where the link begins.
    link: Option<u32>,
    change: Option<RevisionKind>,
    comments: Vec<u32>,
}

impl Marks {
    /// The words for the way from these marks to `now`.
    fn on_the_way_to(&self, now: &Marks, out: &mut Saying) {
        if self.link.is_some() && now.link.is_none() {
            out.words("end of link");
        }
        if self.change.is_some() && now.change.is_none() {
            out.words("end of the change");
        }
        if !self.comments.is_empty() && now.comments.is_empty() {
            out.words("end of the comment");
        }
        if now.comments.iter().any(|id| !self.comments.contains(id)) {
            out.words("comment");
        }
        if let Some(kind) = now.change
            && self.change != now.change
        {
            out.words(match kind {
                RevisionKind::Delete => "deleted",
                RevisionKind::MoveFrom => "moved away",
                RevisionKind::MoveTo => "moved here",
                _ => "inserted",
            });
        }
        if now.link.is_some() && self.link != now.link {
            out.words("link");
        }
    }
}

/// How far a command goes, and so what is said after it.
#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Letter,
    Word,
    Line,
    LineEdge(&'static str),
    Paragraph,
    Edge(&'static str),
    Delete,
    /// Undo and Redo: an edit, but the line it leaves the caret in is new.
    History,
    /// A command that may put the caret anywhere, or nowhere else.
    Other,
}

impl Unit {
    fn of(cmd: &Command) -> Self {
        use MoveDirection as D;
        match cmd {
            Command::MoveCaret { direction, .. } => match direction {
                D::Left | D::Right | D::OutOfEquation => Unit::Letter,
                D::WordLeft | D::WordRight => Unit::Word,
                D::Up | D::Down | D::PageUp | D::PageDown => Unit::Line,
                D::LineHome => Unit::LineEdge("start of line"),
                D::LineEnd => Unit::LineEdge("end of line"),
                D::ParagraphUp | D::ParagraphDown => Unit::Paragraph,
                D::DocHome => Unit::Edge("start"),
                D::DocEnd => Unit::Edge("end"),
                D::NextCell | D::PrevCell => Unit::Other,
            },
            Command::DeleteAtCaret { .. } | Command::DeleteRange { .. } => Unit::Delete,
            Command::Undo | Command::Redo => Unit::History,
            _ => Unit::Other,
        }
    }

    /// Whether the key says something also when the caret stays.
    fn answers_always(self) -> bool {
        !matches!(self, Unit::Delete | Unit::History | Unit::Other)
    }
}

/// The session before a command, for what is said after it.
pub(super) struct Heard {
    unit: Unit,
    selection: Option<SelectionState>,
    seq: u64,
    /// The text before a deletion, and the selection in it.
    text: Option<(DocumentTree, SelectionState)>,
}

/// A message being put together.
#[derive(Default)]
struct Saying {
    parts: Vec<SpokenPart>,
    /// The last part is text that is still going on.
    open: bool,
}

impl Saying {
    fn words(&mut self, text: impl Into<String>) {
        self.open = false;
        self.parts.push(SpokenPart::Words { text: text.into() });
    }

    /// Text of the document, in `languages` ([`text_language::beyond_letters`]);
    /// what follows on text goes on with it, in another voice where it has to.
    fn text(&mut self, more: &str, languages: Vec<String>) {
        let shown = more.chars().filter_map(|c| match c {
            '\t' | '\n' | '\r' | '\u{2028}' => Some(' '),
            '\u{202A}'..='\u{202E}' | '\u{AD}' => None,
            c => Some(c),
        });
        let shown: String = shown.collect();
        if shown.is_empty() {
            return;
        }
        if self.open
            && let Some(SpokenPart::Text {
                text,
                languages: before,
                ..
            }) = self.parts.last_mut()
            && text_language::same_voice(before, &languages, &shown)
        {
            return text.push_str(&shown);
        }
        self.parts.push(SpokenPart::Text {
            text: shown,
            languages,
            goes_on: self.open,
        });
        self.open = true;
    }

    /// "blank", when nothing but spaces has been said since `said`.
    fn or_blank(&mut self, said: usize) {
        let nothing =
            |p: &SpokenPart| matches!(p, SpokenPart::Text { text, .. } if text.trim().is_empty());
        if self.parts[said..].iter().all(nothing) {
            self.parts.truncate(said);
            self.words("blank");
        }
    }

    /// Text of the document that stands for itself.
    fn piece(&mut self, text: &str, languages: Vec<String>) {
        self.open = false;
        self.parts.push(SpokenPart::Text {
            text: text.into(),
            languages,
            goes_on: false,
        });
    }

    /// One letter: by its name where a voice would say nothing, or not what
    /// it is.
    fn letter(&mut self, cluster: &str, languages: Vec<String>) {
        let mut chars = cluster.chars();
        let (first, more) = (chars.next(), chars.next());
        match (first, more) {
            (Some(c), None) => match name_of(c) {
                Some(name) => self.words(name),
                None if c.is_uppercase() => self.words(format!("capital {c}")),
                None => self.piece(cluster, languages),
            },
            _ => {
                let bare: String = cluster.chars().filter(|c| haraka(*c).is_none()).collect();
                if !bare.is_empty() {
                    self.piece(&bare, languages);
                }
                cluster
                    .chars()
                    .filter_map(haraka)
                    .for_each(|name| self.words(name));
            }
        }
    }
}

/// The message as one English sentence.
fn plain(parts: &[SpokenPart]) -> String {
    let mut all = String::new();
    for part in parts {
        let (text, goes_on) = match part {
            SpokenPart::Words { text } => (text, false),
            SpokenPart::Text { text, goes_on, .. } => (text, *goes_on),
        };
        if goes_on {
            all.push_str(text);
            continue;
        }
        if !all.is_empty() {
            all.truncate(all.trim_end().len());
            all.push_str(", ");
        }
        all.push_str(text.trim_start());
    }
    all.truncate(all.trim_end().len());
    all
}

/// An Arabic vowel or reading sign that stands on its letter.
fn haraka(c: char) -> Option<&'static str> {
    Some(match c {
        '\u{64B}' => "fathatan",
        '\u{64C}' => "dammatan",
        '\u{64D}' => "kasratan",
        '\u{64E}' => "fatha",
        '\u{64F}' => "damma",
        '\u{650}' => "kasra",
        '\u{651}' => "shadda",
        '\u{652}' => "sukun",
        '\u{653}' => "madda",
        '\u{654}' => "hamza above",
        '\u{655}' => "hamza below",
        '\u{670}' => "superscript alef",
        _ => return None,
    })
}

/// The name of a character no voice says by itself.
fn name_of(c: char) -> Option<&'static str> {
    if let Some(name) = haraka(c) {
        return Some(name);
    }
    Some(match c {
        ' ' => "space",
        '\t' => "tab",
        '\u{A0}' | '\u{202F}' => "no-break space",
        '\u{2000}'..='\u{200A}' | '\u{3000}' => "wide space",
        '\u{2028}' | '\n' | '\r' => "line break",
        '\u{C}' => "page break",
        '\u{E}' => "column break",
        '\u{AD}' => "optional hyphen",
        '\u{2011}' => "no-break hyphen",
        '\u{200B}' => "zero-width space",
        '\u{200C}' => "zero-width non-joiner",
        '\u{200D}' => "zero-width joiner",
        '\u{200E}' => "left-to-right mark",
        '\u{200F}' => "right-to-left mark",
        '\u{640}' => "kashida",
        '.' => "period",
        ',' => "comma",
        ';' => "semicolon",
        ':' => "colon",
        '?' => "question mark",
        '!' => "exclamation mark",
        '\u{60C}' => "Arabic comma",
        '\u{61B}' => "Arabic semicolon",
        '\u{61F}' => "Arabic question mark",
        '\'' | '\u{2019}' => "apostrophe",
        '\u{2018}' => "opening single quote",
        '"' => "quotation mark",
        '\u{201C}' | '\u{AB}' => "opening quote",
        '\u{201D}' | '\u{BB}' => "closing quote",
        '(' => "opening parenthesis",
        ')' => "closing parenthesis",
        '[' => "opening bracket",
        ']' => "closing bracket",
        '{' => "opening brace",
        '}' => "closing brace",
        '<' => "less than",
        '>' => "greater than",
        '-' => "hyphen",
        '\u{2013}' => "en dash",
        '\u{2014}' => "em dash",
        '\u{2026}' => "ellipsis",
        '/' => "slash",
        '\\' => "backslash",
        '|' => "vertical bar",
        '_' => "underscore",
        '@' => "at sign",
        '#' => "number sign",
        '%' | '\u{66A}' => "percent",
        '&' => "ampersand",
        '*' => "asterisk",
        '+' => "plus",
        '=' => "equals",
        '~' => "tilde",
        '^' => "circumflex",
        '`' => "grave accent",
        '\u{2022}' => "bullet",
        '\u{B7}' => "middle dot",
        _ => return None,
    })
}

/// `n` of something, in words the shell has the Arabic plurals of.
fn count(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

/// A stretch of one paragraph.
#[derive(Clone, Copy)]
struct Stretch<'a> {
    path: &'a EngineBlockPath,
    lo: u32,
    hi: u32,
}

/// The document the caret is in, for reading.
#[derive(Clone, Copy)]
struct Page<'d> {
    doc: &'d DocumentTree,
    walk: CaretWalk<'d>,
    /// The comments of a story are not among [`DocumentTree::comment_ranges`].
    body: bool,
    /// The text alone, without what else it is.
    bare: bool,
}

impl<'d> Page<'d> {
    fn of(doc: &'d DocumentTree, body: bool) -> Self {
        Page {
            doc,
            walk: CaretWalk::of(doc),
            body,
            bare: false,
        }
    }

    /// The comments on the letter at `at`; one on a place is on the letter
    /// behind it.
    fn comments_at(&self, path: &EngineBlockPath, at: u32) -> Vec<u32> {
        use std::cmp::Ordering::{Equal, Greater, Less};
        if !self.body {
            return Vec::new();
        }
        let side = |p: &engine::LogicalPos| p.path.cmp_doc_order(path).then(p.offset.cmp(&at));
        self.doc
            .comment_ranges
            .iter()
            .filter(|r| {
                let (start, end) = (side(&r.start), side(&r.end));
                start != Greater && (end == Greater || (start == Equal && end != Less))
            })
            .map(|r| r.id)
            .collect()
    }

    /// Issue #1362 — the languages of `text`, which stands at `at`, that its
    /// letters do not tell.
    fn languages(
        &self,
        path: &EngineBlockPath,
        p: &engine::Paragraph,
        at: u32,
        text: &str,
    ) -> Vec<String> {
        let own = p.spans.iter().find(|r| r.start <= at && at < r.end);
        let own = own.map(|r| &r.style);
        let look = self
            .doc
            .resolve_text_style_at(path, p.style_id.as_deref(), own);
        text_language::beyond_letters(&look, self.doc.theme.as_deref(), text)
    }

    fn marks_at(&self, path: &EngineBlockPath, p: &engine::Paragraph, at: u32) -> Marks {
        if self.bare {
            return Marks::default();
        }
        Marks {
            link: p
                .followed_links()
                .iter()
                .find(|l| l.start <= at && at < l.end)
                .map(|l| l.start),
            change: a11y_review::change_at(p, at).map(|r| r.kind),
            comments: self.comments_at(path, at),
        }
    }

    /// What the caret at `path` is in, without what the text there is.
    fn place(&self, story: Option<engine::StoryRef>, path: &EngineBlockPath) -> Place {
        let p = self.doc.paragraph_at_path(path);
        let cells = path.steps.iter().enumerate().filter_map(|(i, step)| {
            let engine::PathStep::Cell { row, col } = step else {
                return None;
            };
            let table = EngineBlockPath {
                steps: path.steps[..i].to_vec(),
            };
            let left = self.doc.table_at_path(&table)?.cell_region(*row, *col);
            Some((table, *row, left.map_or(*col, |g| g.left)))
        });
        Place {
            story,
            heading: p.and_then(|p| engine::toc::HeadingLevels::of(self.doc).level(p)),
            item: p.and_then(|p| a11y_delta::a11y_list_item(p, Some(self.walk.hidden))),
            cells: cells.collect(),
            path: path.clone(),
            marks: Marks::default(),
        }
    }

    /// The words for the way from `was` to `now`.
    fn places(&self, was: &Place, now: &Place, out: &mut Saying) {
        let same_story = was.story == now.story;
        let moved = !same_story || was.path != now.path;
        let stays = |t: &EngineBlockPath| same_story && was.cells.iter().any(|(w, ..)| w == t);
        if same_story && was.cells.len() > now.cells.len() {
            out.words("out of the table");
        }
        for (table, ..) in now.cells.iter().filter(|(t, ..)| !stays(t)) {
            if let Some(t) = self.doc.table_at_path(table) {
                out.words(format!(
                    "table with {} and {}",
                    count(t.rows.len(), "row", "rows"),
                    count(t.column_count(), "column", "columns"),
                ));
            }
        }
        if let Some(cell @ (_, row, col)) = now.cells.last()
            && (!same_story || was.cells.last() != Some(cell))
        {
            out.words(format!("row {}, column {}", row + 1, col + 1));
        }
        if let Some(level) = now.heading
            && (moved || was.heading != now.heading)
        {
            out.words(format!("heading {level}"));
        }
        let sign = |place: &Place| {
            let item = place.item.as_ref()?;
            Some((item.marker.clone(), item.checked))
        };
        match (sign(now), sign(was)) {
            /* Issue #1226 — a box to tick has no name of its own. */
            (Some(now), was) if moved || was.as_ref() != Some(&now) => match now {
                (_, Some(true)) => out.words("checked"),
                (_, Some(false)) => out.words("not checked"),
                (marker, None) => out.piece(&marker, Vec::new()),
            },
            (None, Some(_)) if same_story => out.words("out of the list"),
            _ => {}
        }
    }

    /// Read `s`; `marks` is what the listener knows of the text in front of
    /// it, and afterwards of its last letter.
    fn read(&self, s: Stretch<'_>, marks: &mut Marks, by_name: bool, out: &mut Saying) {
        let Some(p) = self.doc.paragraph_at_path(s.path) else {
            return;
        };
        let (lo, hi) = (p.snap_offset(s.lo), p.snap_offset(s.hi));
        if lo >= hi {
            return;
        }
        let hidden = self.walk.hidden.visible_at(self.doc, s.path, p);
        let hides = |at: u32| hidden.hidden().iter().any(|(a, b)| *a <= at && at < *b);
        let objects = a11y_inline_marks(p, A11yScope::BODY, "", self.doc.charts.as_deref());
        let kind_at = |at: u32| {
            p.inline_objects
                .iter()
                .find(|o| o.at == at)
                .map(|o| &o.kind)
        };
        let mut edges = vec![lo, hi];
        edges.extend(p.followed_links().iter().flat_map(|l| [l.start, l.end]));
        edges.extend(p.revisions.iter().flat_map(|r| [r.start, r.end]));
        edges.extend(hidden.hidden().iter().flat_map(|(a, b)| [*a, *b]));
        let whole = |at: u32| {
            let len = p.text.get(at as usize..).and_then(|t| t.chars().next());
            [at, at + len.map_or(0, char::len_utf8) as u32]
        };
        edges.extend(objects.iter().flat_map(|m| whole(m.at)));
        edges.extend(p.inline_objects.iter().flat_map(|o| whole(o.at)));
        edges.extend(
            p.spans
                .iter()
                .filter(|r| names_language(r))
                .flat_map(|r| [r.start, r.end]),
        );
        if self.body {
            let here = |at: &engine::LogicalPos| (at.path == *s.path).then_some(at.offset);
            let ends = self
                .doc
                .comment_ranges
                .iter()
                .flat_map(|r| [&r.start, &r.end]);
            edges.extend(ends.filter_map(here));
        }
        edges.retain(|at| (lo..=hi).contains(at));
        engine::sort::natural(&mut edges);
        edges.dedup();
        let single = by_name && {
            use unicode_segmentation::UnicodeSegmentation;
            let mut clusters = p.text[lo as usize..hi as usize].graphemes(true);
            clusters.next().is_some() && clusters.next().is_none()
        };
        for piece in edges.windows(2) {
            let (a, b) = (piece[0], piece[1]);
            if hides(a) {
                continue;
            }
            let now = self.marks_at(s.path, p, a);
            marks.on_the_way_to(&now, out);
            *marks = now;
            let object = objects.iter().find(|m| m.at == a);
            let languages = |text: &str| self.languages(s.path, p, a, text);
            if let Some(kind) = kind_at(a)
                && let Some(anchor) = kind.note_reference()
            {
                out.words(match anchor.kind {
                    engine::NoteKind::Footnote => "footnote reference",
                    engine::NoteKind::Endnote => "endnote reference",
                });
            } else if let Some(m) = object {
                match &m.object {
                    Some(object) => say_object(object, languages, out),
                    None if single => out.letter(&m.text, languages(&m.text)),
                    None => out.text(&m.text, languages(&m.text)),
                }
            } else {
                let shown = self.walk.hidden.reading_at(self.doc, s.path, |here| {
                    here.displayed(p, a as usize, b as usize)
                        .replace(engine::text_input::OBJECT_SENTINEL, "")
                });
                let languages = languages(&shown);
                match single {
                    true => out.letter(&shown, languages),
                    false => out.text(&shown, languages),
                }
            }
        }
    }

    /// Read what lies between two places; `false`: too much of it.
    fn between(
        &self,
        from: &engine::LogicalPos,
        to: &engine::LogicalPos,
        out: &mut Saying,
    ) -> bool {
        let block = |p: &engine::LogicalPos| match p.path.steps.first() {
            Some(engine::PathStep::Block(i)) => *i,
            _ => 0,
        };
        if block(to).abs_diff(block(from)) > NEAR_BLOCKS {
            return false;
        }
        let targets = self.doc.range_targets(from, to);
        if targets.iter().map(|t| t.hi - t.lo).sum::<u32>() > READ_AT_MOST {
            return false;
        }
        let said = out.parts.len();
        let bare = Page {
            bare: true,
            ..*self
        };
        for (i, t) in targets.iter().enumerate() {
            /* Two paragraphs are two words. */
            if i > 0 && out.open {
                out.text(" ", Vec::new());
            }
            let s = Stretch {
                path: &t.path,
                lo: t.lo,
                hi: t.hi,
            };
            bare.read(s, &mut Marks::default(), true, out);
        }
        if out.parts.len() == said && targets.len() > 1 {
            out.words("paragraph mark");
        }
        true
    }

    /// The word the caret at `off` stands in front of.
    fn word_at(&self, path: &EngineBlockPath, off: u32) -> Option<(u32, u32)> {
        let seen = self.walk.steps(path)?;
        let from = seen.to_visible(off) as usize;
        let to = word_stop_forward(&seen.text, from);
        let len = seen.text.get(from..to)?.trim_end().len();
        if len == 0 {
            return self.letter_at(path, off);
        }
        Some((off, seen.to_stored((from + len) as u32, SeamSide::Before)))
    }

    /// The letter the caret at `off` stands in front of.
    fn letter_at(&self, path: &EngineBlockPath, off: u32) -> Option<(u32, u32)> {
        use unicode_segmentation::UnicodeSegmentation;
        let seen = self.walk.steps(path)?;
        let from = seen.to_visible(off);
        let next = seen.text.get(from as usize..)?.graphemes(true).next()?;
        let to = from + next.len() as u32;
        Some((
            seen.to_stored(from, SeamSide::After),
            seen.to_stored(to, SeamSide::Before),
        ))
    }
}

/// Whether a run may be in another language than the text around it.
fn names_language(run: &engine::StyleRun) -> bool {
    run.style.lang.is_some() || run.style.char_style.is_some()
}

/// An object in the text: what it is and what it shows.
fn say_object(
    object: &bridge::A11yObjectRef,
    languages: impl Fn(&str) -> Vec<String>,
    out: &mut Saying,
) {
    use bridge::A11yObjectKind as K;
    out.words(match object.kind {
        K::Image => "picture",
        K::TextBox => "text box",
        K::Math => "formula",
        K::HorizontalLine => "horizontal line",
        K::PageBreak => "page break",
        K::ColumnBreak => "column break",
    });
    if let Some(alt) = object.alt.as_deref().filter(|a| !a.trim().is_empty()) {
        out.piece(alt, languages(alt));
    }
}

fn stored(pos: &BridgeLogicalPos) -> engine::LogicalPos {
    engine::LogicalPos::new(bridge_to_engine_path(pos.path.clone()), pos.offset)
}

impl Engine {
    /// `Command::SetCaretReading`.
    pub(super) fn do_set_caret_reading(&mut self, on: bool, passed: bool) -> Event {
        self.caret_reading = on.then(|| Reading {
            passed,
            ..Default::default()
        });
        let now = match on {
            true => "Screen reader support is on",
            false => "Screen reader support is off",
        };
        self.announce(AnnouncementPriority::Polite, now);
        self.selection_changed()
    }

    /// The session before `cmd`; `None` while nothing is read out.
    pub(super) fn listen(&mut self, cmd: &Command) -> Option<Heard> {
        self.caret_reading.as_ref()?;
        let unit = Unit::of(cmd);
        let seq = self.mutation_seq;
        Some(self.in_view(|e| {
            let selection = e.selection.clone();
            let deletes = selection.clone().filter(|_| unit == Unit::Delete);
            let text = deletes.map(|mut sel| {
                let doc = e.selection_doc();
                let shown = e.selected_near(&doc, &mut sel);
                (shown.unwrap_or(doc), sel)
            });
            Heard {
                unit,
                selection,
                seq,
                text,
            }
        }))
    }

    /// The text at the ends of `sel`, and between them, as on the page.
    fn selected_near(&self, doc: &DocumentTree, sel: &mut SelectionState) -> Option<DocumentTree> {
        self.near_as_shown(doc, &mut [&mut sel.anchor, &mut sel.caret], NEAR_BLOCKS)
    }

    /// Say what the command left the caret at.
    pub(super) fn say(&mut self, heard: Heard, evt: &Event) {
        if self.caret_reading.is_none() || matches!(evt, Event::Error { .. }) {
            return;
        }
        let edited = self.mutation_seq != heard.seq;
        let words = match evt {
            Event::SelectionChanged {
                selection_words, ..
            } => *selection_words,
            _ => None,
        };
        let (parts, place) = self.in_view(|e| {
            let said = e.what_is_met(&heard, edited, words);
            (said.0.parts, said.1)
        });
        let Some(reading) = self.caret_reading.as_mut() else {
            return;
        };
        reading.place = place;
        if parts.is_empty() {
            return;
        }
        reading.said = std::mem::take(&mut self.pending_announcements)
            .into_iter()
            .map(|(_, text)| SpokenPart::Words { text })
            .chain(parts)
            .collect();
    }

    /// The message about the caret, once.
    pub(super) fn drain_caret_reading(&mut self) -> Option<Event> {
        let spoken = std::mem::take(&mut self.caret_reading.as_mut()?.said);
        (!spoken.is_empty()).then(|| Event::Announcement {
            priority: AnnouncementPriority::Assertive,
            message: plain(&spoken),
            spoken,
        })
    }

    fn what_is_met(&self, heard: &Heard, edited: bool, words: Option<u32>) -> (Saying, Place) {
        let mut out = Saying::default();
        let (Some(reading), Some(sel)) = (&self.caret_reading, &self.selection) else {
            return (out, Place::default());
        };
        let was = &reading.place;
        let story = self.active_story.part();
        let place = self.with_selection_doc(|stored_doc| {
            let elsewhere = was.story != story;
            let before = heard.selection.as_ref();
            let moved = elsewhere
                || before.is_none_or(|b| {
                    b.anchor != sel.anchor || b.caret != sel.caret || b.kind != sel.kind
                });
            /* From here on places in the text as it reads on the page. */
            let (mut sel, mut before) = (sel.clone(), before.cloned());
            let shown = match before.as_mut().filter(|_| !edited && !elsewhere) {
                Some(b) => {
                    let of_both = [&mut sel.anchor, &mut sel.caret, &mut b.anchor, &mut b.caret];
                    self.near_as_shown(stored_doc, &mut { of_both }, NEAR_BLOCKS)
                }
                None => self.selected_near(stored_doc, &mut sel),
            };
            let doc = shown.as_ref().unwrap_or(stored_doc);
            let (sel, before) = (&sel, before.as_ref());
            let caret = stored(&sel.caret);
            let page = Page::of(doc, story.is_none());
            let mut now = page.place(story, &caret.path);
            let selects = sel.anchor != sel.caret;
            let here = |out: &mut Saying| page.places(was, &now, out);
            let mut marks = was.marks.clone();
            let mut reads_on = false;
            match heard.unit {
                Unit::Delete if edited => {
                    self.say_deleted(heard, doc, sel, &mut out);
                    here(&mut out);
                }
                /* What was typed or put in is known to whoever did it; the
                place it leads to may be new. */
                Unit::Other if edited && !elsewhere => {
                    if was.path != now.path {
                        here(&mut out);
                    }
                }
                unit if !moved && !unit.answers_always() && unit != Unit::History => {}
                unit => {
                    here(&mut out);
                    if selects {
                        let before = before.filter(|_| !edited && !elsewhere);
                        self.say_selection(&page, before, sel, words, &mut out);
                    } else {
                        let selected = before.is_some_and(|b| b.anchor != b.caret);
                        if selected && moved && unit.answers_always() {
                            out.words("unselected");
                        }
                        reads_on = self.say_unit(
                            &page,
                            unit,
                            (before.filter(|_| moved), reading.passed),
                            &caret,
                            &mut marks,
                            &mut out,
                        );
                    }
                }
            }
            now.marks = match doc.paragraph_at_path(&caret.path) {
                _ if reads_on => marks,
                Some(p) => page.marks_at(&caret.path, p, caret.offset),
                None => Marks::default(),
            };
            now
        });
        (out, place)
    }

    /// The letter, word, line or paragraph at the caret. `true`: `marks` says
    /// what the listener knows of the text there now.
    fn say_unit(
        &self,
        page: &Page<'_>,
        unit: Unit,
        (before, passed): (Option<&SelectionState>, bool),
        caret: &engine::LogicalPos,
        marks: &mut Marks,
        out: &mut Saying,
    ) -> bool {
        let path = &caret.path;
        let edge = |at_end: bool| {
            let at = self.with_selection_doc(|doc| story_edge_pos(doc, at_end));
            let caret = self.selection.as_ref().map(|s| &s.caret);
            caret == Some(&self.settled_pos(&at))
        };
        let of_story = |end: bool| match (page.body, end) {
            (true, false) => "start of the document",
            (true, true) => "end of the document",
            (false, false) => "start of the text",
            (false, true) => "end of the text",
        };
        /* A key that leads nowhere says why. */
        if before.is_none() && unit.answers_always() && !matches!(unit, Unit::LineEdge(_)) {
            if edge(true) {
                out.words(of_story(true));
                if matches!(unit, Unit::Letter | Unit::Word) {
                    return false;
                }
            } else if edge(false) {
                out.words(of_story(false));
            }
        }
        let whole = page.walk.text(path);
        let empty = whole.as_ref().is_none_or(|t| t.text.is_empty());
        let one = match unit {
            Unit::Letter => page.letter_at(path, caret.offset),
            Unit::Word => page.word_at(path, caret.offset),
            _ => {
                match unit {
                    Unit::LineEdge(words) => out.words(words),
                    Unit::Edge(side) if before.is_some() => out.words(of_story(side == "end")),
                    _ => {}
                }
                let len = page.doc.paragraph_at_path(path).map_or(0, |p| p.text.len());
                let (lo, hi) = match unit {
                    Unit::Paragraph => (0, len as u32),
                    _ => self.line_at_caret(page).unwrap_or((0, len as u32)),
                };
                let said = out.parts.len();
                page.read(Stretch { path, lo, hi }, &mut Marks::default(), true, out);
                out.or_blank(said);
                return false;
            }
        };
        /* On a Mac: what the caret went over. */
        let gone_over = before
            .filter(|_| passed)
            .map(|b| stored(&b.caret))
            .filter(|b| b.path == *path && b.offset < caret.offset)
            .map(|b| (b.offset, caret.offset));
        match gone_over.or(one) {
            Some((lo, hi)) => page.read(Stretch { path, lo, hi }, marks, true, out),
            None => {
                marks.on_the_way_to(&Marks::default(), out);
                *marks = Marks::default();
                out.words(if empty { "blank" } else { "end of paragraph" });
            }
        }
        true
    }

    /// The bytes of the line the caret is drawn on, as `page` has them.
    fn line_at_caret(&self, page: &Page<'_>) -> Option<(u32, u32)> {
        let caret = &self.selection.as_ref()?.caret;
        let geom = self.geometry_at_caret(caret).ok()?;
        let line = caret_line(&geom, caret, self.caret_line_hint)?;
        let path = bridge_to_engine_path(caret.path.clone());
        let shown = page.doc.paragraph_at_path(&path)?;
        self.with_selection_doc(|doc| {
            let p = doc.paragraph_at_path(&path)?;
            let at = |offset: u32| p.offset_after_update(shown, offset);
            Some((at(line.start_byte), at(line.end_byte)))
        })
    }

    /// What came into the selection, and what left it.
    fn say_selection(
        &self,
        page: &Page<'_>,
        before: Option<&SelectionState>,
        sel: &SelectionState,
        words: Option<u32>,
        out: &mut Saying,
    ) {
        if let SelectionKind::TableCells {
            from_row,
            from_col,
            to_row,
            to_col,
            ..
        } = &sel.kind
        {
            let cells = (from_row.abs_diff(*to_row) + 1) * (from_col.abs_diff(*to_col) + 1);
            if cells > 1 {
                return out.words(format!("{cells} cells selected"));
            }
        }
        let long = |out: &mut Saying| match words {
            Some(n) => out.words(format!("{} selected", count(n as usize, "word", "words"))),
            None => out.words("selected"),
        };
        let mut say = |from: &engine::LogicalPos, to: &engine::LogicalPos, how: &str| {
            let (from, to) = if comes_before(to, from) {
                (to, from)
            } else {
                (from, to)
            };
            let said = out.parts.len();
            if page.between(from, to, out) {
                if out.parts.len() > said {
                    out.words(how);
                }
            } else {
                long(out);
            }
        };
        let (anchor, now) = (stored(&sel.anchor), stored(&sel.caret));
        let grown_from = before
            .filter(|b| b.anchor == sel.anchor && b.caret != sel.caret)
            .filter(|b| matches!(b.kind, SelectionKind::Linear | SelectionKind::Object { .. }))
            .map(|b| stored(&b.caret));
        let Some(was) = grown_from else {
            return say(&anchor, &now, "selected");
        };
        let side = |p: &engine::LogicalPos| cmp_places(p, &anchor);
        match (side(&was), side(&now)) {
            (a, b) if a != b && a.is_ne() => {
                say(&was, &anchor, "unselected");
                say(&anchor, &now, "selected");
            }
            (_, b) => {
                let grew = cmp_places(&now, &was) == b;
                say(&was, &now, if grew { "selected" } else { "unselected" });
            }
        }
    }

    /// What a deletion took, or marked.
    fn say_deleted(
        &self,
        heard: &Heard,
        doc: &DocumentTree,
        sel: &SelectionState,
        out: &mut Saying,
    ) {
        let Some((text, before)) = &heard.text else {
            return;
        };
        fn len(d: &DocumentTree, path: &EngineBlockPath) -> usize {
            d.paragraph_at_path(path).map_or(0, |p| p.text.len())
        }
        let was = Page::of(text, self.active_story.part().is_none());
        let (a, b) = (stored(&before.anchor), stored(&before.caret));
        let now = stored(&sel.caret);
        let (from, to) = if a != b {
            if comes_before(&b, &a) { (b, a) } else { (a, b) }
        } else if comes_before(&now, &b) {
            (now, b)
        } else if comes_before(&b, &now) {
            (b, now)
        } else {
            let went = len(text, &b.path).saturating_sub(len(doc, &b.path)) as u32;
            let mut to = b.clone();
            to.offset += went;
            (b, to)
        };
        let said = out.parts.len();
        let short = was.between(&from, &to, out);
        if !short {
            let n = text.words_in(&text.range_targets(&from, &to)) as usize;
            out.words(count(n, "word", "words"));
        } else if out.parts.len() == said {
            /* Two paragraphs became one, or a list's marker went. */
            if len(text, &from.path) != len(doc, &from.path) {
                out.words("paragraph mark");
            } else {
                return;
            }
        }
        let stays = |at: &engine::LogicalPos| len(text, &at.path) == len(doc, &at.path);
        let marked = self.tracking_changes && stays(&from) && stays(&to);
        out.words(if marked {
            "marked as deleted"
        } else {
            "deleted"
        });
    }
}

fn cmp_places(a: &engine::LogicalPos, b: &engine::LogicalPos) -> std::cmp::Ordering {
    a.path.cmp_doc_order(&b.path).then(a.offset.cmp(&b.offset))
}

fn comes_before(a: &engine::LogicalPos, b: &engine::LogicalPos) -> bool {
    cmp_places(a, b).is_lt()
}
