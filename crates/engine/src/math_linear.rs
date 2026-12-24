//! Issue #858 — a formula as one line of text
//! ([`MathFormula::linear_text`]): the accessibility label, the plain-text
//! copy, the text a PDF reader extracts. ONE spelling for all of them.
//!
//! It follows UnicodeMath (Unicode Technical Note #28, "UnicodeMath, a nearly
//! plain-text encoding of mathematics"), the linear format Word itself
//! writes: `a/b`, `x^2`, `a_i`, `√(x+1)`, `∑_(i=1)^n`, parentheses only
//! around an operand that is more than letters and digits, a space where the
//! next letter would join an operand that ended. Where UnicodeMath writes a
//! mark that only its parser wants (`▒` in front of an n-ary operand,
//! `■(a&b@c&d)` for a matrix), a person gets the plain form: a space, and
//! `a, b; c, d`.

use crate::math::{
    FractionKind, MathAlphabet, MathArg, MathFormula, MathKind, MathRun,
    is_invisible_operator as invisible,
};
use crate::math_letters::{is_symbol_letter, styled_letter};

impl MathFormula {
    /// The formula as one line of text (one per line of a display formula).
    pub fn linear_text(&self) -> String {
        let spelled: &str = self.spelled.0.get_or_init(|| self.spell().into());
        spelled.to_owned()
    }

    fn spell(&self) -> String {
        let mut w = Linear {
            formula: self,
            out: String::new(),
            operand_open: false,
        };
        for (i, line) in self.lines().enumerate() {
            if i > 0 {
                w.out.push('\n');
                w.operand_open = false;
            }
            w.row(line, RowMarks::None);
        }
        w.out
    }
}

/// The characters of a row that are marks for the layout, not text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RowMarks {
    None,
    /// A row of an equation array: `&` aligns it.
    Aligned,
    /// The same, with its number behind a `#`.
    Numbered,
}

/// Characters an operand may hold without parentheses, and that would join
/// one written without them.
fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(c, '.' | '∞' | '\'' | '′' | '″' | '%' | '°')
        || matches!(c, '\u{0300}'..='\u{036F}' | '\u{20D0}'..='\u{20FF}')
}

fn is_combining(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036F}' | '\u{20D0}'..='\u{20FF}')
}

struct Linear<'a> {
    formula: &'a MathFormula,
    out: String,
    /// The last thing written is an operand without parentheses (`1/2`,
    /// `x^2`): a letter or a bracket right behind it needs a space.
    operand_open: bool,
}

impl Linear<'_> {
    /// A space, when what follows would read as part of the last operand.
    fn lead(&mut self) {
        if self.operand_open {
            self.out.push(' ');
            self.operand_open = false;
        }
    }

    /// A space, when what follows starts with a word and a word stands right
    /// before it (`x` and `1/2`, `x` and `sin`).
    fn split_words(&mut self) {
        self.lead();
        if self.out.chars().next_back().is_some_and(is_word_char) {
            self.out.push(' ');
        }
    }

    fn symbol(&mut self, c: char) {
        self.lead();
        self.out.push(c);
    }

    fn text(&mut self, run: &MathRun, marks: RowMarks) {
        let alphabet = run.alphabet;
        /* `ℝ` is not `R`; an italic or a bold letter is the same letter. */
        let letter = move |c| match alphabet {
            MathAlphabet::Script | MathAlphabet::Fraktur | MathAlphabet::DoubleStruck => {
                styled_letter(alphabet, false, false, c)
            }
            MathAlphabet::Roman | MathAlphabet::SansSerif | MathAlphabet::Monospace => c,
        };
        let mut shown = run
            .text
            .chars()
            .filter(|&c| !invisible(c) && (marks == RowMarks::None || c != '&'))
            .map(|c| match (c, marks) {
                ('#', RowMarks::Numbered) => ' ',
                _ => letter(c),
            })
            .peekable();
        let Some(&first) = shown.peek() else {
            return;
        };
        if is_word_char(first) || matches!(first, '(' | '[' | '{') {
            self.lead();
        }
        self.operand_open = false;
        self.out.extend(shown);
    }

    /// The runs and objects of a row.
    fn row(&mut self, at: usize, marks: RowMarks) {
        let formula = self.formula;
        for child in formula.children(at) {
            match &formula.node(child).kind {
                MathKind::Run(run) => self.text(run, marks),
                _ => self.object(child),
            }
        }
    }

    fn arg_row(&mut self, at: usize, arg: MathArg) {
        if let Some(arg) = self.formula.arg(at, arg) {
            self.row(arg, RowMarks::None);
        }
    }

    /// An argument that stands behind (or before) an operator: bare when it
    /// is one word, in parentheses otherwise.
    fn operand(&mut self, at: Option<usize>) {
        match at {
            Some(at) if self.is_word(at) => {
                self.row(at, RowMarks::None);
                self.operand_open = true;
            }
            _ => {
                self.lead();
                self.out.push('(');
                if let Some(at) = at {
                    self.row(at, RowMarks::None);
                }
                self.out.push(')');
                self.operand_open = false;
            }
        }
    }

    fn script(&mut self, mark: char, at: Option<usize>) {
        if at.is_some() {
            self.out.push(mark);
            self.operand_open = false;
            self.operand(at);
        }
    }

    /// One word, or one object that carries its own brackets.
    fn is_word(&self, at: usize) -> bool {
        let formula = self.formula;
        let mut chars = 0usize;
        let mut objects = 0usize;
        for child in formula.children(at) {
            match &formula.node(child).kind {
                MathKind::Run(r) => {
                    if !r.text.chars().all(|c| is_word_char(c) || invisible(c)) {
                        return false;
                    }
                    chars += r.text.chars().count();
                }
                MathKind::Delimiters {
                    open: Some(_),
                    close: Some(_),
                    ..
                }
                | MathKind::Accent { .. }
                | MathKind::Bar { .. } => objects += 1,
                _ => return false,
            }
        }
        (chars > 0 && objects == 0) || (chars == 0 && objects == 1)
    }

    /// The base of a script: one letter, a number, a name, or one object
    /// that reads as one thing stands bare.
    fn base(&mut self, at: usize) {
        let formula = self.formula;
        let Some(base) = formula.arg(at, MathArg::Base) else {
            return;
        };
        let mut children = formula.children(base);
        let bare = match (children.next(), children.next()) {
            /* Scripts on nothing: they sit on the text before them. */
            (None, _) => true,
            (Some(only), None) => match &formula.node(only).kind {
                MathKind::Run(r) => is_unit(r),
                kind => !matches!(
                    kind,
                    MathKind::Fraction(_)
                        | MathKind::Scripts
                        | MathKind::PreScripts
                        | MathKind::Nary { .. }
                        | MathKind::Function
                ),
            },
            _ => false,
        };
        if bare {
            self.row(base, RowMarks::None);
        } else {
            self.lead();
            self.out.push('(');
            self.row(base, RowMarks::None);
            self.out.push(')');
        }
        self.operand_open = false;
    }

    /// A mark on a base: right behind one letter (a combining mark), in
    /// front of or behind parentheses otherwise.
    fn marked(&mut self, at: usize, combining: Option<char>, spacing: Option<char>) {
        let formula = self.formula;
        let base = formula.arg(at, MathArg::Base);
        let one_letter = base.is_some_and(|base| {
            let mut letters = 0usize;
            formula.children(base).all(|c| match &formula.node(c).kind {
                MathKind::Run(r) => {
                    letters += r.text.chars().filter(|&c| !is_combining(c)).count();
                    true
                }
                _ => false,
            }) && letters == 1
        });
        if let (true, Some(mark), Some(base)) = (one_letter, combining, base) {
            self.row(base, RowMarks::None);
            self.out.push(mark);
            return;
        }
        self.lead();
        if let Some(mark) = spacing {
            self.out.push(mark);
        }
        self.out.push('(');
        if let Some(base) = base {
            self.row(base, RowMarks::None);
        }
        self.out.push(')');
        if let (None, Some(mark)) = (spacing, combining) {
            self.out.push(mark);
        }
        self.operand_open = false;
    }

    /// `rows` written one after another, `; ` between them.
    fn rows(&mut self, at: usize, marks: RowMarks) {
        for (i, row) in self.formula.children(at).enumerate() {
            if i > 0 {
                self.out.push_str("; ");
                self.operand_open = false;
            }
            if self.formula.node(row).kind == MathKind::MatrixRow {
                for (j, cell) in self.formula.children(row).enumerate() {
                    if j > 0 {
                        self.out.push_str(", ");
                        self.operand_open = false;
                    }
                    self.row(cell, RowMarks::None);
                }
            } else {
                self.row(row, marks);
            }
        }
    }

    fn object(&mut self, at: usize) {
        let formula = self.formula;
        let arg = |arg| formula.arg(at, arg);
        match &formula.node(at).kind {
            MathKind::Fraction(kind) => {
                let numerator = arg(MathArg::Numerator);
                if numerator.is_some_and(|n| self.is_word(n)) {
                    self.split_words();
                }
                self.operand(numerator);
                self.out.push(match kind {
                    FractionKind::NoBar => '¦',
                    _ => '/',
                });
                self.operand_open = false;
                self.operand(arg(MathArg::Denominator));
            }
            MathKind::Scripts => {
                self.base(at);
                self.script('_', arg(MathArg::Sub));
                self.script('^', arg(MathArg::Sup));
            }
            MathKind::PreScripts => {
                self.symbol('(');
                self.script('_', arg(MathArg::Sub));
                self.script('^', arg(MathArg::Sup));
                self.out.push(')');
                self.operand_open = false;
                self.base(at);
            }
            MathKind::Radical => {
                let degree = arg(MathArg::Degree)
                    .map(|d| {
                        let mut w = Linear {
                            formula,
                            out: String::new(),
                            operand_open: false,
                        };
                        w.row(d, RowMarks::None);
                        w.out
                    })
                    .unwrap_or_default();
                self.symbol(match degree.as_str() {
                    "3" => '∛',
                    "4" => '∜',
                    _ => '√',
                });
                match degree.as_str() {
                    "" | "2" | "3" | "4" => self.operand(arg(MathArg::Base)),
                    _ => {
                        self.out.push('(');
                        self.out.push_str(&degree);
                        self.out.push('&');
                        self.arg_row(at, MathArg::Base);
                        self.out.push(')');
                        self.operand_open = false;
                    }
                }
            }
            MathKind::Nary { operator, .. } => {
                if let Some(c) = operator {
                    self.symbol(*c);
                }
                let (sub, sup) = (arg(MathArg::Sub), arg(MathArg::Sup));
                self.script('_', sub);
                self.script('^', sup);
                if sub.is_some() || sup.is_some() {
                    self.operand_open = false;
                    self.out.push(' ');
                }
                self.arg_row(at, MathArg::Base);
            }
            MathKind::Delimiters {
                open,
                separator,
                close,
                ..
            } => {
                self.lead();
                self.out.extend(open);
                for (i, term) in formula.children(at).enumerate() {
                    if i > 0 {
                        self.out.extend(separator);
                        self.operand_open = false;
                    }
                    self.row(term, RowMarks::None);
                }
                self.out.extend(close);
                self.operand_open = false;
            }
            MathKind::Matrix { .. } => {
                self.lead();
                self.rows(at, RowMarks::None);
            }
            MathKind::EquationArray { full_width, .. } => {
                self.lead();
                self.rows(
                    at,
                    match full_width {
                        true => RowMarks::Numbered,
                        false => RowMarks::Aligned,
                    },
                );
            }
            MathKind::Function => {
                self.split_words();
                self.arg_row(at, MathArg::FunctionName);
                self.operand_open = false;
                let bracketed = arg(MathArg::Base).is_some_and(|base| {
                    match formula.children(base).next().map(|c| &formula.node(c).kind) {
                        Some(MathKind::Delimiters { open, .. }) => open.is_some(),
                        Some(MathKind::Run(r)) => r.text.starts_with(['(', '[', '{', ' ']),
                        first => first.is_none(),
                    }
                });
                if !bracketed {
                    self.out.push(' ');
                }
                self.arg_row(at, MathArg::Base);
                self.operand_open = self.out.chars().next_back().is_some_and(is_word_char);
            }
            MathKind::Limit { above } => {
                self.base(at);
                self.script(if *above { '^' } else { '_' }, arg(MathArg::Limit));
            }
            MathKind::Accent { mark } => self.marked(at, *mark, None),
            MathKind::Bar { above: true } => self.marked(at, Some('\u{0305}'), Some('¯')),
            MathKind::Bar { above: false } => self.marked(at, Some('\u{0332}'), Some('▁')),
            MathKind::GroupCharacter {
                mark,
                above,
                mark_on_line: true,
            } => {
                if let Some(mark) = mark {
                    self.symbol(*mark);
                }
                self.script(if *above { '_' } else { '^' }, arg(MathArg::Base));
            }
            MathKind::GroupCharacter { mark, .. } => self.marked(at, None, *mark),
            MathKind::Box { .. } | MathKind::BorderBox(_) => self.arg_row(at, MathArg::Base),
            MathKind::Phantom { show, .. } => {
                if *show {
                    self.arg_row(at, MathArg::Base);
                }
            }
            MathKind::Line | MathKind::Arg(_) | MathKind::Run(_) | MathKind::MatrixRow => {}
        }
    }
}

/// `true` for a run that reads as one thing: one letter, a number, or a name
/// (upright, `lim`, or in a script whose letters are not symbols).
fn is_unit(run: &MathRun) -> bool {
    let letters = run.text.chars().filter(|&c| !is_combining(c)).count();
    letters <= 1
        || run.text.chars().all(|c| c.is_numeric() || c == '.')
        || run
            .text
            .chars()
            .all(|c| c.is_alphabetic() && !(run.italic && is_symbol_letter(c)))
}
