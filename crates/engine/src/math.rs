//! Issue #858 — an Office Math formula (`<m:oMath>` / `<m:oMathPara>`,
//! ECMA-376 Part 1 §22.1) as the document model holds it.
//!
//! A formula is ONE atomic inline object, like a picture: a U+FFFC sentinel
//! in the paragraph's text plus a [`crate::InlineObject`] of kind
//! [`crate::InlineKind::Math`]. This module is what the object SAYS — a
//! read-only tree of fractions, scripts, radicals and so on, which layout
//! typesets (`layout::math`) and [`MathFormula::linear_text`] spells as one
//! line of text (the accessibility label, the plain-text copy, the PDF's
//! extracted text). What the file says stays on the object as bytes
//! (`InlineObject::source_xml`), and that is what a save writes, so nothing
//! the tree leaves out can be lost. An edit (issue #898, [`crate::math_edit`])
//! makes a new tree AND new bytes; the tree is what a reader of those bytes
//! makes of them.
//!
//! # A flat tree
//!
//! The nodes lie in one `Vec` in document order, each knowing how many nodes
//! its subtree holds ([`MathNode::len`]). Cloning, comparing, hashing,
//! dropping and (de)serializing a formula therefore never recurses, however
//! the file nested it. A formula ENTERS the model through two doors, and both
//! hold the bounds below:
//!
//! - [`MathBuilder`], which the OMML reader drives: an object nested deeper
//!   than [`MAX_MATH_DEPTH`], or past [`MAX_MATH_NODES`], is not opened, but
//!   the text inside it stays (in the row around it, or at the formula's
//!   end) — a hostile formula loses structure, never its text;
//! - a restored snapshot, whose nodes are checked as they are read
//!   ([`MathFormula::is_sound`]): a tree that breaks the rules becomes a
//!   plain row of its runs.
//!
//! So everything that walks a formula may recurse: it is at most
//! `2 × MAX_MATH_DEPTH + 2` nodes deep (an object and its argument per level).

use serde::{Deserialize, Serialize};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::OnceLock;

/// The most objects (a fraction in a radical in a script …) a formula nests.
/// Script sizes stop shrinking at the second level, so nothing near this
/// depth is readable; real documents stay under ten.
pub const MAX_MATH_DEPTH: usize = 64;

/// The most nodes one formula holds.
pub const MAX_MATH_NODES: usize = 20_000;

/// The most bytes of text one formula holds; the rest is replaced by one
/// ellipsis (the source bytes are kept whole).
pub const MAX_MATH_TEXT: usize = 64 * 1024;

/// The most columns of a matrix (ECMA-376 §22.1.2.20: 1 to 64).
pub const MAX_MATH_COLUMNS: usize = 64;

/// The widest exact distance between rows or columns, in twentieths of a
/// point (§22.1.2.21 / §22.1.2.86: 22 inches).
const MAX_GAP_TWIPS: u16 = 31_680;

/// The widest multiple of the natural distance, in hundredths (§22.1.2.86:
/// 132 half lines).
const MAX_GAP_PERCENT: u16 = 6_600;

/// `<m:oMathParaPr><m:jc>` — where a display formula stands between the
/// margins (ECMA-376 §22.1.3.4 `ST_Jc`). Physical sides, as Word reads them.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MathJustify {
    /// The lines share one left edge and the group is centred.
    #[default]
    CenterGroup,
    /// Every line is centred.
    Center,
    Left,
    Right,
}

/// `<m:scr>` — the mathematical alphabet of a run (§22.1.2.94).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MathAlphabet {
    #[default]
    Roman,
    Script,
    Fraktur,
    DoubleStruck,
    SansSerif,
    Monospace,
}

/// What an object's own marks (a fraction rule, a radical sign, a bracket)
/// and a run's letters are painted with, when the formula says so
/// (`<m:ctrlPr><w:rPr>` / the run's `<w:rPr>`). An absent field takes the
/// paragraph's formatting.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[serde(default)]
pub struct MathFormat {
    pub color: Option<[u8; 4]>,
    /// `<w:sz>` in half-points: the size at text level; scripts scale it.
    pub half_points: Option<u16>,
    /// `<m:argPr><m:argSz>` of an argument: how many script levels larger
    /// (positive) or smaller than usual it is set, -2 to 2.
    pub size_step: i8,
}

/// The most levels `<m:argSz>` moves an argument by.
const MAX_SIZE_STEP: i8 = 2;

/// `<m:r>` — a run of characters sharing one style.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
#[serde(default)]
pub struct MathRun {
    pub text: String,
    pub alphabet: MathAlphabet,
    /// `<m:sty>` (`b` / `bi`), or `<w:b>` on a normal-text run.
    pub bold: bool,
    /// `<m:sty>`: italic is the DEFAULT of a formula's letters (variables);
    /// `p` / `b` are upright. On a normal-text run, `<w:i>`.
    pub italic: bool,
    /// `<m:nor>` — ordinary text inside the formula ("if", "where"): set in
    /// the document's text face, no operator spacing.
    pub normal_text: bool,
    /// `<m:lit>` — operators read as letters (no spacing around them).
    pub literal: bool,
    /// `<m:aln>` — the lines of a display formula align here.
    pub align_here: bool,
    /// `<w:rFonts w:ascii>` / `w:cs` of a normal-text run.
    pub font_family: Option<String>,
    pub font_family_cs: Option<String>,
    /// `<w:rStyle w:val="PlaceholderText"/>`: "Type equation here.", what an
    /// empty formula says (issue #898). It is no text of the formula: the
    /// first character typed takes its place.
    pub placeholder: bool,
}

impl Default for MathRun {
    fn default() -> Self {
        Self {
            text: String::new(),
            alphabet: MathAlphabet::Roman,
            bold: false,
            italic: true,
            normal_text: false,
            literal: false,
            align_here: false,
            font_family: None,
            font_family_cs: None,
            placeholder: false,
        }
    }
}

/// Which element of the file a node came from, while the formula is open for
/// changing (issue #898): the writer gives the node that element's own
/// spelling back. `0` = none; it is no part of what the node is.
#[derive(Debug, Clone, Copy, Default)]
pub struct MathOrigin(pub u32);

impl PartialEq for MathOrigin {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for MathOrigin {}

impl Hash for MathOrigin {
    fn hash<H: Hasher>(&self, _: &mut H) {}
}

/// What an argument is to the object above it.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MathArg {
    /// `<m:e>` — the base, the operand, a delimited term, a matrix cell.
    Base,
    /// `<m:num>` / `<m:den>`.
    Numerator,
    Denominator,
    /// `<m:sub>` / `<m:sup>`.
    Sub,
    Sup,
    /// `<m:deg>`.
    Degree,
    /// `<m:fName>`.
    FunctionName,
    /// `<m:lim>`.
    Limit,
}

/// `<m:type>` of a fraction (§22.1.2.107 `ST_FType`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FractionKind {
    #[default]
    Bar,
    Skewed,
    Linear,
    NoBar,
}

/// `<m:limLoc>` — where an n-ary operator's limits stand in a DISPLAY
/// formula. In a line of text they always stand beside the operator.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LimitPlace {
    /// Above and below the operator.
    UnderOver,
    /// Beside it, as a subscript and a superscript.
    Beside,
}

/// `<m:mcJc>` — a matrix column's alignment.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MathColumnAlign {
    #[default]
    Center,
    Left,
    Right,
}

/// `<m:baseJc>` — which part of a matrix or an equation array stands on the
/// line: its centre (the default), its first or its last row.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MathBlockAlign {
    #[default]
    Center,
    Top,
    Bottom,
}

/// `<m:rSpRule>` + `<m:rSp>`, `<m:cGpRule>` + `<m:cGp>` — a row or column
/// distance.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MathGap {
    /// Hundredths of the natural unit: a line for rows, an em for columns.
    Percent(u16),
    /// Twentieths of a point.
    Twips(u16),
}

impl Default for MathGap {
    fn default() -> Self {
        MathGap::Percent(100)
    }
}

impl MathGap {
    fn clamp(&mut self) {
        match self {
            MathGap::Percent(p) => *p = (*p).min(MAX_GAP_PERCENT),
            MathGap::Twips(t) => *t = (*t).min(MAX_GAP_TWIPS),
        }
    }
}

/// `<m:borderBoxPr>` — the lines of a boxed formula.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(default)]
pub struct BoxLines {
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
    pub strike_horizontal: bool,
    pub strike_vertical: bool,
    /// Bottom left to top right.
    pub strike_rising: bool,
    /// Top left to bottom right.
    pub strike_falling: bool,
}

impl Default for BoxLines {
    fn default() -> Self {
        Self {
            top: true,
            bottom: true,
            left: true,
            right: true,
            strike_horizontal: false,
            strike_vertical: false,
            strike_rising: false,
            strike_falling: false,
        }
    }
}

/// One node of a formula. Objects hold [`MathKind::Arg`] nodes (a matrix:
/// [`MathKind::MatrixRow`]s holding them); a [`MathKind::Line`] and an
/// `Arg` hold runs and objects, in reading order.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub enum MathKind {
    /// One line of the formula — the only kind at the top level. An inline
    /// formula has one; a display formula one per `<m:oMath>` or break.
    Line,
    Arg(MathArg),
    Run(MathRun),
    /// `<m:f>`: `Numerator`, `Denominator`.
    Fraction(FractionKind),
    /// `<m:sSub>` / `<m:sSup>` / `<m:sSubSup>`: `Base`, `Sub`, `Sup`.
    Scripts,
    /// `<m:sPre>`: the scripts stand before the base.
    PreScripts,
    /// `<m:rad>`: `Degree` (absent when hidden), `Base`.
    Radical,
    /// `<m:nary>`: `Sub`, `Sup` (absent when hidden), `Base`.
    Nary {
        operator: Option<char>,
        /// `None`: the operator's own habit — an integral takes its limits
        /// beside it, every other operator above and below.
        limits: Option<LimitPlace>,
        /// `<m:grow>` — the operator grows with its operand.
        grow: bool,
    },
    /// `<m:d>`: one `Base` per term.
    Delimiters {
        open: Option<char>,
        separator: Option<char>,
        close: Option<char>,
        grow: bool,
    },
    /// `<m:m>`: `MatrixRow`s.
    Matrix {
        columns: Vec<MathColumnAlign>,
        align: MathBlockAlign,
        row_gap: MathGap,
        column_gap: MathGap,
    },
    MatrixRow,
    /// `<m:eqArr>`: one `Base` per row; `&` in a row's own runs marks where
    /// the rows align. `full_width` (`maxDist`): the array takes the whole
    /// width of the text, and what stands behind a `#` in a row — the number
    /// of the equation — goes to its far end.
    EquationArray {
        align: MathBlockAlign,
        row_gap: MathGap,
        full_width: bool,
    },
    /// `<m:func>`: `FunctionName`, `Base`.
    Function,
    /// `<m:limLow>` / `<m:limUpp>`: `Base`, `Limit`.
    Limit {
        above: bool,
    },
    /// `<m:acc>`: `Base`.
    Accent {
        mark: Option<char>,
    },
    /// `<m:bar>`: `Base`.
    Bar {
        above: bool,
    },
    /// `<m:box>`: `Base`. `operator` — it is spaced like an operator
    /// (`opEmu`), `differential` — a thin space stands before it (`diff`).
    Box {
        operator: bool,
        differential: bool,
    },
    /// `<m:borderBox>`: `Base`.
    BorderBox(BoxLines),
    /// `<m:groupChr>`: `Base`. `above` — the character stands over the base
    /// (an overbrace); `mark_on_line` — the CHARACTER stands on the line and
    /// the base over or under it (a labelled arrow), not the base.
    GroupCharacter {
        mark: Option<char>,
        above: bool,
        mark_on_line: bool,
    },
    /// `<m:phant>`: `Base` — it takes its room, and shows only when `show`.
    Phantom {
        show: bool,
        zero_width: bool,
        zero_ascent: bool,
        zero_descent: bool,
    },
}

impl MathKind {
    /// An object: a node that nests (what [`MAX_MATH_DEPTH`] counts).
    pub fn is_object(&self) -> bool {
        !matches!(
            self,
            MathKind::Line | MathKind::Arg(_) | MathKind::Run(_) | MathKind::MatrixRow
        )
    }

    /// A row: a node whose children are runs and objects in reading order.
    pub fn is_row(&self) -> bool {
        matches!(self, MathKind::Line | MathKind::Arg(_))
    }

    /// Does this object have an `arg`?
    fn takes(&self, arg: MathArg) -> bool {
        match self {
            MathKind::Fraction(_) => matches!(arg, MathArg::Numerator | MathArg::Denominator),
            MathKind::Scripts | MathKind::PreScripts | MathKind::Nary { .. } => {
                matches!(arg, MathArg::Base | MathArg::Sub | MathArg::Sup)
            }
            MathKind::Radical => matches!(arg, MathArg::Base | MathArg::Degree),
            MathKind::Function => matches!(arg, MathArg::Base | MathArg::FunctionName),
            MathKind::Limit { .. } => matches!(arg, MathArg::Base | MathArg::Limit),
            MathKind::Delimiters { .. }
            | MathKind::MatrixRow
            | MathKind::EquationArray { .. }
            | MathKind::Accent { .. }
            | MathKind::Bar { .. }
            | MathKind::Box { .. }
            | MathKind::BorderBox(_)
            | MathKind::GroupCharacter { .. }
            | MathKind::Phantom { .. } => arg == MathArg::Base,
            MathKind::Line | MathKind::Arg(_) | MathKind::Run(_) | MathKind::Matrix { .. } => false,
        }
    }

    /// An object with any number of `Base`s (terms, cells, rows); every
    /// other object has each of its arguments once.
    fn repeats(&self) -> bool {
        matches!(
            self,
            MathKind::Delimiters { .. } | MathKind::MatrixRow | MathKind::EquationArray { .. }
        )
    }

    /// The ONE placement rule: may this node stand directly below `parent`
    /// (`None`: at the top of the formula)?
    fn fits_in(&self, parent: Option<&MathKind>) -> bool {
        match (self, parent) {
            (MathKind::Line, None) => true,
            (MathKind::MatrixRow, Some(MathKind::Matrix { .. })) => true,
            (MathKind::Arg(arg), Some(object)) => object.takes(*arg),
            (MathKind::Run(_), Some(row)) => row.is_row(),
            (object, Some(row)) => object.is_object() && row.is_row(),
            (_, None) => false,
        }
    }
}

/// One node: what it is, how it is painted, and how many nodes its subtree
/// holds (itself included), which start right behind it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct MathNode {
    pub kind: MathKind,
    #[serde(default)]
    pub format: MathFormat,
    len: u32,
    #[serde(skip)]
    pub origin: MathOrigin,
}

impl MathNode {
    /// A node whose subtree holds `len` nodes, itself included.
    pub(crate) fn new(kind: MathKind, format: MathFormat, len: usize, origin: MathOrigin) -> Self {
        Self {
            kind,
            format,
            len: len as u32,
            origin,
        }
    }

    pub(crate) fn set_len(&mut self, len: usize) {
        self.len = len as u32;
    }

    /// Nodes in this subtree, this one included.
    pub fn len(&self) -> usize {
        self.len as usize
    }

    /// `true` for a node with nothing below it.
    pub fn is_empty(&self) -> bool {
        self.len <= 1
    }
}

/// A formula (see the module docs).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash, Default)]
#[serde(from = "MathWire")]
pub struct MathFormula {
    display: bool,
    justify: MathJustify,
    nodes: Vec<MathNode>,
    #[serde(skip)]
    pub(crate) spelled: Spelled,
}

/// [`MathFormula::linear_text`] once it was asked for. The accessibility tree
/// is built after every keystroke and holds the text of every formula, and a
/// formula never changes. It is no part of what the formula is: two are the
/// same, and hash and print the same, whether or not this is filled.
#[derive(Clone, Default)]
pub(crate) struct Spelled(pub(crate) OnceLock<Box<str>>);

impl PartialEq for Spelled {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Spelled {}

impl Hash for Spelled {
    fn hash<H: Hasher>(&self, _: &mut H) {}
}

impl fmt::Debug for Spelled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("..")
    }
}

/// What a snapshot holds; [`MathFormula::from`] checks it.
#[derive(Deserialize, Default)]
#[serde(default)]
struct MathWire {
    display: bool,
    justify: MathJustify,
    nodes: Vec<MathNode>,
}

impl From<MathWire> for MathFormula {
    fn from(wire: MathWire) -> Self {
        let mut formula = MathFormula {
            display: wire.display,
            justify: wire.justify,
            nodes: wire.nodes,
            spelled: Spelled::default(),
        };
        formula.clamp_measures();
        if formula.is_sound() {
            return formula;
        }
        /* Not a tree this engine built: keep what can be read, the runs. */
        let mut b = MathBuilder::new();
        b.open(MathKind::Line, MathFormat::default());
        for node in formula.nodes {
            if let MathKind::Run(run) = node.kind {
                b.run(run, node.format);
            }
        }
        b.close();
        b.finish(formula.display, formula.justify)
    }
}

impl MathFormula {
    /// Every size and distance brought into the range its attribute may hold
    /// (a file and a restored snapshot can spell any number).
    fn clamp_measures(&mut self) {
        let size = |pt: f32| (pt * 2.0) as u16;
        for node in &mut self.nodes {
            if let Some(half_points) = &mut node.format.half_points {
                *half_points = (*half_points)
                    .clamp(size(crate::MIN_FONT_SIZE_PT), size(crate::MAX_FONT_SIZE_PT));
            }
            node.format.size_step = node.format.size_step.clamp(-MAX_SIZE_STEP, MAX_SIZE_STEP);
            match &mut node.kind {
                MathKind::Matrix {
                    columns,
                    align: _,
                    row_gap,
                    column_gap,
                } => {
                    columns.truncate(MAX_MATH_COLUMNS);
                    row_gap.clamp();
                    column_gap.clamp();
                }
                MathKind::EquationArray {
                    align: _,
                    row_gap,
                    full_width: _,
                } => row_gap.clamp(),
                _ => {}
            }
        }
    }

    /// The formula of `nodes`, when they are one ([`Self::is_sound`]).
    pub(crate) fn of_nodes(
        display: bool,
        justify: MathJustify,
        nodes: Vec<MathNode>,
    ) -> Option<Self> {
        let mut formula = MathFormula {
            display,
            justify,
            nodes,
            spelled: Spelled::default(),
        };
        formula.clamp_measures();
        formula.is_sound().then_some(formula)
    }

    /// The same formula on a line of its own (`display`) or in the text, and
    /// where it stands there.
    pub fn placed(&self, display: bool, justify: MathJustify) -> Self {
        MathFormula {
            display,
            justify,
            nodes: self.nodes.clone(),
            spelled: Spelled::default(),
        }
    }

    /// `<m:oMathPara>`: the formula stands on a line of its own, in display
    /// style. `false`: it stands in a line of text.
    pub fn is_display(&self) -> bool {
        self.display
    }

    pub fn justify(&self) -> MathJustify {
        self.justify
    }

    /// Every node, in document order.
    pub(crate) fn formats_mut(&mut self) -> impl Iterator<Item = &mut MathFormat> {
        self.nodes.iter_mut().map(|node| &mut node.format)
    }

    pub fn nodes(&self) -> &[MathNode] {
        &self.nodes
    }

    /// The node at `index` (an index [`Self::lines`], [`Self::children`] or
    /// [`Self::arg`] answered).
    pub fn node(&self, index: usize) -> &MathNode {
        &self.nodes[index]
    }

    /// The indices of the formula's lines.
    pub fn lines(&self) -> MathChildren<'_> {
        MathChildren {
            nodes: &self.nodes,
            next: 0,
            end: self.nodes.len(),
        }
    }

    /// The indices of the nodes directly below `index`.
    pub fn children(&self, index: usize) -> MathChildren<'_> {
        MathChildren {
            nodes: &self.nodes,
            next: index + 1,
            end: index + self.nodes[index].len(),
        }
    }

    /// The `arg` argument of the object at `index`, when it has one.
    pub fn arg(&self, index: usize, arg: MathArg) -> Option<usize> {
        self.children(index)
            .find(|&c| self.nodes[c].kind == MathKind::Arg(arg))
    }

    /// `true` when nothing of the formula can be seen or read.
    pub fn is_blank(&self) -> bool {
        self.nodes
            .iter()
            .all(|n| matches!(n.kind, MathKind::Line | MathKind::Arg(_)))
    }

    /// The bytes this formula holds in memory beyond its own struct.
    pub fn heap_bytes(&self) -> usize {
        self.nodes.capacity() * std::mem::size_of::<MathNode>()
            + self
                .nodes
                .iter()
                .map(|n| match &n.kind {
                    MathKind::Run(r) => {
                        r.text.capacity()
                            + r.font_family.as_ref().map_or(0, String::capacity)
                            + r.font_family_cs.as_ref().map_or(0, String::capacity)
                    }
                    MathKind::Matrix { columns, .. } => columns.capacity(),
                    _ => 0,
                })
                .sum::<usize>()
    }

    /// The rules every formula of the model keeps: subtree sizes that nest,
    /// `Line`s and only `Line`s at the top, rows holding runs and objects,
    /// objects holding arguments, and the three bounds of the module docs.
    pub fn is_sound(&self) -> bool {
        let n = self.nodes.len();
        if n > MAX_MATH_NODES + 2 {
            return false;
        }
        let mut text = 0usize;
        /* (first index past the open subtree, the open node). */
        let mut open: Vec<(usize, usize)> = Vec::new();
        let mut objects = 0usize;
        for (i, node) in self.nodes.iter().enumerate() {
            while let Some(&(end, at)) = open.last()
                && i >= end
            {
                objects -= usize::from(self.nodes[at].kind.is_object());
                open.pop();
            }
            let end = match i.checked_add(node.len()) {
                Some(end) if end > i && end <= open.last().map_or(n, |&(end, _)| end) => end,
                _ => return false,
            };
            let parent = open.last().map(|&(_, at)| at);
            if !node.kind.fits_in(parent.map(|at| &self.nodes[at].kind)) {
                return false;
            }
            /* The siblings before this node were checked: `arg` reads no
            further than it. */
            if let (MathKind::Arg(arg), Some(at)) = (&node.kind, parent)
                && !self.nodes[at].kind.repeats()
                && self.arg(at, *arg) != Some(i)
            {
                return false;
            }
            if let MathKind::Run(r) = &node.kind {
                text += r.text.len();
            }
            objects += usize::from(node.kind.is_object());
            if objects > MAX_MATH_DEPTH || text > MAX_MATH_TEXT + '…'.len_utf8() {
                return false;
            }
            open.push((end, i));
        }
        true
    }
}

/// The nodes directly below one node, or the formula's lines.
#[derive(Debug, Clone)]
pub struct MathChildren<'a> {
    nodes: &'a [MathNode],
    next: usize,
    end: usize,
}

impl Iterator for MathChildren<'_> {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        if self.next >= self.end {
            return None;
        }
        let at = self.next;
        self.next += self.nodes[at].len();
        Some(at)
    }
}

/// Builds a [`MathFormula`] in document order (the OMML reader's sink),
/// holding the bounds of the module docs.
#[derive(Debug, Default)]
pub struct MathBuilder {
    nodes: Vec<MathNode>,
    /// The open nodes, outermost first.
    open: Vec<usize>,
    /// How many of them are objects.
    objects: usize,
    /// Openings refused since the last accepted one; their closings only
    /// count this back down.
    refused: u32,
    last_line: Option<usize>,
    text: usize,
    /// Text that found no row to stand in: appended to the last line.
    left_over: String,
    cut: bool,
    run_origin: MathOrigin,
}

impl MathBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Open a node; what follows, up to its [`Self::close`], is inside it.
    /// Past a bound — or where no such node may stand — the node is refused
    /// and its text joins what is open.
    pub fn open(&mut self, kind: MathKind, format: MathFormat) {
        let too_deep = kind.is_object() && self.objects >= MAX_MATH_DEPTH;
        let parent = self.open.last().copied();
        let misplaced = !kind.fits_in(parent.map(|at| &self.nodes[at].kind))
            || matches!((&kind, parent), (MathKind::Arg(arg), Some(at)) if self.has(at, *arg));
        if self.refused > 0 || too_deep || misplaced || self.nodes.len() >= MAX_MATH_NODES {
            self.refused += 1;
            return;
        }
        self.objects += usize::from(kind.is_object());
        if kind == MathKind::Line {
            self.last_line = Some(self.nodes.len());
        }
        self.open.push(self.nodes.len());
        self.nodes
            .push(MathNode::new(kind, format, 1, MathOrigin::default()));
    }

    /// Has the open object at `at` its one `arg` already?
    fn has(&self, at: usize, arg: MathArg) -> bool {
        let mut children = MathChildren {
            nodes: &self.nodes,
            next: at + 1,
            end: self.nodes.len(),
        };
        !self.nodes[at].kind.repeats() && children.any(|c| self.nodes[c].kind == MathKind::Arg(arg))
    }

    /// Close the node [`Self::open`] opened last.
    pub fn close(&mut self) {
        if self.refused > 0 {
            self.refused -= 1;
            return;
        }
        let Some(at) = self.open.pop() else {
            return;
        };
        self.objects -= usize::from(self.nodes[at].kind.is_object());
        self.nodes[at].len = (self.nodes.len() - at) as u32;
    }

    /// The innermost open node, unless it was refused: an object's
    /// properties are read after it was opened.
    pub fn current(&mut self) -> Option<&mut MathNode> {
        if self.refused > 0 {
            return None;
        }
        self.open.last().map(|&at| &mut self.nodes[at])
    }

    /// Append a run to the row that is open. One that stands where no row is
    /// (straight in a fraction, say) keeps its text at the formula's end.
    pub fn run(&mut self, mut run: MathRun, format: MathFormat) {
        if run.text.is_empty() && !run.align_here {
            return;
        }
        let room = MAX_MATH_TEXT - self.text.min(MAX_MATH_TEXT);
        if run.text.len() > room {
            let mut end = room;
            while !run.text.is_char_boundary(end) {
                end -= 1;
            }
            run.text.truncate(end);
            self.cut = true;
        }
        self.text += run.text.len();
        let row_open = self
            .open
            .last()
            .is_some_and(|&at| self.nodes[at].kind.is_row());
        if row_open && self.nodes.len() < MAX_MATH_NODES {
            let origin = std::mem::take(&mut self.run_origin);
            self.nodes
                .push(MathNode::new(MathKind::Run(run), format, 1, origin));
        } else {
            self.left_over.push_str(&run.text);
        }
    }

    /// `false` once text was cut or left its place: the formula says less
    /// than what was read.
    pub fn is_whole(&self) -> bool {
        !self.cut && self.left_over.is_empty()
    }

    /// The element the next run comes from.
    pub fn next_run_from(&mut self, origin: MathOrigin) {
        self.run_origin = origin;
    }

    /// Close everything that is open and hand the formula over.
    pub fn finish(mut self, display: bool, justify: MathJustify) -> MathFormula {
        self.refused = 0;
        while !self.open.is_empty() {
            self.close();
        }
        if self.cut {
            self.left_over.push('…');
        }
        if !self.left_over.is_empty() {
            /* The last line's subtree ends the vector: a run pushed behind
            it is inside it once the line counts it. */
            let plain = |kind| MathNode::new(kind, MathFormat::default(), 1, MathOrigin::default());
            let line = self.last_line.unwrap_or_else(|| {
                self.nodes.push(plain(MathKind::Line));
                self.nodes.len() - 1
            });
            self.nodes[line].len += 1;
            self.nodes.push(plain(MathKind::Run(MathRun {
                text: std::mem::take(&mut self.left_over),
                ..MathRun::default()
            })));
        }
        let mut formula = MathFormula {
            display,
            justify,
            nodes: self.nodes,
            spelled: Spelled::default(),
        };
        formula.clamp_measures();
        debug_assert!(formula.is_sound(), "the builder keeps the rules");
        formula
    }
}

/// Issue #858 — serde for the shared tree on [`crate::InlineKind::Math`]
/// (serde's own `Arc` support is an off-by-default feature).
pub(crate) mod shared {
    use super::MathFormula;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::sync::Arc;

    pub fn serialize<S: Serializer>(f: &Arc<MathFormula>, s: S) -> Result<S::Ok, S::Error> {
        f.as_ref().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Arc<MathFormula>, D::Error> {
        MathFormula::deserialize(d).map(Arc::new)
    }
}

/// Characters a formula carries for its structure only: never drawn, never
/// read (invisible times, function application, …).
pub fn is_invisible_operator(c: char) -> bool {
    matches!(c, '\u{2061}'..='\u{2064}' | '\u{200B}' | '\u{FEFF}')
}

#[cfg(test)]
#[path = "math_tests.rs"]
mod tests;
