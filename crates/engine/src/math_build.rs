//! Issue #898 — the build-up: a formula typed as one line of text becomes
//! fractions, scripts, roots, …
//!
//! The language is UnicodeMath ([Unicode Technical Note
//! #28](https://www.unicode.org/notes/tn28/)), which Word types formulas in:
//! `a/b`, `x^2`, `a_1`, `√(x+1)`, `∑_(i=1)^n▒a_i`, `■(a&b@c&d)`. It is the
//! inverse of [`crate::math::MathFormula::linear_text`]: what that writes is
//! read back as a formula that says the same.
//!
//! The operands and precedences are those of TN28 (Table 3.1 and Appendix A).
//! Objects that are there already are operands; `⬚` is an empty one, where
//! the caret goes. Every bracket finds its partner in ONE pass before
//! anything is parsed, so a line of unmatched ones costs no more than any
//! other text, and nesting stops at the depth a formula may have.

use crate::math::{
    BoxLines, FractionKind, LimitPlace, MAX_MATH_DEPTH, MAX_MATH_NODES, MathArg, MathBlockAlign,
    MathColumnAlign, MathGap, MathKind, MathOrigin,
};
use crate::math_class::{MathClass, class_of, drawn};
use crate::math_names;
use crate::math_tree::{Item, Look, MathTooLarge, Object, Row, Slot, is_mark};
use std::rc::Rc;

/// What a character is to the build-up.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    /// Part of an operand: a letter, `∞`, a prime.
    Letter,
    Digit,
    /// Ordinary text in the formula.
    Word,
    Object,
    Hole,
    Open,
    Close,
    /// `|`, `‖`: opens or closes.
    Bar,
    Space,
    Fraction(FractionKind),
    /// `_` (`false`) and `^`.
    Script {
        up: bool,
    },
    /// `┬` (`false`) and `┴`.
    Limit {
        above: bool,
    },
    Root,
    Nary,
    /// `■`, `█`, `Ⓒ`, `⒨`, …
    Array,
    /// `¯`, `▁`, `⏞`, …: a mark over or under what follows.
    Cover,
    /// `▭`, `□`.
    Frame,
    /// U+2061, and `▒`.
    Apply,
    Quote,
    Escape,
    Cell,
    RowEnd,
    Mark,
    Factorial,
    /// Everything else: it ends an operand.
    Operator,
}

fn class(item: &Item) -> Class {
    let c = match item {
        Item::Object(_) => return Class::Object,
        Item::Hole => return Class::Hole,
        Item::Char(_, look) if look.run.normal_text => return Class::Word,
        Item::Char(c, look) if look.run.literal && !c.is_whitespace() => return Class::Letter,
        Item::Char(c, _) => *c,
    };
    match c {
        '0'..='9' => Class::Digit,
        ' ' => Class::Space,
        '⬚' => Class::Hole,
        '(' | '[' | '{' | '⟨' | '⌈' | '⌊' | '├' | '〖' | '⟦' => Class::Open,
        ')' | ']' | '}' | '⟩' | '⌉' | '⌋' | '┤' | '〗' | '⟧' => Class::Close,
        '|' | '‖' => Class::Bar,
        '/' => Class::Fraction(FractionKind::Bar),
        '¦' => Class::Fraction(FractionKind::NoBar),
        '⁄' => Class::Fraction(FractionKind::Skewed),
        '∕' => Class::Fraction(FractionKind::Linear),
        '_' => Class::Script { up: false },
        '^' => Class::Script { up: true },
        '┬' => Class::Limit { above: false },
        '┴' => Class::Limit { above: true },
        '√' | '∛' | '∜' => Class::Root,
        '■' | '█' | 'Ⓒ' | '⒨' | '⒩' | '⒱' | 'ⓢ' | 'Ⓢ' => Class::Array,
        '¯' | '▁' | '⏞' | '⏟' | '⏜' | '⏝' | '⏠' | '⏡' | '⎴' | '⎵' => {
            Class::Cover
        }
        '▭' | '□' => Class::Frame,
        '\u{2061}' | '▒' => Class::Apply,
        '"' => Class::Quote,
        '\\' => Class::Escape,
        '&' => Class::Cell,
        '@' => Class::RowEnd,
        '!' | '‼' => Class::Factorial,
        '∞' | '∂' | '∇' | '′' | '″' | '‴' | '⁗' | '\'' | '%' | '°' | '∅' | '∆' | '\u{200B}' => {
            Class::Letter
        }
        _ if is_nary(c) => Class::Nary,
        _ if is_mark(c) => Class::Mark,
        _ if c.is_numeric() => Class::Digit,
        _ if c.is_alphabetic() => Class::Letter,
        _ => Class::Operator,
    }
}

fn is_nary(c: char) -> bool {
    matches!(c, '∏'..='∑' | '∫'..='∳' | '⋀'..='⋃' | '⨀'..='⨌')
}

/// An integral takes its limits beside it.
fn is_integral(c: char) -> bool {
    matches!(c, '∫'..='∳' | '⨌')
}

/// Does typing `c` end the operand in front of it, so that it is built up?
pub(crate) fn ends_operand(c: char, before: Option<&Item>) -> bool {
    match class(&Item::Char(c, Rc::default())) {
        Class::Space | Class::Close | Class::Cell | Class::RowEnd | Class::Bar => true,
        /* `3.1`, `1,000`: part of the number, if a digit follows. */
        Class::Operator if matches!(c, '.' | ',') => {
            before.is_none_or(|b| class(b) != Class::Digit)
        }
        Class::Operator => true,
        _ => false,
    }
}

/// Would the page set a space itself where somebody types one, behind `front`
/// and in front of `next`? Then Word takes the typed one away: both together
/// are too wide a gap ([Murray Sargent, "User Spaces in Math
/// Zones"](https://learn.microsoft.com/en-us/archive/blogs/murrays/user-spaces-in-math-zones)).
pub(crate) fn page_sets_space(front: &[Item], next: Option<&Item>) -> bool {
    use MathClass::*;
    let class_at = |item: &Item| match item {
        Item::Char(c, look) if !(look.run.literal || look.run.normal_text) => class_of(drawn(*c)),
        _ => Ord,
    };
    let Some((last, before)) = front.split_last() else {
        return false;
    };
    let before_it = before.last().map(class);
    if before_it == Some(Class::Escape) || class(last) == Class::Escape {
        return false;
    }
    match class_at(last) {
        Rel => true,
        /* With nothing to its left it is a sign. */
        Bin => before
            .last()
            .is_some_and(|i| !matches!(class_at(i), Bin | Op | Rel | Open | Punct)),
        /* `10, 100` are two numbers, `10,100` is one. */
        Punct => before_it != Some(Class::Digit),
        Op | Open => false,
        Ord | Close | Inner => next.is_some_and(|i| matches!(class_at(i), Bin | Rel)),
    }
}

/// `row` without the spaces the page sets itself. In quotes they are text.
pub(crate) fn without_set_spaces(row: Row) -> Row {
    let is_space = |item: &Item| class(item) == Class::Space;
    let mut out = Row::with_capacity(row.len());
    let mut quoted = false;
    let mut items = row.into_iter().peekable();
    while let Some(item) = items.next() {
        let escaped = out.last().is_some_and(|i| class(i) == Class::Escape);
        quoted ^= class(&item) == Class::Quote && !escaped;
        if quoted || !is_space(&item) {
            out.push(item);
            continue;
        }
        let mut spaces = vec![item];
        spaces.extend(std::iter::from_fn(|| items.next_if(is_space)));
        if !page_sets_space(&out, items.peek()) {
            out.extend(spaces);
        }
    }
    out
}

/// Is `c` a closing bracket?
pub(crate) fn is_closing(c: char) -> bool {
    class(&Item::Char(c, Rc::default())) == Class::Close
}

/// Is a bracket open at the end of `row`?
pub(crate) fn is_open(row: &[Item]) -> bool {
    let partners = partners(row);
    row.iter()
        .zip(partners)
        .any(|(item, partner)| partner.is_none() && class(item) == Class::Open)
}

/// Where the expression that ends at `end` begins: back over operands, whole
/// brackets and the operators that bind tighter than a sum.
pub(crate) fn expression_start(row: &[Item], end: usize) -> usize {
    let partners = partners(&row[..end]);
    let mut at = end;
    let mut behind_space = None;
    let start = loop {
        let Some(item) = at.checked_sub(1).map(|i| &row[i]) else {
            break 0;
        };
        at = match class(item) {
            Class::Space if behind_space.is_none() && at < end => {
                behind_space = Some(at);
                at - 1
            }
            Class::Letter
            | Class::Digit
            | Class::Word
            | Class::Object
            | Class::Hole
            | Class::Mark
            | Class::Factorial
            | Class::Fraction(_)
            | Class::Script { .. }
            | Class::Limit { .. }
            | Class::Root
            | Class::Nary
            | Class::Array
            | Class::Cover
            | Class::Frame
            | Class::Apply => at - 1,
            Class::Close | Class::Bar => match partners[at - 1] {
                Some(open) if open < at - 1 => open,
                _ => break at,
            },
            Class::Quote => match row[..at - 1].iter().rposition(|i| class(i) == Class::Quote) {
                Some(open) => open,
                None => break at,
            },
            /* `x^-1`, `3.14`. */
            Class::Operator => {
                let Item::Char(c, _) = item else { break at };
                let before = at.checked_sub(2).map(|i| class(&row[i]));
                match c {
                    '+' | '-' | '−' | '*' | '∗' | '±' | '∓'
                        if matches!(before, Some(Class::Script { .. })) =>
                    {
                        at - 1
                    }
                    '.' | ',' if before == Some(Class::Digit) && at < end => at - 1,
                    _ => break at,
                }
            }
            Class::Open | Class::Space | Class::Escape | Class::Cell | Class::RowEnd => break at,
        };
    };
    /* An expression ends at a space, but for `_a^b x`: scripts nothing stands
    in front of belong to what is behind it. */
    match behind_space {
        Some(space) if !matches!(row.get(start).map(class), Some(Class::Script { .. })) => space,
        _ => start,
    }
}

/// For every bracket the place of its partner, in one pass.
fn partners(row: &[Item]) -> Vec<Option<usize>> {
    let mut found = vec![None; row.len()];
    /* The open ones, a bar with its character. */
    let mut open: Vec<(usize, Option<char>)> = Vec::new();
    for (i, item) in row.iter().enumerate() {
        let mut pair = |open: usize| {
            found[open] = Some(i);
            found[i] = Some(open);
        };
        match class(item) {
            Class::Open => open.push((i, None)),
            Class::Close => {
                /* A bar nobody closed is a character. */
                if let Some(at) = open.iter().rposition(|(_, bar)| bar.is_none()) {
                    pair(open[at].0);
                    open.truncate(at);
                }
            }
            Class::Bar => {
                let Item::Char(c, _) = item else { continue };
                let after_operand = i.checked_sub(1).is_some_and(|b| {
                    matches!(
                        class(&row[b]),
                        Class::Letter
                            | Class::Digit
                            | Class::Word
                            | Class::Object
                            | Class::Hole
                            | Class::Mark
                            | Class::Factorial
                            | Class::Close
                            | Class::Bar
                            | Class::Quote
                    )
                });
                match open.last() {
                    Some(&(at, Some(bar))) if bar == *c && after_operand => {
                        pair(at);
                        open.pop();
                    }
                    _ => open.push((i, Some(*c))),
                }
            }
            _ => {}
        }
    }
    found
}

/// Built from a line of text.
pub(crate) struct Built {
    pub(crate) row: Row,
    /// How many objects were made.
    pub(crate) objects: usize,
}

/// Build up `row`. `typed`: it is what stands in front of the caret, and more
/// may follow — letters that spell a function so far are letters. `space`: a
/// space ended it, so what lacks its operand gets an empty one.
pub(crate) fn build(row: Row, typed: bool, space: bool) -> Result<Built, MathTooLarge> {
    let partners = partners(&row);
    let end = row.len();
    let mut parser = Parser {
        input: row,
        partners,
        at: 0,
        end,
        depth: 0,
        built: 0,
        typed,
        space,
        in_cells: false,
        cells: 0,
    };
    let row = parser.expression()?;
    Ok(Built {
        row,
        objects: parser.built,
    })
}

struct Parser {
    input: Row,
    partners: Vec<Option<usize>>,
    at: usize,
    /// The end of the bracket being read.
    end: usize,
    depth: usize,
    built: usize,
    typed: bool,
    space: bool,
    /// `&` and `@` end a cell and a row here.
    in_cells: bool,
    /// The cells of every matrix so far.
    cells: usize,
}

/// An operand, and whether it is one pair of parentheses somebody typed: as a
/// numerator, a script or a radicand they are left out.
#[derive(Default)]
struct Part {
    row: Row,
    group: bool,
}

/// What a script may begin with, or be: `x^-1`, `x^+`, `x^*`.
fn is_sign(item: &Item) -> bool {
    matches!(
        item,
        Item::Char('+' | '-' | '−' | '*' | '∗' | '±' | '∓' | '⊥' | '†' | '⋆', _)
    )
}

/// What stands in a number in front of a digit: `3.1`, `1,000`.
fn is_point(item: &Item) -> bool {
    matches!(item, Item::Char('.' | ',' | '٫' | '٬', look) if !look.run.literal)
}

impl Part {
    fn plain(row: Row) -> Self {
        Self { row, group: false }
    }

    fn bare(self) -> Row {
        if self.group
            && let [Item::Object(object)] = self.row.as_slice()
            && let [term] = object.slots.as_slice()
        {
            return term.row.clone();
        }
        self.row
    }
}

/// Does `row` start with an object whose text starts with a word?
fn begins_with_a_word(row: &[Item]) -> bool {
    matches!(row.first(), Some(Item::Object(object))
        if matches!(object.kind, MathKind::Fraction(_) | MathKind::Function))
}

/// How many objects nest in `row`. Every object of it was measured when it
/// was made, so this goes no deeper than a formula may.
fn height(row: &[Item]) -> usize {
    let of = |item: &Item| match item {
        Item::Object(o) => 1 + o.slots.iter().map(|s| height(&s.row)).max().unwrap_or(0),
        _ => 0,
    };
    row.iter().map(of).max().unwrap_or(0)
}

/// The calls that nest while a text is read: two or three for every object,
/// so more than any formula needs.
const MAX_CALLS: usize = 4 * MAX_MATH_DEPTH;

impl Parser {
    fn class_at(&self, at: usize) -> Option<Class> {
        (at < self.end).then(|| class(&self.input[at]))
    }

    fn peek(&self) -> Option<Class> {
        self.class_at(self.at)
    }

    fn take(&mut self) -> Item {
        self.at += 1;
        std::mem::replace(&mut self.input[self.at - 1], Item::Hole)
    }

    fn take_char(&mut self) -> char {
        match self.take() {
            Item::Char(c, _) => c,
            _ => '\u{FFFD}',
        }
    }

    fn make(&mut self, kind: MathKind, slots: Vec<Slot>) -> Result<Item, MathTooLarge> {
        self.finish(Object::new(kind, slots))
    }

    fn finish(&mut self, object: Object) -> Result<Item, MathTooLarge> {
        self.built += 1;
        match object
            .slots
            .iter()
            .any(|s| height(&s.row) >= MAX_MATH_DEPTH)
        {
            true => Err(MathTooLarge),
            false => Ok(Item::Object(Box::new(object))),
        }
    }

    fn delimited(
        &mut self,
        open: Option<char>,
        close: Option<char>,
        separator: char,
        terms: Vec<Row>,
    ) -> Result<Item, MathTooLarge> {
        let slots = terms
            .into_iter()
            .map(|row| Slot::new(MathArg::Base, row))
            .collect();
        let kind = MathKind::Delimiters {
            open,
            separator: Some(separator),
            close,
            grow: true,
        };
        self.make(kind, slots)
    }

    /// One call deeper; whoever asks goes back with `self.depth -= 1`.
    fn deeper(&mut self) -> Result<(), MathTooLarge> {
        self.depth += 1;
        match self.depth > MAX_CALLS {
            true => Err(MathTooLarge),
            false => Ok(()),
        }
    }

    /// Everything up to the end of the bracket, or of the cell.
    fn expression(&mut self) -> Result<Row, MathTooLarge> {
        self.deeper()?;
        let mut row = Row::new();
        let mut ended = false;
        while let Some(next) = self.peek() {
            match next {
                Class::Cell | Class::RowEnd if self.in_cells => break,
                /* A space that ended a construct did its work. */
                Class::Space if std::mem::take(&mut ended) => self.at += 1,
                _ => {
                    let before = self.built;
                    let part = self.fraction()?;
                    /* `2 1/3`, `x sin y`: the space only kept the two apart. */
                    if self.built > before
                        && begins_with_a_word(&part.row)
                        && let [.., last, Item::Char(' ', _)] = row.as_slice()
                        && matches!(class(last), Class::Letter | Class::Digit)
                    {
                        row.pop();
                    }
                    row.extend(part.row);
                    ended = self.built > before && !matches!(row.last(), Some(Item::Hole));
                }
            }
        }
        self.depth -= 1;
        Ok(row)
    }

    /// The inside of the bracket that opens at the cursor; the cursor goes
    /// behind it.
    fn inside<T>(
        &mut self,
        cells: bool,
        read: impl FnOnce(&mut Self) -> Result<T, MathTooLarge>,
    ) -> Result<Option<T>, MathTooLarge> {
        let Some(close) = self.partners[self.at].filter(|&c| c > self.at && c < self.end) else {
            return Ok(None);
        };
        let (end, in_cells) = (self.end, self.in_cells);
        self.at += 1;
        self.end = close;
        self.in_cells = cells;
        let read = read(self)?;
        self.at = close + 1;
        self.end = end;
        self.in_cells = in_cells;
        Ok(Some(read))
    }

    /// `a/b/c`; an operator stands alone. The cursor always moves; nothing
    /// comes of what says nothing (`""`, `〖〗`).
    fn fraction(&mut self) -> Result<Part, MathTooLarge> {
        let start = self.at;
        let mut left = self.operand()?;
        if left.row.is_empty() {
            if self.at > start {
                return Ok(left);
            }
            let sign = self.take();
            return match self.peek() {
                /* An operator with a script is its base. */
                Some(Class::Script { .. } | Class::Limit { .. })
                    if !matches!(class(&sign), Class::Space) =>
                {
                    self.scripts(vec![sign]).map(Part::plain)
                }
                _ => Ok(Part::plain(vec![sign])),
            };
        }
        while let Some(Class::Fraction(kind)) = self.peek() {
            let slash = self.at;
            self.at += 1;
            let right = self.operand()?;
            if right.row.is_empty() {
                self.at = slash;
                break;
            }
            let slots = vec![
                Slot::new(MathArg::Numerator, left.bare()),
                Slot::new(MathArg::Denominator, right.bare()),
            ];
            left = Part::plain(vec![self.make(MathKind::Fraction(kind), slots)?]);
        }
        Ok(left)
    }

    /// Factors side by side.
    fn operand(&mut self) -> Result<Part, MathTooLarge> {
        let mut operand = self.factor()?;
        if operand.row.is_empty() {
            return Ok(operand);
        }
        loop {
            let next = self.factor()?;
            if next.row.is_empty() {
                return Ok(operand);
            }
            operand.row.extend(next.row);
            operand.group = false;
        }
    }

    /// One thing with its scripts; empty at an operator.
    fn factor(&mut self) -> Result<Part, MathTooLarge> {
        self.deeper()?;
        let part = self.factor_here()?;
        self.depth -= 1;
        Ok(part)
    }

    fn factor_here(&mut self) -> Result<Part, MathTooLarge> {
        let Some(class) = self.peek() else {
            return Ok(Part::default());
        };
        let start = self.at;
        let mut base = match class {
            Class::Letter => {
                if let Some(function) = self.function()? {
                    return Ok(Part::plain(function));
                }
                self.letter()
            }
            Class::Digit => Part::plain(self.number()),
            Class::Word => {
                let mut row = vec![self.take()];
                while self.peek() == Some(Class::Word) {
                    row.push(self.take());
                }
                Part::plain(row)
            }
            Class::Object | Class::Mark => Part::plain(vec![self.take()]),
            Class::Hole => {
                self.at += 1;
                Part::plain(vec![Item::Hole])
            }
            Class::Open | Class::Bar => self.brackets()?,
            Class::Root => Part::plain(self.root()?),
            Class::Nary => return self.nary().map(Part::plain),
            Class::Array => self.array()?,
            Class::Cover | Class::Frame => Part::plain(self.cover(class)?),
            Class::Quote => Part::plain(self.quoted()),
            Class::Escape => Part::plain(self.escaped()),
            Class::Script { .. } => return self.leading_scripts().map(Part::plain),
            Class::Limit { .. } => {
                let row = self.scripts(Row::new())?;
                return Ok(Part::plain(row));
            }
            _ => Part::default(),
        };
        if self.at == start {
            return Ok(Part::default());
        }
        while self.peek() == Some(Class::Mark) {
            base = Part::plain(vec![self.marked(base)?]);
        }
        while self.peek() == Some(Class::Factorial) {
            base.row.push(self.take());
            base.group = false;
        }
        match self.peek() {
            Some(Class::Script { .. } | Class::Limit { .. }) => {
                let before = self.at;
                let row = self.scripts(base.row)?;
                Ok(Part {
                    row,
                    group: base.group && self.at == before,
                })
            }
            _ => Ok(base),
        }
    }

    /// One letter; of a script whose letters are no symbols, the word.
    fn letter(&mut self) -> Part {
        let symbol = |item: &Item| matches!(item, Item::Char(c, _) if crate::math_letters::is_symbol_letter(*c) || !c.is_alphabetic());
        let first = self.take();
        let mut row = vec![first];
        if !symbol(&row[0]) {
            while self.peek() == Some(Class::Letter) && !symbol(&self.input[self.at]) {
                row.push(self.take());
            }
        }
        Part::plain(row)
    }

    /// Digits, with the points and commas between them.
    fn number(&mut self) -> Row {
        let mut row = vec![self.take()];
        loop {
            let point = self.input.get(self.at).is_some_and(is_point);
            if self.peek() == Some(Class::Digit)
                || point && self.class_at(self.at + 1) == Some(Class::Digit)
            {
                row.push(self.take());
            } else {
                return row;
            }
        }
    }

    /// `"if "` — ordinary text.
    fn quoted(&mut self) -> Row {
        let close = (self.at + 1..self.end).find(|&i| class(&self.input[i]) == Class::Quote);
        let Some(close) = close else {
            return Row::new();
        };
        self.at += 1;
        let mut row = Row::new();
        while self.at < close {
            row.push(match self.take() {
                Item::Char(c, look) => Item::Char(c, as_text(&look)),
                other => other,
            });
        }
        self.at += 1;
        self.built += 1;
        row
    }

    /// `\/` — the next character is no operator.
    fn escaped(&mut self) -> Row {
        if self.at + 1 >= self.end || !matches!(self.input[self.at + 1], Item::Char(..)) {
            return Row::new();
        }
        self.at += 1;
        self.built += 1;
        match self.take() {
            Item::Char(c, look) => vec![Item::Char(c, literal(&look))],
            other => vec![other],
        }
    }

    /// Letters and digits side by side, or one object, or what a pair of
    /// brackets holds: what a root, a script or a mark reaches over.
    fn simple(&mut self, signed: bool) -> Result<Part, MathTooLarge> {
        self.deeper()?;
        let part = self.simple_here(signed)?;
        self.depth -= 1;
        Ok(part)
    }

    fn simple_here(&mut self, signed: bool) -> Result<Part, MathTooLarge> {
        let mut row = Row::new();
        if signed && self.at < self.end && self.input.get(self.at).is_some_and(is_sign) {
            row.push(self.take());
        }
        let signs = row.len();
        loop {
            match self.peek() {
                Some(Class::Letter) => {
                    let mut letter = self.letter();
                    while self.peek() == Some(Class::Mark) {
                        letter = Part::plain(vec![self.marked(letter)?]);
                    }
                    row.extend(letter.row);
                }
                Some(Class::Digit) => row.extend(self.number()),
                _ => break,
            }
        }
        if row.len() > signs {
            return Ok(Part::plain(row));
        }
        let part = match self.peek() {
            Some(Class::Script { .. } | Class::Limit { .. }) | None => Part::default(),
            Some(Class::Open | Class::Bar) => self.brackets()?,
            Some(Class::Object) => Part::plain(vec![self.take()]),
            Some(Class::Hole) => {
                self.at += 1;
                Part::plain(vec![Item::Hole])
            }
            _ => self.factor()?,
        };
        if signs == 0 {
            return Ok(part);
        }
        row.extend(part.row);
        Ok(Part::plain(row))
    }

    /// `(a+b)`, `|x|`, `(a│b)`; nothing when the bracket has no partner.
    fn brackets(&mut self) -> Result<Part, MathTooLarge> {
        let mut open = match &self.input[self.at] {
            Item::Char(c, _) => Some(*c),
            _ => None,
        };
        if self.class_at(self.at + 1).is_some_and(|c| {
            matches!(c, Class::Script { .. })
                && open == Some('(')
                && self.partners[self.at].is_some_and(|c| c < self.end)
        }) && let Some(row) = self.prescripts()?
        {
            return Ok(Part::plain(row));
        }
        let mut separator = '|';
        let mut opener = None;
        let terms = self.inside(false, |p| {
            /* `├]`: the bracket behind the opener, whatever way it faces. */
            if open == Some('├')
                && matches!(p.peek(), Some(Class::Close | Class::Open | Class::Bar))
                && p.partners[p.at].is_none_or(|c| c >= p.end)
            {
                opener = Some(p.take_char());
            }
            let mut terms = vec![p.expression_to_separator()?];
            while p.at < p.end {
                separator = p.take_char();
                terms.push(p.expression_to_separator()?);
            }
            Ok(terms)
        })?;
        let Some(mut terms) = terms else {
            return Ok(Part::default());
        };
        let mut close = match &self.input[self.at - 1] {
            Item::Char(c, _) => Some(*c),
            _ => None,
        };
        if open == Some('〖') {
            return Ok(Part::plain(terms.into_iter().flatten().collect()));
        }
        if open == Some('├') {
            open = opener;
        }
        if close == Some('┤') {
            close = None;
        }
        /* `|(|x|-|y|)|`: the parentheses only say which bar is whose. */
        if open == Some('|')
            && close == Some('|')
            && let [term] = terms.as_mut_slice()
            && let [Item::Object(inner)] = term.as_slice()
            && matches!(
                inner.kind,
                MathKind::Delimiters {
                    open: Some('('),
                    close: Some(')'),
                    ..
                }
            )
            && inner.origin.0 == 0
            && let [only] = inner.slots.as_slice()
            && only
                .row
                .iter()
                .any(|i| matches!(i, Item::Object(o) if matches!(o.kind, MathKind::Delimiters { open: Some('|'), .. })))
        {
            *term = only.row.clone();
        }
        let group = open == Some('(') && close == Some(')') && terms.len() == 1;
        Ok(Part {
            row: vec![self.delimited(open, close, separator, terms)?],
            group,
        })
    }

    /// Up to the next `│` or `∣` of this bracket.
    fn expression_to_separator(&mut self) -> Result<Row, MathTooLarge> {
        let is_separator =
            |item: &Item| matches!(item, Item::Char('│' | '∣', look) if !look.run.literal);
        let mut to = self.at;
        while to < self.end && !is_separator(&self.input[to]) {
            to = match self.partners[to] {
                Some(close) if close > to && close < self.end => close + 1,
                _ => to + 1,
            };
        }
        let end = std::mem::replace(&mut self.end, to);
        let row = self.expression()?;
        self.end = end;
        Ok(row)
    }

    /// `(_a^b)c` — the scripts stand before the base.
    fn prescripts(&mut self) -> Result<Option<Row>, MathTooLarge> {
        let Some(close) = self.partners[self.at] else {
            return Ok(None);
        };
        let from = self.at;
        /* Only one pair of scripts between the parentheses, and something
        behind them: whatever else stands there (`(^13 C)O`) has no place in
        prescripts and would be lost. */
        let (mut at, mut last, mut turns) = (from + 1, None, 0);
        while at < close {
            let Class::Script { up } = class(&self.input[at]) else {
                return Ok(None);
            };
            turns += usize::from(last.is_some_and(|before: bool| before != up));
            last = Some(up);
            match self.behind_operand(at + 1, close) {
                Some(to) if turns < 2 => at = to,
                _ => return Ok(None),
            }
        }
        if self.class_at(close + 1).is_none_or(|c| {
            matches!(
                c,
                Class::Operator | Class::Space | Class::Close | Class::Fraction(_)
            )
        }) {
            return Ok(None);
        }
        let scripts = self.inside(false, |p| p.script_pair())?;
        let (sub, sup) = scripts.unwrap_or_default();
        let base = match self.peek() {
            Some(Class::Letter) => self.letter(),
            _ => self.simple(false)?,
        };
        let slots = vec![
            Slot::new(MathArg::Sub, sub.unwrap_or_default()),
            Slot::new(MathArg::Sup, sup.unwrap_or_default()),
            Slot::new(MathArg::Base, base.row),
        ];
        let row = vec![self.make(MathKind::PreScripts, slots)?];
        self.scripts(row).map(Some)
    }

    /// Where the operand of a script ends that begins at `at`, in front of
    /// `end`: letters and numbers, a bracket or an object, with or without a
    /// sign, as [`Self::simple`] reads them. `None` for anything else.
    fn behind_operand(&self, at: usize, end: usize) -> Option<usize> {
        let class_at = |i: usize| (i < end).then(|| class(&self.input[i]));
        let signed = at < end && is_sign(&self.input[at]);
        let mut to = at + usize::from(signed);
        match class_at(to) {
            None | Some(Class::Script { .. }) => signed.then_some(to),
            Some(Class::Object | Class::Hole) => Some(to + 1),
            Some(Class::Open | Class::Bar) => {
                let close = self.partners[to].filter(|&c| c > to + 1 && c < end);
                close.map(|c| c + 1)
            }
            Some(Class::Letter | Class::Digit) => {
                /* A mark stands on a letter, a point between two digits. */
                let mut on_letter = false;
                while let Some(class) = class_at(to) {
                    let point = !on_letter && is_point(&self.input[to]);
                    match class {
                        Class::Letter => on_letter = true,
                        Class::Digit => on_letter = false,
                        Class::Mark if on_letter => {}
                        _ if point && class_at(to + 1) == Some(Class::Digit) => {}
                        _ => break,
                    }
                    to += 1;
                }
                Some(to)
            }
            _ => None,
        }
    }

    /// `_a^b x`: with nothing in front of them, two scripts belong to what
    /// stands behind them.
    fn leading_scripts(&mut self) -> Result<Row, MathTooLarge> {
        let mut made = Row::new();
        match self.script_pair()? {
            (None, None) => {}
            (Some(sub), Some(sup)) => {
                let mark = self.at;
                self.at += usize::from(self.peek() == Some(Class::Space));
                let base = match self.peek() {
                    Some(Class::Letter) => self.letter().row,
                    Some(
                        Class::Digit | Class::Open | Class::Object | Class::Hole | Class::Word,
                    ) => self.simple(false)?.row,
                    _ => Row::new(),
                };
                made.push(if base.is_empty() {
                    self.at = mark;
                    self.scripted(base, Some(sub), Some(sup))?
                } else {
                    let slots = vec![
                        Slot::new(MathArg::Sub, sub),
                        Slot::new(MathArg::Sup, sup),
                        Slot::new(MathArg::Base, base),
                    ];
                    self.make(MathKind::PreScripts, slots)?
                });
            }
            (sub, sup) => made.push(self.scripted(Row::new(), sub, sup)?),
        }
        self.scripts(made)
    }

    /// `_a^b`, `^b_a`, or one of them.
    fn script_pair(&mut self) -> Result<(Option<Row>, Option<Row>), MathTooLarge> {
        let (mut sub, mut sup) = (None, None);
        while let Some(Class::Script { up }) = self.peek() {
            let slot = if up { &mut sup } else { &mut sub };
            if slot.is_some() {
                break;
            }
            let mark = self.at;
            self.at += 1;
            let row = self.script_operand(up)?;
            if row.is_empty() {
                self.at = mark;
                break;
            }
            *slot = Some(row);
        }
        Ok((sub, sup))
    }

    /// What `_` or `^` takes: `a_b_c` is `a_(b_c)`.
    fn script_operand(&mut self, up: bool) -> Result<Row, MathTooLarge> {
        self.deeper()?;
        let part = self.simple(true)?;
        let more = self.peek() == Some(Class::Script { up });
        let row = if more && !part.row.is_empty() {
            let mark = self.at;
            self.at += 1;
            let inner = self.script_operand(up)?;
            if inner.is_empty() {
                self.at = mark;
                part.bare()
            } else {
                /* The base is the last letter, or the brackets. */
                let mut row = part.row;
                let mut cut = row.len() - 1;
                while cut > 0 && crate::math_tree::joins_the_last(&row[cut]) {
                    cut -= 1;
                }
                if !matches!(class(&row[cut]), Class::Letter | Class::Object) {
                    cut = 0;
                }
                let base = row.split_off(cut);
                let arg = if up { MathArg::Sup } else { MathArg::Sub };
                let slots = vec![Slot::new(MathArg::Base, base), Slot::new(arg, inner)];
                row.push(self.make(MathKind::Scripts, slots)?);
                row
            }
        } else {
            part.bare()
        };
        self.depth -= 1;
        Ok(row)
    }

    /// The scripts and limits behind `base`; `base` as it is without any.
    fn scripts(&mut self, mut base: Row) -> Result<Row, MathTooLarge> {
        loop {
            match self.peek() {
                Some(Class::Script { .. }) => {
                    let (sub, sup) = self.script_pair()?;
                    if sub.is_none() && sup.is_none() {
                        break;
                    }
                    base = vec![self.scripted(base, sub, sup)?];
                }
                Some(Class::Limit { above }) => {
                    let mark = self.at;
                    self.at += 1;
                    let limit = self.simple(true)?;
                    if limit.row.is_empty() {
                        self.at = mark;
                        break;
                    }
                    base = vec![self.limit(base, above, limit.bare())?];
                }
                _ => break,
            }
        }
        /* Nothing came of it: the sign is a character. */
        if base.is_empty() && self.at < self.end {
            base.push(self.take());
        }
        Ok(base)
    }

    fn limit(&mut self, base: Row, above: bool, limit: Row) -> Result<Item, MathTooLarge> {
        if let [Item::Char(c, _)] = base.as_slice()
            && is_stretched_arrow(*c)
        {
            /* `→┴(a+b)`: the arrow is as long as what stands over it. */
            let kind = MathKind::GroupCharacter {
                mark: Some(*c),
                above: !above,
                mark_on_line: true,
            };
            return self.make(kind, vec![Slot::new(MathArg::Base, limit)]);
        }
        let slots = vec![
            Slot::new(MathArg::Base, base),
            Slot::new(MathArg::Limit, limit),
        ];
        self.make(MathKind::Limit { above }, slots)
    }

    fn scripted(
        &mut self,
        base: Row,
        sub: Option<Row>,
        sup: Option<Row>,
    ) -> Result<Item, MathTooLarge> {
        /* Under a brace the script is its text. */
        if let [Item::Object(object)] = base.as_slice()
            && let MathKind::GroupCharacter {
                above,
                mark_on_line: false,
                ..
            } = object.kind
        {
            let (over, under) = (sup.is_some(), sub.is_some());
            if over != under && over == above {
                let limit = sup.or(sub).unwrap_or_default();
                return self.limit(base, above, limit);
            }
        }
        /* `a_1` is built already and `^2` comes behind it. */
        if let [Item::Object(object)] = base.as_slice()
            && object.kind == MathKind::Scripts
            && (sub.is_none() || object.slot(MathArg::Sub).is_none())
            && (sup.is_none() || object.slot(MathArg::Sup).is_none())
        {
            let mut object = object.clone();
            object
                .slots
                .extend(sub.map(|row| Slot::new(MathArg::Sub, row)));
            object
                .slots
                .extend(sup.map(|row| Slot::new(MathArg::Sup, row)));
            crate::sort::by_key(&mut object.slots, |s| {
                (s.arg != MathArg::Base, s.arg == MathArg::Sup)
            });
            return self.finish(*object);
        }
        let mut slots = vec![Slot::new(MathArg::Base, base)];
        slots.extend(sub.map(|row| Slot::new(MathArg::Sub, row)));
        slots.extend(sup.map(|row| Slot::new(MathArg::Sup, row)));
        self.make(MathKind::Scripts, slots)
    }

    /// `√x`, `∛x`, `√(n&x)`.
    fn root(&mut self) -> Result<Row, MathTooLarge> {
        let mark = self.at;
        let sign = self.take_char();
        let degree = match sign {
            '∛' => Some('3'),
            '∜' => Some('4'),
            _ => None,
        };
        let look = Rc::<Look>::default();
        if degree.is_none()
            && self.peek() == Some(Class::Open)
            && let Some(cells) = self.cells_here()
            && cells == (1, 2)
        {
            let parts = self.inside(true, |p| {
                let degree = p.expression()?;
                p.at += 1;
                Ok((degree, p.expression()?))
            })?;
            if let Some((degree, base)) = parts {
                let slots = vec![
                    Slot::new(MathArg::Degree, degree),
                    Slot::new(MathArg::Base, base),
                ];
                return Ok(vec![self.make(MathKind::Radical, slots)?]);
            }
        }
        let base = self.simple(false)?;
        if base.row.is_empty() {
            /* A root of nothing yet: a sign while one types on. */
            self.at = mark + 1;
            self.input[mark] = Item::Char(sign, look);
            return Ok(vec![self.input[mark].clone()]);
        }
        let mut slots = Vec::new();
        slots.extend(degree.map(|d| Slot::new(MathArg::Degree, vec![Item::Char(d, look)])));
        slots.push(Slot::new(MathArg::Base, base.bare()));
        Ok(vec![self.make(MathKind::Radical, slots)?])
    }

    /// The rows and the most cells of a row in the bracket at the cursor.
    fn cells_here(&self) -> Option<(usize, usize)> {
        let close = self.partners[self.at].filter(|&c| c > self.at && c < self.end)?;
        let (mut rows, mut cells, mut most) = (1, 1, 1);
        let mut at = self.at + 1;
        while at < close {
            match class(&self.input[at]) {
                Class::Cell => cells += 1,
                Class::RowEnd => {
                    rows += 1;
                    cells = 1;
                }
                _ => {}
            }
            most = most.max(cells);
            at = match self.partners[at] {
                Some(to) if to > at && to < close => to + 1,
                _ => at + 1,
            };
        }
        Some((rows, most))
    }

    /// `■(a&b@c&d)`, `█(…)`, `Ⓒ(…)`, `⒨(…)`.
    fn array(&mut self) -> Result<Part, MathTooLarge> {
        let mark = self.at;
        let sign = self.take_char();
        if self.peek() != Some(Class::Open) || self.partners[self.at].is_none() {
            self.at = mark + 1;
            let sign = Item::Char(sign, Rc::default());
            self.input[mark] = sign.clone();
            return Ok(Part::plain(vec![sign]));
        }
        let aligned = matches!(sign, '█' | 'Ⓒ');
        let rows = self.inside(true, |p| {
            let mut rows: Vec<Vec<Row>> = vec![Vec::new()];
            loop {
                let mut cell = p.expression()?;
                /* A row of equations keeps its `&`: they align it. */
                while aligned && p.peek() == Some(Class::Cell) {
                    cell.push(p.take());
                    cell.extend(p.expression()?);
                }
                if let Some(row) = rows.last_mut() {
                    row.push(cell);
                }
                match p.peek() {
                    Some(Class::Cell) => p.at += 1,
                    Some(_) => {
                        p.at += 1;
                        rows.push(Vec::new());
                    }
                    None => return Ok(rows),
                }
            }
        })?;
        let mut rows = rows.unwrap_or_default();
        if aligned {
            let slots = rows
                .into_iter()
                .flatten()
                .map(|row| Slot::new(MathArg::Base, row))
                .collect();
            let kind = MathKind::EquationArray {
                align: MathBlockAlign::Center,
                row_gap: MathGap::default(),
                full_width: false,
            };
            let array = self.make(kind, slots)?;
            return Ok(Part::plain(vec![match sign {
                'Ⓒ' => self.delimited(Some('{'), None, '|', vec![vec![array]])?,
                _ => array,
            }]));
        }
        let columns = rows.iter().map(Vec::len).max().unwrap_or(1);
        /* A thousand `&` and a thousand `@` are a million cells. */
        self.cells = self
            .cells
            .saturating_add(columns.saturating_mul(rows.len()));
        if self.cells > MAX_MATH_NODES {
            return Err(MathTooLarge);
        }
        for row in &mut rows {
            row.resize(columns, Row::new());
        }
        let mut matrix = Object::new(
            matrix_of(columns),
            rows.iter_mut()
                .flat_map(std::mem::take)
                .map(|cell| Slot::new(MathArg::Base, cell))
                .collect(),
        );
        matrix.rows = vec![columns; rows.len()];
        let matrix = self.finish(matrix)?;
        let around = match sign {
            '⒨' => Some(('(', ')')),
            '⒩' => Some(('‖', '‖')),
            '⒱' => Some(('|', '|')),
            'ⓢ' => Some(('[', ']')),
            'Ⓢ' => Some(('{', '}')),
            _ => None,
        };
        Ok(Part::plain(vec![match around {
            Some((open, close)) => {
                self.delimited(Some(open), Some(close), '|', vec![vec![matrix]])?
            }
            None => matrix,
        }]))
    }

    /// `¯(x+1)`, `⏞(x+y)`, `▭(E=mc^2)`.
    fn cover(&mut self, class: Class) -> Result<Row, MathTooLarge> {
        let mark = self.at;
        let sign = self.take_char();
        let base = self.simple(false)?;
        if base.row.is_empty() {
            self.at = mark + 1;
            let sign = Item::Char(sign, Rc::default());
            self.input[mark] = sign.clone();
            return Ok(vec![sign]);
        }
        let kind = match sign {
            '¯' => MathKind::Bar { above: true },
            '▁' => MathKind::Bar { above: false },
            '▭' => MathKind::BorderBox(BoxLines::default()),
            _ if class == Class::Frame => MathKind::Box {
                operator: false,
                differential: false,
            },
            _ => MathKind::GroupCharacter {
                mark: Some(sign),
                above: matches!(sign, '⏞' | '⏜' | '⏠' | '⎴'),
                mark_on_line: false,
            },
        };
        let slots = vec![Slot::new(MathArg::Base, base.bare())];
        Ok(vec![self.make(kind, slots)?])
    }

    /// The combining mark at the cursor on `base`.
    fn marked(&mut self, base: Part) -> Result<Item, MathTooLarge> {
        let mark = self.take_char();
        let kind = match mark {
            '\u{0305}' => MathKind::Bar { above: true },
            '\u{0332}' => MathKind::Bar { above: false },
            mark => MathKind::Accent { mark: Some(mark) },
        };
        self.make(kind, vec![Slot::new(MathArg::Base, base.bare())])
    }

    /// What stands behind a space or `▒`, or right here; a hole when nothing
    /// does.
    fn argument(&mut self) -> Result<Row, MathTooLarge> {
        let mark = self.at;
        if matches!(self.peek(), Some(Class::Space)) {
            self.at += 1;
        }
        if matches!(self.peek(), Some(Class::Apply)) {
            self.at += 1;
            if matches!(self.peek(), Some(Class::Space)) {
                self.at += 1;
            }
        }
        self.deeper()?;
        let starts = match self.peek() {
            None | Some(Class::Cell | Class::RowEnd | Class::Close | Class::Space) => false,
            Some(Class::Operator) => matches!(
                self.input[self.at],
                Item::Char('-' | '−' | '+' | '±' | '∓' | '¬', _)
            ),
            Some(_) => true,
        };
        let row = if starts {
            let mut row = Row::new();
            if self.peek() == Some(Class::Operator) {
                row.push(self.take());
            }
            if self.at < self.end {
                row.extend(self.fraction()?.row);
            }
            row
        } else {
            if self.at == mark + 1 && self.at < self.end {
                self.at = mark;
            }
            vec![Item::Hole]
        };
        self.depth -= 1;
        Ok(row)
    }

    /// `∑_(i=1)^n▒a_i`.
    fn nary(&mut self) -> Result<Row, MathTooLarge> {
        let mark = self.at;
        let sign = self.take();
        let Item::Char(operator, look) = &sign else {
            return Ok(vec![sign]);
        };
        let (operator, look) = (*operator, look.clone());
        let mut limits = match is_integral(operator) {
            true => LimitPlace::Beside,
            false => LimitPlace::UnderOver,
        };
        let (mut sub, mut sup) = self.script_pair()?;
        while let Some(Class::Limit { above }) = self.peek() {
            self.at += 1;
            let row = self.simple(true)?.bare();
            limits = LimitPlace::UnderOver;
            *(if above { &mut sup } else { &mut sub }) = Some(row);
        }
        let limited = sub.is_some() || sup.is_some();
        let applied = self.peek() == Some(Class::Apply);
        let follows = match self.peek() {
            None => self.space,
            Some(class) => !matches!(
                class,
                Class::Operator | Class::Close | Class::Cell | Class::RowEnd | Class::Space
            ),
        };
        if !limited && !applied && !follows {
            self.at = mark + 1;
            return Ok(vec![Item::Char(operator, look)]);
        }
        let base = self.argument()?;
        let mut slots = Vec::new();
        slots.extend(sub.map(|row| Slot::new(MathArg::Sub, row)));
        slots.extend(sup.map(|row| Slot::new(MathArg::Sup, row)));
        slots.push(Slot::new(MathArg::Base, base));
        let kind = MathKind::Nary {
            operator: Some(operator),
            limits: Some(limits),
            grow: false,
        };
        Ok(vec![self.make(kind, slots)?])
    }

    /// `sin x`, `lim_(n→∞) a_n`: a function's name, spelled in letters nobody
    /// stands beside, and its argument.
    fn function(&mut self) -> Result<Option<Row>, MathTooLarge> {
        let letter = |item: &Item| matches!(item, Item::Char(c, l) if c.is_ascii_alphabetic() && !l.run.literal && !l.run.normal_text);
        let begins = self
            .at
            .checked_sub(1)
            .is_none_or(|b| !letter(&self.input[b]));
        if !begins {
            return Ok(None);
        }
        let mut to = self.at;
        let mut name = String::new();
        while to < self.end && letter(&self.input[to]) && name.len() < 8 {
            if let Item::Char(c, _) = &self.input[to] {
                name.push(*c);
            }
            to += 1;
        }
        if to < self.end && letter(&self.input[to]) {
            return Ok(None);
        }
        let Some(limit_below) = math_names::function(&name) else {
            return Ok(None);
        };
        let mark = self.at;
        let mut row = Row::new();
        while self.at < to {
            row.push(match self.take() {
                Item::Char(c, look) => Item::Char(c, upright(&look)),
                other => other,
            });
        }
        let named = row.clone();
        if limit_below && self.peek() == Some(Class::Script { up: false }) {
            let sign = self.at;
            self.at += 1;
            let below = self.script_operand(false)?;
            if below.is_empty() {
                self.at = sign;
            } else {
                row = vec![self.limit(row, false, below)?];
            }
        }
        if matches!(
            self.peek(),
            Some(Class::Script { .. } | Class::Limit { .. })
        ) {
            row = self.scripts(row)?;
        }
        let scripted = row != named;
        let follows = match self.peek() {
            None => self.space || scripted,
            Some(Class::Space | Class::Apply) => true,
            Some(class) => !matches!(
                class,
                Class::Operator
                    | Class::Close
                    | Class::Cell
                    | Class::RowEnd
                    | Class::Fraction(_)
                    | Class::Script { .. }
                    | Class::Limit { .. }
                    | Class::Factorial
            ),
        };
        if !follows {
            if !scripted && self.typed {
                /* Letters that may still be something else. */
                self.at = mark;
                for (i, item) in named.into_iter().enumerate() {
                    if let Item::Char(c, look) = item {
                        self.input[mark + i] = Item::Char(c, italic(&look));
                    }
                }
                return Ok(None);
            }
            return Ok(Some(row));
        }
        /* `sin(x) b` is sin(x) times b: the brackets hold all of it. */
        let argument = if self.peek() == Some(Class::Open) {
            self.factor()?.row
        } else {
            self.argument()?
        };
        let slots = vec![
            Slot::new(MathArg::FunctionName, row),
            Slot::new(MathArg::Base, argument),
        ];
        Ok(Some(vec![self.make(MathKind::Function, slots)?]))
    }
}

/// A matrix of `columns` centred columns.
pub(crate) fn matrix_of(columns: usize) -> MathKind {
    MathKind::Matrix {
        columns: vec![MathColumnAlign::Center; columns.min(crate::math::MAX_MATH_COLUMNS)],
        align: MathBlockAlign::Center,
        row_gap: MathGap::default(),
        column_gap: MathGap::default(),
    }
}

fn is_stretched_arrow(c: char) -> bool {
    matches!(c, '\u{2190}'..='\u{21FF}' | '\u{27F0}'..='\u{27FF}')
}

fn with_run(look: &Rc<Look>, change: impl FnOnce(&mut crate::math::MathRun)) -> Rc<Look> {
    let mut new = look.as_ref().clone();
    change(&mut new.run);
    new.origin = MathOrigin::default();
    Rc::new(new)
}

/// Ordinary text.
pub(crate) fn as_text(look: &Rc<Look>) -> Rc<Look> {
    with_run(look, |run| {
        run.normal_text = true;
        run.italic = false;
    })
}

/// A character that is no operator, whatever it looks like.
pub(crate) fn literal(look: &Rc<Look>) -> Rc<Look> {
    with_run(look, |run| run.literal = true)
}

fn upright(look: &Rc<Look>) -> Rc<Look> {
    with_run(look, |run| run.italic = false)
}

fn italic(look: &Rc<Look>) -> Rc<Look> {
    with_run(look, |run| run.italic = true)
}

/// Every `\name` of `row` as the character it stands for; the space that ends
/// a name goes with it.
pub(crate) fn with_names(row: Row) -> Row {
    let mut out = Row::with_capacity(row.len());
    let mut items = row.into_iter().peekable();
    while let Some(item) = items.next() {
        let Item::Char('\\', look) = &item else {
            out.push(item);
            continue;
        };
        let look = look.clone();
        let mut name = String::new();
        let mut letters = Row::new();
        while let Some(Item::Char(c, _)) =
            items.next_if(|i| matches!(i, Item::Char(c, _) if c.is_ascii_alphabetic()))
        {
            name.push(c);
            letters.push(Item::Char(c, look.clone()));
        }
        match math_names::keyword(&name) {
            Some(c) => {
                out.push(Item::Char(c, look));
                items.next_if(|i| matches!(i, Item::Char(' ', _)));
            }
            None => {
                out.push(item);
                out.extend(letters);
            }
        }
    }
    out
}

/// A line of text as a row of characters that look like `look`.
pub(crate) fn characters(text: &str, look: &Rc<Look>) -> Row {
    text.chars()
        .filter(|c| !c.is_control() && *c != '\u{FFFC}')
        .map(|c| Item::Char(c, look.clone()))
        .collect()
}
