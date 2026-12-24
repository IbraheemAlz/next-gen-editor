//! Issue #898 — what a key does in a formula.
//!
//! A [`MathEditor`] is a formula opened for one edit, with the selection in
//! it. Everything here is about rows and slots; which formula of which story
//! it is, undo, review mode and the file's bytes are the caller's
//! (`engine_wasm::formula_edit`, `format_docx::parts::omml_write`).
//!
//! Typing is Word's: a line of UnicodeMath text becomes structure as it is
//! typed. A space, a closing bracket or an operator ends the operand in front
//! of it, and THAT operand is built up ([`crate::math_build`]); nothing else
//! of the row is touched, so a formula somebody wrote as plain characters
//! stays what it is. The space that built something is used up by it.

use crate::math::{
    MAX_MATH_TEXT, MathArg, MathFormula, MathJustify, MathKind, MathOrigin, MathRun,
};
use crate::math_build::{
    build, characters, ends_operand, expression_start, is_closing, is_open, literal,
    page_sets_space, with_names, without_set_spaces,
};
use crate::math_names;
use crate::math_tree::{Item, Look, Object, Row, Slot, Tree, take_holes};
pub use crate::math_tree::{MathPos, MathSelection, MathTooLarge};
use std::rc::Rc;

/// What an empty formula says (Word's own words).
pub const PLACEHOLDER: &str = "Type equation here.";

/// What Backspace or Delete came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MathDeletion {
    /// Something went.
    Changed,
    /// An object was selected: the next press takes it.
    Selected,
    /// There is nothing on that side.
    Nothing,
    /// The formula is empty: it goes as a whole.
    Formula,
}

/// A formula opened for changing (see the module docs).
#[derive(Debug, Clone)]
pub struct MathEditor {
    tree: Tree,
    selection: MathSelection,
}

/// `(row, first item)` of a place.
type Place = (Vec<u32>, usize);

/// The longest text [`MathEditor::type_text`] takes key by key.
const MAX_KEYS: usize = 256;

impl MathEditor {
    /// `formula` with `selection` in it, moved to where a caret can rest.
    pub fn open(formula: &MathFormula, selection: &MathSelection) -> Self {
        let mut editor = Self {
            tree: Tree::open(formula),
            selection: selection.clone(),
        };
        editor.settle();
        editor
    }

    /// An empty formula.
    pub fn new(display: bool, justify: MathJustify) -> Self {
        let mut editor = Self {
            tree: Tree {
                display,
                justify,
                lines: vec![Slot::new(MathArg::Base, Row::new())],
            },
            selection: MathSelection::default(),
        };
        editor.settle();
        editor
    }

    /// The formula as it is now. One with nothing in it says
    /// [`PLACEHOLDER`], selected, so that the next character takes its place.
    pub fn close(mut self) -> Result<(MathFormula, MathSelection), MathTooLarge> {
        /* In a line of text a break with nothing behind it breaks nothing. */
        let lines = &mut self.tree.lines;
        while !self.tree.display && lines.len() > 1 && lines[lines.len() - 1].row.is_empty() {
            lines.pop();
        }
        if self.tree.lines.iter().all(|line| line.row.is_empty()) {
            let look = Rc::new(Look {
                run: MathRun {
                    italic: false,
                    placeholder: true,
                    ..MathRun::default()
                },
                ..Look::default()
            });
            self.tree.lines.truncate(1);
            self.tree.lines[0].row = characters(PLACEHOLDER, &look);
            self.selection = MathSelection::default();
        }
        self.settle();
        Ok((self.tree.close()?, self.selection))
    }

    pub fn selection(&self) -> &MathSelection {
        &self.selection
    }

    pub fn select(&mut self, selection: MathSelection) {
        self.selection = selection;
        self.settle();
    }

    /// Nothing was written into the formula yet.
    pub fn is_empty(&self) -> bool {
        self.tree
            .lines
            .iter()
            .all(|line| line.row.iter().all(is_placeholder))
    }

    fn settle(&mut self) {
        self.selection.anchor = self.tree.settled(&self.selection.anchor);
        self.selection.caret = self.tree.settled(&self.selection.caret);
        let caret = &self.selection.caret;
        let row = self.tree.row(&caret.path).map_or(&[][..], Vec::as_slice);
        if !row.is_empty() && row.iter().all(is_placeholder) {
            self.selection = MathSelection {
                anchor: MathPos {
                    path: caret.path.clone(),
                    at: 0,
                },
                caret: self.tree.row_end(&caret.path),
            };
        }
    }

    fn set_caret(&mut self, (path, at): Place) {
        self.selection = MathSelection::caret(MathPos {
            path,
            at: at as u32,
        });
    }

    /* ---- the selected part ---- */

    /// The row and the items the selection covers. Two lines of a formula are
    /// covered from line to line ([`Self::take_lines`]).
    fn covered(&self) -> Option<(Vec<u32>, usize, usize)> {
        let (path, from, to) = Tree::covered(&self.selection.anchor, &self.selection.caret)?;
        let len = self.tree.row(&path)?.len();
        Some((path, from.min(len), to.min(len)))
    }

    /// Whether the selection stands for a rectangle of its own: the items it
    /// covers in one row (`None` for a caret).
    pub fn selected_range(&self) -> Option<MathSelection> {
        if self.selection.is_caret() {
            return None;
        }
        let place = |path: &[u32], at: usize| MathPos {
            path: path.to_vec(),
            at: at as u32,
        };
        match self.covered() {
            Some((path, from, to)) => Some(MathSelection {
                anchor: place(&path, from),
                caret: place(&path, to),
            }),
            None => {
                let ((a, from), (b, to)) = self.line_ends();
                Some(MathSelection {
                    anchor: place(&[a as u32], from),
                    caret: place(&[b as u32], to),
                })
            }
        }
    }

    /// The ends of a selection over several lines, as items of those lines.
    fn line_ends(&self) -> ((usize, usize), (usize, usize)) {
        let (a, b) = (&self.selection.anchor, &self.selection.caret);
        let (first, last) = match a.path.first() <= b.path.first() {
            true => (a, b),
            false => (b, a),
        };
        let line = |p: &MathPos| p.path.first().copied().unwrap_or(0) as usize;
        let from = first.path.get(1).copied().unwrap_or(first.at) as usize;
        let to = match last.path.get(1) {
            Some(&unit) => unit as usize + 1,
            None => last.at as usize,
        };
        ((line(first), from), (line(last), to))
    }

    /// The selected part as a formula of its own, for the clipboard.
    pub fn selected(&self) -> Option<MathFormula> {
        if self.selection.is_caret() {
            return None;
        }
        let mut lines: Vec<Row> = Vec::new();
        match self.covered() {
            Some((path, from, to)) => lines.push(self.tree.row(&path)?[from..to].to_vec()),
            None => {
                let ((a, from), (b, to)) = self.line_ends();
                for line in a..=b {
                    let row = &self.tree.lines.get(line)?.row;
                    let start = if line == a { from.min(row.len()) } else { 0 };
                    let end = if line == b {
                        to.min(row.len())
                    } else {
                        row.len()
                    };
                    lines.push(row[start.min(end)..end].to_vec());
                }
            }
        }
        let part = Tree {
            display: self.tree.display && lines.len() > 1,
            justify: self.tree.justify,
            lines: lines
                .into_iter()
                .map(|row| Slot::new(MathArg::Base, row))
                .collect(),
        };
        part.close().ok()
    }

    /// Take the selected part out; the caret stays in its place.
    fn take_selected(&mut self) -> Row {
        if self.selection.is_caret() {
            return Row::new();
        }
        if let Some((path, from, to)) = self.covered() {
            let taken = match self.tree.row_mut(&path) {
                Some(row) => row.drain(from..to).collect(),
                None => Row::new(),
            };
            self.set_caret((path, from));
            return taken;
        }
        let ((a, from), (b, to)) = self.line_ends();
        let lines = &mut self.tree.lines;
        let (a, b) = (a.min(lines.len() - 1), b.min(lines.len() - 1));
        let to = to.min(lines[b].row.len());
        let tail = lines[b].row.split_off(to);
        let from = from.min(lines[a].row.len());
        let mut taken = lines[a].row.split_off(from);
        for line in lines.drain(a + 1..=b) {
            taken.extend(line.row);
        }
        lines[a].row.extend(tail);
        self.set_caret((vec![a as u32], from));
        taken
    }

    /* ---- putting something in ---- */

    /// How a character typed at the caret looks: like the one before it, else
    /// like the one behind it, else as the formula's letters do. Ordinary
    /// text goes on only inside itself.
    fn look(&self) -> Rc<Look> {
        let MathPos { path, at } = &self.selection.caret;
        let at = *at as usize;
        let Some(slot) = self.tree.slot(path) else {
            return Rc::default();
        };
        let of = |item: Option<&Item>| match item {
            Some(Item::Char(_, look)) if !look.run.placeholder => Some(look.clone()),
            _ => None,
        };
        let before = of(at.checked_sub(1).and_then(|i| slot.row.get(i)));
        let behind = of(slot.row.get(at));
        let inside_text = before.as_ref().is_some_and(|l| l.run.normal_text)
            && behind.as_ref().is_some_and(|l| l.run.normal_text);
        let math = |look: &Rc<Look>| !look.run.normal_text || inside_text;
        if let Some(look) = before.filter(math).or(behind.filter(math)) {
            let look = Look::plain(&look);
            if !look.run.literal {
                return look;
            }
            let mut look = look.as_ref().clone();
            look.run.literal = false;
            look.origin = MathOrigin::default();
            return Rc::new(look);
        }
        let mut look = Look::default();
        if let Some((object, ..)) = self.tree.owner(path) {
            look.format = object.format;
        }
        look.format.size_step = 0;
        look.run.italic = slot.arg != MathArg::FunctionName;
        Rc::new(look)
    }

    /// Put `items` where the caret is and the caret behind them.
    fn put(&mut self, items: Row) {
        let MathPos { path, at } = self.selection.caret.clone();
        let len = items.len();
        if let Some(row) = self.tree.row_mut(&path) {
            let at = (at as usize).min(row.len());
            row.splice(at..at, items);
            self.set_caret((path, at + len));
        }
    }

    /// Type `text`: characters, and structure where they complete one. `true`
    /// when something was built up, which is an undo step of its own.
    pub fn type_text(&mut self, text: &str) -> Result<bool, MathTooLarge> {
        /* No keys send this much at once (dictation, a script do): it is read
        as a whole, not again from its start for each character. */
        if text.chars().nth(MAX_KEYS).is_some() {
            let text: String = text.chars().filter(|&c| is_typed(c)).collect();
            self.insert_linear(&text)?;
            return Ok(true);
        }
        self.take_selected();
        let mut built = false;
        for c in text.chars() {
            if !is_typed(c) {
                continue;
            }
            /* A no-break space from the keyboard is a space the build-up
            leaves alone. */
            built |= self.type_char(c)?;
        }
        Ok(built)
    }

    /// Type `text` as it is, before anything of it is built up; how many
    /// characters stand in front of the caret for it comes back.
    pub fn type_plain(&mut self, text: &str) -> usize {
        self.take_selected();
        let look = self.look();
        let items: Row = text
            .chars()
            .filter(|&c| is_typed(c))
            .map(|c| Item::Char(c, look.clone()))
            .collect();
        let typed = items.len();
        self.put(items);
        typed
    }

    /// Select the `count` characters in front of the caret.
    pub fn select_before(&mut self, count: usize) {
        let caret = self.selection.caret.clone();
        self.selection.anchor = MathPos {
            at: caret.at.saturating_sub(count as u32),
            path: caret.path,
        };
    }

    fn type_char(&mut self, c: char) -> Result<bool, MathTooLarge> {
        let look = self.look();
        let MathPos { path, at } = self.selection.caret.clone();
        let at = at as usize;
        let Some(row) = self.tree.row_mut(&path) else {
            return Ok(false);
        };
        let quoted = is_quoted(&row[..at]);
        if look.run.normal_text || quoted && c != '"' {
            self.put(vec![Item::Char(c, look)]);
            return Ok(false);
        }
        let mut at = at;
        if let Some((start, name)) = name_before(&row[..at])
            && !c.is_ascii_alphabetic()
        {
            if name.is_empty() {
                /* `\{`: the character itself. */
                if !c.is_whitespace() && !c.is_alphanumeric() {
                    row[start] = Item::Char(c, literal(&look));
                    self.set_caret((path, start + 1));
                    return Ok(false);
                }
            } else if let Some(sign) = math_names::keyword(&name) {
                row.splice(start..at, [Item::Char(sign, look.clone())]);
                at = start + 1;
                self.set_caret((path.clone(), at));
                if c == ' ' {
                    return Ok(true);
                }
            }
        }
        let Some(row) = self.tree.row_mut(&path) else {
            return Ok(false);
        };
        if let Some(Item::Char(first, before)) = at.checked_sub(1).map(|i| &row[i])
            && !before.run.literal
            && !before.run.normal_text
            && let Some(third) = math_names::pair(*first, c)
        {
            row[at - 1] = Item::Char(third, look);
            return Ok(false);
        }
        /* `a + b`: the page sets the space beside an operator. */
        let typed = Item::Char(c, look.clone());
        let spaces = match c {
            ' ' => 0,
            _ => row[..at].iter().rev().take_while(|i| is_space(i)).count(),
        };
        if spaces > 0 && !quoted && page_sets_space(&row[..at - spaces], Some(&typed)) {
            row.drain(at - spaces..at);
            at -= spaces;
            self.set_caret((path.clone(), at));
        }
        let Some(row) = self.tree.row_mut(&path) else {
            return Ok(false);
        };
        let mut built = false;
        if ends_operand(c, row[..at].last()) || quoted {
            let start = match quoted {
                false => expression_start(row, at),
                true => row[..at].iter().rposition(is_quote).unwrap_or(at),
            };
            let mut part = row[start..at].to_vec();
            if quoted {
                part.push(Item::Char(c, look.clone()));
            }
            let result = build(part, true, c == ' ')?;
            /* `_a^b` waits for its base behind the space. */
            let waits = c == ' '
                && matches!(result.row.as_slice(), [Item::Object(o)] if o.lacks_its_base());
            if result.objects > 0 && !waits {
                let mut new = result.row;
                let holes = take_holes(&mut new);
                let len = new.len();
                row.splice(start..at, new);
                let hole = holes.first().map(|hole| absolute(&path, start, hole));
                built = true;
                let in_hole = c == ' ' || matches!(c, '-' | '−' | '+' | '±' | '∓' | '¬');
                self.set_caret(match hole {
                    Some(hole) if in_hole => hole,
                    _ => (path, start + len),
                });
                if c == ' ' || quoted {
                    return Ok(true);
                }
            }
        }
        let MathPos { path, at } = &self.selection.caret;
        let at = *at as usize;
        if c == ' '
            && !built
            && let Some(row) = self.tree.row(path)
            && page_sets_space(&row[..at], row.get(at))
        {
            return Ok(false);
        }
        let left = is_closing(c) && self.leave_to_close();
        /* The look where the caret is NOW: it may have gone into a slot. */
        let look = if built || left { self.look() } else { look };
        self.put(vec![Item::Char(c, look)]);
        Ok(built)
    }

    /// `(sin x)`: the bracket about to be typed closes the one in front of the
    /// object whose slot the caret ends, so the caret goes behind the object.
    /// `false` when the slot has an open one itself, or nothing has.
    fn leave_to_close(&mut self) -> bool {
        let caret = self.selection.caret.clone();
        let (mut path, mut at) = (caret.path.as_slice(), caret.at as usize);
        while let Some(row) = self.tree.row(path) {
            if is_open(&row[..at.min(row.len())]) {
                let left = path != caret.path;
                if left {
                    self.set_caret((path.to_vec(), at));
                }
                return left;
            }
            let ends = at >= row.len();
            match self.tree.owner(path).filter(|_| ends) {
                /* A cell may hold an interval, `]0,1)`. */
                Some((object, above, unit, _)) if object.cell(0).is_none() => {
                    (path, at) = (above, unit + 1);
                }
                _ => return false,
            }
        }
        false
    }

    /// Insert `linear` built up: a structure of the gallery, a symbol, pasted
    /// text. `⬚` is an empty slot; what was selected goes into the first one,
    /// and the caret into the next, else behind it all.
    pub fn insert_linear(&mut self, linear: &str) -> Result<(), MathTooLarge> {
        if linear.len() > MAX_MATH_TEXT {
            return Err(MathTooLarge);
        }
        let look = self.look();
        let selected = match self.is_empty() {
            true => {
                self.take_selected();
                Row::new()
            }
            false => self.take_selected(),
        };
        let line = linear.replace(['\r', '\n', '\t', '\u{2028}', '\u{2029}'], " ");
        let typed = without_set_spaces(with_names(characters(&line, &look)));
        let mut row = build(typed, false, false)?.row;
        let holes = take_holes(&mut row);
        let MathPos { path, at } = self.selection.caret.clone();
        self.put(row);
        let mut places = holes.iter().map(|h| absolute(&path, at as usize, h));
        let mut next = places.next();
        if let (Some(first), false) = (&next, selected.is_empty()) {
            let after = self.selection.clone();
            self.set_caret(first.clone());
            let len = selected.len();
            self.put(selected);
            let (row, unit) = first.clone();
            next = places.next().map(|place| moved_by(place, &row, unit, len));
            if next.is_none() {
                self.selection = after;
            }
        }
        if let Some(place) = next {
            self.set_caret(place);
        }
        Ok(())
    }

    /// Insert the rows of another formula (a pasted one).
    pub fn insert_formula(&mut self, formula: &MathFormula) {
        self.take_selected();
        let mut row = Row::new();
        for line in Tree::open(formula).lines {
            row.extend(line.row.into_iter().filter(|i| !is_placeholder(i)));
        }
        /* Its elements are another file's: these bytes do not hold them. */
        forget_origins(&mut row);
        self.put(row);
    }

    /* ---- taking something out ---- */

    /// Backspace (`forward`: Delete), or its word form.
    pub fn delete(&mut self, forward: bool, word: bool) -> MathDeletion {
        if self.is_empty() {
            return MathDeletion::Formula;
        }
        if !self.selection.is_caret() {
            self.take_selected();
            return MathDeletion::Changed;
        }
        let caret = self.selection.caret.clone();
        let at = caret.at as usize;
        let Some(row) = self.tree.row(&caret.path) else {
            return MathDeletion::Nothing;
        };
        let beside = match forward {
            true => row.get(at),
            false => at.checked_sub(1).and_then(|i| row.get(i)),
        };
        let Some(item) = beside else {
            return self.delete_at_edge(forward);
        };
        let whole = matches!(item, Item::Object(object) if !object.is_blank());
        let to = match word && !whole {
            true => self.tree.word_step(&caret, forward),
            false => self.tree.extend(&caret, forward),
        };
        let Some(to) = to.filter(|to| to.path == caret.path) else {
            return MathDeletion::Nothing;
        };
        self.selection = MathSelection {
            anchor: caret,
            caret: to,
        };
        if whole {
            return MathDeletion::Selected;
        }
        self.take_selected();
        MathDeletion::Changed
    }

    /// Backspace at the start of a slot takes the structure away and keeps
    /// what was written in it; Delete at the end of one never does.
    fn delete_at_edge(&mut self, forward: bool) -> MathDeletion {
        let path = self.selection.caret.path.clone();
        let Some((object, above, unit, slot)) = self.tree.owner(&path) else {
            return self.join_lines(path.first().map_or(0, |&l| l as usize), forward);
        };
        let above = above.to_vec();
        let whole = MathSelection {
            anchor: MathPos {
                path: above.clone(),
                at: unit as u32,
            },
            caret: MathPos {
                path: above.clone(),
                at: unit as u32 + 1,
            },
        };
        if object.is_blank() {
            self.selection = whole;
            self.take_selected();
            return MathDeletion::Changed;
        }
        let arg = object.slots[slot].arg;
        match &object.kind {
            /* Rows and terms side by side are joined. */
            MathKind::EquationArray { .. } | MathKind::Delimiters { .. }
                if object.slots.len() > 1 =>
            {
                let first = match forward {
                    true if slot + 1 < object.slots.len() => slot,
                    false if slot > 0 => slot - 1,
                    _ => return MathDeletion::Nothing,
                };
                let Some(object) = self.tree.object_mut(&above, unit) else {
                    return MathDeletion::Nothing;
                };
                let second = object.slots.remove(first + 1);
                let at = object.slots[first].row.len();
                object.slots[first].row.extend(second.row);
                let mut path = above;
                path.extend([unit as u32, first as u32]);
                self.set_caret((path, at));
                MathDeletion::Changed
            }
            MathKind::Matrix { .. } => self.delete_cells(&above, unit, slot, whole),
            _ if forward => MathDeletion::Nothing,
            /* In front of the base of `x^2` is in front of all of it. */
            MathKind::Scripts if arg == MathArg::Base => {
                self.set_caret((above, unit));
                self.delete(false, false)
            }
            MathKind::Nary { .. } | MathKind::PreScripts => {
                self.selection = whole;
                MathDeletion::Selected
            }
            MathKind::Scripts => {
                self.take_script(above, unit, slot);
                MathDeletion::Changed
            }
            _ => {
                self.dissolve(above, unit, slot);
                MathDeletion::Changed
            }
        }
    }

    fn join_lines(&mut self, line: usize, forward: bool) -> MathDeletion {
        let first = match forward {
            true if line + 1 < self.tree.lines.len() => line,
            false if line > 0 => line - 1,
            _ => return MathDeletion::Nothing,
        };
        let second = self.tree.lines.remove(first + 1);
        let at = self.tree.lines[first].row.len();
        self.tree.lines[first].row.extend(second.row);
        self.set_caret((vec![first as u32], at));
        MathDeletion::Changed
    }

    /// The object's slots in one row, where it stood.
    fn dissolve(&mut self, above: Vec<u32>, unit: usize, slot: usize) {
        let Some(row) = self.tree.row_mut(&above) else {
            return;
        };
        let Some(Item::Object(object)) = row.get_mut(unit) else {
            return;
        };
        let slots = std::mem::take(&mut object.slots);
        let at: usize = slots[..slot].iter().map(|s| s.row.len()).sum();
        row.splice(unit..=unit, slots.into_iter().flat_map(|s| s.row));
        self.set_caret((above, unit + at));
    }

    /// A script goes and what it said stands behind its base.
    fn take_script(&mut self, above: Vec<u32>, unit: usize, slot: usize) {
        let Some(object) = self.tree.object_mut(&above, unit) else {
            return;
        };
        if object.slots.len() < 3 {
            return self.dissolve(above, unit, slot);
        }
        let script = object.slots.remove(slot);
        if let Some(row) = self.tree.row_mut(&above) {
            row.splice(unit + 1..unit + 1, script.row);
        }
        self.set_caret((above, unit + 1));
    }

    /// A row or a column nothing is written in goes; otherwise the matrix is
    /// selected.
    fn delete_cells(
        &mut self,
        above: &[u32],
        unit: usize,
        slot: usize,
        whole: MathSelection,
    ) -> MathDeletion {
        let Some(object) = self.tree.object_mut(above, unit) else {
            return MathDeletion::Nothing;
        };
        let Some((row, column)) = object.cell(slot) else {
            return MathDeletion::Nothing;
        };
        let rows = object.rows.len();
        let blank = |object: &Object, slot: usize| object.slots[slot].row.is_empty();
        let first = slot - column;
        let cells = object.rows[row];
        let to = if rows > 1 && (first..first + cells).all(|s| blank(object, s)) {
            object.rows.remove(row);
            object.slots.drain(first..first + cells);
            object.slot_of_cell(row.saturating_sub(1), column)
        } else if object.rows.iter().all(|&cells| cells > 1)
            && (0..rows)
                .filter_map(|r| object.slot_of_cell(r, column))
                .all(|s| blank(object, s))
        {
            for r in (0..rows).rev() {
                if let Some(s) = object.slot_of_cell(r, column) {
                    object.slots.remove(s);
                    object.rows[r] -= 1;
                }
            }
            if let MathKind::Matrix { columns, .. } = &mut object.kind
                && column < columns.len()
            {
                columns.remove(column);
            }
            object.slot_of_cell(row, column.saturating_sub(1))
        } else {
            self.selection = whole;
            return MathDeletion::Selected;
        };
        let mut path = above.to_vec();
        path.extend([unit as u32, to.unwrap_or(0) as u32]);
        self.selection = MathSelection::caret(self.tree.row_end(&path));
        MathDeletion::Changed
    }

    /* ---- moving ---- */

    /// An arrow key. `false`: the caret leaves the formula on that side.
    pub fn step(&mut self, forward: bool, extend: bool, word: bool) -> bool {
        if !extend && let Some(range) = self.selected_range() {
            if self.is_empty() {
                return false;
            }
            let end = if forward { range.caret } else { range.anchor };
            self.selection = MathSelection::caret(end);
            return true;
        }
        let caret = &self.selection.caret;
        let to = match (extend, word) {
            (_, true) => self.tree.word_step(caret, forward),
            (true, false) => self.tree.extend(caret, forward),
            (false, false) => self.tree.step(caret, forward),
        };
        let Some(to) = to else {
            return false;
        };
        self.selection.caret = to;
        if !extend {
            self.selection.anchor = self.selection.caret.clone();
        }
        true
    }

    /// Tab: the next slot. `false`: there is none on that side.
    pub fn next_slot(&mut self, forward: bool) -> bool {
        match self.tree.next_slot(&self.selection.caret, forward) {
            Some(to) => {
                self.selection = MathSelection::caret(to);
                true
            }
            None => false,
        }
    }

    /// The row over (`up`) or under the caret's.
    pub fn row_beside(&self, up: bool) -> Option<Vec<u32>> {
        self.tree.row_beside(&self.selection.caret.path, up)
    }

    /// The start (or end) of the caret's line of the formula. `false`: the
    /// caret is there.
    pub fn to_line_edge(&mut self, end: bool, extend: bool) -> bool {
        let line = vec![self.selection.caret.path.first().copied().unwrap_or(0)];
        let to = match end {
            true => self.tree.row_end(&line),
            false => MathPos { path: line, at: 0 },
        };
        if self.selection.caret == to || self.is_empty() {
            return false;
        }
        self.selection.caret = to;
        if !extend {
            self.selection.anchor = self.selection.caret.clone();
        }
        true
    }

    pub fn first_place(&self) -> MathPos {
        self.tree.start()
    }

    pub fn last_place(&self) -> MathPos {
        self.tree.end()
    }

    /// Everything of the formula selected.
    pub fn select_all(&mut self) {
        self.selection = MathSelection {
            anchor: self.tree.start(),
            caret: self.tree.end(),
        };
    }

    /// The word, the number or the object at the caret selected.
    pub fn select_word(&mut self) {
        let caret = self.selection.caret.clone();
        let end = self
            .tree
            .word_step(&caret, true)
            .filter(|to| to.path == caret.path)
            .unwrap_or_else(|| caret.clone());
        let start = self
            .tree
            .word_step(&end, false)
            .filter(|to| to.path == caret.path)
            .unwrap_or(caret);
        self.selection = MathSelection {
            anchor: start,
            caret: end,
        };
        self.settle();
    }

    /// Enter: a new row of an equation array; with `new_line` a new line of a
    /// display formula. `false`: neither is here, Enter is the paragraph's.
    pub fn break_row(&mut self, new_line: bool) -> bool {
        let caret = &self.selection.caret;
        if let Some((object, above, unit, slot)) = self.tree.owner(&caret.path) {
            if !matches!(object.kind, MathKind::EquationArray { .. }) {
                return false;
            }
            let (above, at) = (above.to_vec(), caret.at as usize);
            let Some(object) = self.tree.object_mut(&above, unit) else {
                return false;
            };
            let rest = object.slots[slot].row.split_off(at);
            object
                .slots
                .insert(slot + 1, Slot::new(MathArg::Base, rest));
            let mut path = above;
            path.extend([unit as u32, slot as u32 + 1]);
            self.set_caret((path, 0));
            return true;
        }
        if !new_line || !self.tree.display || self.is_empty() {
            return false;
        }
        self.take_selected();
        let MathPos { path, at } = self.selection.caret.clone();
        let line = path.first().map_or(0, |&l| l as usize);
        let rest = self.tree.lines[line].row.split_off(at as usize);
        self.tree
            .lines
            .insert(line + 1, Slot::new(MathArg::Base, rest));
        self.set_caret((vec![line as u32 + 1], 0));
        true
    }
}

fn is_placeholder(item: &Item) -> bool {
    matches!(item, Item::Char(_, look) if look.run.placeholder)
}

/// What a key or a paste can put into a formula: no control character, no
/// line of its own and no object.
fn is_typed(c: char) -> bool {
    !c.is_control() && !matches!(c, '\u{FFFC}' | '\u{2028}' | '\u{2029}')
}

/// A space between two parts of a formula, not one of a word in it.
fn is_space(item: &Item) -> bool {
    matches!(item, Item::Char(' ', look) if !look.run.normal_text)
}

fn is_quote(item: &Item) -> bool {
    matches!(item, Item::Char('"', look) if !look.run.literal && !look.run.normal_text)
}

/// Is a quotation open at the end of `row`?
fn is_quoted(row: &[Item]) -> bool {
    row.iter().filter(|i| is_quote(i)).count() % 2 == 1
}

/// The `\name` that ends `row`: where its backslash is and its letters.
fn name_before(row: &[Item]) -> Option<(usize, String)> {
    let letters = row
        .iter()
        .rev()
        .take_while(|i| matches!(i, Item::Char(c, _) if c.is_ascii_alphabetic()))
        .count();
    let start = row.len().checked_sub(letters + 1)?;
    let Item::Char('\\', look) = &row[start] else {
        return None;
    };
    if look.run.literal {
        return None;
    }
    let name = row[start + 1..].iter().filter_map(|i| match i {
        Item::Char(c, _) => Some(*c),
        _ => None,
    });
    Some((start, name.collect()))
}

/// A place in a row that was put at item `start` of the row `path`.
fn absolute(path: &[u32], start: usize, (way, unit): &(Vec<u32>, usize)) -> Place {
    let mut to = path.to_vec();
    match way.split_first() {
        None => (to, start + unit),
        Some((&first, rest)) => {
            to.push(start as u32 + first);
            to.extend_from_slice(rest);
            (to, *unit)
        }
    }
}

/// `place` after `len` items were put at item `unit` of `row`.
fn moved_by((mut path, mut at): Place, row: &[u32], unit: usize, len: usize) -> Place {
    if path == row {
        if at >= unit {
            at += len;
        }
    } else if path.starts_with(row) && path[row.len()] as usize >= unit {
        path[row.len()] += len as u32;
    }
    (path, at)
}

fn forget_origins(row: &mut Row) {
    for item in row {
        match item {
            Item::Char(_, look) => {
                if look.origin.0 != 0 {
                    let mut new = look.as_ref().clone();
                    new.origin = MathOrigin::default();
                    *look = Rc::new(new);
                }
            }
            Item::Object(object) => {
                object.origin = MathOrigin::default();
                for slot in &mut object.slots {
                    slot.origin = MathOrigin::default();
                    forget_origins(&mut slot.row);
                }
            }
            Item::Hole => {}
        }
    }
}

#[cfg(test)]
#[path = "math_edit_tests.rs"]
mod tests;
