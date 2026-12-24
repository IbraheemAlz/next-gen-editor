//! Text and the content control it goes into (issue #1120): what a paste
//! becomes in a control that holds text alone, and the prompts that come back
//! when a review decision empties a control.
//!
//! WHERE the text goes is not decided here: an empty control takes it in
//! (`SourceMarkup::note_insert`), and so does one whose first words it takes
//! the place of (`DocumentTree::text_in_its_control`).

use super::*;
use crate::content_controls::holds;
use engine::StoryRef;
use engine::content_control::{ControlKind, PlacedControl};

/// The prompts a review decision brought back, each with its story and range.
#[derive(Default)]
pub(crate) struct Prompts(Vec<(StoryRef, EnginePos, EnginePos)>);

impl Prompts {
    /// The selection `[anchor, caret]` of the story `at`, read before they
    /// came back. A caret in the emptied control has its prompt selected, as a
    /// click in it does.
    pub(crate) fn moved(
        &self,
        at: &StoryRef,
        anchor: BridgeLogicalPos,
        caret: BridgeLogicalPos,
    ) -> (BridgeLogicalPos, BridgeLogicalPos) {
        let here = || self.0.iter().filter(|(story, ..)| story == at);
        let mut selected = None;
        let mut to = |p: BridgeLogicalPos| {
            let old = to_engine_pos(p.clone());
            let mut p = p;
            for (_, start, end) in here().filter(|(_, start, _)| start.path == old.path) {
                if start.offset < old.offset {
                    p.offset += end.offset - start.offset;
                } else if *start == old {
                    selected = Some((start.offset, end.offset));
                }
            }
            p
        };
        let collapsed = anchor == caret;
        let (mut anchor, mut caret) = (to(anchor), to(caret));
        if let Some((start, end)) = selected.filter(|_| collapsed) {
            /* Those in front of it moved it already. */
            anchor.offset = caret.offset;
            caret.offset += end - start;
        }
        (anchor, caret)
    }
}

/// What a paste of `blocks` says as text, the pictures in it aside.
fn text_of(blocks: &[engine::Block]) -> (String, u32) {
    let tree = DocumentTree::from_blocks(blocks.iter().cloned());
    let first = to_engine_pos(bpos_top(0, 0));
    let all = tree.range_targets(&first, &tree.end_of_document());
    let mut pictures = 0;
    for target in &all {
        let p = tree.paragraph_at_path(&target.path);
        let objects = p.iter().flat_map(|p| &p.inline_objects);
        pictures += objects
            .filter(|o| matches!(o.kind, engine::InlineKind::Image { .. }))
            .count() as u32;
    }
    (tree.targets_plain_text(&all), pictures)
}

/// The tree of the story `at` of `doc`; the body's is the document itself,
/// whose blocks stay the ones they are.
fn tree_of(doc: &DocumentTree, at: &StoryRef) -> Option<DocumentTree> {
    if *at == StoryRef::body() {
        return Some(doc.clone());
    }
    doc.story_tree(at)
}

impl Engine {
    /// The innermost control the text a paste puts in goes into.
    fn control_pasted_into(&self) -> Option<PlacedControl> {
        let sel = self.selection.as_ref()?;
        let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
        self.with_selection_doc(|d| {
            let end = self.typing_replace_end(d, &start, end, "x");
            let (s, e) = (to_engine_pos(start), to_engine_pos(end));
            let around = d.content_controls_at(&s, &e);
            around.into_iter().find(|c| holds(c, &s, &e))
        })
    }

    /// What stands between two lines pasted into the control around the
    /// selection when it has no paragraphs: a line break where it takes
    /// several lines, else a space (what Word does there is not measured). In
    /// a protected form nothing leaves a control inside a line.
    pub(crate) fn joins_pasted_lines(&self) -> Option<char> {
        let c = self.control_pasted_into()?;
        match c.control.kind {
            ControlKind::PlainText { multi_line: true } => Some('\u{2028}'),
            ControlKind::PlainText { .. } | ControlKind::ComboBox { .. } | ControlKind::Date(_) => {
                Some(' ')
            }
            _ if c.is_run_level() && self.fills_in_a_form() => Some(' '),
            _ => None,
        }
    }

    fn fills_in_a_form(&self) -> bool {
        self.protection_mode() == Some(engine::ProtectionEdit::Forms)
    }

    /// `text`, pasted, as the control around the selection takes it. A
    /// spreadsheet ends the copy of a cell with a line end: it is no line.
    pub(crate) fn lines_for_control(&self, text: String) -> String {
        let breaks = ['\n', '\u{2028}'];
        if !text.contains(breaks) {
            return text;
        }
        match self.joins_pasted_lines() {
            Some(' ') => text.trim_end_matches(breaks).replace(breaks, " "),
            Some(joint) => text
                .trim_end_matches(breaks)
                .replace('\n', joint.encode_utf8(&mut [0; 4])),
            None => text,
        }
    }

    /// What a control that holds text alone gets of the pasted `blocks`: their
    /// text, and how many pictures stay out. `None`: they go in as they are.
    pub(crate) fn text_for_control(
        &self,
        blocks: &[engine::Block],
    ) -> Option<(String, Option<bridge::PictureNotPasted>)> {
        self.joins_pasted_lines()?;
        let formatted = self
            .control_pasted_into()
            .is_some_and(|c| c.control.kind == ControlKind::RichText);
        if formatted && matches!(blocks, [engine::Block::Paragraph(_)]) {
            return None;
        }
        let (text, count) = text_of(blocks);
        let left = (count > 0).then_some(bridge::PictureNotPasted {
            reason: bridge::PictureSkipReason::TextOnly,
            count,
        });
        Some((text, left))
    }

    /// `new`, the document after a review decision, with the prompt back in
    /// every control the decision emptied.
    pub(crate) fn with_prompts_back(&self, new: &DocumentTree) -> (DocumentTree, Prompts) {
        let mut out = new.clone();
        let mut prompts = Prompts::default();
        let mut known: Option<Vec<Option<i64>>> = None;
        /* A text box is addressed by a place in the story around it, which
        comes before it: from the last one to the first. */
        for at in new.story_refs().into_iter().rev() {
            let Some(mut tree) = tree_of(&out, &at) else {
                continue;
            };
            let mut emptied = tree.controls_without_prompt();
            if emptied.is_empty() {
                continue;
            }
            /* Those that were empty in the file stay as they are. */
            let known = known.get_or_insert_with(|| {
                let old = self.undo.current();
                let trees = old.story_refs().into_iter();
                trees
                    .filter_map(|at| tree_of(old, &at))
                    .flat_map(|tree| tree.controls_without_prompt())
                    .map(|c| c.control.id)
                    .collect()
            });
            emptied.retain(|c| !known.contains(&c.control.id));
            for c in emptied.iter().rev() {
                /* One that holds another one is not empty any more once that
                one shows its prompt. */
                let shares = emptied.iter().any(|o| o != c && o.start == c.start);
                if shares && !tree.controls_without_prompt().contains(c) {
                    continue;
                }
                if let Some((with, start, end)) = self.with_placeholder(&tree, c) {
                    tree = with;
                    prompts.0.push((at.clone(), start, end));
                }
            }
            out = match at == StoryRef::body() {
                true => tree,
                false => write_story(&out, &at, &tree),
            };
        }
        (out, prompts)
    }
}
