//! Issues #1298 / #1299 — `Command::NewStyle` and `Command::UpdateStyle`: a
//! style of the user's own made from the live selection, and a style brought
//! to match it. The rules are the model's (`engine/src/own_styles.rs`); this
//! says which text a bare caret means and commits.

use bridge::{ErrorKind, Event};
use engine::{NewStyle, RangeTarget, SpanStyle, StyleKind, StyleRefusal};

use crate::format_commands::{Span, no_selection, whole_paragraph, word_at_caret};
use crate::{Engine, bridge_to_engine_path};

fn refused(command: &str, why: StyleRefusal) -> Event {
    let (kind, message) = match why {
        StyleRefusal::BadName => (ErrorKind::StyleNameInvalid, "no name for a style".into()),
        StyleRefusal::NameTaken => (ErrorKind::StyleNameTaken, "the name is taken".into()),
        StyleRefusal::NoSuchStyle(id) => {
            (ErrorKind::NoSuchTarget, format!("unknown style id {id}"))
        }
    };
    Event::error_kind(kind, format!("{command}: {message}"))
}

impl Engine {
    /// What is typed at the bare caret `at` looks like, armed formatting
    /// included; `None` over a selection.
    fn typing_look(&self, (start, end): &Span) -> Option<SpanStyle> {
        let bare = start == end && !self.holds_mark_alone(start, end);
        bare.then(|| self.caret_style(start, true).direct)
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
        let word = || word_at_caret(&doc, &span.0).filter(|_| kind == StyleKind::Character);
        let targets = match typing {
            None => self.format_targets_in(&doc, &span.0, &span.1),
            Some(_) => match word() {
                Some(word) => vec![word],
                None => whole_paragraph(&doc, &span.0),
            },
        };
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

    /// `Command::UpdateStyle`.
    pub(crate) fn do_update_style(&mut self, id: &str) -> Event {
        const NAME: &str = "UpdateStyle";
        let Some(span) = self.live_span() else {
            return no_selection(NAME);
        };
        let Some(doc) = self.format_doc() else {
            return self.story_vanished();
        };
        let paragraphs = doc.with_style_for(id);
        let paragraphs = paragraphs.0.styles.contains_key(&paragraphs.1);
        let words = doc.with_char_style_for(id);
        let words = words.0.char_styles.get(&words.1);
        if !paragraphs && words.is_none_or(|style| style.is_default) {
            return refused(NAME, StyleRefusal::NoSuchStyle(id.to_owned()));
        }
        let typing = self.typing_look(&span);
        let word = || word_at_caret(&doc, &span.0).filter(|_| !paragraphs);
        let targets = match typing {
            None => self.format_targets_in(&doc, &span.0, &span.1),
            Some(_) => vec![word().unwrap_or_else(|| RangeTarget {
                path: bridge_to_engine_path(span.0.path.clone()),
                lo: span.0.offset,
                hi: span.0.offset,
                mark: false,
            })],
        };
        let look = self.default_text_look();
        let updated = self.with_review(|review| {
            doc.try_update_style(&targets, id, typing.as_ref(), &look, review)
        });
        if updated.is_some() {
            self.pending_format = None;
            /* Its text stands in every story. */
            self.layout_cache.get_mut().clear();
        }
        self.commit_format(updated, "Style updated to match the selection")
    }
}
