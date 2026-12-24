//! What an import leaves out, by class: the engine turns it into the open
//! warnings, so a partial import never looks like a clean one.

use std::collections::BTreeMap;

/// A class of `.doc` content the importer left out of the document, or
/// could not read whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LegacyContent {
    /// Tables nested deeper than the model nests (issue #576): the cells
    /// of those levels were imported as plain paragraphs of the deepest
    /// imported cell.
    Tables,
    /// The lists are damaged: some paragraphs came in without their markers.
    Lists,
    /// Pictures the file does not hold or holds damaged, and shapes it does
    /// not say the outline of.
    Pictures,
    /// The border of a picture that has one on some of its sides only (issue
    /// #1376).
    PictureBorders,
    /// The header and footer stories.
    HeadersFooters,
    /// Footnotes and endnotes.
    Notes,
    /// Comments, or the text they are about.
    Comments,
    /// Text boxes whose shape is damaged or stands nowhere.
    TextBoxes,
    /// Boxes to tick and lists to choose from whose data is damaged.
    Forms,
    /// The password that takes away the document's protection, which stays.
    Protection,
    /// Bookmarks.
    Bookmarks,
    /// The style sheet or the font table is damaged: the styles (or the
    /// font names) it could not read were not imported.
    Styles,
    /// Tracked changes of a table's formatting, which this reader only notices
    /// (issue #1285), or the names of the authors, which are damaged.
    TrackedChanges,
}

impl LegacyContent {
    /// One line for the open-warning details list (never document text).
    pub fn describe(self) -> &'static str {
        match self {
            LegacyContent::Tables => {
                "tables nested too deeply: the innermost tables' cell text was imported as plain \
                 paragraphs"
            }
            LegacyContent::Lists => {
                "lists, which are damaged: some paragraphs were imported without their number or \
                 bullet"
            }
            LegacyContent::Pictures => {
                "pictures and drawn shapes that are damaged or not in the file"
            }
            LegacyContent::PictureBorders => {
                "the borders of pictures that have one on some of their sides only"
            }
            LegacyContent::HeadersFooters => "headers and footers, which are damaged",
            LegacyContent::Notes => "footnotes or endnotes, which are damaged",
            LegacyContent::Comments => {
                "comments, which are damaged: some are missing, or mark no text"
            }
            LegacyContent::TextBoxes => "text boxes whose shape is damaged or missing",
            LegacyContent::Forms => "check boxes and lists of a form, which are damaged",
            LegacyContent::Protection => {
                "the password of the document's protection: a saved copy is protected without one"
            }
            LegacyContent::Bookmarks => "bookmarks, which are damaged",
            LegacyContent::Styles => {
                "the style sheet or font table, which is damaged: what could not be read was \
                 imported as direct formatting only"
            }
            LegacyContent::TrackedChanges => {
                "tracked changes of a table's formatting, which show as accepted, or the names of \
                 the authors, which are damaged"
            }
        }
    }
}

/// One entry of the import report: `count` occurrences of `content` (a
/// damaged table of the file counts once).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotImported {
    pub content: LegacyContent,
    pub count: u32,
}

/// The report being written.
#[derive(Debug, Default)]
pub(crate) struct Report(BTreeMap<LegacyContent, u32>);

impl Report {
    /// `n` more occurrences of `content` were left out.
    pub(crate) fn add(&mut self, content: LegacyContent, n: u32) {
        if n > 0 {
            let count = self.0.entry(content).or_default();
            *count = count.saturating_add(n);
        }
    }

    /// The entries in [`LegacyContent`] order.
    pub(crate) fn entries(self) -> Vec<NotImported> {
        self.0
            .into_iter()
            .map(|(content, count)| NotImported { content, count })
            .collect()
    }
}
