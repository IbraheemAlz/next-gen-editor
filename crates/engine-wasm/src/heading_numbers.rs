//! Issue #1224 — `Command::SetHeadingNumbers` on the wire. What it does is the
//! model's (`engine::heading_numbers`).

use engine::{HeadingNumbering, HeadingNumbers, ListMarker};

use super::list_format::MAX_LEVEL_TEXT;
use super::*;

/// `numbers` as the model takes them, or why they are none.
fn read(numbers: bridge::HeadingNumbers) -> Result<HeadingNumbers, String> {
    let bridge::HeadingNumbers {
        word,
        arabic_digits,
    } = numbers;
    let word = word.trim().to_owned();
    /* `Chapter %1` is the text of the level. */
    if word.chars().count() + 3 > MAX_LEVEL_TEXT {
        return Err(format!(
            "a word and its number have at most {MAX_LEVEL_TEXT} characters"
        ));
    }
    if ListMarker::quotes(&word) {
        return Err("the word in front of a number has no `%1` of its own".into());
    }
    Ok(HeadingNumbers {
        word,
        arabic_digits,
    })
}

pub(super) fn on_the_wire(numbering: HeadingNumbering) -> bridge::HeadingNumbering {
    match numbering {
        HeadingNumbering::Off => bridge::HeadingNumbering::Off,
        HeadingNumbering::Own(HeadingNumbers {
            word,
            arabic_digits,
        }) => bridge::HeadingNumbering::Own {
            numbers: bridge::HeadingNumbers {
                word,
                arabic_digits,
            },
        },
        HeadingNumbering::Other => bridge::HeadingNumbering::Other,
    }
}

impl Engine {
    /// `Command::SetHeadingNumbers`: the styles of the document, whatever story
    /// is open.
    pub(crate) fn do_set_heading_numbers(
        &mut self,
        numbers: Option<bridge::HeadingNumbers>,
    ) -> Event {
        let numbers = match numbers.map(read).transpose() {
            Ok(numbers) => numbers,
            Err(why) => {
                return Event::error_kind(
                    bridge::ErrorKind::InvalidArgument,
                    format!("SetHeadingNumbers: {why}"),
                );
            }
        };
        let doc = self.undo.current().clone();
        let changed = doc
            .try_set_heading_numbers(numbers.as_ref())
            .map(|after| self.with_review(|review| after.settle_list_changes(&doc, review)));
        if !self.push_edit_if_changed(changed) {
            return self.selection_changed();
        }
        self.layout_cache.get_mut().clear();
        self.dirty.invalidate(full_page_rect(self.scale()));
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        let said = match numbers {
            Some(_) => "Headings numbered",
            None => "Heading numbers removed",
        };
        self.announce(AnnouncementPriority::Polite, said);
        self.selection_changed()
    }
}
