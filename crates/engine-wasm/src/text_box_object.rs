//! Issue #167 — a text box is two things: an object of the text around it,
//! with a border that takes hold of it, and a story of its own.
//!
//! As an object it is what a picture is (`object_selection.rs`,
//! `picture_commands.rs`); here is the way between the two. Outwards: Escape
//! ([`Command::StepOut`]) and a press on the border ([`Command::SelectObject`]
//! names the story around the box). Inwards: Enter ([`Command::StepIn`]) and
//! whatever is typed. None of them edits the document, and none asks the
//! layout for more than the page to show, so a replay goes the same way.

use super::*;
use crate::object_selection::{caret_at, object_selection};
use bridge::HeaderFooterArea;

/// The session outside a text box that was entered for one command.
pub(super) struct Outside {
    story: StoryTarget,
    stash: Option<SelectionState>,
}

/// The story around the text box whose text `story` is, and the box in it.
fn around(story: &StoryTarget) -> Option<(StoryTarget, EngineBlockPath, u32)> {
    let StoryTarget::TextBox {
        host,
        at,
        page,
        section_block,
        inner,
    } = story
    else {
        return None;
    };
    Some(match inner {
        Some((inner_host, inner_at)) => {
            let outer = StoryTarget::TextBox {
                host: host.clone(),
                at: *at,
                page: *page,
                section_block: *section_block,
                inner: None,
            };
            (outer, inner_host.clone(), *inner_at)
        }
        None => (StoryTarget::Body, host.clone(), *at),
    })
}

/// Whether the wire names `story` that way ([`Command::SelectObject`]).
fn is_named(story: &StoryTarget, name: Option<&(HeaderFooterArea, String)>) -> bool {
    match story {
        StoryTarget::Body => name.is_none(),
        StoryTarget::TextBox {
            host, at, inner, ..
        } => name.is_some_and(|(area, rid)| {
            *area == HeaderFooterArea::TextBox
                && *rid == text_box_story_rid(host, *at, inner.as_ref())
        }),
        _ => false,
    }
}

impl Engine {
    /// Of the stories around the text box being edited the one named so.
    pub(super) fn story_around(
        &self,
        name: Option<&(HeaderFooterArea, String)>,
    ) -> Option<StoryTarget> {
        let mut story = around(&self.active_story)?.0;
        while !is_named(&story, name) {
            story = around(&story)?.0;
        }
        Some(story)
    }

    pub(super) fn doc_of_story(&self, story: &StoryTarget) -> DocumentTree {
        let doc = self.undo.current();
        let tree = story.part().and_then(|part| doc.story_tree(&part));
        tree.unwrap_or_else(|| doc.clone())
    }

    /// Edit `story`, one around the text box being edited. The caller says
    /// what is selected there and has committed a live composition.
    pub(super) fn go_out_to(&mut self, story: StoryTarget) {
        self.active_story = story;
        if !self.story_active() {
            self.stashed_body_selection = None;
        }
    }

    pub(super) fn go_back_to(&mut self, outside: Outside) {
        self.active_story = outside.story;
        self.stashed_body_selection = outside.stash;
    }

    /// `Command::StepOut` — Escape.
    pub(super) fn do_step_out(&mut self) -> Event {
        if self.object_is_selected() {
            let front = self.selection.take();
            self.selection = front.map(|s| caret_at(ordered(s.anchor, s.caret).0));
            self.caret_affinity = CaretAffinity::default();
            self.pending_format = None;
            return self.selection_changed();
        }
        let Some((outer, path, at)) = around(&self.active_story) else {
            return self.do_exit_header_footer();
        };
        self.flush_composition_for_story_switch();
        self.go_out_to(outer);
        self.caret_affinity = CaretAffinity::default();
        self.pending_format = None;
        self.selection = Some(object_selection(engine_to_bridge_path(path), at, false));
        self.announce_box("Text box selected");
        self.selection_changed()
    }

    /// `Command::StepIn`.
    pub(super) fn do_step_in(&mut self) -> Event {
        self.go_into_box();
        self.selection_changed()
    }

    /// Enter on a selected text box goes into its text, where on a picture it
    /// splits the paragraph behind it.
    pub(super) fn resolve_enter_on_box(&self, cmd: Command) -> Command {
        match cmd {
            Command::SplitParagraph { at: None } if self.selected_text_box().is_some() => {
                Command::StepIn
            }
            cmd => cmd,
        }
    }

    /// The text box selected as an object: its anchor in the story being
    /// edited.
    fn selected_text_box(&self) -> Option<(EngineBlockPath, u32)> {
        if !self.object_is_selected() {
            return None;
        }
        let sel = self.selection.as_ref()?;
        let at = sel.anchor.offset.min(sel.caret.offset);
        let path = bridge_to_engine_path(sel.anchor.path.clone());
        let boxed = self.with_selection_doc(|d| d.text_box_at(&path, at).is_some());
        boxed.then_some((path, at))
    }

    /// The caret behind the text of the selected text box; what was edited
    /// before. `None`, and nothing happens, where none is selected or its text
    /// cannot be edited: in a header, a footer (#162) and a note.
    pub(super) fn go_into_box(&mut self) -> Option<Outside> {
        let (path, at) = self.selected_text_box()?;
        let outside = Outside {
            story: self.active_story.clone(),
            stash: self.stashed_body_selection.clone(),
        };
        let (host, at, inner) = match &self.active_story {
            StoryTarget::Body => (path, at, None),
            StoryTarget::TextBox {
                host,
                at: outer,
                inner: None,
                ..
            } => (host.clone(), *outer, Some((path, at))),
            _ => return None,
        };
        let page = self.text_box_page(&host, at).unwrap_or(0);
        let section_block = lazy_nav::top_block_of(&host).unwrap_or(0);
        self.enter_text_box_story(host, at, inner, page, section_block);
        let end = self.with_selection_doc(|d| {
            let path = d.path_to_last_paragraph_deep()?;
            let offset = d.paragraph_at_path(&path)?.text.len() as u32;
            Some(BridgeLogicalPos {
                path: engine_to_bridge_path(path),
                offset,
            })
        });
        if let Some(end) = end {
            self.selection = Some(caret_at(end));
        }
        Some(outside)
    }

    /// Issue #165 — the live announcement names the text box that is edited or
    /// selected as the screen reader's mirror does (its `docPr` name), so that
    /// somebody who does not see the page hears which one it is.
    pub(super) fn announce_box(&mut self, what: &str) {
        let (doc, path, at) = match self.selected_text_box() {
            Some((path, at)) => (self.selection_doc(), path, at),
            None if self.object_is_selected() => return,
            None => match around(&self.active_story) {
                Some((outer, path, at)) => (self.doc_of_story(&outer), path, at),
                None => return,
            },
        };
        let name = doc.paragraph_at_path(&path).and_then(|p| {
            let io = p.inline_objects.iter().find(|io| io.at == at)?;
            io.text_box_label()?.0
        });
        let message = match name {
            Some(name) => format!("{what}: {name}"),
            None => what.to_string(),
        };
        self.announce(AnnouncementPriority::Polite, message);
    }
}
