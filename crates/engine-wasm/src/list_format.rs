//! Issues #1221 / #1223 — the formats of a list on the wire: the command that
//! chooses one, and what the list menus show as chosen. What a choice does is
//! the model's (`engine::list_format`).

use bridge::ListScheme as Scheme;
use engine::numbering::NumFmt;
use engine::{ListFormat, ListMarker, ListScheme, PageNumFormat};

use super::*;

/// The most characters Word takes in the text of a level (`<w:lvlText>`).
const MAX_LEVEL_TEXT: usize = 31;
/// The most characters of a `w:format` pattern: four numbers in any format.
const MAX_PATTERN: usize = 64;

/// The two schemes tables: the wire's and the model's.
const SCHEMES: [(Scheme, ListScheme); 6] = [
    (Scheme::Letters, ListScheme::Letters),
    (Scheme::Brackets, ListScheme::Brackets),
    (Scheme::Outline, ListScheme::Outline),
    (Scheme::Roman, ListScheme::Roman),
    (Scheme::Arabic, ListScheme::Arabic),
    (Scheme::ArabicOutline, ListScheme::ArabicOutline),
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

fn number_format(token: &str, pattern: Option<String>) -> Result<NumFmt, String> {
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
        let (start, end) = ordered(range.start, range.end);
        let paths = self.formatted_paragraphs_in(&doc, &start, &end);
        let changed = doc
            .try_set_list_format(&paths, &format)
            .map(|after| self.with_review(|review| after.settle_list_changes(&doc, review)));
        let said = match format {
            ListFormat::Marker(ListMarker::Bullet { .. }) => "Bullet list",
            _ => "Numbered list",
        };
        self.commit_format(changed, said)
    }

    /// `Command::GetNumbering`.
    pub(crate) fn do_get_numbering(&self) -> Event {
        let caret = self.selection.as_ref().map(|s| s.caret.path.clone());
        let (marker, scheme) = self.with_selection_doc(|d| {
            let item =
                caret.and_then(|path| d.paragraph_at_path(&bridge_to_engine_path(path))?.list_item);
            let Some(item) = item else {
                return (None, None);
            };
            let level = |ilvl| d.numbering.level_for(item.num_id, ilvl);
            let scheme = ListScheme::of(level)
                .and_then(|shown| SCHEMES.iter().find(|(_, own)| *own == shown))
                .map(|(wire, _)| *wire);
            let marker = level(item.ilvl).and_then(ListMarker::of);
            (marker.map(on_the_wire), scheme)
        });
        Event::Numbering { marker, scheme }
    }
}
