//! Issue #898 — where every element of a formula lies in its bytes, for an
//! edit to write back what it does not change.
//!
//! The walk that reads the tree notes, for every node it makes, the element
//! the node came from ([`engine::math::MathOrigin`] names it). Every byte of
//! the formula belongs to exactly one element: what stands in front of it
//! and makes no node of its own (a bookmark, a deleted run, white space) is
//! its `lead`, the start tag with the properties its `head`, what follows its
//! last child its `tail`.

use super::{Frame, Walk};
use engine::math::{MathFormat, MathKind};
use std::ops::Range;

/// One element of a formula's bytes.
#[derive(Debug, Clone, Default)]
pub(super) struct Element {
    /// The bytes in front of it that no element holds.
    pub(super) lead: Range<usize>,
    /// Its start tag and its properties.
    pub(super) head: Range<usize>,
    /// What stands between its last child and its end tag.
    pub(super) tail: Range<usize>,
    pub(super) end: Range<usize>,
    /// The element around it that is none of the tree (`<w:ins>`): its
    /// number, 0 for none.
    pub(super) wrapper: u32,
    pub(super) is_wrapper: bool,
    /// What it was read as: an edit that leaves this alone keeps the head. A
    /// run is held without its text.
    pub(super) node: Option<(MathKind, MathFormat)>,
    /// The text of a run that is one node of the tree.
    pub(super) text: Option<String>,
    /// Where that text stands, when it is all in one `<m:t>`.
    pub(super) text_at: Option<Range<usize>>,
    /// The run says something that is in no `<m:t>` (a tab, a break).
    mixed: bool,
    /// `<m:brk>`: the run starts a line.
    pub(super) starts_line: bool,
    nodes: usize,
}

/// An open element of the walk; there is one for each of its frames.
#[derive(Debug, Clone, Copy)]
struct Mark {
    element: u32,
    /// Where the bytes begin that no element holds yet.
    cursor: usize,
    /// Something in it is in the tree.
    used: bool,
}

#[derive(Debug, Default)]
pub(super) struct Index {
    /// Element `n` is number `n + 1`.
    pub(super) elements: Vec<Element>,
    marks: Vec<Mark>,
    /// The tree is not all of the formula (it was cut at a bound), or not
    /// made of elements.
    pub(super) irregular: bool,
}

impl Index {
    pub(super) fn element(&mut self, number: u32) -> Option<&mut Element> {
        self.elements.get_mut((number as usize).checked_sub(1)?)
    }

    /// A run gave the tree a node.
    pub(super) fn run_read(&mut self, number: u32, kind: MathKind, format: MathFormat) {
        if self.element(number).is_none() {
            self.irregular = true;
            return;
        }
        if let Some(element) = self.element(number)
            && let MathKind::Run(mut run) = kind
        {
            let text = std::mem::take(&mut run.text);
            element.nodes += 1;
            element.text = (element.nodes == 1).then_some(text);
            element.node.get_or_insert((MathKind::Run(run), format));
        }
        if let Some(mark) = self.marks.iter_mut().rfind(|m| m.element == number) {
            mark.used = true;
        }
    }

    /// The properties of the innermost element end at `end`.
    fn properties_end(&mut self, end: usize) {
        if let Some(mark) = self.marks.last_mut() {
            mark.cursor = end;
            let number = mark.element;
            if let Some(element) = self.element(number) {
                element.head.end = end;
            }
        }
    }
}

impl Walk {
    /// `frame` is about to be opened by the start tag at `tag`.
    pub(super) fn index_open(&mut self, frame: &Frame, name: &[u8], tag: Range<usize>) {
        let in_run = self.open.last().is_some_and(Frame::in_run);
        let refused = matches!(frame, Frame::Node { .. }) && self.tree.current().is_none();
        let Some(index) = &mut self.index else {
            return;
        };
        let is_node = matches!(frame, Frame::Node { .. });
        let is_run = matches!(frame, Frame::Run);
        let is_wrapper = match frame {
            Frame::Through { .. } | Frame::Alternate { .. } => {
                !in_run
                    && !is_properties(name)
                    && !matches!(
                        self.open.last(),
                        Some(Frame::RunProperties | Frame::Properties | Frame::Property)
                    )
            }
            _ => false,
        };
        /* Text no run holds is no formula's. */
        index.irregular |= refused || matches!(frame, Frame::Text) && !in_run;
        if !(is_node || is_run || is_wrapper) {
            index.marks.push(Mark {
                element: 0,
                cursor: tag.end,
                used: false,
            });
            return;
        }
        let parent = index.marks.last().copied();
        let lead = parent.map_or(tag.start..tag.start, |p| p.cursor..tag.start);
        let around = parent.map_or(0, |p| p.element);
        let wrapper = match index.element(around) {
            Some(element) if element.is_wrapper => around,
            _ => 0,
        };
        index.elements.push(Element {
            lead,
            head: tag.clone(),
            tail: tag.end..tag.end,
            end: tag.end..tag.end,
            wrapper,
            is_wrapper,
            ..Element::default()
        });
        let number = index.elements.len() as u32;
        index.marks.push(Mark {
            element: number,
            cursor: tag.end,
            used: is_node,
        });
        if is_node && let Some(node) = self.tree.current() {
            node.origin.0 = number;
        }
        if is_run {
            self.run.element = number;
        }
    }

    /// The node about to be closed is complete: what it was read as.
    pub(super) fn index_node(&mut self) {
        let Some(index) = &mut self.index else {
            return;
        };
        let read = self.tree.current().map(|n| (n.kind.clone(), n.format));
        if let Some(number) = index.marks.last().map(|m| m.element)
            && let Some(element) = index.element(number)
        {
            element.node = read;
        }
    }

    /// The open run says something that no `<m:t>` holds.
    pub(super) fn index_mixed(&mut self) {
        let number = self.run.element;
        if let Some(element) = self.index.as_mut().and_then(|i| i.element(number)) {
            element.mixed = true;
            element.text_at = None;
        }
    }

    /// The innermost element ends with the tag at `tag` (empty for
    /// `<m:e/>`), and the walk has left it.
    pub(super) fn index_close(&mut self, name: &[u8], tag: Range<usize>) {
        let run = self.run.element;
        let Some(index) = &mut self.index else {
            return;
        };
        let Some(mark) = index.marks.pop() else {
            return;
        };
        if let Some(element) = index.element(mark.element) {
            element.tail = mark.cursor..tag.start;
            element.end = tag.clone();
            /* What gave the tree nothing is a lead of what comes next. */
            if mark.used
                && let Some(parent) = index.marks.last_mut()
            {
                parent.cursor = tag.end;
                parent.used = true;
            }
        } else if is_properties(name) {
            index.properties_end(tag.end);
        } else if matches!(name, b"m:t" | b"w:t")
            && let Some(element) = index.element(run)
        {
            /* A second one: the text is in neither. */
            let first = !std::mem::replace(&mut element.mixed, true);
            element.text_at = (first && !tag.is_empty()).then_some(mark.cursor..tag.start);
        }
    }

    /// An element of the innermost run or object that is all properties was
    /// read whole.
    pub(super) fn index_properties(&mut self, end: usize) {
        if let Some(index) = &mut self.index {
            index.properties_end(end);
        }
    }
}

/// The properties an element starts with.
fn is_properties(name: &[u8]) -> bool {
    name.starts_with(b"m:") && name.ends_with(b"Pr") && !matches!(name, b"m:ctrlPr" | b"m:mcPr")
}
