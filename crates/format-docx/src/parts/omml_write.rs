//! Issue #898 — the bytes of a formula somebody changed.
//!
//! [`open_formula`] reads a formula together with the place of each of its
//! elements ([`super::index`]). [`OpenFormula::write`] spells the changed tree:
//! an element the edit left alone is its own bytes again, attributes,
//! properties and bookmarks included; one it changed or made is written as
//! Word writes it. The result is read back: were it not the formula it was
//! made from, everything would be spelled anew.
//!
//! Defaults and the order of properties are the schema's (ECMA-376 Part 1
//! §22.1.2), the formatting of what is new (`Cambria Math`, the italic
//! `<m:ctrlPr>`) is what Word writes.

use super::index::Element;
use super::{PLACEHOLDER_STYLE, Walk, is_arrow, is_formula, self_bound};
use crate::schema::grab_bag::{NamespaceScope, fragment_qname};
use crate::writer::{push_escaped, push_escaped_attr};
use engine::math::{
    FractionKind, LimitPlace, MathAlphabet, MathArg, MathBlockAlign, MathColumnAlign, MathFormat,
    MathFormula, MathGap, MathJustify, MathKind, MathRun,
};
use engine::{InlineKind, InlineObject};
use std::fmt::Write as _;
use std::ops::Range;
use std::sync::Arc;

/// A formula's bytes opened for an edit.
#[derive(Debug)]
pub struct OpenFormula {
    /// What they say; its nodes know their elements.
    pub formula: MathFormula,
    xml: Vec<u8>,
    elements: Vec<Element>,
}

/// Open the formula element `xml`. `None`: the tree says less than the bytes
/// do (a formula cut at the bounds of the model), so an edit would lose text.
pub fn open_formula(xml: &[u8]) -> Option<OpenFormula> {
    if !is_formula(fragment_qname(xml)) {
        return None;
    }
    let walk = Walk::over_shown(xml, true);
    let index = walk.index?;
    if walk.broken_off || index.irregular || !walk.tree.is_whole() {
        return None;
    }
    Some(OpenFormula {
        formula: walk.tree.finish(walk.display, walk.justify),
        xml: xml.to_vec(),
        elements: index.elements,
    })
}

impl OpenFormula {
    /// `formula`, an edit of [`Self::formula`], as bytes.
    pub fn write(&self, formula: &MathFormula) -> Vec<u8> {
        let kept = Writer::new(Some(self), formula).spell();
        let reads = Walk::over_shown(&kept, false);
        let whole = !reads.broken_off && reads.open.is_empty() && reads.tree.is_whole();
        if whole && reads.tree.finish(reads.display, reads.justify) == *formula {
            return kept;
        }
        new_formula(formula)
    }
}

/// The bytes of a formula made here: it declares its own namespaces, so it can
/// stand in any part.
pub fn new_formula(formula: &MathFormula) -> Vec<u8> {
    let xml = Writer::new(None, formula).spell();
    self_bound(&xml, &NamespaceScope::default())
}

/// The inline object of a formula an edit made, at byte `at`. The tree is what
/// a reader makes of the bytes, so the page shows what a reopened file will.
pub fn formula_from(at: u32, xml: Vec<u8>) -> InlineObject {
    InlineObject {
        at,
        kind: InlineKind::Math {
            formula: Arc::new(super::read_formula(&xml)),
        },
        anchor: None,
        source_xml: Some(xml),
        drawing: None,
        look: None,
    }
}

struct Writer<'a> {
    source: Option<&'a OpenFormula>,
    formula: &'a MathFormula,
    out: String,
    /// The leads that were written: a run cut in two has one.
    led: Vec<bool>,
}

/// The name of an element from its start tag.
fn name_of(head: &str) -> &str {
    let name = head.strip_prefix('<').unwrap_or(head);
    let end = name
        .find(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '/'))
        .unwrap_or(name.len());
    &name[..end]
}

/// Does this markup break a line? The lines of the tree say where one ends.
fn breaks(markup: &str) -> bool {
    markup.contains("<w:br") || markup.contains("<w:cr")
}

/// What a new run and a new object are formatted with.
const MATH_FONT: &str = "<w:rFonts w:ascii=\"Cambria Math\" w:hAnsi=\"Cambria Math\"/>";

impl<'a> Writer<'a> {
    fn new(source: Option<&'a OpenFormula>, formula: &'a MathFormula) -> Self {
        Self {
            source,
            formula,
            out: String::new(),
            led: vec![false; source.map_or(0, |s| s.elements.len())],
        }
    }

    fn element(&self, number: u32) -> Option<&'a Element> {
        let source = self.source?;
        source.elements.get((number as usize).checked_sub(1)?)
    }

    fn source_of(&self, at: usize) -> Option<&'a Element> {
        self.element(self.formula.node(at).origin.0)
    }

    fn text(&self, range: &Range<usize>) -> &'a str {
        self.source
            .and_then(|s| s.xml.get(range.clone()))
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .unwrap_or_default()
    }

    fn spell(mut self) -> Vec<u8> {
        let lines: Vec<usize> = self.formula.lines().collect();
        if self.formula.is_display() {
            self.display(&lines);
        } else {
            self.inline(&lines);
        }
        self.out.into_bytes()
    }

    /// The attributes the source's root had: it may be the one element that
    /// declares the prefixes.
    fn root_attributes(&self) -> &'a str {
        let Some(root) = self.element(1) else {
            return "";
        };
        let head = self.text(&root.head);
        let tag = &head[..head.find('>').unwrap_or(head.len())];
        tag.strip_suffix('/')
            .unwrap_or(tag)
            .get(1 + name_of(head).len()..)
            .unwrap_or_default()
    }

    fn inline(&mut self, lines: &[usize]) {
        let root = self
            .element(1)
            .filter(|r| self.text(&r.head).starts_with("<m:oMath") && !r.is_wrapper);
        match root {
            Some(root) => self.open(self.text(&root.head)),
            None => {
                let _ = write!(self.out, "<m:oMath{}>", self.root_attributes());
            }
        }
        for (i, &line) in lines.iter().enumerate() {
            if i > 0 && !self.starts_line(line) {
                self.line_break();
            }
            self.row(line, i > 0);
        }
        if let Some(root) = root {
            let tail = self.text(&root.tail);
            if !breaks(tail) {
                self.out.push_str(tail);
            }
        }
        self.out.push_str("</m:oMath>");
    }

    fn display(&mut self, lines: &[usize]) {
        let root = self.element(1).filter(|r| r.is_wrapper);
        let source = self.source.map(|s| &s.formula);
        match root {
            Some(root) if source.is_some_and(|s| s.justify() == self.formula.justify()) => {
                self.open(self.text(&root.head));
            }
            _ => {
                let _ = write!(self.out, "<m:oMathPara{}>", self.root_attributes());
                let place = match self.formula.justify() {
                    MathJustify::CenterGroup => "",
                    MathJustify::Center => "center",
                    MathJustify::Left => "left",
                    MathJustify::Right => "right",
                };
                if !place.is_empty() {
                    let _ = write!(
                        self.out,
                        "<m:oMathParaPr><m:jc m:val=\"{place}\"/></m:oMathParaPr>"
                    );
                }
            }
        }
        /* The lines with an element of their own, as the source had them. */
        let owned: Vec<u32> = self.source.map_or(Vec::new(), |s| {
            let of = |line| s.formula.node(line).origin.0;
            s.formula.lines().map(of).filter(|&n| n != 0).collect()
        });
        let place = |line: usize| {
            let number = self.formula.node(line).origin.0;
            owned.iter().position(|&n| n == number && n != 0)
        };
        let places: Vec<Option<usize>> = lines.iter().map(|&line| place(line)).collect();
        let mut wrappers = Vec::new();
        for (i, &line) in lines.iter().enumerate() {
            let element = self.source_of(line).filter(|e| !e.is_wrapper);
            /* `<m:brk>` in the middle of an `<m:oMath>`. */
            let goes_on = i > 0 && element.is_none() && self.starts_line(line);
            if !goes_on {
                if i > 0 {
                    self.out.push_str("</m:oMath>");
                }
                self.wrap(&mut wrappers, element, true);
                if let Some(element) = element {
                    self.lead(line, element);
                }
                match element.map(|e| self.text(&e.head)) {
                    Some(head) if name_of(head) == "m:oMath" => self.open(head),
                    _ => self.out.push_str("<m:oMath>"),
                }
            }
            self.row(line, goes_on);
            /* What ends the line: as the source had it while the same line
            follows, else a break where one does. */
            let tail = element.map_or("", |e| self.text(&e.tail));
            let follows = lines.get(i + 1);
            let as_before = match (places[i], follows) {
                (Some(here), None) => here + 1 == owned.len(),
                (Some(here), Some(_)) => places[i + 1] == Some(here + 1),
                _ => false,
            };
            if as_before || !breaks(tail) {
                self.out.push_str(tail);
            }
            if let Some(&next) = follows
                && !as_before
                && !self.starts_line(next)
            {
                self.line_break();
            }
        }
        if !lines.is_empty() {
            self.out.push_str("</m:oMath>");
        }
        self.unwrap(&mut wrappers, 0);
        if let Some(root) = root {
            self.out.push_str(self.text(&root.tail));
        }
        self.out.push_str("</m:oMathPara>");
    }

    /// Does the first run of `line` say itself that a line starts with it?
    fn starts_line(&self, line: usize) -> bool {
        self.formula.children(line).next().is_some_and(|first| {
            self.source_of(first)
                .is_some_and(|e| e.starts_line && self.keeps_head(first, e))
        })
    }

    fn line_break(&mut self) {
        let _ = write!(self.out, "<m:r><w:rPr>{MATH_FONT}</w:rPr><w:br/></m:r>");
    }

    /// A start tag (with what else its head holds) that its content follows.
    fn open(&mut self, head: &str) {
        match head.strip_suffix("/>") {
            Some(tag) if !tag.contains('>') => {
                self.out.push_str(tag);
                self.out.push('>');
            }
            _ => self.out.push_str(head),
        }
    }

    /// The end of an element whose start tag [`Self::open`] wrote at `from`,
    /// its content at `content`: an empty one stays the one tag it was.
    fn close(&mut self, element: &Element, from: usize, content: usize) {
        let head = self.text(&element.head);
        self.out.push_str(self.text(&element.tail));
        if !element.end.is_empty() {
            self.out.push_str(self.text(&element.end));
        } else if self.out.len() == content {
            self.out.truncate(from);
            self.out.push_str(head);
        } else {
            let _ = write!(self.out, "</{}>", name_of(head));
        }
    }

    /// The markup in front of an element that is no part of the tree.
    fn lead(&mut self, at: usize, element: &Element) {
        let number = self.formula.node(at).origin.0;
        self.lead_of(number, element);
    }

    fn lead_of(&mut self, number: u32, element: &Element) {
        let written = &mut self.led[number as usize - 1];
        if std::mem::replace(written, true) {
            return;
        }
        let lead = self.text(&element.lead);
        if !breaks(lead) {
            self.out.push_str(lead);
        }
    }

    /// The elements around `element` that are none of the tree, outermost
    /// first; `root`: without the `<m:oMathPara>` itself.
    fn wrappers_of(&self, element: Option<&Element>, root: bool) -> Vec<u32> {
        let mut around = Vec::new();
        let mut next = element.map_or(0, |e| e.wrapper);
        while let Some(wrapper) = self.element(next) {
            around.push(next);
            next = wrapper.wrapper;
        }
        around.reverse();
        if root && !around.is_empty() {
            around.remove(0);
        }
        around
    }

    /// Close and open the elements around what comes next.
    fn wrap(&mut self, open: &mut Vec<u32>, element: Option<&Element>, root: bool) {
        let wanted = self.wrappers_of(element, root);
        let same = open.iter().zip(&wanted).take_while(|(a, b)| a == b).count();
        self.unwrap(open, same);
        for &number in &wanted[same..] {
            if let Some(wrapper) = self.element(number) {
                self.lead_of(number, wrapper);
                self.open(self.text(&wrapper.head));
                open.push(number);
            }
        }
    }

    fn unwrap(&mut self, open: &mut Vec<u32>, keep: usize) {
        while open.len() > keep
            && let Some(wrapper) = open.pop().and_then(|n| self.element(n))
        {
            let tail = self.text(&wrapper.tail);
            if !breaks(tail) {
                self.out.push_str(tail);
            }
            let _ = write!(self.out, "</{}>", name_of(self.text(&wrapper.head)));
        }
    }

    /// The nodes below `at`. `new_line`: a break inside an `<m:oMath>` put
    /// them on a line of their own.
    fn row(&mut self, at: usize, new_line: bool) {
        let mut open = Vec::new();
        for (i, child) in self.formula.children(at).enumerate() {
            let element = self.source_of(child);
            self.wrap(&mut open, element, false);
            if let Some(element) = element {
                self.lead(child, element);
            }
            if matches!(self.formula.node(child).kind, MathKind::Run(_)) {
                self.run(child, element, new_line && i == 0);
            } else {
                self.object(child, element);
            }
        }
        self.unwrap(&mut open, 0);
    }

    /// Is this node still what its element was read as?
    fn keeps_head(&self, at: usize, element: &Element) -> bool {
        let node = self.formula.node(at);
        let Some((kind, format)) = &element.node else {
            return false;
        };
        *format == node.format
            && match (kind, &node.kind) {
                (MathKind::Run(was), MathKind::Run(is)) => {
                    MathRun {
                        text: is.text.clone(),
                        ..was.clone()
                    } == *is
                }
                (was, is) => was == is,
            }
    }

    fn run(&mut self, at: usize, element: Option<&'a Element>, starts_line: bool) {
        let node = self.formula.node(at);
        let MathKind::Run(run) = &node.kind else {
            return;
        };
        let kept = element
            .filter(|e| self.keeps_head(at, e))
            .filter(|e| !e.starts_line || starts_line);
        if let Some(element) = kept
            && element.text.as_ref() == Some(&run.text)
        {
            let end = if element.end.is_empty() {
                element.head.end
            } else {
                element.end.end
            };
            self.out.push_str(self.text(&(element.head.start..end)));
            return;
        }
        /* All of the run as it was, around the new text. */
        if let Some(element) = kept
            && let Some(text) = element.text_at.clone()
        {
            let front = self.text(&(element.head.start..text.start));
            let spaced = run.text.starts_with(' ') || run.text.ends_with(' ');
            let (tag, bare) = front.split_at(front.rfind('<').unwrap_or(front.len()));
            self.out.push_str(tag);
            match bare.strip_suffix('>') {
                Some(open) if spaced && !open.contains("xml:space") => {
                    let _ = write!(self.out, "{open} xml:space=\"preserve\">");
                }
                _ => self.out.push_str(bare),
            }
            push_escaped(&run.text, &mut self.out);
            self.out.push_str(self.text(&(text.end..element.end.end)));
            return;
        }
        let mut name = "m:r";
        match kept.map(|e| self.text(&e.head)) {
            Some(head) => {
                name = name_of(head);
                self.open(head);
            }
            None => {
                self.out.push_str("<m:r>");
                self.run_properties(run, &node.format);
            }
        }
        let text = if name == "w:r" { "w:t" } else { "m:t" };
        if !run.text.is_empty() {
            let edge = run.text.starts_with(' ') || run.text.ends_with(' ');
            self.out.push('<');
            self.out.push_str(text);
            if edge || name == "w:r" {
                self.out.push_str(" xml:space=\"preserve\"");
            }
            self.out.push('>');
            push_escaped(&run.text, &mut self.out);
            let _ = write!(self.out, "</{text}>");
        }
        let _ = write!(self.out, "</{name}>");
    }

    /// `<m:rPr>` and `<w:rPr>` of a new run.
    fn run_properties(&mut self, run: &MathRun, format: &MathFormat) {
        let mut properties = String::new();
        if run.literal {
            properties.push_str("<m:lit/>");
        }
        if run.normal_text {
            properties.push_str("<m:nor/>");
        } else {
            let alphabet = match run.alphabet {
                MathAlphabet::Roman => "",
                MathAlphabet::Script => "script",
                MathAlphabet::Fraktur => "fraktur",
                MathAlphabet::DoubleStruck => "double-struck",
                MathAlphabet::SansSerif => "sans-serif",
                MathAlphabet::Monospace => "monospace",
            };
            if !alphabet.is_empty() {
                let _ = write!(properties, "<m:scr m:val=\"{alphabet}\"/>");
            }
            let style = match (run.bold, run.italic) {
                (false, true) => "",
                (false, false) => "p",
                (true, false) => "b",
                (true, true) => "bi",
            };
            if !style.is_empty() {
                let _ = write!(properties, "<m:sty m:val=\"{style}\"/>");
            }
        }
        if run.align_here {
            properties.push_str("<m:aln/>");
        }
        if !properties.is_empty() {
            let _ = write!(self.out, "<m:rPr>{properties}</m:rPr>");
        }
        let mut formatting = String::new();
        if run.placeholder {
            let _ = write!(formatting, "<w:rStyle w:val=\"{PLACEHOLDER_STYLE}\"/>");
        }
        if run.normal_text {
            let mut fonts = String::new();
            for (family, slots) in [
                (&run.font_family, &["w:ascii", "w:hAnsi"][..]),
                (&run.font_family_cs, &["w:cs"][..]),
            ] {
                for slot in family.iter().flat_map(|_| slots) {
                    let _ = write!(fonts, " {slot}=\"");
                    push_escaped_attr(family.as_deref().unwrap_or_default(), &mut fonts);
                    fonts.push('"');
                }
            }
            if !fonts.is_empty() {
                let _ = write!(formatting, "<w:rFonts{fonts}/>");
            }
        } else {
            formatting.push_str(MATH_FONT);
        }
        if run.bold {
            formatting.push_str("<w:b/>");
        }
        if run.italic {
            formatting.push_str("<w:i/>");
        }
        push_format(format, &mut formatting);
        let _ = write!(self.out, "<w:rPr>{formatting}</w:rPr>");
    }

    fn has(&self, at: usize, arg: MathArg) -> bool {
        self.formula.arg(at, arg).is_some()
    }

    fn object(&mut self, at: usize, element: Option<&'a Element>) {
        let node = self.formula.node(at);
        let name = object_name(&node.kind, |arg| self.has(at, arg));
        let kept =
            element.filter(|e| self.keeps_head(at, e) && name_of(self.text(&e.head)) == name);
        if let Some(element) = kept {
            let from = self.out.len();
            self.open(self.text(&element.head));
            let content = self.out.len();
            for child in self.formula.children(at) {
                let element = self.source_of(child);
                if let Some(element) = element {
                    self.lead(child, element);
                }
                self.part(child, element);
            }
            self.close(element, from, content);
            return;
        }
        let _ = write!(self.out, "<{name}>");
        if !matches!(node.kind, MathKind::MatrixRow) {
            self.object_properties(at, &name);
        }
        /* An argument the object hides stands there empty. */
        let hidden: &[(MathArg, &str)] = match node.kind {
            MathKind::Radical => &[(MathArg::Degree, "m:deg")],
            MathKind::Nary { .. } | MathKind::PreScripts => {
                &[(MathArg::Sub, "m:sub"), (MathArg::Sup, "m:sup")]
            }
            _ => &[],
        };
        for (arg, name) in hidden {
            match self.formula.arg(at, *arg) {
                Some(child) => self.part(child, self.source_of(child)),
                None => {
                    let _ = write!(self.out, "<{name}/>");
                }
            }
        }
        for child in self.formula.children(at) {
            let written = matches!(&self.formula.node(child).kind,
                MathKind::Arg(arg) if hidden.iter().any(|(hidden, _)| hidden == arg));
            if !written {
                self.part(child, self.source_of(child));
            }
        }
        let _ = write!(self.out, "</{name}>");
    }

    /// An argument, or a row of a matrix.
    fn part(&mut self, at: usize, element: Option<&'a Element>) {
        let node = self.formula.node(at);
        let MathKind::Arg(arg) = node.kind else {
            return self.object(at, element);
        };
        let name = argument_name(arg);
        let kept =
            element.filter(|e| self.keeps_head(at, e) && name_of(self.text(&e.head)) == name);
        if let Some(element) = kept {
            let from = self.out.len();
            self.open(self.text(&element.head));
            let content = self.out.len();
            self.row(at, false);
            self.close(element, from, content);
            return;
        }
        let _ = write!(self.out, "<{name}>");
        if node.format.size_step != 0 {
            let _ = write!(
                self.out,
                "<m:argPr><m:argSz m:val=\"{}\"/></m:argPr>",
                node.format.size_step
            );
        }
        self.row(at, false);
        let _ = write!(self.out, "</{name}>");
    }

    /// `<m:fPr>`, `<m:naryPr>`, … of a new object.
    fn object_properties(&mut self, at: usize, name: &str) {
        let node = self.formula.node(at);
        let mut p = String::new();
        match &node.kind {
            MathKind::Fraction(kind) => {
                let kind = match kind {
                    FractionKind::Bar => "",
                    FractionKind::Skewed => "skw",
                    FractionKind::Linear => "lin",
                    FractionKind::NoBar => "noBar",
                };
                push_value("type", kind, &mut p);
            }
            MathKind::Radical => push_flag("degHide", !self.has(at, MathArg::Degree), &mut p),
            MathKind::Nary {
                operator,
                limits,
                grow,
            } => {
                push_character("chr", *operator, Some('∫'), &mut p);
                push_value(
                    "limLoc",
                    match limits {
                        Some(LimitPlace::UnderOver) => "undOvr",
                        Some(LimitPlace::Beside) => "subSup",
                        None => "",
                    },
                    &mut p,
                );
                push_flag("grow", *grow, &mut p);
                push_flag("subHide", !self.has(at, MathArg::Sub), &mut p);
                push_flag("supHide", !self.has(at, MathArg::Sup), &mut p);
            }
            MathKind::Delimiters {
                open,
                separator,
                close,
                grow,
            } => {
                push_character("begChr", *open, Some('('), &mut p);
                push_character("sepChr", *separator, Some('|'), &mut p);
                push_character("endChr", *close, Some(')'), &mut p);
                if !grow {
                    push_value("grow", "0", &mut p);
                }
            }
            MathKind::Matrix {
                columns,
                align,
                row_gap,
                column_gap,
            } => {
                push_value("baseJc", block_align(*align), &mut p);
                let (row, column) = (gap_rule(*row_gap), gap_rule(*column_gap));
                push_number("rSpRule", row.0, &mut p);
                push_number("cGpRule", column.0, &mut p);
                push_number("rSp", row.1, &mut p);
                push_number("cGp", column.1, &mut p);
                push_columns(columns, &mut p);
            }
            MathKind::EquationArray {
                align,
                row_gap,
                full_width,
            } => {
                push_value("baseJc", block_align(*align), &mut p);
                push_flag("maxDist", *full_width, &mut p);
                let gap = gap_rule(*row_gap);
                push_number("rSpRule", gap.0, &mut p);
                push_number("rSp", gap.1, &mut p);
            }
            MathKind::Accent { mark } => {
                push_character("chr", *mark, Some('\u{0302}'), &mut p);
            }
            MathKind::Bar { above } => {
                if *above {
                    push_value("pos", "top", &mut p);
                }
            }
            MathKind::Box {
                operator,
                differential,
            } => {
                push_flag("opEmu", *operator, &mut p);
                push_flag("diff", *differential, &mut p);
            }
            MathKind::BorderBox(lines) => {
                push_flag("hideTop", !lines.top, &mut p);
                push_flag("hideBot", !lines.bottom, &mut p);
                push_flag("hideLeft", !lines.left, &mut p);
                push_flag("hideRight", !lines.right, &mut p);
                push_flag("strikeH", lines.strike_horizontal, &mut p);
                push_flag("strikeV", lines.strike_vertical, &mut p);
                push_flag("strikeBLTR", lines.strike_rising, &mut p);
                push_flag("strikeTLBR", lines.strike_falling, &mut p);
            }
            MathKind::GroupCharacter {
                mark,
                above,
                mark_on_line,
            } => {
                push_character("chr", *mark, Some('\u{23DF}'), &mut p);
                let side = |top: bool| if top { "top" } else { "bot" };
                /* An arrow over its base is the one the reader takes for a
                character on the line when nothing says otherwise. */
                let habit = *above && mark.is_some_and(is_arrow);
                if *above {
                    push_value("pos", "top", &mut p);
                }
                if *mark_on_line != habit || *above {
                    push_value("vertJc", side(*above == *mark_on_line), &mut p);
                }
            }
            MathKind::Phantom {
                show,
                zero_width,
                zero_ascent,
                zero_descent,
            } => {
                if !show {
                    push_value("show", "0", &mut p);
                }
                push_flag("zeroWid", *zero_width, &mut p);
                push_flag("zeroAsc", *zero_ascent, &mut p);
                push_flag("zeroDesc", *zero_descent, &mut p);
            }
            MathKind::Scripts
            | MathKind::PreScripts
            | MathKind::Function
            | MathKind::Limit { .. }
            | MathKind::Line
            | MathKind::Arg(_)
            | MathKind::Run(_)
            | MathKind::MatrixRow => {}
        }
        let mut formatting = format!("{MATH_FONT}<w:i/>");
        push_format(&node.format, &mut formatting);
        let _ = write!(
            self.out,
            "<{name}Pr>{p}<m:ctrlPr><w:rPr>{formatting}</w:rPr></m:ctrlPr></{name}Pr>"
        );
    }
}

/// Colour and size, in their place of a `<w:rPr>`.
fn push_format(format: &MathFormat, out: &mut String) {
    match format.named_color() {
        Some([r, g, b, _]) => {
            let _ = write!(out, "<w:color w:val=\"{r:02X}{g:02X}{b:02X}\"/>");
        }
        None if format.color.is_some() => out.push_str("<w:color w:val=\"auto\"/>"),
        None => {}
    }
    if let Some(size) = format.half_points {
        let _ = write!(out, "<w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/>");
    }
}

fn push_value(name: &str, value: &str, out: &mut String) {
    if !value.is_empty() {
        let _ = write!(out, "<m:{name} m:val=\"{value}\"/>");
    }
}

fn push_flag(name: &str, on: bool, out: &mut String) {
    push_value(name, if on { "1" } else { "" }, out);
}

fn push_number(name: &str, value: u32, out: &mut String) {
    if value != 0 {
        let _ = write!(out, "<m:{name} m:val=\"{value}\"/>");
    }
}

/// A character property; without a character its value is empty.
fn push_character(name: &str, value: Option<char>, default: Option<char>, out: &mut String) {
    if value != default {
        let _ = write!(out, "<m:{name} m:val=\"");
        push_escaped_attr(&value.map(String::from).unwrap_or_default(), out);
        out.push_str("\"/>");
    }
}

fn block_align(align: MathBlockAlign) -> &'static str {
    match align {
        MathBlockAlign::Center => "",
        MathBlockAlign::Top => "top",
        MathBlockAlign::Bottom => "bot",
    }
}

/// `<m:rSpRule>` and `<m:rSp>` of a distance ([`super::gap`]).
fn gap_rule(gap: MathGap) -> (u32, u32) {
    match gap {
        MathGap::Percent(100) => (0, 0),
        MathGap::Percent(150) => (1, 0),
        MathGap::Percent(200) => (2, 0),
        MathGap::Percent(p) => (4, u32::from(p) / 50),
        MathGap::Twips(t) => (3, u32::from(t)),
    }
}

/// `<m:mcs>`: columns of one alignment side by side share an entry.
fn push_columns(columns: &[MathColumnAlign], out: &mut String) {
    if columns.is_empty() {
        return;
    }
    out.push_str("<m:mcs>");
    for same in columns.chunk_by(|a, b| a == b) {
        let align = match same[0] {
            MathColumnAlign::Center => "center",
            MathColumnAlign::Left => "left",
            MathColumnAlign::Right => "right",
        };
        let _ = write!(
            out,
            "<m:mc><m:mcPr><m:count m:val=\"{}\"/><m:mcJc m:val=\"{align}\"/></m:mcPr></m:mc>",
            same.len()
        );
    }
    out.push_str("</m:mcs>");
}

fn object_name(kind: &MathKind, has: impl Fn(MathArg) -> bool) -> String {
    match kind {
        MathKind::Fraction(_) => "m:f",
        MathKind::Scripts => match (has(MathArg::Sub), has(MathArg::Sup)) {
            (true, false) => "m:sSub",
            (false, _) => "m:sSup",
            (true, true) => "m:sSubSup",
        },
        MathKind::PreScripts => "m:sPre",
        MathKind::Radical => "m:rad",
        MathKind::Nary { .. } => "m:nary",
        MathKind::Delimiters { .. } => "m:d",
        MathKind::Matrix { .. } => "m:m",
        MathKind::MatrixRow => "m:mr",
        MathKind::EquationArray { .. } => "m:eqArr",
        MathKind::Function => "m:func",
        MathKind::Limit { above: false } => "m:limLow",
        MathKind::Limit { above: true } => "m:limUpp",
        MathKind::Accent { .. } => "m:acc",
        MathKind::Bar { .. } => "m:bar",
        MathKind::Box { .. } => "m:box",
        MathKind::BorderBox(_) => "m:borderBox",
        MathKind::GroupCharacter { .. } => "m:groupChr",
        MathKind::Phantom { .. } => "m:phant",
        MathKind::Line | MathKind::Arg(_) | MathKind::Run(_) => "m:e",
    }
    .to_owned()
}

fn argument_name(arg: MathArg) -> &'static str {
    match arg {
        MathArg::Base => "m:e",
        MathArg::Numerator => "m:num",
        MathArg::Denominator => "m:den",
        MathArg::Sub => "m:sub",
        MathArg::Sup => "m:sup",
        MathArg::Degree => "m:deg",
        MathArg::FunctionName => "m:fName",
        MathArg::Limit => "m:lim",
    }
}

#[cfg(test)]
#[path = "omml_write_tests.rs"]
mod tests;
