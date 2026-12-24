//! Issue #1038 — line breaks, tabs and spaces, into HTML and out of it.
//!
//! HTML has an element for a line break and no character; it shows a run of
//! white space as one space, and nothing of it at the edge of a line. So the
//! characters of a paragraph's text that HTML would lose are spelled
//! ([`push_text`], the clipboard's and the exported file's ONE text writer) the
//! way Word spells them:
//!
//! - a line break is a `<br>`, one that clears the objects beside its line a
//!   `<br clear="all">`, a page or column break one with Word's declaration;
//! - a tab is `mso-tab-count` around the tab itself (`white-space: pre` shows
//!   it everywhere else);
//! - a space HTML would drop is `mso-spacerun` around a no-break one.
//!
//! [`LineText`] reads them back, and any other program's markup by the rules
//! of CSS (`white-space`): what a browser would not show of the white space is
//! not in the document.

use crate::clearing_break::BreakClear;
use crate::html_css::declarations;
use crate::text_input::{COLUMN_BREAK, PAGE_BREAK};

/// Shift+Enter.
pub(crate) const LINE_BREAK: char = '\u{2028}';
/// U+00A0 NO-BREAK SPACE: `&nbsp;` (issue #599). It is content: nothing here
/// collapses it, and layout breaks no line at it.
pub(crate) const NBSP: char = '\u{00A0}';

/// The most tabs one `mso-tab-count` stands for.
const MAX_TABS: usize = 64;

/// Whether `c` ends a line of its paragraph.
fn ends_line(c: char) -> bool {
    matches!(c, LINE_BREAK | '\r' | '\n' | PAGE_BREAK | COLUMN_BREAK)
}

/// `c` as plain text says it: a line break of any kind but a page break is a
/// new line (a text file carries U+000C itself).
pub(crate) fn plain_char(c: char) -> char {
    match c {
        LINE_BREAK | '\r' | COLUMN_BREAK => '\n',
        other => other,
    }
}

/// Write `text[lo..hi]` as the text of an HTML element. `text` is the whole
/// paragraph: what stands around the piece decides which of its spaces HTML
/// would drop.
pub fn push_text(text: &str, lo: usize, hi: usize, out: &mut String) {
    push_text_clearing(text, (lo, hi), &[], out);
}

/// [`push_text`] of a paragraph with the line breaks `clears`, in order, that
/// clear one side of the page or both (issue #1352).
pub(crate) fn push_text_clearing(
    text: &str,
    (lo, hi): (usize, usize),
    clears: &[(u32, BreakClear)],
    out: &mut String,
) {
    let Some(piece) = text.get(lo..hi) else {
        return;
    };
    let special = |c: char| matches!(c, ' ' | '\t' | '&' | '<' | '>') || ends_line(c);
    let mut done = 0;
    while let Some(at) = piece[done..].find(special).map(|rel| done + rel) {
        out.push_str(&piece[done..at]);
        let rest = &piece[at..];
        let Some(c) = rest.chars().next() else { break };
        let run = rest.len() - rest.trim_start_matches(c).len();
        let before = text[..lo + at].chars().next_back();
        done = at + run;
        let after = text[lo + done..].chars().next();
        match c {
            ' ' => push_spaces(run, before, after, out),
            '\t' => {
                out.push_str(&format!(
                    "<span style=\"mso-tab-count:{run};white-space:pre\">"
                ));
                out.push_str(&rest[..run]);
                out.push_str("</span>");
            }
            _ => {
                let one = match c {
                    '&' => "&amp;",
                    '<' => "&lt;",
                    '>' => "&gt;",
                    PAGE_BREAK => {
                        "<br clear=\"all\" style=\"mso-special-character:line-break;\
                         page-break-before:always\">"
                    }
                    COLUMN_BREAK => {
                        "<br clear=\"all\" style=\"mso-column-break-before:always;\
                         break-before:column\">"
                    }
                    _ => "<br>",
                };
                for i in 0..run / c.len_utf8() {
                    let here = (lo + at + i * c.len_utf8()) as u32;
                    match clears.binary_search_by_key(&here, |(at, _)| *at) {
                        Ok(i) if c == LINE_BREAK => {
                            let side = clears[i].1.word();
                            out.push_str(&format!(
                                "<br clear=\"{side}\" \
                                 style=\"mso-special-character:line-break\">"
                            ));
                        }
                        _ => out.push_str(one),
                    }
                }
                /* The last `<br>` of an element ends its last line and
                starts none. */
                if one == "<br>" && after.is_none() {
                    out.push_str(one);
                }
            }
        }
    }
    out.push_str(&piece[done..]);
}

/// `run` spaces in a row, `before` and `after` them.
fn push_spaces(run: usize, before: Option<char>, after: Option<char>, out: &mut String) {
    let edge = |c: Option<char>| c.is_none_or(ends_line);
    /* One plain space next to the word that follows, so a line may break
    there; HTML shows it unless a line starts with it. */
    let plain = !edge(after) && after != Some(' ') && (run > 1 || !edge(before));
    let kept = run - usize::from(plain);
    if kept > 0 {
        out.push_str("<span style=\"mso-spacerun:yes\">");
        out.extend(std::iter::repeat_n(NBSP, kept));
        out.push_str("</span>");
    }
    if plain {
        out.push(' ');
    }
}

/// What the white space of the markup is worth (CSS `white-space`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum WhiteSpace {
    /// A run of it is one space.
    #[default]
    Collapse,
    /// `pre`, `pre-wrap`, `break-spaces`: as it stands.
    Keep,
    /// `pre-line`: the line ends as they stand, the rest as in `Collapse`.
    KeepLines,
    /// Word's `mso-spacerun`: every character of it is an ordinary space.
    Spaces,
}

/// What the declarations of an element say about its white space.
pub(crate) fn declared_white_space(css: &str) -> Option<WhiteSpace> {
    declarations(css)
        .filter_map(|(name, v)| {
            let is = |names: &[&str]| names.iter().any(|n| v.eq_ignore_ascii_case(n));
            match name.as_ref() {
                "white-space" | "white-space-collapse" => {
                    if is(&["pre", "pre-wrap", "break-spaces", "preserve"]) {
                        Some(WhiteSpace::Keep)
                    } else if is(&["pre-line", "preserve-breaks"]) {
                        Some(WhiteSpace::KeepLines)
                    } else {
                        is(&["normal", "nowrap", "collapse", "initial"])
                            .then_some(WhiteSpace::Collapse)
                    }
                }
                "mso-spacerun" => is(&["yes"]).then_some(WhiteSpace::Spaces),
                _ => None,
            }
        })
        .last()
}

/// The tabs an element stands for (`mso-tab-count: 2`), whatever Word put
/// into it for the programs that do not know it.
pub(crate) fn declared_tabs(css: &str) -> Option<usize> {
    let count = crate::html_css::value_of(css, "mso-tab-count")?;
    let digits = count.split_ascii_whitespace().next()?;
    Some(digits.parse::<usize>().ok()?.clamp(1, MAX_TABS))
}

/// What a `<br>` is, by its declarations; `None` when it is not part of the
/// text (the break between two sections that share a page).
pub(crate) fn break_char(css: &str) -> Option<char> {
    let (mut page, mut column, mut section) = (false, false, false);
    for (name, v) in declarations(css) {
        let is = |word: &str| v.eq_ignore_ascii_case(word);
        match name.as_ref() {
            "page-break-before" => page = is("always"),
            "break-before" => {
                page |= is("page") || is("always");
                column |= is("column");
            }
            "mso-column-break-before" => column = is("always"),
            "mso-break-type" => section = is("section-break"),
            _ => {}
        }
    }
    match (page, column) {
        (true, _) => Some(PAGE_BREAK),
        (_, true) => Some(COLUMN_BREAK),
        _ if section => None,
        _ => Some(LINE_BREAK),
    }
}

/// What the text of a paragraph under construction ends with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tail {
    /// Nothing yet, or a break: white space is dropped.
    #[default]
    Start,
    /// A space more white space collapses into.
    Space,
    Ink,
}

/// The white space of one paragraph as it is read, piece by piece: CSS Text
/// 3, 4.1.1 and 4.1.2, over the boundaries of the inline elements. The text
/// itself is the caller's: a piece can take back the space the one before it
/// ended with, so each writer says where what it wrote begins.
#[derive(Debug, Default)]
pub(crate) struct LineText {
    tail: Tail,
    /// There is a paragraph here, not only the white space between two.
    content: bool,
    /// What was copied begins in this paragraph: a space in front of its
    /// first word is a part of it.
    pub(crate) starts_copy: bool,
    /// White space came before anything else: does a line of the source end
    /// in it?
    lead: Option<bool>,
    /// The same of the space the text ends with.
    trail_wrapped: bool,
    /// The text ends with a line break.
    open_break: bool,
}

/// How a finished paragraph's text ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ending {
    /// With a space on the same line of the source, which no page shows: it
    /// is a part of the text only where the copy ends with it.
    Space,
    Ink,
}

impl LineText {
    /// Go on with `raw` (character references decoded).
    pub(crate) fn read(&mut self, raw: &str, white: WhiteSpace, text: &mut String) -> usize {
        let mut start = text.len();
        let mut chars = raw.chars().peekable();
        while let Some(c) = chars.next() {
            let line_end = matches!(c, '\n' | '\r');
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            let space = c.is_ascii_whitespace();
            match white {
                WhiteSpace::Spaces if space || c == NBSP => {
                    self.ink(text);
                    text.push(' ');
                }
                WhiteSpace::Keep | WhiteSpace::KeepLines if line_end => {
                    let content = self.content;
                    start = start.min(self.line_break(LINE_BREAK, text));
                    self.content = content;
                }
                WhiteSpace::Keep if space => {
                    text.push(c);
                    self.tail = Tail::Ink;
                    self.open_break = false;
                    /* Indentation between two tags is no paragraph. */
                    self.content |= self.lead != Some(true);
                }
                _ if space => self.collapse(line_end, text),
                _ => {
                    self.ink(text);
                    text.push(c);
                }
            }
        }
        start
    }

    /// Something that is no white space comes next.
    pub(crate) fn ink(&mut self, text: &mut String) {
        if self.starts_copy && !self.content && self.lead == Some(false) {
            text.push(' ');
        }
        self.tail = Tail::Ink;
        self.open_break = false;
        self.content = true;
    }

    fn collapse(&mut self, line_end: bool, text: &mut String) {
        match self.tail {
            Tail::Start => *self.lead.get_or_insert(false) |= line_end,
            Tail::Space => self.trail_wrapped |= line_end,
            Tail::Ink => {
                text.push(' ');
                self.tail = Tail::Space;
                self.trail_wrapped = line_end;
            }
        }
    }

    /// A `<br>` of `kind` ([`break_char`]).
    pub(crate) fn line_break(&mut self, kind: char, text: &mut String) -> usize {
        /* The line ended there, and the space it hung on with it. */
        if self.tail == Tail::Space {
            text.pop();
        }
        let start = text.len();
        text.push(kind);
        self.tail = Tail::Start;
        self.content = true;
        self.lead.get_or_insert(true);
        self.open_break = kind == LINE_BREAK;
        start
    }

    /// Whether nothing of a paragraph has come yet.
    pub(crate) fn is_blank(&self) -> bool {
        !self.content
    }

    /// The markup says that there is a paragraph here, and no text for it.
    pub(crate) fn blank(&mut self) {
        self.content = true;
    }

    /// The paragraph is over; `None`: there was none. Its text loses what
    /// only its last line had: the break that ended it, or a space.
    pub(crate) fn finish(&mut self, text: &mut String) -> Option<Ending> {
        let line = std::mem::take(self);
        if !line.content {
            text.clear();
            return None;
        }
        let hanging = line.tail == Tail::Space;
        if hanging || line.open_break {
            text.pop();
        }
        Some(if hanging && !line.trail_wrapped {
            Ending::Space
        } else {
            Ending::Ink
        })
    }
}

#[cfg(test)]
#[path = "html_text_tests.rs"]
mod tests;
