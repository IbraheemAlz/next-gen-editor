//! Issue #898 — a formula opened for changing, and the places a caret has in
//! one.
//!
//! [`crate::math::MathFormula`] is flat, which is what a model wants. An edit
//! wants rows it can cut and join: a [`Tree`] holds the same formula as rows
//! of [`Item`]s, one per caret step (a character, or a whole object).
//! [`Tree::open`] and [`Tree::close`] are the two ways between them, and
//! `close` is where the bounds of the model are held: what an edit makes is a
//! formula by the model's rules, or it is refused.
//!
//! # A place in a formula
//!
//! [`MathPos`] says which row and how many items in. The row is named by the
//! way down to it (line, then item and slot, …), never by a node number: a
//! run that is split or joined moves no place.

use crate::math::{
    MathArg, MathFormat, MathFormula, MathJustify, MathKind, MathNode, MathOrigin, MathRun,
    is_invisible_operator,
};
use serde::{Deserialize, Serialize};
use std::rc::Rc;

/// A place in a formula: `at` items into the row `path` leads to. `path`
/// holds the line, then for every object on the way down the item it is and
/// which of its slots (its arguments in document order, a matrix's cells row
/// by row).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct MathPos {
    pub path: Vec<u32>,
    pub at: u32,
}

/// Two ends in one formula; `caret` is the one that moves.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct MathSelection {
    pub anchor: MathPos,
    pub caret: MathPos,
}

impl MathSelection {
    pub fn caret(at: MathPos) -> Self {
        Self {
            anchor: at.clone(),
            caret: at,
        }
    }

    pub fn is_caret(&self) -> bool {
        self.anchor == self.caret
    }
}

/// An edit made the formula larger than the model holds one
/// ([`crate::math::MAX_MATH_NODES`] and its like). Nothing was changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MathTooLarge;

/// How the characters of a run look. Its `text` is empty.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Look {
    pub(crate) run: MathRun,
    pub(crate) format: MathFormat,
    pub(crate) origin: MathOrigin,
}

impl Look {
    /// The same look for characters that do not begin at an alignment mark.
    pub(crate) fn plain(look: &Rc<Look>) -> Rc<Look> {
        if !look.run.align_here {
            return look.clone();
        }
        let mut plain = look.as_ref().clone();
        plain.run.align_here = false;
        Rc::new(plain)
    }

    /// Characters of both stand in one run.
    fn joins(&self, next: &Look) -> bool {
        let same = |a: &MathRun, b: &MathRun| {
            a.align_here == b.align_here && a == b
                || a.align_here && {
                    let mut plain = a.clone();
                    plain.align_here = false;
                    plain == *b
                }
        };
        !next.run.align_here
            && self.origin.0 == next.origin.0
            && self.format == next.format
            && same(&self.run, &next.run)
    }
}

/// One caret step of a row.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Item {
    Char(char, Rc<Look>),
    Object(Box<Object>),
    /// Where something is still to be typed: the build-up leaves one in an
    /// argument nobody wrote. Never in a formula ([`take_holes`]).
    Hole,
}

pub(crate) type Row = Vec<Item>;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Object {
    pub(crate) kind: MathKind,
    pub(crate) format: MathFormat,
    pub(crate) origin: MathOrigin,
    pub(crate) slots: Vec<Slot>,
    /// A matrix: how many cells each row has.
    pub(crate) rows: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Slot {
    pub(crate) arg: MathArg,
    pub(crate) format: MathFormat,
    pub(crate) origin: MathOrigin,
    pub(crate) row: Row,
}

impl Slot {
    pub(crate) fn new(arg: MathArg, row: Row) -> Self {
        Self {
            arg,
            format: MathFormat::default(),
            origin: MathOrigin::default(),
            row,
        }
    }
}

impl Object {
    pub(crate) fn new(kind: MathKind, slots: Vec<Slot>) -> Self {
        Self {
            kind,
            format: MathFormat::default(),
            origin: MathOrigin::default(),
            slots,
            rows: Vec::new(),
        }
    }

    pub(crate) fn slot(&self, arg: MathArg) -> Option<&Slot> {
        self.slots.iter().find(|s| s.arg == arg)
    }

    /// Nothing was written into any of its slots.
    pub(crate) fn is_blank(&self) -> bool {
        self.slots.iter().all(|s| s.row.is_empty())
    }

    /// Two scripts and nothing they belong to.
    pub(crate) fn lacks_its_base(&self) -> bool {
        let base = self.slot(MathArg::Base);
        self.kind == MathKind::Scripts
            && self.slots.len() == 3
            && base.is_some_and(|b| b.row.is_empty())
    }

    /// The row and column of slot `i` of a matrix.
    pub(crate) fn cell(&self, i: usize) -> Option<(usize, usize)> {
        let mut first = 0;
        for (row, &cells) in self.rows.iter().enumerate() {
            if i < first + cells {
                return Some((row, i - first));
            }
            first += cells;
        }
        None
    }

    /// The slot of a matrix's cell.
    pub(crate) fn slot_of_cell(&self, row: usize, column: usize) -> Option<usize> {
        let &cells = self.rows.get(row)?;
        (column < cells).then(|| self.rows[..row].iter().sum::<usize>() + column)
    }
}

/// A character that belongs to the one before it: no caret stands between
/// them.
pub(crate) fn joins_the_last(item: &Item) -> bool {
    matches!(item, Item::Char(c, _) if is_mark(*c) || is_invisible_operator(*c))
}

/// A combining mark: an accent of the letter before it.
pub(crate) fn is_mark(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036F}' | '\u{064B}'..='\u{065F}' | '\u{20D0}'..='\u{20FF}')
}

impl MathFormula {
    /// How many caret steps the thing at `node` is in its row.
    fn items(&self, node: usize) -> u32 {
        match &self.node(node).kind {
            MathKind::Run(run) => run.text.chars().count().max(1) as u32,
            _ => 1,
        }
    }

    /// The arguments of the object at `node`, as a path counts them.
    fn slots(&self, node: usize) -> impl Iterator<Item = usize> {
        self.children(node).flat_map(|c| {
            let is_row = self.node(c).kind == MathKind::MatrixRow;
            let cells = is_row.then(|| self.children(c)).into_iter().flatten();
            (!is_row).then_some(c).into_iter().chain(cells)
        })
    }

    /// The node of the row (a line, an argument) that `path`
    /// ([`MathPos::path`]) leads to.
    pub fn row_node(&self, path: &[u32]) -> Option<usize> {
        let (&line, way) = path.split_first()?;
        let mut row = self.lines().nth(line as usize)?;
        for step in way.chunks(2) {
            let &[item, slot] = step else {
                return None;
            };
            let mut next = 0;
            let object = self.children(row).find(|&c| {
                next += self.items(c);
                next > item
            })?;
            if matches!(self.node(object).kind, MathKind::Run(_)) {
                return None;
            }
            row = self.slots(object).nth(slot as usize)?;
        }
        Some(row)
    }

    /// The path to the row at `node`.
    pub fn row_path(&self, node: usize) -> Option<Vec<u32>> {
        let holds = |n: &usize| (*n..*n + self.node(*n).len()).contains(&node);
        let (line, mut row) = self.lines().enumerate().find(|(_, l)| holds(l))?;
        let mut path = vec![line as u32];
        while row != node {
            let mut item = 0;
            let object = self.children(row).find(|c| {
                item += self.items(*c);
                holds(c)
            })?;
            let (slot, inner) = self.slots(object).enumerate().find(|(_, s)| holds(s))?;
            path.extend([item - 1, slot as u32]);
            row = inner;
        }
        Some(path)
    }
}

/// A formula as rows.
#[derive(Debug, Clone)]
pub(crate) struct Tree {
    pub(crate) display: bool,
    pub(crate) justify: MathJustify,
    pub(crate) lines: Vec<Slot>,
}

impl Tree {
    pub(crate) fn open(formula: &MathFormula) -> Self {
        let lines = formula
            .lines()
            .map(|at| open_slot(formula, at, MathArg::Base))
            .collect();
        let mut tree = Self {
            display: formula.is_display(),
            justify: formula.justify(),
            lines,
        };
        if tree.lines.is_empty() {
            tree.lines.push(Slot::new(MathArg::Base, Row::new()));
        }
        tree
    }

    /// The formula of these rows, or none that the model holds.
    pub(crate) fn close(&self) -> Result<MathFormula, MathTooLarge> {
        let mut nodes = Vec::new();
        for line in &self.lines {
            close_slot(&mut nodes, MathKind::Line, line);
        }
        MathFormula::of_nodes(self.display, self.justify, nodes).ok_or(MathTooLarge)
    }

    pub(crate) fn slot(&self, path: &[u32]) -> Option<&Slot> {
        let (&line, mut way) = path.split_first()?;
        let mut slot = self.lines.get(line as usize)?;
        while let [unit, inner, rest @ ..] = way {
            let Item::Object(object) = slot.row.get(*unit as usize)? else {
                return None;
            };
            slot = object.slots.get(*inner as usize)?;
            way = rest;
        }
        way.is_empty().then_some(slot)
    }

    pub(crate) fn row(&self, path: &[u32]) -> Option<&Row> {
        self.slot(path).map(|s| &s.row)
    }

    pub(crate) fn row_mut(&mut self, path: &[u32]) -> Option<&mut Row> {
        let (&line, mut way) = path.split_first()?;
        let mut slot = self.lines.get_mut(line as usize)?;
        while let [unit, inner, rest @ ..] = way {
            let Item::Object(object) = slot.row.get_mut(*unit as usize)? else {
                return None;
            };
            slot = object.slots.get_mut(*inner as usize)?;
            way = rest;
        }
        way.is_empty().then_some(&mut slot.row)
    }

    /// The object whose slot `path` leads to, with its item number and the
    /// slot's; `None` for a line.
    pub(crate) fn owner<'p>(&self, path: &'p [u32]) -> Option<(&Object, &'p [u32], usize, usize)> {
        let [above @ .., unit, slot] = path else {
            return None;
        };
        if above.is_empty() {
            return None;
        }
        match self.row(above)?.get(*unit as usize)? {
            Item::Object(object) => Some((object, above, *unit as usize, *slot as usize)),
            _ => None,
        }
    }

    /// The object at item `unit` of the row `path` leads to.
    pub(crate) fn object_mut(&mut self, path: &[u32], unit: usize) -> Option<&mut Object> {
        match self.row_mut(path)?.get_mut(unit)? {
            Item::Object(object) => Some(object),
            _ => None,
        }
    }

    /// The nearest place to `pos` a caret can rest at.
    pub(crate) fn settled(&self, pos: &MathPos) -> MathPos {
        let mut path = pos.path.clone();
        path.truncate(2 * crate::math::MAX_MATH_DEPTH + 1);
        let mut at = pos.at;
        while self.row(&path).is_none() {
            if path.len() < 3 {
                let line = path
                    .first()
                    .map_or(0, |&l| l.min(self.lines.len() as u32 - 1));
                path = vec![line];
                break;
            }
            path.pop();
            at = path.pop().unwrap_or(0);
        }
        let row = self.row(&path).map_or(&[][..], Vec::as_slice);
        let mut at = (at as usize).min(row.len());
        while at > 0 && row.get(at).is_some_and(joins_the_last) {
            at -= 1;
        }
        MathPos {
            path,
            at: at as u32,
        }
    }

    pub(crate) fn start(&self) -> MathPos {
        MathPos {
            path: vec![0],
            at: 0,
        }
    }

    pub(crate) fn end(&self) -> MathPos {
        self.row_end(&[self.lines.len() as u32 - 1])
    }

    pub(crate) fn row_end(&self, path: &[u32]) -> MathPos {
        MathPos {
            path: path.to_vec(),
            at: self.row(path).map_or(0, Vec::len) as u32,
        }
    }

    /// The caret's next stop: a character on, into an object and through its
    /// slots, out behind it. `None`: it leaves the formula.
    pub(crate) fn step(&self, pos: &MathPos, forward: bool) -> Option<MathPos> {
        let row = self.row(&pos.path)?;
        let at = pos.at as usize;
        let beside = if forward {
            row.get(at).map(|item| (item, at))
        } else {
            at.checked_sub(1).map(|at| (&row[at], at))
        };
        let Some((item, unit)) = beside else {
            return self.leave(&pos.path, forward);
        };
        if let Item::Object(object) = item
            && !object.slots.is_empty()
        {
            let slot = if forward { 0 } else { object.slots.len() - 1 };
            let mut path = pos.path.clone();
            path.extend([unit as u32, slot as u32]);
            return Some(self.row_side(path, forward));
        }
        Some(self.over(&pos.path, at, forward))
    }

    /// One item on in its own row, marks and all.
    fn over(&self, path: &[u32], at: usize, forward: bool) -> MathPos {
        let row = self.row(path).map_or(&[][..], Vec::as_slice);
        let mut to = if forward {
            (at + 1).min(row.len())
        } else {
            at.saturating_sub(1)
        };
        while row.get(to).is_some_and(joins_the_last) && to > 0 {
            if forward {
                to += 1;
            } else {
                to -= 1;
            }
        }
        MathPos {
            path: path.to_vec(),
            at: to as u32,
        }
    }

    fn row_side(&self, path: Vec<u32>, start: bool) -> MathPos {
        if start {
            MathPos { path, at: 0 }
        } else {
            self.row_end(&path)
        }
    }

    /// Past the end of a row: the object's next slot, else beside the object;
    /// from a line the next line.
    fn leave(&self, path: &[u32], forward: bool) -> Option<MathPos> {
        let next = |i: usize, len: usize| match forward {
            true => Some(i + 1).filter(|&i| i < len),
            false => i.checked_sub(1),
        };
        let Some((object, above, unit, slot)) = self.owner(path) else {
            let line = next(*path.first()? as usize, self.lines.len())?;
            return Some(self.row_side(vec![line as u32], forward));
        };
        if let Some(slot) = next(slot, object.slots.len()) {
            let mut path = above.to_vec();
            path.extend([unit as u32, slot as u32]);
            return Some(self.row_side(path, forward));
        }
        Some(MathPos {
            path: above.to_vec(),
            at: (unit + usize::from(forward)) as u32,
        })
    }

    /// A step of the moving end of a selection: an object beside it is taken
    /// whole, and out of a slot the object around it is.
    pub(crate) fn extend(&self, pos: &MathPos, forward: bool) -> Option<MathPos> {
        let row = self.row(&pos.path)?;
        let at = pos.at as usize;
        if if forward { at < row.len() } else { at > 0 } {
            return Some(self.over(&pos.path, at, forward));
        }
        match self.owner(&pos.path) {
            Some((_, above, unit, _)) => Some(MathPos {
                path: above.to_vec(),
                at: (unit + usize::from(forward)) as u32,
            }),
            None => self.leave(&pos.path, forward),
        }
    }

    /// The end of the word (or number) beside the caret, or the far side of
    /// the object there.
    pub(crate) fn word_step(&self, pos: &MathPos, forward: bool) -> Option<MathPos> {
        let row = self.row(&pos.path)?;
        let class = |i: usize| match &row[i] {
            Item::Char(c, _) if c.is_alphanumeric() || is_mark(*c) => 1,
            Item::Char(' ', _) => 2,
            Item::Char(..) => 3,
            Item::Object(_) | Item::Hole => 0,
        };
        let mut at = pos.at as usize;
        let beside = |at: usize| match forward {
            true => (at < row.len()).then_some(at),
            false => at.checked_sub(1),
        };
        let Some(first) = beside(at).map(class) else {
            return self.leave(&pos.path, forward);
        };
        loop {
            at = if forward { at + 1 } else { at - 1 };
            match beside(at) {
                Some(next) if first != 0 && class(next) == first => {}
                _ => break,
            }
        }
        Some(MathPos {
            path: pos.path.clone(),
            at: at as u32,
        })
    }

    /// The next slot of the formula in reading order (Tab), from wherever the
    /// caret stands in one.
    pub(crate) fn next_slot(&self, pos: &MathPos, forward: bool) -> Option<MathPos> {
        let mut at = pos.clone();
        let mut steps = 0usize;
        loop {
            let next = self.step(&at, forward)?;
            steps += 1;
            /* Every step goes on in reading order, so this ends; the count
            is there for the day it does not. */
            if steps > crate::math::MAX_MATH_TEXT + crate::math::MAX_MATH_NODES {
                return None;
            }
            if next.path != pos.path
                && next.path.len() > 1
                && (next.at == 0 || !forward)
                && next.path != at.path
                && !at.path.starts_with(&next.path)
            {
                return Some(next);
            }
            at = next;
        }
    }

    /// The row above (`up`) or below the one the caret is in, as the page
    /// shows them: the other part of a fraction, the other script, the cell
    /// of the next row, the next line. `None`: there is none in the formula.
    pub(crate) fn row_beside(&self, path: &[u32], up: bool) -> Option<Vec<u32>> {
        let mut path = path.to_vec();
        loop {
            let Some((object, above, unit, slot)) = self.owner(&path) else {
                let line = *path.first()? as usize;
                let to = if up { line.checked_sub(1)? } else { line + 1 };
                return (to < self.lines.len()).then(|| vec![to as u32]);
            };
            if let Some(to) = slot_beside(object, slot, up) {
                let mut beside = above.to_vec();
                beside.extend([unit as u32, to as u32]);
                return Some(beside);
            }
            path = above.to_vec();
        }
    }

    /// The row both places lie in and the items between them: an object one
    /// of them is inside of counts whole. `None` for places in two lines.
    pub(crate) fn covered(a: &MathPos, b: &MathPos) -> Option<(Vec<u32>, usize, usize)> {
        let common = a
            .path
            .iter()
            .zip(&b.path)
            .take_while(|(a, b)| a == b)
            .count();
        /* A path is a line, then pairs: cut inside a pair, the row is the one
        that holds the object. */
        let depth = common.checked_sub((common + 1) % 2).filter(|&d| d > 0)?;
        let end = |p: &MathPos| match p.path.get(depth) {
            Some(&unit) => (unit as usize, unit as usize + 1),
            None => (p.at as usize, p.at as usize),
        };
        let (ends, others) = (end(a), end(b));
        Some((
            a.path[..depth].to_vec(),
            ends.0.min(others.0),
            ends.1.max(others.1),
        ))
    }
}

/// The holes of `row` taken out, and where they were, in reading order.
pub(crate) fn take_holes(row: &mut Row) -> Vec<(Vec<u32>, usize)> {
    let mut found = Vec::new();
    sweep_holes(row, &mut Vec::new(), &mut found);
    found
}

/// The slot over or under slot `slot` of `object`.
fn slot_beside(object: &Object, slot: usize, up: bool) -> Option<usize> {
    use MathArg::*;
    let arg = object.slots.get(slot)?.arg;
    let find = |wanted: MathArg| object.slots.iter().position(|s| s.arg == wanted);
    match (&object.kind, arg, up) {
        (MathKind::Fraction(_), Denominator, true) => find(Numerator),
        (MathKind::Fraction(_), Numerator, false) => find(Denominator),
        (MathKind::Scripts | MathKind::PreScripts | MathKind::Nary { .. }, Sub | Base, true) => {
            find(Sup)
        }
        (MathKind::Scripts | MathKind::PreScripts | MathKind::Nary { .. }, Sup | Base, false) => {
            find(Sub)
        }
        (MathKind::Limit { above }, Base, up) if *above == up => find(Limit),
        (MathKind::Limit { above }, Limit, up) if *above != up => find(Base),
        (MathKind::Matrix { .. }, _, up) => {
            let (row, column) = object.cell(slot)?;
            let row = if up { row.checked_sub(1)? } else { row + 1 };
            object.slot_of_cell(row, column)
        }
        (MathKind::EquationArray { .. }, _, true) => slot.checked_sub(1),
        (MathKind::EquationArray { .. }, _, false) => {
            Some(slot + 1).filter(|&s| s < object.slots.len())
        }
        _ => None,
    }
}

fn sweep_holes(row: &mut Row, way: &mut Vec<u32>, found: &mut Vec<(Vec<u32>, usize)>) {
    let mut unit = 0;
    row.retain_mut(|item| {
        match item {
            Item::Hole => {
                found.push((way.clone(), unit));
                return false;
            }
            Item::Object(object) => {
                for (i, slot) in object.slots.iter_mut().enumerate() {
                    way.extend([unit as u32, i as u32]);
                    sweep_holes(&mut slot.row, way, found);
                    way.truncate(way.len() - 2);
                }
            }
            Item::Char(..) => {}
        }
        unit += 1;
        true
    });
}

fn open_slot(formula: &MathFormula, at: usize, arg: MathArg) -> Slot {
    let node = formula.node(at);
    let mut row = Row::new();
    for child in formula.children(at) {
        open_item(formula, child, &mut row);
    }
    Slot {
        arg,
        format: node.format,
        origin: node.origin,
        row,
    }
}

fn open_item(formula: &MathFormula, at: usize, row: &mut Row) {
    let node = formula.node(at);
    if let MathKind::Run(run) = &node.kind {
        let first = Rc::new(Look {
            run: MathRun {
                text: String::new(),
                ..run.clone()
            },
            format: node.format,
            origin: node.origin,
        });
        let rest = Look::plain(&first);
        if run.text.is_empty() {
            /* It only marks where lines align. */
            row.push(Item::Char('\u{200B}', first));
            return;
        }
        let mut chars = run.text.chars();
        row.extend(chars.next().map(|c| Item::Char(c, first)));
        row.extend(chars.map(|c| Item::Char(c, rest.clone())));
        return;
    }
    let mut object = Object {
        kind: node.kind.clone(),
        format: node.format,
        origin: node.origin,
        slots: Vec::new(),
        rows: Vec::new(),
    };
    for child in formula.children(at) {
        match formula.node(child).kind {
            MathKind::MatrixRow => {
                let before = object.slots.len();
                for cell in formula.children(child) {
                    object.slots.push(open_slot(formula, cell, MathArg::Base));
                }
                object.rows.push(object.slots.len() - before);
            }
            MathKind::Arg(arg) => object.slots.push(open_slot(formula, child, arg)),
            _ => {}
        }
    }
    row.push(Item::Object(Box::new(object)));
}

fn close_slot(nodes: &mut Vec<MathNode>, kind: MathKind, slot: &Slot) {
    let at = nodes.len();
    nodes.push(MathNode::new(kind, slot.format, 1, slot.origin));
    let mut run: Option<Rc<Look>> = None;
    for item in &slot.row {
        match item {
            Item::Char(c, look) => match (&run, nodes.last_mut()) {
                (
                    Some(open),
                    Some(MathNode {
                        kind: MathKind::Run(run),
                        ..
                    }),
                ) if open.joins(look) => run.text.push(*c),
                _ => {
                    /* The mark of [`open_item`] is no character. */
                    let mark = *c == '\u{200B}' && look.run.align_here;
                    let text = MathRun {
                        text: (!mark).then_some(*c).into_iter().collect(),
                        ..look.run.clone()
                    };
                    nodes.push(MathNode::new(
                        MathKind::Run(text),
                        look.format,
                        1,
                        look.origin,
                    ));
                    run = Some(look.clone());
                }
            },
            Item::Object(object) => {
                run = None;
                close_object(nodes, object);
            }
            Item::Hole => {}
        }
    }
    let len = nodes.len() - at;
    nodes[at].set_len(len);
}

fn close_object(nodes: &mut Vec<MathNode>, object: &Object) {
    let at = nodes.len();
    nodes.push(MathNode::new(
        object.kind.clone(),
        object.format,
        1,
        object.origin,
    ));
    if matches!(object.kind, MathKind::Matrix { .. }) {
        let mut slots = object.slots.iter();
        for &cells in &object.rows {
            let row = nodes.len();
            nodes.push(MathNode::new(
                MathKind::MatrixRow,
                MathFormat::default(),
                1,
                MathOrigin::default(),
            ));
            for cell in slots.by_ref().take(cells) {
                close_slot(nodes, MathKind::Arg(MathArg::Base), cell);
            }
            let len = nodes.len() - row;
            nodes[row].set_len(len);
        }
    } else {
        for slot in &object.slots {
            close_slot(nodes, MathKind::Arg(slot.arg), slot);
        }
    }
    let len = nodes.len() - at;
    nodes[at].set_len(len);
}
