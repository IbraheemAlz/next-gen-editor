//! Issue #863 — `Command::SetPageNumbers`: Word's Insert > Page Numbers.
//! What goes into the band is the model's (`engine::page_numbers`).

use super::*;

impl Engine {
    pub(crate) fn do_set_page_numbers(
        &mut self,
        numbers: Option<bridge::BridgePageNumbers>,
    ) -> Event {
        /* The text the numbers are for: the body's, also while a band, a note
        or a text box of it is edited. */
        let caret = if self.story_active() {
            self.stashed_body_selection.as_ref()
        } else {
            self.selection.as_ref()
        }
        .map(|sel| bridge_to_engine_path(sel.caret.path.clone()));
        let block = match &self.active_story {
            StoryTarget::Header { section_block, .. }
            | StoryTarget::Footer { section_block, .. }
            | StoryTarget::Note { section_block, .. }
            | StoryTarget::TextBox { section_block, .. } => *section_block,
            StoryTarget::Body => caret
                .as_ref()
                .and_then(crate::lazy_nav::top_block_of)
                .unwrap_or(0),
        };
        let doc = self.undo.current();
        let numbers = numbers.map(|n| engine::PageNumbers {
            top: n.edge == bridge::PageEdge::Top,
            side: match n.side {
                bridge::PageSide::Left => engine::PageSide::Left,
                bridge::PageSide::Center => engine::PageSide::Center,
                bridge::PageSide::Right => engine::PageSide::Right,
            },
            total: n.total,
            rtl: caret
                .and_then(|path| {
                    let layer = doc.table_layer_at(&path);
                    let styles = doc.style_cascade();
                    let base = self.layout_base_direction();
                    doc.paragraph_at_path(&path).map(|p| {
                        paragraph_base_direction(p, &styles.in_table_cell(layer.as_ref()), base)
                    })
                })
                .unwrap_or_else(|| self.document_direction())
                == ShapingDirection::Rtl,
        });
        let Some(next) = doc.try_set_page_numbers(block, numbers) else {
            return self.selection_changed();
        };
        if let Some(refused) = self.refuse_untracked("SetPageNumbers: a page number") {
            return refused;
        }
        self.undo.push(next);
        self.dirty.invalidate(full_page_rect(self.scale()));
        self.keep_band_caret(numbers);
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        self.selection_changed()
    }

    /// The band being edited has other paragraphs now: the caret stands
    /// behind the number that was put there, as in Word, or where it stood.
    fn keep_band_caret(&mut self, numbers: Option<engine::PageNumbers>) {
        let role = |role: &engine::HeaderFooterRole| *role != engine::HeaderFooterRole::First;
        let put = match &self.active_story {
            StoryTarget::Header { role: r, .. } => role(r) && numbers.is_some_and(|n| n.top),
            StoryTarget::Footer { role: r, .. } => role(r) && numbers.is_some_and(|n| !n.top),
            StoryTarget::Body | StoryTarget::Note { .. } | StoryTarget::TextBox { .. } => return,
        };
        let (Some(band), Some(sel)) = (self.story_doc(), self.selection.clone()) else {
            return;
        };
        let (anchor, caret) = if put {
            let number = EngineBlockPath::top(0);
            let behind = BridgeLogicalPos {
                offset: band
                    .paragraph_at_path(&number)
                    .map_or(0, |p| p.text.len() as u32),
                path: engine_to_bridge_path(number),
            };
            (behind.clone(), behind)
        } else {
            (clamp_pos(&band, sel.anchor), clamp_pos(&band, sel.caret))
        };
        self.selection = Some(SelectionState {
            anchor,
            caret,
            ideal_x: None,
            kind: SelectionKind::Linear,
        });
    }
}
