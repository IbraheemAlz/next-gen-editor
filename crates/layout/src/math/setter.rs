//! Issue #858 — the objects of a formula, each a [`Piece`] around a baseline
//! (Knuth, *The TeXbook*, Appendix G; the rule numbers are its).

use super::atoms::{Class, class_of, combining, is_integral, settle_binary, space_between};
use super::glyphs::{Faces, Look};
use super::{MathBase, MathBox, MathGlyphRun, MathRow, MathRule};
use engine::math::{
    BoxLines, FractionKind, LimitPlace, MathAlphabet, MathArg, MathBlockAlign, MathColumnAlign,
    MathFormat, MathFormula, MathGap, MathKind, MathRun, is_invisible_operator,
};
use engine::math_letters::is_symbol_letter;
use text_pipeline::{FontStack, KernCorner, is_complex_script};

/// The most accents typed behind one letter that stand over it: each moves
/// everything below it, so an endless pile would take for ever.
const MAX_TYPED_ACCENTS: usize = 8;

/// Between two lines of a formula, in em.
pub(super) const LINE_GAP: f32 = 0.3;

/// The text of a formula that says where to type it.
const PLACEHOLDER_GREY: [u8; 4] = [0x80, 0x80, 0x80, 255];

/// An accent typed behind its letter.
fn is_typed_accent(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36F}' | '\u{20D0}'..='\u{20FF}')
}

/// A box under construction: its left edge on `x = 0`, its baseline on
/// `y = 0`, `y` growing down.
#[derive(Debug, Clone, Default)]
pub(super) struct Piece {
    pub width: f32,
    /// Of a grown glyph, when its ink is wider than its advance.
    pub ink_width: f32,
    pub ascent: f32,
    pub descent: f32,
    /// How far the top of the last glyph leans out of the box.
    pub italic: f32,
    /// The glyph and its size, when the piece is one glyph.
    pub glyph: Option<(u16, f32)>,
    /// It is a glyph of the formula's own face.
    pub own_face: bool,
    pub left: Class,
    pub right: Class,
    /// Of a word: where its characters behind the first begin.
    pub inner: Vec<f32>,
    pub runs: Vec<MathGlyphRun>,
    pub rules: Vec<MathRule>,
    pub rows: Vec<MathRow>,
}

impl Piece {
    fn of_class(mut self, class: Class) -> Self {
        (self.left, self.right) = (class, class);
        self
    }

    fn height(&self) -> f32 {
        self.ascent + self.descent
    }

    /// Put `child` with its left edge on `x` and its baseline on `y`.
    pub(super) fn place(&mut self, child: Piece, x: f32, y: f32) {
        self.width = self.width.max(x + child.width);
        self.ascent = self.ascent.max(child.ascent - y);
        self.descent = self.descent.max(child.descent + y);
        for mut run in child.runs {
            for g in &mut run.glyphs {
                g.x += x;
                g.y += y;
            }
            match self.runs.last_mut() {
                Some(last)
                    if last.font == run.font
                        && last.px_size == run.px_size
                        && last.color == run.color
                        && (last.faux_bold, last.faux_italic)
                            == (run.faux_bold, run.faux_italic) =>
                {
                    last.glyphs.append(&mut run.glyphs);
                }
                _ => self.runs.push(run),
            }
        }
        self.rules.extend(child.rules.into_iter().map(|r| MathRule {
            x: r.x + x,
            y: r.y + y,
            ..r
        }));
        self.rows.extend(child.rows.into_iter().map(|mut row| {
            row.shift(x, y);
            row
        }));
    }

    /// A filled rectangle; `y` is its top.
    fn rule(&mut self, x: f32, y: f32, width: f32, height: f32, color: [u8; 4]) {
        self.width = self.width.max(x + width);
        self.ascent = self.ascent.max(-y);
        self.descent = self.descent.max(y + height);
        self.rules.push(MathRule {
            x,
            y,
            width,
            height,
            color,
        });
    }

    pub(super) fn into_box(self, width: f32) -> MathBox {
        MathBox {
            width,
            ascent: self.ascent,
            descent: self.descent,
            slack: 0.0,
            lead: None,
            runs: self.runs,
            rules: self.rules,
            rows: self.rows,
            text: String::new(),
        }
    }
}

/// D, T, S or SS, cramped or not.
#[derive(Debug, Clone, Copy)]
struct Style {
    display: bool,
    /// 0 text, 1 script, 2 script of a script.
    level: u8,
    cramped: bool,
}

impl Style {
    fn smaller(self, by: i8) -> Self {
        Self {
            display: false,
            level: (self.level as i8 + by).clamp(0, 2) as u8,
            ..self
        }
    }

    fn script(self) -> Self {
        self.smaller(1)
    }

    /// A numerator: text size in display style, script size in text style.
    fn part(self) -> Self {
        self.smaller(i8::from(!self.display))
    }

    fn text(self) -> Self {
        self.smaller(0)
    }

    fn cramped(self) -> Self {
        Self {
            cramped: true,
            ..self
        }
    }
}

/// One thing in a row.
#[derive(Default)]
struct Atom {
    piece: Piece,
    /// `None`: a typed space, which is no neighbour to anyone.
    class: Option<(Class, Class)>,
    mark: Option<Mark>,
    /// The accents typed over it, in this run and the ones behind it.
    accents: usize,
    /// Its first item in the row (`engine::math_edit::MathPos::at`).
    item: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    /// Rows align here.
    Align,
    /// What follows is the number of the equation.
    Number,
    /// What follows is on a further line: the whole was too wide for one.
    Break,
}

/// What `&` and `#` are in a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Marks {
    Text,
    Align,
    AlignAndNumber,
}

/// One line of the formula.
pub(super) struct Line {
    pub piece: Piece,
    pub indent: f32,
    /// Where it aligns with the other lines.
    pub align_at: Option<f32>,
}

pub(super) struct Setter<'a> {
    formula: &'a MathFormula,
    faces: Faces<'a>,
    base: MathBase<'a>,
}

impl<'a> Setter<'a> {
    pub(super) fn new(formula: &'a MathFormula, fonts: &'a FontStack, base: &MathBase<'a>) -> Self {
        Self {
            formula,
            faces: Faces::new(fonts, base),
            base: *base,
        }
    }

    /// How far the further lines of a formula that is too wide stand in from
    /// its first: an inch in a formula of its own line (§22.1.2.122,
    /// `<m:wrapIndent>`), but never most of the column; nothing in a text.
    fn wrap_indent(&self) -> f32 {
        const INCH: f32 = 72.0;
        match self.formula.is_display() {
            true => (INCH * self.base.scale).min(self.base.width / 4.0),
            false => 0.0,
        }
    }

    /// Issue #899 — the atoms of a line of the formula that a further line
    /// starts with, because all of them do not go side by side into the
    /// column. As in Word a line breaks in front of an operator that stands
    /// free, never in a bracket or a fraction: as full as it gets, but rather
    /// at a relation than at another operator when that leaves it half full
    /// (*The TeXbook*, chapter 14). What has no operator stays too wide.
    fn breaks(&self, atoms: &[Atom], style: Style) -> Vec<usize> {
        let mut out = Vec::new();
        let column = self.base.width;
        if !(column > 0.0 && column.is_finite()) {
            return out;
        }
        let mut classes = settled(atoms).into_iter();
        let quad = self.px(style);
        /* The operators of the line so far: which atom, where, a relation? */
        let mut operators: Vec<(usize, f32, bool)> = Vec::new();
        let (mut line_start, mut x) = (0.0, 0.0);
        let mut previous: Option<Class> = None;
        for (i, atom) in atoms.iter().enumerate() {
            let class = atom.class.and_then(|_| classes.next());
            if let Some((left, right)) = class {
                x += previous.map_or(0.0, |p| space_between(p, left, false) * quad);
                let relation = left == Class::Rel;
                if (relation || left == Class::Bin) && previous.is_some_and(|p| p != Class::Rel) {
                    operators.push((i, x, relation));
                }
                previous = Some(right);
            }
            let end = x + atom.piece.width;
            loop {
                let room = match out.is_empty() {
                    true => column,
                    false => column - self.wrap_indent(),
                };
                if end - line_start <= room {
                    break;
                }
                operators.retain(|o| o.1 > line_start);
                let filled = |o: &&(usize, f32, bool)| o.2 && o.1 - line_start >= room / 2.0;
                let Some(&(at, start, _)) = operators.iter().rfind(filled).or(operators.last())
                else {
                    break;
                };
                out.push(at);
                line_start = start;
            }
            x = end;
        }
        out
    }

    /// The lines of one line that was too wide, under each other.
    fn under_each_other(&self, lines: Vec<Piece>) -> Piece {
        let mut lines = lines.into_iter();
        let mut out = lines.next().unwrap_or_default();
        for line in lines {
            let y = out.descent + LINE_GAP * self.base.px_size + line.ascent;
            out.place(line, self.wrap_indent(), y);
        }
        out
    }

    /// The white space the line leaves above the formula.
    pub(super) fn leading(&self) -> f32 {
        self.faces.constants.leading * self.base.px_size
    }

    pub(super) fn line(&mut self, at: usize) -> Line {
        let style = Style {
            display: self.formula.is_display(),
            level: 0,
            cramped: false,
        };
        let atoms = self.atoms(at, style, Marks::Text);
        let breaks = self.breaks(&atoms.0, style);
        let segments = self.segments(at, atoms, style, &breaks);
        let mut align_at = None;
        let mut lines = vec![Piece::default()];
        for (mark, segment) in segments {
            let line = lines.pop().unwrap_or_default();
            if mark == Some(Mark::Align) && lines.is_empty() && align_at.is_none() {
                align_at = Some(line.width);
            }
            if mark == Some(Mark::Break) {
                lines.extend([line, segment]);
            } else {
                lines.push(beside(line, segment, 0.0));
            }
        }
        Line {
            piece: self.under_each_other(lines),
            indent: 0.0,
            align_at,
        }
    }

    fn px(&self, style: Style) -> f32 {
        let c = &self.faces.constants;
        self.base.px_size
            * match style.level {
                0 => 1.0,
                1 => c.script_scale,
                _ => c.script_script_scale,
            }
    }

    /// The size and colour of an object's own marks.
    fn look(&self, format: &MathFormat, style: Style) -> Look {
        let text = format
            .half_points
            .map_or(self.base.px_size, |h| f32::from(h) / 2.0 * self.base.scale);
        Look {
            px: self.px(style) * text / self.base.px_size.max(0.01),
            color: format.named_color().unwrap_or(self.base.color),
            alphabet: MathAlphabet::Roman,
            bold: false,
            italic: false,
        }
    }

    fn arg_style(&self, at: usize, style: Style) -> Style {
        match self.formula.node(at).format.size_step {
            0 => style,
            step => style.smaller(-step),
        }
    }

    /// The argument `arg` of the object at `at`: nothing when it has none.
    fn arg(&mut self, at: usize, arg: MathArg, style: Style) -> Option<Piece> {
        let arg = self.formula.arg(at, arg)?;
        Some(self.row(arg, style))
    }

    fn required(&mut self, at: usize, arg: MathArg, style: Style) -> Piece {
        self.arg(at, arg, style).unwrap_or_default()
    }

    fn row(&mut self, at: usize, style: Style) -> Piece {
        let style = self.arg_style(at, style);
        let atoms = self.atoms(at, style, Marks::Text);
        let mut out = Piece::default();
        for (_, segment) in self.segments(at, atoms, style, &[]) {
            out = beside(out, segment, 0.0);
        }
        if self.formula.node(at).len() == 1 {
            out = self.nothing_yet(out, style);
        }
        out
    }

    /// An argument nobody wrote yet: Word's dotted box, where it is to be
    /// typed.
    fn nothing_yet(&self, empty: Piece, style: Style) -> Piece {
        let px = self.px(style);
        let (side, line, pad) = (0.5 * px, 0.04 * px, 0.06 * px);
        let mut out = Piece::default();
        const DASHES: u8 = 4;
        if self.faces.spend(4 * usize::from(DASHES)) {
            let step = side / f32::from(DASHES);
            let (dash, top) = (step * 0.55, -0.1 * px - side);
            for i in 0..DASHES {
                let along = (f32::from(i) + 0.225) * step;
                for far in [0.0, side - line] {
                    out.rule(pad + along, top + far, dash, line, self.base.color);
                    out.rule(pad + far, top + along, line, dash, self.base.color);
                }
            }
        }
        out.width = side + 2.0 * pad;
        out.rows = empty.rows;
        for row in &mut out.rows {
            row.shift(out.width / 2.0, 0.0);
        }
        out.of_class(Class::Ord)
    }

    /* ------------------------------------------------ rows */

    /// The things in the row at `at`, and how many items they are for the
    /// caret: a character each, an object.
    fn atoms(&mut self, at: usize, style: Style, marks: Marks) -> (Vec<Atom>, u32) {
        let mut atoms = Vec::new();
        let mut item = 0;
        let formula = self.formula;
        for child in formula.children(at) {
            let node = formula.node(child);
            match &node.kind {
                MathKind::Run(run) => {
                    self.run(run, &node.format, style, (marks, item), &mut atoms);
                    item += run.text.chars().count().max(1) as u32;
                }
                _ => {
                    let piece = self.object(child, style);
                    atoms.push(Atom {
                        class: Some((piece.left, piece.right)),
                        piece,
                        item,
                        ..Atom::default()
                    });
                    item += 1;
                }
            }
        }
        (atoms, item)
    }

    fn run(
        &mut self,
        run: &MathRun,
        format: &MathFormat,
        style: Style,
        (marks, first): (Marks, u32),
        atoms: &mut Vec<Atom>,
    ) {
        let mut look = Look {
            alphabet: run.alphabet,
            bold: run.bold,
            italic: run.italic,
            ..self.look(format, style)
        };
        if run.placeholder && format.named_color().is_none() {
            look.color = PLACEHOLDER_GREY;
        }
        let mark = |mark, item| Atom {
            mark: Some(mark),
            item,
            ..Atom::default()
        };
        if run.align_here {
            atoms.push(mark(Mark::Align, first));
        }
        if run.normal_text {
            let piece = self.faces.words(
                &run.text,
                &look,
                run.font_family.as_deref(),
                run.font_family_cs.as_deref(),
                false,
            );
            atoms.push(Atom {
                piece,
                class: Some((Class::Ord, Class::Ord)),
                item: first,
                ..Atom::default()
            });
            return;
        }
        /* A name (`sin`) and a word of a joined script are shaped as one. */
        let in_word = |c: char| match is_symbol_letter(c) {
            true => !run.italic && run.alphabet == MathAlphabet::Roman,
            false => is_complex_script(c) || c.is_alphabetic() && !run.italic,
        };
        let is_digit = |c: char| matches!(c, '0'..='9' | '٠'..='٩' | '۰'..='۹');
        let mut rest = run.text.as_str();
        let mut next = first;
        while let Some(c) = rest.chars().next() {
            let item = next;
            let mut word = rest.find(|c| !in_word(c)).unwrap_or(rest.len());
            /* An accent belongs to the letter in front of it, not to the word. */
            if rest[word..].starts_with(is_typed_accent)
                && let Some(last) = rest[..word].chars().next_back()
                && !is_complex_script(last)
            {
                word -= last.len_utf8();
            }
            if word > c.len_utf8() || (word > 0 && !is_symbol_letter(c)) {
                let (word, after) = rest.split_at(word);
                rest = after;
                next += word.chars().count() as u32;
                let piece = self.faces.words(word, &look, None, None, true);
                atoms.push(Atom {
                    piece,
                    class: Some((Class::Ord, Class::Ord)),
                    item,
                    ..Atom::default()
                });
                continue;
            }
            let before = &run.text[..run.text.len() - rest.len()];
            rest = &rest[c.len_utf8()..];
            next += 1;
            match (c, marks) {
                ('&', Marks::Align | Marks::AlignAndNumber) => {
                    atoms.push(mark(Mark::Align, item));
                    continue;
                }
                ('#', Marks::AlignAndNumber) => {
                    atoms.push(mark(Mark::Number, item));
                    continue;
                }
                _ => {}
            }
            if is_invisible_operator(c) {
                continue;
            }
            let space = super::atoms::space_width(c)
                .map(|w| w * look.px)
                .or_else(|| c.is_whitespace().then(|| self.faces.space(look.px)));
            if let Some(width) = space {
                atoms.push(Atom {
                    piece: Piece {
                        width,
                        ..Piece::default()
                    },
                    item,
                    ..Atom::default()
                });
                continue;
            }
            /* The comma of "1,000" is part of the number. */
            let in_number = c == ',' && before.ends_with(is_digit) && rest.starts_with(is_digit);
            let class = match run.literal || in_number {
                true => Class::Ord,
                false => class_of(super::atoms::drawn(c)),
            };
            if is_typed_accent(c)
                && let Some(last) = atoms.last_mut()
                && last.mark.is_none()
                && last.accents < MAX_TYPED_ACCENTS
            {
                let base = std::mem::take(&mut last.piece);
                last.piece = self.accented(base, Some(c), &look);
                last.accents += 1;
                continue;
            }
            atoms.push(Atom {
                piece: self.faces.char(c, &look),
                class: Some((class, class)),
                item,
                ..Atom::default()
            });
        }
    }

    /// The atoms of the row at node `at` put side by side with the space
    /// their classes ask for, cut at every mark and in front of the atoms
    /// `breaks` names; the mark is the one in front of the piece. Each piece
    /// knows where the row's items stand in it.
    fn segments(
        &self,
        at: usize,
        (atoms, items): (Vec<Atom>, u32),
        style: Style,
        breaks: &[usize],
    ) -> Vec<(Option<Mark>, Piece)> {
        let quad = self.px(style);
        let mut out: Vec<(Option<Mark>, Piece)> = vec![(None, Piece::default())];
        let is_line = self.formula.node(at).kind == MathKind::Line;
        let mut rows = vec![MathRow::new(at, is_line, quad)];
        let mut classes = settled(&atoms).into_iter();
        let mut breaks = breaks.iter().peekable();
        let mut previous: Option<Class> = None;
        for (i, atom) in atoms.into_iter().enumerate() {
            /* Behind what stands before it, not in front of the space it
            keeps: where the next character would appear. */
            if let (Some((_, before)), Some(row)) = (out.last(), rows.last_mut()) {
                row.stop(atom.item, before.width);
            }
            if breaks.next_if_eq(&&i).is_some() {
                out.push((Some(Mark::Break), Piece::default()));
                let mut row = MathRow::new(at, is_line, quad);
                row.stop(atom.item, 0.0);
                rows.push(row);
                previous = None;
            }
            if let Some(mark) = atom.mark {
                out.push((Some(mark), Piece::default()));
                rows.push(MathRow::new(at, is_line, quad));
                continue;
            }
            let Some((_, row)) = out.last_mut() else {
                continue;
            };
            let mut space = 0.0;
            if atom.class.is_some()
                && let Some((left, right)) = classes.next()
            {
                match previous {
                    Some(p) => space = space_between(p, left, style.level > 0) * quad,
                    None => row.left = left,
                }
                row.right = right;
                previous = Some(right);
            }
            let (left, right) = (row.left, row.right);
            let row_so_far = std::mem::take(row);
            let x = row_so_far.width + space;
            if let Some(places) = rows.last_mut() {
                for (i, inner) in atom.piece.inner.iter().enumerate() {
                    places.stop(atom.item + 1 + i as u32, x + inner);
                }
            }
            *row = beside(row_so_far, atom.piece, space);
            row.inner.clear();
            (row.left, row.right) = (left, right);
        }
        /* The first piece's left class and the last one's right class are the
        row's. */
        if let (Some((_, last)), Some(row)) = (out.last(), rows.last_mut()) {
            row.stop(items, last.width);
        }
        for ((_, piece), mut row) in out.iter_mut().zip(rows) {
            row.reach(piece.ascent, piece.descent);
            piece.rows.push(row);
        }
        out
    }

    /* ------------------------------------------------ objects */

    fn object(&mut self, at: usize, style: Style) -> Piece {
        let formula = self.formula;
        let node = formula.node(at);
        let look = self.look(&node.format, style);
        match &node.kind {
            MathKind::Fraction(kind) => self.fraction(at, *kind, &look, style),
            MathKind::Scripts => self.scripts(at, style),
            MathKind::PreScripts => self.pre_scripts(at, style),
            MathKind::Radical => self.radical(at, &look, style),
            MathKind::Nary {
                operator,
                limits,
                grow,
            } => self.nary(at, *operator, *limits, *grow, &look, style),
            MathKind::Delimiters {
                open,
                separator,
                close,
                grow,
            } => self.delimiters(at, (*open, *separator, *close), *grow, &look, style),
            MathKind::Matrix {
                columns,
                align,
                row_gap,
                column_gap,
            } => self.matrix(at, columns, *align, *row_gap, *column_gap, style),
            MathKind::EquationArray {
                align,
                row_gap,
                full_width,
            } => self.equations(at, *align, *row_gap, *full_width, style),
            MathKind::Function => self.function(at, style),
            MathKind::Limit { above } => {
                let base = self.required(at, MathArg::Base, style);
                let limit = self.required(at, MathArg::Limit, style.script());
                let class = (base.left, base.right);
                let mut out = match above {
                    true => self.limits(base, Some(limit), None, look.px),
                    false => self.limits(base, None, Some(limit), look.px),
                };
                (out.left, out.right) = class;
                out
            }
            MathKind::Accent { mark } => {
                let base = self.required(at, MathArg::Base, style.cramped());
                self.accented(base, *mark, &look)
            }
            MathKind::Bar { above } => {
                let base = self.required(at, MathArg::Base, style.cramped());
                self.barred(base, *above, &look)
            }
            MathKind::Box {
                operator,
                differential,
            } => {
                let mut out = self.required(at, MathArg::Base, style);
                if *operator {
                    out = out.of_class(Class::Rel);
                }
                if *differential {
                    out = beside(Piece::default(), out, look.px / 6.0);
                }
                out
            }
            MathKind::BorderBox(lines) => {
                let base = self.required(at, MathArg::Base, style);
                self.border_box(base, lines, &look)
            }
            MathKind::GroupCharacter {
                mark,
                above,
                mark_on_line,
            } => self.group_character(at, *mark, *above, *mark_on_line, &look, style),
            MathKind::Phantom {
                show,
                zero_width,
                zero_ascent,
                zero_descent,
            } => {
                let mut out = self.required(at, MathArg::Base, style);
                if !show {
                    out.runs.clear();
                    out.rules.clear();
                    out.glyph = None;
                }
                if *zero_width {
                    out.width = 0.0;
                }
                if *zero_ascent {
                    out.ascent = 0.0;
                }
                if *zero_descent {
                    out.descent = 0.0;
                }
                out
            }
            MathKind::Line | MathKind::Arg(_) | MathKind::Run(_) | MathKind::MatrixRow => {
                Piece::default()
            }
        }
    }

    /// Rule 15.
    #[inline(never)]
    fn fraction(&mut self, at: usize, kind: FractionKind, look: &Look, style: Style) -> Piece {
        let part = match kind {
            FractionKind::Linear | FractionKind::Skewed => style.text(),
            _ => style.part(),
        };
        let num = self.required(at, MathArg::Numerator, part);
        let den = self.required(at, MathArg::Denominator, part.cramped());
        let (px, k, d) = (look.px, self.faces.constants, usize::from(style.display));
        let axis = k.axis_height * px;
        let mut out = Piece::default();
        match kind {
            FractionKind::Linear => {
                let slash = self.faces.char('/', look);
                let x = num.width;
                out.place(num, 0.0, 0.0);
                let after = x + slash.width;
                out.place(slash, x, 0.0);
                out.place(den, after, 0.0);
                return out;
            }
            FractionKind::Skewed => {
                /* The numerator's middle a little above the axis, the
                denominator's below it, the slash between them. */
                let up = axis * 0.7 + num.descent.max(0.0);
                let down = (den.ascent - axis).max(0.0) * 0.5 + axis * 0.4;
                let top = up + num.ascent;
                let bottom = down + den.descent;
                let slash = self.faces.grown('/', look, top + bottom, true);
                let x = num.width - 0.08 * px;
                let after = x + slash.width - 0.08 * px;
                let y = (slash.ascent - slash.descent) / 2.0 - (top - bottom) / 2.0;
                out.place(num, 0.0, -up);
                out.place(slash, x.max(0.0), y);
                out.place(den, after.max(0.0), down);
                return out;
            }
            FractionKind::Bar | FractionKind::NoBar => {}
        }
        let (up, down);
        let rule = k.fraction_rule * px;
        if kind == FractionKind::Bar {
            up = (k.num_shift[d] * px).max(axis + rule / 2.0 + k.num_gap_min[d] * px + num.descent);
            down =
                (k.den_shift[d] * px).max(den.ascent + k.den_gap_min[d] * px + rule / 2.0 - axis);
        } else {
            let (top, bottom) = (k.stack_top_shift[d] * px, k.stack_bottom_shift[d] * px);
            let gap = (top - num.descent) + (bottom - den.ascent);
            let short = (k.stack_gap_min[d] * px - gap).max(0.0) / 2.0;
            (up, down) = (top + short, bottom + short);
        }
        let pad = 0.06 * px;
        let width = num.width.max(den.width);
        if kind == FractionKind::Bar {
            out.rule(pad, -axis - rule / 2.0, width, rule, look.color);
        }
        let (nx, dx) = ((width - num.width) / 2.0, (width - den.width) / 2.0);
        out.place(num, pad + nx, -up);
        out.place(den, pad + dx, down);
        out.width = width + 2.0 * pad;
        out.of_class(Class::Inner)
    }

    /// Rule 18: how far the scripts of `base` go down and up.
    fn script_shifts(
        &self,
        base: &Piece,
        sub: Option<&Piece>,
        sup: Option<&Piece>,
        px: f32,
        style: Style,
    ) -> (f32, f32) {
        let k = &self.faces.constants;
        let tall = base.glyph.is_none();
        let mut down = 0.0_f32;
        let mut up = 0.0_f32;
        if let Some(sub) = sub {
            down = (k.sub_shift_down * px).max(sub.ascent - k.sub_top_max * px);
            if tall {
                down = down.max(base.descent + k.sub_drop_min * px);
            }
        }
        if let Some(sup) = sup {
            let shift = match style.cramped {
                true => k.sup_shift_up_cramped,
                false => k.sup_shift_up,
            };
            up = (shift * px).max(k.sup_bottom_min * px + sup.descent);
            if tall {
                up = up.max(base.ascent - k.sup_drop_max * px);
            }
        }
        if let (Some(sub), Some(sup)) = (sub, sup) {
            let short = k.sub_sup_gap_min * px - ((up - sup.descent) + (down - sub.ascent));
            if short > 0.0 {
                let raise = (k.sup_bottom_max_with_sub * px - (up - sup.descent)).clamp(0.0, short);
                up += raise;
                down += short - raise;
            }
        }
        (down, up)
    }

    /// `sub` and `sup` behind `base`.
    fn with_scripts(
        &self,
        base: Piece,
        sub: Option<Piece>,
        sup: Option<Piece>,
        px: f32,
        style: Style,
        operator: bool,
    ) -> Piece {
        if sub.is_none() && sup.is_none() {
            return base;
        }
        let (down, up) = self.script_shifts(&base, sub.as_ref(), sup.as_ref(), px, style);
        let class = (base.left, base.right);
        let width = base.width;
        /* The slant of a letter moves its superscript, the slant of an
        integral its subscript. */
        let lean = base.italic;
        let (sub_x, sup_x) = match operator {
            true => (width - lean, width),
            false => (width, width + lean),
        };
        let mut out = Piece::default();
        let mut end = width;
        let sub_kern = sub.as_ref().map_or(0.0, |s| {
            self.faces
                .kern(&base, KernCorner::BottomRight, s.ascent - down)
        });
        let sup_kern = sup.as_ref().map_or(0.0, |s| {
            self.faces.kern(&base, KernCorner::TopRight, up - s.descent)
        });
        out.place(base, 0.0, 0.0);
        if let Some(sub) = sub {
            end = end.max(sub_x + sub_kern + sub.width);
            out.place(sub, sub_x + sub_kern, down);
        }
        if let Some(sup) = sup {
            end = end.max(sup_x + sup_kern + sup.width);
            out.place(sup, sup_x + sup_kern, -up);
        }
        out.width = end + self.faces.constants.space_after_script * px;
        (out.left, out.right) = class;
        out
    }

    #[inline(never)]
    fn scripts(&mut self, at: usize, style: Style) -> Piece {
        let base = self.required(at, MathArg::Base, style);
        let sub = self.arg(at, MathArg::Sub, style.script().cramped());
        let sup = self.arg(at, MathArg::Sup, style.script());
        self.with_scripts(base, sub, sup, self.px(style), style, false)
    }

    #[inline(never)]
    fn pre_scripts(&mut self, at: usize, style: Style) -> Piece {
        let base = self.required(at, MathArg::Base, style);
        let sub = self.arg(at, MathArg::Sub, style.script().cramped());
        let sup = self.arg(at, MathArg::Sup, style.script());
        let px = self.px(style);
        let (down, up) = self.script_shifts(&base, sub.as_ref(), sup.as_ref(), px, style);
        let width = sub.iter().chain(&sup).map(|p| p.width).fold(0.0, f32::max);
        let class = (base.left, base.right);
        let mut out = Piece::default();
        if let Some(sub) = sub {
            let x = width - sub.width;
            out.place(sub, x, down);
        }
        if let Some(sup) = sup {
            let x = width - sup.width;
            out.place(sup, x, -up);
        }
        let gap = self.faces.constants.space_after_script * px;
        out.italic = base.italic;
        out.place(base, width + gap, 0.0);
        (out.left, out.right) = class;
        out
    }

    /// Rule 11.
    #[inline(never)]
    fn radical(&mut self, at: usize, look: &Look, style: Style) -> Piece {
        let base = self.required(at, MathArg::Base, style.cramped());
        let degree = self.arg(
            at,
            MathArg::Degree,
            Style {
                display: false,
                level: 2,
                cramped: false,
            },
        );
        let (px, k) = (look.px, self.faces.constants);
        let rule = k.radical_rule * px;
        let gap = k.radical_gap[usize::from(style.display)] * px;
        /* An empty root is as high as a letter. */
        let inside = base.height().max(0.5 * px);
        let sign = self.faces.grown('√', look, inside + gap + rule, true);
        let height = sign.height();
        let gap = gap.max((gap + height - rule - inside) / 2.0);
        let top = base.ascent.max(inside - base.descent) + gap + rule;
        let mut out = Piece::default();
        let mut x = 0.0;
        if let Some(degree) = degree.filter(|d| d.width > 0.0) {
            let before = k.radical_kern_before_degree * px;
            let after = (k.radical_kern_after_degree * px).max(-(degree.width + before));
            let raise = k.radical_degree_raise * height - (height - top);
            x = before + degree.width + after;
            let y = -(raise + degree.descent);
            out.place(degree, before, y);
        }
        let sign_ascent = sign.ascent;
        let after = x + sign.width;
        out.place(sign, x, sign_ascent - top);
        /* The rule starts inside the sign's own corner. */
        let lap = rule / 4.0;
        out.rule(after - lap, -top, base.width + lap, rule, look.color);
        out.ascent = out.ascent.max(top + k.radical_extra_ascender * px / 2.0);
        out.place(base, after, 0.0);
        out
    }

    /// Rule 13, and 13a for limits above and below.
    #[inline(never)]
    fn nary(
        &mut self,
        at: usize,
        operator: Option<char>,
        limits: Option<LimitPlace>,
        grow: bool,
        look: &Look,
        style: Style,
    ) -> Piece {
        let formula = self.formula;
        let operand_style = style;
        let operand = formula
            .arg(at, MathArg::Base)
            .map(|b| self.row(b, operand_style));
        let sub = self.arg(at, MathArg::Sub, style.script().cramped());
        let sup = self.arg(at, MathArg::Sup, style.script());
        let (px, k) = (look.px, self.faces.constants);
        let axis = k.axis_height * px;
        let sign = operator.map(|c| {
            let mut target = match style.display {
                true => k.display_operator_min_height * px,
                false => 0.0,
            };
            if let (true, Some(o)) = (grow, &operand) {
                target = target.max(2.0 * (o.ascent - axis).max(o.descent + axis));
            }
            let sign = self.faces.grown(c, look, target, true);
            on_axis(sign, axis)
        });
        let beside_it = !style.display
            || limits == Some(LimitPlace::Beside)
            || limits.is_none() && operator.is_some_and(is_integral);
        let head = match sign {
            Some(sign) if beside_it => {
                let mut sign = sign;
                sign.glyph = None;
                self.with_scripts(sign, sub, sup, px, style, true)
            }
            Some(sign) => self.limits(sign, sup, sub, px),
            None => self.with_scripts(Piece::default(), sub, sup, px, style, false),
        };
        let Some(operand) = operand else {
            return head.of_class(Class::Op);
        };
        let space = space_between(Class::Op, operand.left, style.level > 0) * px;
        let right = operand.right;
        let mut out = beside(head, operand, space);
        (out.left, out.right) = (Class::Op, right);
        out
    }

    /// `over` and `under` centred above and below `base`.
    fn limits(&self, base: Piece, over: Option<Piece>, under: Option<Piece>, px: f32) -> Piece {
        let k = &self.faces.constants;
        let lean = match base.glyph {
            Some(_) => base.italic / 2.0,
            None => 0.0,
        };
        let width = [Some(&base), over.as_ref(), under.as_ref()]
            .into_iter()
            .flatten()
            .map(|p| p.width)
            .fold(0.0, f32::max);
        let (ascent, descent) = (base.ascent, base.descent);
        let mut out = Piece::default();
        let x = (width - base.width) / 2.0;
        out.place(base, x, 0.0);
        if let Some(over) = over {
            let rise = (k.upper_limit_rise_min * px)
                .max(k.upper_limit_gap_min * px + over.descent.max(0.0));
            let x = (width - over.width) / 2.0 + lean;
            out.place(over, x, -(ascent + rise));
        }
        if let Some(under) = under {
            let drop =
                (k.lower_limit_gap_min * px + under.ascent).max(k.lower_limit_drop_min * px * 0.7);
            let x = (width - under.width) / 2.0 - lean;
            out.place(under, x.max(0.0), descent + drop);
        }
        out.width = width;
        out
    }

    /// Rule 19: brackets as high as what they hold, centred on the axis.
    #[inline(never)]
    fn delimiters(
        &mut self,
        at: usize,
        (open, separator, close): (Option<char>, Option<char>, Option<char>),
        grow: bool,
        look: &Look,
        style: Style,
    ) -> Piece {
        let formula = self.formula;
        let terms: Vec<Piece> = formula
            .children(at)
            .map(|term| self.row(term, style))
            .collect();
        let (px, k) = (look.px, self.faces.constants);
        let axis = k.axis_height * px;
        let ascent = terms.iter().map(|t| t.ascent).fold(0.0, f32::max);
        let descent = terms.iter().map(|t| t.descent).fold(0.0, f32::max);
        let reach = 2.0 * (ascent - axis).max(descent + axis);
        let target = match grow && ascent + descent > 0.9 * px {
            true => (reach * 0.901).max(reach - 0.5 * px),
            false => 0.0,
        };
        let bracket = |c: char| {
            let glyph = self.faces.grown(c, look, target, true);
            match target > 0.0 {
                true => on_axis(glyph, axis),
                false => glyph,
            }
        };
        let mut out = Piece::default();
        if let Some(c) = open {
            out = beside(out, bracket(c), 0.0);
        }
        let mut first = true;
        for term in terms {
            if let (false, Some(c)) = (first, separator) {
                let gap = match class_of(c) {
                    Class::Punct => (0.0, px / 6.0),
                    _ => (px / 10.0, px / 10.0),
                };
                out = beside(out, bracket(c), gap.0);
                out.width += gap.1;
            }
            first = false;
            out = beside(out, term, 0.0);
        }
        if let Some(c) = close {
            out = beside(out, bracket(c), 0.0);
        }
        out.glyph = None;
        out.left = Class::Open;
        out.right = Class::Close;
        out
    }

    fn row_gap(&self, gap: MathGap, px: f32) -> f32 {
        match gap {
            /* A line is 1.2 em: 0.9 of it letters. */
            MathGap::Percent(p) => 0.3 * px + 1.2 * px * (f32::from(p) / 100.0 - 1.0),
            MathGap::Twips(t) => f32::from(t) / 20.0 * self.base.scale,
        }
        .max(0.0)
    }

    /// Where the baselines of `rows` (ascent, descent) stand around the
    /// formula's baseline.
    fn stacked(&self, rows: &[(f32, f32)], gap: f32, align: MathBlockAlign, px: f32) -> Vec<f32> {
        let mut y = 0.0_f32;
        let mut baselines = Vec::with_capacity(rows.len());
        for (i, (ascent, descent)) in rows.iter().enumerate() {
            y += if i > 0 { gap } else { 0.0 } + ascent;
            baselines.push(y);
            y += descent;
        }
        let shift = match align {
            MathBlockAlign::Center => y / 2.0 + self.faces.constants.axis_height * px,
            MathBlockAlign::Top => baselines.first().copied().unwrap_or(0.0),
            MathBlockAlign::Bottom => baselines.last().copied().unwrap_or(0.0),
        };
        baselines.iter().map(|b| b - shift).collect()
    }

    #[inline(never)]
    fn matrix(
        &mut self,
        at: usize,
        columns: &[MathColumnAlign],
        align: MathBlockAlign,
        row_gap: MathGap,
        column_gap: MathGap,
        style: Style,
    ) -> Piece {
        let style = style.text();
        let px = self.px(style);
        let formula = self.formula;
        let rows: Vec<Vec<Piece>> = formula
            .children(at)
            .map(|row| {
                formula
                    .children(row)
                    .map(|cell| self.row(cell, style))
                    .collect()
            })
            .collect();
        let count = rows.iter().map(Vec::len).max().unwrap_or(0);
        let widths: Vec<f32> = (0..count)
            .map(|c| {
                rows.iter()
                    .filter_map(|r| r.get(c))
                    .map(|p| p.width)
                    .fold(0.0, f32::max)
            })
            .collect();
        let gap = match column_gap {
            MathGap::Percent(p) => px * f32::from(p) / 100.0,
            MathGap::Twips(t) => f32::from(t) / 20.0 * self.base.scale,
        };
        let extents: Vec<(f32, f32)> = rows
            .iter()
            .map(|r| {
                let ascent = r.iter().map(|p| p.ascent).fold(0.7 * px, f32::max);
                let descent = r.iter().map(|p| p.descent).fold(0.2 * px, f32::max);
                (ascent, descent)
            })
            .collect();
        let baselines = self.stacked(&extents, self.row_gap(row_gap, px), align, px);
        let mut out = Piece::default();
        for (row, y) in rows.into_iter().zip(baselines) {
            let mut x = 0.0;
            for (c, cell) in row.into_iter().enumerate() {
                let free = widths[c] - cell.width;
                let dx = match columns.get(c).copied().unwrap_or_default() {
                    MathColumnAlign::Center => free / 2.0,
                    MathColumnAlign::Left => 0.0,
                    MathColumnAlign::Right => free,
                };
                out.place(cell, x + dx, y);
                x += widths[c] + gap;
            }
        }
        out.width = widths.iter().sum::<f32>() + gap * count.saturating_sub(1) as f32;
        out.of_class(Class::Inner)
    }

    #[inline(never)]
    fn equations(
        &mut self,
        at: usize,
        align: MathBlockAlign,
        row_gap: MathGap,
        full_width: bool,
        style: Style,
    ) -> Piece {
        let px = self.px(style);
        let formula = self.formula;
        let marks = match full_width {
            true => Marks::AlignAndNumber,
            false => Marks::Align,
        };
        let mut rows: Vec<Vec<Piece>> = Vec::new();
        let mut numbers: Vec<Option<Piece>> = Vec::new();
        for row in formula.children(at) {
            let style = self.arg_style(row, style);
            let atoms = self.atoms(row, style, marks);
            let mut number = None;
            let mut segments = Vec::new();
            let empty = formula.node(row).len() == 1;
            for (mark, mut piece) in self.segments(row, atoms, style, &[]) {
                if empty {
                    piece = self.nothing_yet(piece, style);
                }
                match (mark, &mut number) {
                    (Some(Mark::Number), _) => number = Some(piece),
                    (_, Some(n)) => *n = beside(std::mem::take(n), piece, 0.0),
                    _ => segments.push(piece),
                }
            }
            rows.push(segments);
            numbers.push(number);
        }
        /* The marks of a row take turns: the first aligns, the second is
        where the space goes, … */
        let count = rows.iter().map(Vec::len).max().unwrap_or(0);
        let widths: Vec<f32> = (0..count)
            .map(|c| {
                rows.iter()
                    .filter_map(|r| r.get(c))
                    .map(|p| p.width)
                    .fold(0.0, f32::max)
            })
            .collect();
        let gap_before = |c: usize| match c > 0 && c % 2 == 0 {
            true => px,
            false => 0.0,
        };
        let natural = widths.iter().sum::<f32>() + (0..count).map(gap_before).sum::<f32>();
        let width = match full_width && self.formula.is_display() && self.base.width.is_finite() {
            true => natural.max(self.base.width),
            false => natural,
        };
        let extents: Vec<(f32, f32)> = rows
            .iter()
            .zip(&numbers)
            .map(|(r, n)| {
                let all = || r.iter().chain(n);
                let ascent = all().map(|p| p.ascent).fold(0.7 * px, f32::max);
                let descent = all().map(|p| p.descent).fold(0.2 * px, f32::max);
                (ascent, descent)
            })
            .collect();
        let baselines = self.stacked(&extents, self.row_gap(row_gap, px), align, px);
        let mut out = Piece::default();
        for ((row, number), y) in rows.into_iter().zip(numbers).zip(baselines) {
            let mut x = (width - natural) / 2.0;
            let marked = count > 1;
            for (c, segment) in row.into_iter().enumerate() {
                x += gap_before(c);
                let free = widths[c] - segment.width;
                let dx = match (marked, c % 2) {
                    (false, _) => free / 2.0,
                    (true, 0) => free,
                    (true, _) => 0.0,
                };
                out.place(segment, x + dx, y);
                x += widths[c];
            }
            if let Some(number) = number {
                let x = width - number.width;
                out.place(number, x, y);
            }
        }
        out.width = width;
        out.of_class(Class::Inner)
    }

    #[inline(never)]
    fn function(&mut self, at: usize, style: Style) -> Piece {
        let name = self
            .arg(at, MathArg::FunctionName, style)
            .unwrap_or_default();
        let argument = self.required(at, MathArg::Base, style);
        let (left, right) = match name.width > 0.0 {
            true => (Class::Op, argument.right),
            false => (argument.left, argument.right),
        };
        let space = match name.width > 0.0 && argument.width > 0.0 {
            true => space_between(Class::Op, argument.left, style.level > 0) * self.px(style),
            false => 0.0,
        };
        let mut out = beside(name, argument, space);
        (out.left, out.right) = (left, right);
        out
    }

    /// Rule 12.
    fn accented(&self, base: Piece, mark: Option<char>, look: &Look) -> Piece {
        let class = (base.left, base.right);
        let below = matches!(mark, Some('\u{323}'..='\u{333}' | '\u{20E8}'..='\u{20EF}'));
        let mark = match mark.map(combining) {
            Some('\u{305}') => return self.barred(base, true, look),
            Some('\u{332}') => return self.barred(base, false, look),
            mark => mark,
        };
        let Some((mark, axis)) = mark.and_then(|m| self.faces.accent(m, look, base.width)) else {
            return base;
        };
        let k = &self.faces.constants;
        let at = self.faces.accent_axis(&base);
        let (width, ascent, descent) = (base.width, base.ascent, base.descent);
        let glyph = (base.glyph, base.own_face, base.italic);
        let mut out = Piece::default();
        out.place(base, 0.0, 0.0);
        let y = match below {
            true => descent + k.bar_gap * look.px + mark.ascent.max(0.0),
            false => ascent.min(k.accent_base_height * look.px) - ascent,
        };
        out.place(mark, at - axis, y);
        out.width = width;
        (out.glyph, out.own_face, out.italic) = glyph;
        (out.left, out.right) = class;
        out
    }

    /// Rules 9 and 10.
    fn barred(&self, base: Piece, above: bool, look: &Look) -> Piece {
        let k = &self.faces.constants;
        let (gap, rule, extra) = (
            k.bar_gap * look.px,
            k.bar_rule * look.px,
            k.bar_extra * look.px,
        );
        let (width, ascent, descent) = (base.width, base.ascent, base.descent);
        let mut out = Piece::default();
        out.place(base, 0.0, 0.0);
        if above {
            out.rule(0.0, -(ascent + gap + rule), width, rule, look.color);
            out.ascent += extra;
        } else {
            out.rule(0.0, descent + gap, width, rule, look.color);
            out.descent += extra;
        }
        out
    }

    fn border_box(&self, base: Piece, lines: &BoxLines, look: &Look) -> Piece {
        let rule = self.faces.constants.fraction_rule * look.px;
        let pad = 0.2 * look.px;
        let (w, a, d) = (
            base.width + 2.0 * pad,
            base.ascent + pad,
            base.descent + pad,
        );
        let mut out = Piece::default();
        out.place(base, pad, 0.0);
        (out.width, out.ascent, out.descent) = (w, a, d);
        let height = a + d;
        let color = look.color;
        let mut line = |x: f32, y: f32, w: f32, h: f32, on: bool| {
            if on {
                out.rule(x, y, w, h, color);
            }
        };
        line(0.0, -a, w, rule, lines.top);
        line(0.0, d - rule, w, rule, lines.bottom);
        line(0.0, -a, rule, height, lines.left);
        line(w - rule, -a, rule, height, lines.right);
        line(0.0, (d - a - rule) / 2.0, w, rule, lines.strike_horizontal);
        line((w - rule) / 2.0, -a, rule, height, lines.strike_vertical);
        /* A slanted line as steps no longer than it is thick. */
        let steps = (w.max(height) / rule.max(0.5)).ceil().clamp(1.0, 400.0);
        let slanted = usize::from(lines.strike_rising) + usize::from(lines.strike_falling);
        let drawn = slanted > 0 && self.faces.spend(slanted * steps as usize);
        for i in 0..if drawn { steps as usize } else { 0 } {
            let t = i as f32 / steps;
            let (sw, sh) = (w / steps + rule * 0.3, height / steps + rule * 0.3);
            line(t * w, d - t * height - sh, sw, sh, lines.strike_rising);
            line(t * w, t * height - a, sw, sh, lines.strike_falling);
        }
        out
    }

    #[inline(never)]
    fn group_character(
        &mut self,
        at: usize,
        mark: Option<char>,
        above: bool,
        mark_on_line: bool,
        look: &Look,
        style: Style,
    ) -> Piece {
        let base_style = match mark_on_line {
            true => style.script(),
            false => style,
        };
        let base = self.required(at, MathArg::Base, base_style);
        let Some(mark) = mark else {
            return base;
        };
        let k = self.faces.constants;
        let width = match mark_on_line {
            true => base.width + 0.4 * look.px,
            false => base.width,
        };
        let sign = self.faces.grown(mark, look, width, false);
        if mark_on_line {
            let out = match above {
                /* The character is above: the base stands below it. */
                true => self.limits(sign, None, Some(base), look.px),
                false => self.limits(sign, Some(base), None, look.px),
            };
            return out.of_class(Class::Rel);
        }
        let gap = k.bar_gap * look.px * 0.75;
        let class = (base.left, base.right);
        let width = base.width.max(sign.width);
        let (bx, sx) = ((width - base.width) / 2.0, (width - sign.width) / 2.0);
        let (ascent, descent) = (base.ascent, base.descent);
        let mut out = Piece::default();
        out.place(base, bx, 0.0);
        let y = match above {
            true => -(ascent + gap + sign.descent),
            false => descent + gap + sign.ascent,
        };
        out.place(sign, sx, y);
        (out.left, out.right) = class;
        out
    }
}

/// The classes of a row's atoms, an operator with nothing beside it as a sign.
fn settled(atoms: &[Atom]) -> Vec<(Class, Class)> {
    let mut classes: Vec<(Class, Class)> = atoms.iter().filter_map(|a| a.class).collect();
    settle_binary(&mut classes);
    classes
}

/// `right` behind `left`, `space` between them.
fn beside(mut left: Piece, right: Piece, space: f32) -> Piece {
    /* A strut (an unseen phantom) has no width and is no nothing. */
    let size = left.width.max(left.ascent).max(left.descent);
    if left.runs.is_empty() && left.rules.is_empty() && size + space == 0.0 {
        let mut right = right;
        right.rows.append(&mut left.rows);
        return right;
    }
    let width = left.width + space + right.width;
    let (italic, class) = (right.italic, right.right);
    let x = left.width + space;
    left.place(right, x, 0.0);
    left.width = width;
    left.italic = italic;
    left.right = class;
    left.glyph = None;
    left
}

/// The glyph moved so that its middle stands on the axis.
fn on_axis(glyph: Piece, axis: f32) -> Piece {
    let y = (glyph.ascent - glyph.descent) / 2.0 - axis;
    let keep = (glyph.italic, glyph.glyph, glyph.own_face);
    let mut out = Piece::default();
    out.place(glyph, 0.0, y);
    (out.italic, out.glyph, out.own_face) = keep;
    out
}
