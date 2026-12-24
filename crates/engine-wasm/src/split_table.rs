//! Issue #1356 — Layout > Split Table, and Ctrl+Shift+Enter in a table:
//! `engine` `table_split` at the first row that is selected, the caret in the
//! empty paragraph afterwards ("Inserts an empty paragraph above the first row
//! in the selection", Word's `Selection.SplitTable`).

use super::text_table_commands::not_converted;
use super::*;

const COMMAND: &str = "SplitTable";

impl Engine {
    /// Ctrl+Shift+Enter is one key in Word: the column break in the text,
    /// Split Table in a table. Which of the two is said by the live selection.
    pub(super) fn resolve_break_in_table(&self, cmd: Command) -> Command {
        match cmd {
            Command::InsertColumnBreak if self.selected_cells().is_some() => Command::SplitTable,
            cmd => cmd,
        }
    }

    /// `Command::SplitTable`.
    pub(crate) fn do_split_table(&mut self) -> Event {
        if let Some(refused) = self.refuse_untracked("SplitTable: splitting a table") {
            return refused;
        }
        let Some((table, rect)) = self.selected_cells() else {
            return not_converted(COMMAND, engine::ConvertRefusal::NoTable);
        };
        let table = bridge_to_engine_path(table);
        let (doc, line) = match self.with_selection_page(|d| d.split_table(&table, rect.top)) {
            Ok(made) => made,
            Err(why) => return not_converted(COMMAND, why),
        };
        let said = match rect.top {
            0 => "Paragraph added above the table",
            _ => "Table split",
        };
        self.announce(AnnouncementPriority::Polite, said);
        let line = to_bridge_pos(line);
        self.commit_in_selection_doc(doc, line.clone(), line)
    }
}
