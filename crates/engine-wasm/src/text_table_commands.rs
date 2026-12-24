//! Commands over the paragraphs the selection reaches, read as records with
//! fields: Word's Sort for text (issue #921) and text made a table, and back
//! (issue #920).

use super::*;
use crate::table_commands::sort_kind;
use bridge::{ErrorKind, ParagraphSortKey, TextFieldsReport, TextSeparator};
use engine::{ConvertRefusal, Converted, GridRect, ParagraphRun, RunRefusal};

fn separator(s: TextSeparator) -> engine::TextSeparator {
    match s {
        TextSeparator::Paragraph => engine::TextSeparator::Paragraph,
        TextSeparator::Tab => engine::TextSeparator::Tab,
        TextSeparator::Comma => engine::TextSeparator::Comma,
        TextSeparator::Other { character } => engine::TextSeparator::Other(character),
    }
}

/// `what` was to be done to them, in words.
pub(super) fn refused(command: &str, what: &str, why: RunRefusal) -> Event {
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
        RunRefusal::StruckMark => (
            ErrorKind::UnsupportedHere,
            "a deleted paragraph mark would join them with other text; \
             accept or reject the changes first"
                .to_owned(),
        ),
        RunRefusal::BadKeys => (
            ErrorKind::InvalidArgument,
            "one to three keys are needed to sort by".to_owned(),
        ),
    };
    Event::error_kind(kind, format!("{command}: {text}"))
}

pub(super) fn not_converted(command: &str, why: ConvertRefusal) -> Event {
    let (kind, text) = match why {
        ConvertRefusal::Run(why) => return refused(command, "converted", why),
        ConvertRefusal::Separator => (
            ErrorKind::InvalidArgument,
            "a character that can be typed is needed as the separator".to_owned(),
        ),
        ConvertRefusal::Size(e) => (table_error_kind(&e), e.to_string()),
        ConvertRefusal::NoTable => (
            ErrorKind::NoSuchTarget,
            "the selection is in no table".to_owned(),
        ),
        ConvertRefusal::Tracked => (
            ErrorKind::UnsupportedHere,
            "tracked paragraphs or rows cannot be converted; accept or reject the changes first"
                .to_owned(),
        ),
        ConvertRefusal::Control => (
            ErrorKind::UnsupportedHere,
            "a content control would be torn apart; select all of it, or the text beside it"
                .to_owned(),
        ),
    };
    Event::error_kind(kind, format!("{command}: {text}"))
}

impl Engine {
    /// The tree the selection addresses and the paragraphs it reaches there.
    pub(super) fn selected_run(&self) -> Option<(DocumentTree, ParagraphRun)> {
        let selection = self.selection.as_ref()?;
        let doc = self.selection_doc();
        let at = |pos: &BridgeLogicalPos| to_engine_pos(clamp_pos(&doc, pos.clone()));
        let run = doc.paragraph_run(&at(&selection.anchor), &at(&selection.caret))?;
        let accepted = self.review.view.resolution() == Some(true);
        let run = match accepted {
            true => doc.whole_lines(run),
            false => run,
        };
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

    /// `Command::ConvertTextToTable`.
    pub(crate) fn do_convert_text_to_table(&mut self, by: TextSeparator, columns: u32) -> Event {
        const COMMAND: &str = "ConvertTextToTable";
        if let Some(refused) = self.refuse_untracked("ConvertTextToTable: a conversion") {
            return refused;
        }
        let Some((doc, run)) = self.selected_run() else {
            return Event::error_kind(
                ErrorKind::NoSuchTarget,
                format!("{COMMAND}: select the text to convert"),
            );
        };
        /* Issues #563 / #378 — the nesting bound `InsertTable` keeps. */
        let around = run.container.iter();
        let level = around
            .filter(|s| matches!(s, engine::PathStep::Cell { .. }))
            .count() as u32
            + 1;
        if level > MAX_TABLE_LAYOUT_DEPTH {
            return Event::error_kind(
                ErrorKind::OutOfRange,
                format!(
                    "{COMMAND}: a table nested {level} levels deep exceeds the \
                     {MAX_TABLE_LAYOUT_DEPTH}-level limit"
                ),
            );
        }
        let (first, last) = run.bounds(&doc);
        let direction = self.paragraph_direction_at(&to_bridge_pos(first.clone()).path);
        let rtl = direction == ShapingDirection::Rtl;
        let made = match self
            .with_selection_page(|d| d.text_to_table(&run, separator(by), columns, rtl))
        {
            Ok(made) => made,
            Err(why) => return not_converted(COMMAND, why),
        };
        if let Some(why) = doc.control_refusal(&first, &last, true) {
            return self.refuse_control_edit(COMMAND, None, why);
        }
        let rows = made.doc.table_at_path(&run.path(run.from));
        let rows = rows.map_or(0, |t| t.rows.len());
        self.announce(
            AnnouncementPriority::Polite,
            format!("Text converted to a table, {rows} rows by {columns} columns"),
        );
        let (start, end) = (to_bridge_pos(made.start), to_bridge_pos(made.end));
        let reply = self.commit_in_selection_doc(made.doc, start.clone(), end.clone());
        if matches!(reply, Event::Error { .. }) {
            return reply;
        }
        /* Its cells, as in Word: the table tools work on all of them. */
        self.store_selection(start, end, None);
        self.selection_changed()
    }

    /// `Command::ConvertTableToText`.
    pub(crate) fn do_convert_table_to_text(&mut self, by: TextSeparator) -> Event {
        const COMMAND: &str = "ConvertTableToText";
        if let Some(refused) = self.refuse_untracked("ConvertTableToText: a conversion") {
            return refused;
        }
        let Some((table, rect)) = self.selected_cells() else {
            return not_converted(COMMAND, ConvertRefusal::NoTable);
        };
        let table = bridge_to_engine_path(table);
        let (top, bottom) = match self.selection_in_one_cell() {
            true => (0, engine::MAX_TABLE_ROWS),
            false => (rect.top, rect.bottom),
        };
        let going = GridRect {
            top,
            left: 0,
            bottom,
            right: engine::MAX_TABLE_COLS,
        };
        let locked = self.with_selection_doc(|d| cell_paste::locked_in_cells(d, &table, going));
        if let Some(why) = locked {
            return self.refuse_control_edit(COMMAND, None, why);
        }
        let made =
            self.with_selection_page(|d| d.table_to_text(&table, (top, bottom), separator(by)));
        let Converted { doc, start, end } = match made {
            Ok(made) => made,
            Err(why) => return not_converted(COMMAND, why),
        };
        self.announce(AnnouncementPriority::Polite, "Table converted to text");
        self.commit_in_selection_doc(doc, to_bridge_pos(start), to_bridge_pos(end))
    }

    /// One undo step that leaves `run` of `edited` selected, `edited` made
    /// from the tree the selection addresses.
    fn commit_run(&mut self, edited: DocumentTree, run: &ParagraphRun) -> Event {
        let (first, last) = run.bounds(&edited);
        self.commit_in_selection_doc(edited, to_bridge_pos(first), to_bridge_pos(last))
    }
}
