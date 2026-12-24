//! Commands over the paragraphs the selection reaches, read as records with
//! fields: Word's Sort for text (issue #921).

use super::*;
use crate::table_commands::sort_kind;
use bridge::{ErrorKind, ParagraphSortKey, TextFieldsReport, TextSeparator};
use engine::{ParagraphRun, RunRefusal};

fn separator(s: TextSeparator) -> engine::TextSeparator {
    match s {
        TextSeparator::Paragraph => engine::TextSeparator::Paragraph,
        TextSeparator::Tab => engine::TextSeparator::Tab,
        TextSeparator::Comma => engine::TextSeparator::Comma,
        TextSeparator::Other { character } => engine::TextSeparator::Other(character),
    }
}

/// `what` was to be done to them, in words.
fn refused(command: &str, what: &str, why: RunRefusal) -> Event {
    let (kind, text) = match why {
        RunRefusal::Table => (
            ErrorKind::UnsupportedHere,
            format!("text with a table in it cannot be {what}; select the text without the table"),
        ),
        RunRefusal::SectionBreak => (
            ErrorKind::UnsupportedHere,
            format!(
                "text with a section break in it cannot be {what}; select the text without the break"
            ),
        ),
        RunRefusal::Field => (
            ErrorKind::UnsupportedHere,
            format!(
                "a table of contents or another field runs over several of the paragraphs, they cannot be {what}"
            ),
        ),
        RunRefusal::BadKeys => (
            ErrorKind::InvalidArgument,
            "one to three keys are needed to sort by".to_owned(),
        ),
    };
    Event::error_kind(kind, format!("{command}: {text}"))
}

impl Engine {
    /// The tree the selection addresses and the paragraphs it reaches there.
    fn selected_run(&self) -> Option<(DocumentTree, ParagraphRun)> {
        let selection = self.selection.as_ref()?;
        let doc = self.selection_doc();
        let at = |pos: &BridgeLogicalPos| to_engine_pos(clamp_pos(&doc, pos.clone()));
        let run = doc.paragraph_run(&at(&selection.anchor), &at(&selection.caret))?;
        Some((doc, run))
    }

    /// `Command::GetTextFields`.
    pub(crate) fn do_get_text_fields(&self, other: Option<char>) -> Event {
        let fields = self.selected_run().map(|(doc, run)| {
            let most = |separator| doc.most_fields(&run, separator);
            TextFieldsReport {
                paragraphs: run.to - run.from + 1,
                tabs: most(engine::TextSeparator::Tab),
                commas: most(engine::TextSeparator::Comma),
                other: other.map(|c| most(engine::TextSeparator::Other(c))),
            }
        });
        Event::TextFields { fields }
    }

    /// `Command::SortParagraphs`.
    pub(crate) fn do_sort_paragraphs(
        &mut self,
        keys: Vec<ParagraphSortKey>,
        by: TextSeparator,
        header: bool,
    ) -> Event {
        if let Some(refused) = self.refuse_untracked("SortParagraphs: a sort") {
            return refused;
        }
        let Some((doc, run)) = self.selected_run() else {
            return Event::error_kind(
                ErrorKind::NoSuchTarget,
                "SortParagraphs: select the paragraphs to sort",
            );
        };
        let keys: Vec<engine::ParagraphSortKey> = keys
            .into_iter()
            .map(|k| engine::ParagraphSortKey {
                field: k.field,
                kind: sort_kind(k.kind),
                descending: k.descending,
            })
            .collect();
        let sorted = match doc.try_sort_paragraphs(&run, &keys, separator(by), header) {
            Ok(Some(sorted)) => sorted,
            Ok(None) => return self.selection_changed(),
            Err(why) => return refused("SortParagraphs", "sorted", why),
        };
        let (first, last) = run.bounds(&doc);
        if let Some(why) = doc.control_refusal(&first, &last, true) {
            return self.refuse_control_edit("SortParagraphs", None, why);
        }
        self.announce(AnnouncementPriority::Polite, "Paragraphs sorted");
        self.commit_run(sorted, &run)
    }

    /// One undo step that leaves `run` of `edited` selected, `edited` made
    /// from the tree the selection addresses.
    fn commit_run(&mut self, edited: DocumentTree, run: &ParagraphRun) -> Event {
        let (first, last) = run.bounds(&edited);
        let (first, last) = (to_bridge_pos(first), to_bridge_pos(last));
        match self.story_active() {
            true => self.commit_story_edit_at(&edited, first, last),
            false => self.commit_edit_at(edited, first, last),
        }
    }
}
