//! Issues #1298 / #1299 — `Command::NewStyle` and `Command::UpdateStyle`: a
//! style of the user's own made from the live selection, and a style brought
//! to match it. The rules are the model's (`engine/src/own_styles.rs`); this
//! says which text a bare caret means and commits. `Command::DeleteStyle`
//! (issue #1300) is `engine/src/style_family.rs`.

use bridge::{AnnouncementPriority, Command, ErrorKind, Event};
use engine::{
    DocumentTree, NewStyle, RangeTarget, SpanStyle, StyleKind, StyleRefusal, style_display_name,
};

use crate::format_commands::{Span, no_selection, whole_paragraph, word_at_caret};
use crate::{Engine, bridge_to_engine_path, full_page_rect};

pub(crate) fn refused(command: &str, why: StyleRefusal) -> Event {
    let (kind, message) = match why {
        StyleRefusal::BadName => (ErrorKind::StyleNameInvalid, "no name for a style".into()),
        StyleRefusal::NameTaken => (ErrorKind::StyleNameTaken, "the name is taken".into()),
        StyleRefusal::NoSuchStyle(id) => {
            (ErrorKind::NoSuchTarget, format!("unknown style id {id}"))
        }
        StyleRefusal::Circle => (
            ErrorKind::InvalidArgument,
            "a style cannot be based on itself".into(),
        ),
        StyleRefusal::BuiltIn => (
            ErrorKind::InvalidArgument,
            "only a style of one's own can be deleted".into(),
        ),
        StyleRefusal::KeepsItsName => (
            ErrorKind::InvalidArgument,
            "only a style of one's own takes another name".into(),
        ),
    };
    Event::error_kind(kind, format!("{command}: {message}"))
}

/// The paragraph style an update of `id` changes, itself or the other half of a
/// linked character style, in `doc` with it defined. `None`: `id` is a style of
/// characters, or none.
fn paragraph_half(doc: &DocumentTree, id: &str) -> Option<(DocumentTree, String)> {
    let (with, own) = doc.with_style_for(id);
    if with.styles.contains_key(&own) {
        return Some((with, own));
    }
    let (with, own) = doc.with_char_style_for(id);
    let link = with.char_styles.get(&own)?.link.clone()?;
    with.styles.contains_key(&link).then_some((with, link))
}

impl Engine {
    /// Whether nothing is selected, not even the mark of a paragraph.
    fn is_bare_caret(&self, (start, end): &Span) -> bool {
        start == end && !self.holds_mark_alone(start, end)
    }

    /// What is typed at the bare caret `at` looks like, armed formatting
    /// included; `None` over a selection.
    fn typing_look(&self, at: &Span) -> Option<SpanStyle> {
        let bare = self.is_bare_caret(at);
        bare.then(|| self.caret_style(&at.0, true).direct)
    }

    /// The text a style goes by: what is selected; at a bare caret the word there
    /// for a style of `characters`, else the paragraph for a `new` one and the
    /// caret alone for an update.
    fn styled_text(
        &self,
        doc: &DocumentTree,
        span: &Span,
        characters: bool,
        new: bool,
    ) -> Vec<RangeTarget> {
        let at = &span.0;
        if !self.is_bare_caret(span) {
            return self.format_targets_in(doc, at, &span.1);
        }
        let word = characters.then(|| word_at_caret(doc, at)).flatten();
        match word {
            Some(word) => vec![word],
            None if new => whole_paragraph(doc, at),
            None => vec![RangeTarget {
                path: bridge_to_engine_path(at.path.clone()),
                lo: at.offset,
                hi: at.offset,
                mark: false,
            }],
        }
    }

    /// Whether `cmd` makes or updates a style of characters: of the text it
    /// changes those it is put on, no whole paragraph.
    pub(crate) fn styles_characters(&self, cmd: &Command) -> bool {
        match cmd {
            Command::NewStyle { kind, .. } => *kind == bridge::StyleKind::Character,
            Command::UpdateStyle { style_id } => {
                self.with_selection_doc(|d| paragraph_half(d, style_id).is_none())
            }
            _ => false,
        }
    }

    /// Issue #1045 — the text `cmd`, a `NewStyle` or an `UpdateStyle`, changes,
    /// for the locks of content controls. A paragraph that comes into a style
    /// hands it the formatting of ALL its text, whatever of it is selected.
    pub(crate) fn styled_targets(
        &self,
        doc: &DocumentTree,
        cmd: &Command,
    ) -> Option<Vec<RangeTarget>> {
        let span = self.live_span()?;
        let id = match cmd {
            Command::UpdateStyle { style_id } => Some(style_id),
            _ => None,
        };
        let characters = self.styles_characters(cmd);
        let text = self.styled_text(doc, &span, characters, id.is_none());
        if characters {
            return Some(text);
        }
        let updated = id.and_then(|id| paragraph_half(doc, id));
        let in_style = |style_id: Option<&str>| {
            updated.as_ref().is_some_and(|(with, id)| {
                let applied = with.style_cascade().applied_style(style_id);
                applied.is_some_and(|s| s.id == *id)
            })
        };
        let held = |t: &RangeTarget| {
            let para = doc.paragraph_at_path(&t.path)?;
            if in_style(para.style_id.as_deref()) {
                return Some(t.clone());
            }
            Some(RangeTarget {
                path: t.path.clone(),
                lo: 0,
                hi: para.text.len() as u32,
                mark: true,
            })
        };
        let paragraphs = doc.paragraph_targets(&text);
        Some(paragraphs.iter().filter_map(held).collect())
    }

    /// `Command::NewStyle`.
    pub(crate) fn do_new_style(
        &mut self,
        name: &str,
        kind: bridge::StyleKind,
        based_on: Option<&str>,
        next: Option<&str>,
    ) -> Event {
        const NAME: &str = "NewStyle";
        let Some(span) = self.live_span() else {
            return no_selection(NAME);
        };
        let Some(doc) = self.format_doc() else {
            return self.story_vanished();
        };
        let kind = match kind {
            bridge::StyleKind::Paragraph => StyleKind::Paragraph,
            bridge::StyleKind::Character => StyleKind::Character,
        };
        let typing = self.typing_look(&span);
        let targets = self.styled_text(&doc, &span, kind == StyleKind::Character, true);
        let id = self.undo.current().own_style_id(name);
        let new = NewStyle {
            id: &id,
            name,
            kind,
            based_on,
            next,
        };
        let look = self.default_text_look();
        let made = self.with_review(|review| {
            doc.try_new_style(&targets, &new, typing.as_ref(), &look, review)
        });
        match made {
            Err(why) => refused(NAME, why),
            Ok(made) => {
                /* As a style that is applied ends what was armed for typing. */
                self.pending_format = None;
                self.commit_format(Some(made), &format!("Style {} created", name.trim()))
            }
        }
    }

    /// `Command::DeleteStyle`.
    pub(crate) fn do_delete_style(&mut self, id: &str) -> Event {
        let doc = self.undo.current();
        let of_paragraphs = doc.styles.get(id).map(|style| &style.name);
        let name = of_paragraphs.or_else(|| Some(&doc.char_styles.get(id)?.name));
        let name = style_display_name(id, name.map_or("", String::as_str));
        let left = match doc.try_delete_style(id) {
            Ok(left) => left,
            Err(why) => return refused("DeleteStyle", why),
        };
        /* What is typed next is in no style that is gone. */
        let gone =
            |id: &str| doc.char_styles.contains_key(id) && !left.char_styles.contains_key(id);
        let armed = self.pending_format.as_ref();
        let armed = armed.and_then(|armed| armed.patch.char_style.as_deref());
        if armed.is_some_and(gone) {
            self.pending_format = None;
        }
        self.commit_styles(Some(left), format!("Style {name} deleted"))
    }

    /// The document with other definitions of styles, which show wherever it
    /// uses them; `None`: they say all of it already (issue #812).
    pub(crate) fn commit_styles(&mut self, changed: Option<DocumentTree>, said: String) -> Event {
        if !self.push_edit_if_changed(changed) {
            return self.selection_changed();
        }
        self.dirty.invalidate(full_page_rect(self.scale()));
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        self.announce(AnnouncementPriority::Polite, said);
        self.selection_changed()
    }

    /// `Command::UpdateStyle`.
    pub(crate) fn do_update_style(&mut self, id: &str) -> Event {
        const NAME: &str = "UpdateStyle";
        let Some(span) = self.live_span() else {
            return no_selection(NAME);
        };
        let Some(doc) = self.format_doc() else {
            return self.story_vanished();
        };
        let paragraphs = paragraph_half(&doc, id).is_some();
        let words = doc.with_char_style_for(id);
        let words = words.0.char_styles.get(&words.1);
        if !paragraphs && words.is_none_or(|style| style.is_default) {
            return refused(NAME, StyleRefusal::NoSuchStyle(id.to_owned()));
        }
        let typing = self.typing_look(&span);
        let targets = self.styled_text(&doc, &span, !paragraphs, false);
        let look = self.default_text_look();
        let updated = self.with_review(|review| {
            doc.try_update_style(&targets, id, typing.as_ref(), &look, review)
        });
        if updated.is_some() {
            self.pending_format = None;
        }
        self.commit_format(updated, "Style updated to match the selection")
    }
}
