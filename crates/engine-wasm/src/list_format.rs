//! Issues #1221 / #1223 — the formats of a list on the wire: the command that
//! chooses one, and what the list menus show as chosen. What a choice does is
//! the model's (`engine::list_format`).

use bridge::ListScheme as Scheme;
use engine::numbering::{ListSynthesisKind, NumFmt};
use engine::{ListFormat, ListMarker, ListReach, ListScheme, PageNumFormat};

use super::*;
use crate::format_commands::Span;

/// The most characters Word takes in the text of a level (`<w:lvlText>`).
pub(super) const MAX_LEVEL_TEXT: usize = 31;
/// The most characters of a `w:format` pattern: four numbers in any format.
const MAX_PATTERN: usize = 64;

/// The most formats of the document a menu shows.
const MAX_USED: usize = 30;

/// The two schemes tables: the wire's and the model's.
const SCHEMES: [(Scheme, ListScheme); 5] = [
    (Scheme::Outline, ListScheme::Outline),
    (Scheme::Brackets, ListScheme::Brackets),
    (Scheme::Signs, ListScheme::Signs),
    (Scheme::ArabicOutline, ListScheme::ArabicOutline),
    (Scheme::Arabic, ListScheme::Arabic),
];

/// `format` as the model takes it, or why it is none.
fn read(format: bridge::ListFormat) -> Result<ListFormat, String> {
    let fits = |text: &str| text.chars().count() <= MAX_LEVEL_TEXT;
    match format {
        bridge::ListFormat::Bullet { text } => {
            if text.trim().is_empty() || !fits(&text) {
                return Err(format!("a bullet has 1 to {MAX_LEVEL_TEXT} characters"));
            }
            Ok(ListFormat::Marker(ListMarker::Bullet { text }))
        }
        bridge::ListFormat::Number {
            format,
            pattern,
            before,
            after,
        } => {
            /* `%1` is one of them. */
            if !fits(&format!("{before}%1{after}")) {
                return Err(format!(
                    "a number and its text have at most {MAX_LEVEL_TEXT} characters"
                ));
            }
            let format = number_format(&format, pattern)?;
            let marker = ListMarker::Number {
                format,
                before,
                after,
            };
            if marker.quotes_a_level() {
                return Err("the text around a number has no `%1` of its own".into());
            }
            Ok(ListFormat::Marker(marker))
        }
        bridge::ListFormat::Levels { scheme } => {
            let known = SCHEMES.iter().find(|(wire, _)| *wire == scheme);
            let (_, scheme) = known.ok_or("an unknown scheme")?;
            Ok(ListFormat::Scheme(*scheme))
        }
    }
}

/// The number format an item's number or a note's mark is asked to have, or
/// why it is none.
pub(super) fn number_format(token: &str, pattern: Option<String>) -> Result<NumFmt, String> {
    match (token, pattern) {
        ("custom", Some(pattern))
            if !pattern.trim().is_empty() && pattern.chars().count() <= MAX_PATTERN =>
        {
            Ok(NumFmt::Custom(pattern))
        }
        ("custom", _) => Err(format!(
            "a custom number format has a pattern of 1 to {MAX_PATTERN} characters"
        )),
        (_, Some(_)) => Err(format!("`{token}` takes no pattern")),
        (_, None) => {
            let format = NumFmt::from_token(token);
            let known = PageNumFormat::ALL.iter().any(|f| f.token() == token);
            if !known || matches!(format, NumFmt::Bullet | NumFmt::None) {
                return Err(format!("no number format `{}`", shortened(token)));
            }
            Ok(format)
        }
    }
}

/// What a refusal repeats of an argument.
fn shortened(token: &str) -> String {
    token.chars().take(MAX_LEVEL_TEXT).collect()
}

fn on_the_wire(marker: ListMarker) -> bridge::ListFormat {
    match marker {
        ListMarker::Bullet { text } => bridge::ListFormat::Bullet { text },
        ListMarker::Number {
            format,
            before,
            after,
        } => bridge::ListFormat::Number {
            format: format.token().to_owned(),
            pattern: match format {
                NumFmt::Custom(pattern) => Some(pattern),
                _ => None,
            },
            before,
            after,
        },
    }
}

impl Engine {
    /// `Command::SetListFormat`.
    pub(crate) fn do_set_list_format(
        &mut self,
        range: BridgeLogicalRange,
        format: bridge::ListFormat,
    ) -> Event {
        let cmd = Command::SetListFormat {
            range: Some(range.clone()),
            format: format.clone(),
        };
        let format = match read(format) {
            Ok(format) => format,
            Err(why) => {
                return Event::error_kind(
                    bridge::ErrorKind::InvalidArgument,
                    format!("SetListFormat: {why}"),
                );
            }
        };
        let Some(doc) = self.format_doc() else {
            return self.story_vanished();
        };
        let span = ordered(range.start, range.end);
        self.give_list_format(&cmd, &doc, &span, &format)
    }

    /// Issue #1478 — what a list button does below the first level of a list
    /// ([`DocumentTree::list_button_changes_list`]); `None` where it makes a list.
    pub(crate) fn list_button_below(
        &mut self,
        span: &Span,
        kind: ListSynthesisKind,
    ) -> Option<Event> {
        let doc = self.format_doc()?;
        let (start, end) = span;
        let paths = self.formatted_paragraphs_in(&doc, start, end);
        if !doc.list_button_changes_list(&paths, kind) {
            return None;
        }
        if doc.shows_list(&self.format_targets_in(&doc, start, end), kind) {
            return Some(self.selection_changed());
        }
        let cmd = Command::ToggleList {
            range: Some(BridgeLogicalRange {
                start: start.clone(),
                end: end.clone(),
            }),
            kind: match kind {
                ListSynthesisKind::Bullet => bridge::ListKind::Bullet,
                ListSynthesisKind::Number => bridge::ListKind::Number,
            },
        };
        let format = ListFormat::Marker(doc.button_marker(&paths, kind));
        Some(self.give_list_format(&cmd, &doc, span, &format))
    }

    /// The paragraphs of `span` in `format`: of a list with a bare caret in it
    /// all items, else the selected ones. One undo step, or none.
    fn give_list_format(
        &mut self,
        cmd: &Command,
        doc: &DocumentTree,
        (start, end): &Span,
        format: &ListFormat,
    ) -> Event {
        let reach = if start == end {
            ListReach::List
        } else {
            ListReach::Items
        };
        let paths = self.formatted_paragraphs_in(doc, start, end);
        let changed = doc.try_set_list_format(&paths, format, reach);
        let restyled = changed.as_ref();
        if let Some(refused) = restyled.and_then(|after| self.refuse_restyled(cmd, doc, after)) {
            return refused;
        }
        let changed =
            changed.map(|after| self.with_review(|review| after.settle_list_changes(doc, review)));
        let said = match format {
            ListFormat::Marker(ListMarker::Bullet { .. })
            | ListFormat::Scheme(ListScheme::Signs) => "Bullet list",
            _ => "Numbered list",
        };
        self.commit_format(changed, said)
    }

    /// `Command::GetNumbering`.
    pub(crate) fn do_get_numbering(&self) -> Event {
        let caret = self.selection.as_ref().map(|s| s.caret.path.clone());
        let (marker, scheme, number) = self.with_selection_doc(|d| {
            let path = caret.map(bridge_to_engine_path);
            let item = path
                .as_ref()
                .and_then(|p| d.paragraph_at_path(p)?.list_item);
            let Some(item) = item else {
                return (None, None, None);
            };
            let level = |ilvl| d.numbering.level_for(item.num_id, ilvl);
            let scheme = ListScheme::of(level)
                .and_then(|shown| SCHEMES.iter().find(|(_, own)| *own == shown))
                .map(|(wire, _)| *wire);
            let marker = level(item.ilvl).and_then(ListMarker::of);
            let number = path.and_then(|p| d.item_number(&p));
            (marker.map(on_the_wire), scheme, number)
        });
        let doc = self.undo.current();
        let used = doc.list_markers_in_use(MAX_USED);
        Event::Numbering {
            marker,
            scheme,
            number,
            headings: heading_numbers::on_the_wire(doc.heading_numbering()),
            used: used
                .into_iter()
                .map(|own| bridge::ListFormatInUse {
                    format: on_the_wire(own.marker),
                    first: own.first,
                })
                .collect(),
        }
    }
}
