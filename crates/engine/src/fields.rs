//! Field state machine — issue #77 (field authoring v2).
//!
//! A complex field is a *sentinel triple* in the run stream (OOXML
//! `<w:fldChar>` begin / separate / end) whose instruction text lives
//! between `begin` and `separate` and whose cached **result** lives
//! between `separate` and `end`. The engine models that as
//! [`Field`] — an overlay over the result's byte range in
//! [`Paragraph::text`] plus the verbatim instruction string.
//!
//! This module is the single home for everything that *interprets* a
//! field, so the TOC epic (#81) can build on it without re-deriving
//! the plumbing:
//!
//! 1. **Instruction parsing** — [`FieldInstruction::parse`] tokenizes
//!    the code (`PAGE \* MERGEFORMAT`, `DATE \@ "d MMMM yyyy"`,
//!    `TOC \o "1-3" \h`) into keyword + positional args + `\x` switches,
//!    quote-aware. [`Field::typed`] dispatches the keyword into a
//!    [`TypedField`].
//! 2. **Environment-driven evaluation** — [`Field::evaluate_in`] turns
//!    a field + a [`FieldEnv`] (page context, render date/clock,
//!    document name, author) into the live result string, or `None`
//!    when the environment cannot resolve it (the cached result then
//!    stands). Page-dependent kinds resolve inside the paginator (which
//!    fills the page context); everything else resolves anywhere.
//! 3. **Field-code view** — [`Field::code_text`] renders the
//!    `{ INSTRUCTION }` form Alt+F9 displays; [`Paragraph::with_field_codes`]
//!    derives a display paragraph, and the two `*_offset_*` helpers map
//!    caret offsets between the derived (code) text and the source
//!    (result) text so navigation stays exact across the toggle.
//! 4. **Atomic ranges** — a field is one caret step: the snapping
//!    helpers on [`Paragraph`] push any offset strictly inside a result
//!    out to its boundary and widen ranges to whole fields.
//! 5. **Update pass** — [`DocumentTree::restamp_fields`] is the
//!    positional model-level update: every field site (body, header
//!    part, footer part) is visited in document order and its result
//!    replaced between the sentinels when the resolver returns a new
//!    value. F9 and the save-time restamp both run through it; a TOC
//!    update is the same pass with a resolver that regenerates the
//!    entry text.

use std::borrow::Cow;
use std::sync::Arc;

use crate::Vector;
use crate::captions::{NumberLook, sequence_name};
use crate::content_control::Head;
use crate::date_language::MonthForm;
use crate::file_record::WallClock;
use crate::nesting::for_each_paragraph_nested;
use crate::style_ref::StyleRef;
use crate::tc_fields::CONTENTS_LIST;
use crate::tracked_fields::NewResult;
use crate::{
    Block, BlockPath, DateCalendar, DateLanguage, DocumentTree, Field, InlineKind, InlineObject,
    LogicalPos, Paragraph, PathStep, StoryRef, TextEdit,
};

/* ================================================================
1. Instruction parsing
================================================================ */

/// One `\x` switch of a field instruction. `name` is the switch
/// character(s) as written (`*`, `@`, `#`, `o`, `h`, `p`, …); `arg` is
/// the token that follows it when that token is not itself a switch
/// (quotes stripped).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldSwitch {
    pub name: String,
    pub arg: Option<String>,
}

/// A tokenized field instruction.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FieldInstruction {
    /// Leading keyword, upper-cased (`PAGE`, `DATE`, `TOC`, …). A
    /// formula field (`= SUM(ABOVE)`) reports `=`.
    pub keyword: String,
    /// Positional (non-switch) arguments after the keyword, quotes
    /// stripped — `REF bookmark`, `MERGEFIELD Name`.
    pub args: Vec<String>,
    /// Switches in source order.
    pub switches: Vec<FieldSwitch>,
}

impl FieldInstruction {
    /// Tokenize `text`. Whitespace separates tokens; a double-quoted
    /// run is one token with the quotes stripped; a token starting
    /// with `\` opens a switch that absorbs the following token as its
    /// argument unless that token is itself a switch. A leading `=`
    /// glued to the first token (`=SUM(ABOVE)`) yields keyword `=`.
    pub fn parse(text: &str) -> Self {
        let tokens = tokenize(text);
        let mut out = FieldInstruction::default();
        let mut iter = tokens.into_iter().peekable();
        match iter.next() {
            Some(Token::Word(w)) if w.starts_with('=') => {
                out.keyword = "=".to_string();
                let rest = w[1..].to_string();
                if !rest.is_empty() {
                    out.args.push(rest);
                }
            }
            Some(Token::Word(w)) => out.keyword = w.to_ascii_uppercase(),
            Some(Token::Switch(s)) => {
                /* Instruction that starts with a switch — no keyword.
                Keep the switch so the code view round-trips it. */
                out.switches.push(FieldSwitch { name: s, arg: None });
            }
            None => {}
        }
        while let Some(tok) = iter.next() {
            match tok {
                Token::Word(w) => out.args.push(w),
                Token::Switch(name) => {
                    /* Issue #697 — a switch that takes no argument never
                    absorbs the next word (`FILENAME \p foo`, `TOC \h
                    Heading`); an optional one only a word it can read. */
                    let takes = match switch_argument(&out.keyword, &name) {
                        SwitchArgument::None => false,
                        SwitchArgument::LevelRange => matches!(
                            iter.peek(),
                            Some(Token::Word(w)) if parse_level_range(Some(w)).is_some()
                        ),
                        SwitchArgument::Required => true,
                    };
                    let arg = match iter.peek() {
                        Some(Token::Word(_)) if takes => match iter.next() {
                            Some(Token::Word(w)) => Some(w),
                            _ => None,
                        },
                        _ => None,
                    };
                    out.switches.push(FieldSwitch { name, arg });
                }
            }
        }
        out
    }

    /// First switch named `name` (`"*"`, `"@"`, `"o"`, …).
    pub fn switch(&self, name: &str) -> Option<&FieldSwitch> {
        self.switches.iter().find(|s| s.name == name)
    }

    pub fn has_switch(&self, name: &str) -> bool {
        self.switch(name).is_some()
    }

    /// Argument of the first switch named `name`, if present.
    pub fn switch_arg(&self, name: &str) -> Option<&str> {
        self.switch(name).and_then(|s| s.arg.as_deref())
    }
}

enum Token {
    Word(String),
    Switch(String),
}

/// What a switch takes after it (issue #697).
enum SwitchArgument {
    /// A flag: the next word is a positional argument.
    None,
    /// An optional level range (`TOC \o "1-3"`, `TOC \n 2-3`): the next
    /// word is taken only when it reads as one.
    LevelRange,
    /// The next word, whatever it is (the general `\*` / `\#` / `\@`
    /// switches, every switch of a kind not listed below).
    Required,
}

/// Issue #697 — the argument rule of switch `name` of field `keyword`
/// (ECMA-376 §17.16.5: the field-specific switches). Unlisted kinds and
/// switches keep the pre-#697 rule — absorb the next word — so the
/// instruction still round-trips verbatim either way (only `args` /
/// `switch_arg` read the split).
fn switch_argument(keyword: &str, name: &str) -> SwitchArgument {
    let flag = match keyword {
        "TOC" => {
            if matches!(name, "o" | "n") {
                return SwitchArgument::LevelRange;
            }
            matches!(name, "h" | "u" | "w" | "x" | "z")
        }
        "FILENAME" => name == "p",
        "PAGEREF" | "NOTEREF" => matches!(name, "f" | "h" | "p"),
        "REF" => matches!(name, "f" | "h" | "n" | "p" | "r" | "t" | "w"),
        "HYPERLINK" => matches!(name, "m" | "n"),
        "DATE" | "TIME" => matches!(name, "h" | "l" | "s" | "u"),
        "SEQ" => matches!(name, "c" | "h" | "n"),
        "STYLEREF" => matches!(name, "l" | "n" | "p" | "r" | "s" | "t" | "w"),
        "TC" => name == "n",
        _ => false,
    };
    if flag {
        SwitchArgument::None
    } else {
        SwitchArgument::Required
    }
}

fn tokenize(text: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        if c == '"' {
            /* A quoted argument. Issue #697 — `\\` and `\"` inside it are
            escapes (Word: `HYPERLINK "C:\\dir\\f.docx"` names `C:\dir\f.docx`);
            any other backslash is literal. An unterminated quote runs to
            the end of the instruction (as Word reads it). */
            chars.next();
            let mut s = String::new();
            while let Some(ch) = chars.next() {
                match ch {
                    '"' => break,
                    '\\' if matches!(chars.peek(), Some('\\' | '"')) => {
                        s.extend(chars.next());
                    }
                    _ => s.push(ch),
                }
            }
            out.push(Token::Word(s));
            continue;
        }
        if c == '\\' {
            chars.next();
            let mut name = String::new();
            while let Some(&ch) = chars.peek() {
                if ch.is_whitespace() || ch == '"' {
                    break;
                }
                name.push(ch);
                chars.next();
            }
            out.push(Token::Switch(name));
            continue;
        }
        let mut w = String::new();
        while let Some(&ch) = chars.peek() {
            if ch.is_whitespace() || ch == '"' {
                break;
            }
            w.push(ch);
            chars.next();
        }
        out.push(Token::Word(w));
    }
    out
}

/// Typed dispatch of the instruction keyword. Kinds the engine does not
/// operate on (REF, TOC, formulas, …) map to [`TypedField::Other`] with
/// the keyword preserved so the code view and the writer round-trip
/// them verbatim; #81 adds `Toc` here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypedField {
    /// Issue #1123 — `look`: how its switches want the number written.
    Page {
        look: NumberLook,
    },
    NumPages {
        look: NumberLook,
    },
    /// Issue #1317 — the number of the section, from 1, and its pages.
    Section {
        look: NumberLook,
    },
    SectionPages {
        look: NumberLook,
    },
    /// Issue #1317 — `STYLEREF`: a chapter's title or number.
    StyleRef {
        code: StyleRef,
    },
    Date {
        /// Issue #1068 — the clock's, or one the file says of itself.
        of: DateOf,
        picture: Option<String>,
        /// Issue #827 — the calendar its switch asks for.
        calendar: DateCalendar,
    },
    Time {
        picture: Option<String>,
    },
    FileName {
        with_path: bool,
    },
    Author,
    /// Issue #81 — `TOC`: a multi-paragraph field whose result is
    /// regenerated from the document's headings (see `crate::toc`).
    Toc {
        switches: TocSwitches,
    },
    Other {
        keyword: String,
    },
}

/// Issue #866 — the captions a table of figures lists: `\c "Figure"`, or
/// `\a "Figure"`, which leaves the label and the number out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocCaptions {
    /// The label, or the name of its `SEQ` fields.
    pub label: String,
    pub with_number: bool,
}

/// Issue #148 — the `TC` fields a table of contents lists: those of one
/// list (`\f`), of some levels (`\l`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocMarked {
    pub list: String,
    pub levels: (u8, u8),
}

/// Issue #81 — the `TOC` switches the engine honours. The chapter number in
/// front of a page number (`\s`, `\d`) is not one of them; it stays in the
/// instruction as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocSwitches {
    /// `\o "a-b"` — the built-in heading styles of these levels, 1-based
    /// inclusive. `None` when `\o` is absent.
    pub outline_levels: Option<(u8, u8)>,
    /// `\h` — entries are internal hyperlinks to `_Toc*` bookmarks.
    pub hyperlinks: bool,
    /// `\z` — hide tab leaders and page numbers in Web layout. Carried
    /// verbatim; print layout (the only view) ignores it.
    pub hide_in_web: bool,
    /// `\u` — also collect paragraphs by their outline level, their own or
    /// their style's.
    pub use_outline_levels: bool,
    /// `\n "a-b"` — omit page numbers for these levels (1-based). A
    /// bare `\n` omits them for every level.
    pub no_page_numbers: Option<(u8, u8)>,
    /// `\t "Style,level,Style,level"` — custom styles mapped to levels.
    pub custom_styles: Vec<(String, u8)>,
    /// `\c` / `\a`: a table of figures. It lists these captions, no
    /// headings.
    pub captions: Option<TocCaptions>,
    /// `\f` / `\l` — entries marked in the text.
    pub marked: Option<TocMarked>,
    /// `\b Name` — only what this bookmark covers is listed.
    pub bookmark: Option<String>,
    /// `\p "x"` — stands between an entry and its page number instead of
    /// the tab.
    pub separator: Option<String>,
    /// `\s Name` — the number this sequence has at an entry stands in front
    /// of its page number: a chapter's, "2-14" (issue #1147).
    pub sequence: Option<String>,
    /// `\d "x"` — between those two; a hyphen without it.
    pub sequence_separator: Option<String>,
    /// `\w` / `\x` — tabs, and line breaks, stay in the entries.
    pub keep_tabs: bool,
    pub keep_breaks: bool,
}

impl Default for TocSwitches {
    /// Word's Insert › Table of Contents default: `TOC \o "1-3" \h \z \u`.
    fn default() -> Self {
        Self {
            outline_levels: Some((1, 3)),
            hyperlinks: true,
            hide_in_web: true,
            use_outline_levels: true,
            no_page_numbers: None,
            custom_styles: Vec::new(),
            captions: None,
            marked: None,
            bookmark: None,
            separator: None,
            sequence: None,
            sequence_separator: None,
            keep_tabs: false,
            keep_breaks: false,
        }
    }
}

/// The longest text `\p` and `\d` put in front of a page number, in characters.
const MAX_TOC_SEPARATOR_CHARS: usize = 5;

fn parse_level_range(arg: Option<&str>) -> Option<(u8, u8)> {
    let a = arg?.trim();
    let (lo, hi) = match a.split_once('-') {
        Some((l, h)) => (l.trim().parse::<u8>().ok()?, h.trim().parse::<u8>().ok()?),
        None => {
            let v = a.parse::<u8>().ok()?;
            (v, v)
        }
    };
    let (lo, hi) = (lo.clamp(1, 9), hi.clamp(1, 9));
    Some((lo.min(hi), lo.max(hi)))
}

impl TocSwitches {
    /// Word's Insert › Table of Figures: `TOC \h \z \c "Figure"`.
    pub fn figures(captions: TocCaptions) -> Self {
        Self {
            outline_levels: None,
            use_outline_levels: false,
            captions: Some(captions),
            ..Self::default()
        }
    }

    /// Read the TOC switches off a parsed instruction.
    pub fn from_instruction(ins: &FieldInstruction) -> Self {
        let outline_levels = if ins.has_switch("o") {
            Some(parse_level_range(ins.switch_arg("o")).unwrap_or((1, 9)))
        } else {
            None
        };
        let no_page_numbers = if ins.has_switch("n") {
            Some(parse_level_range(ins.switch_arg("n")).unwrap_or((1, 9)))
        } else {
            None
        };
        let mut custom_styles = Vec::new();
        if let Some(arg) = ins.switch_arg("t") {
            /* `Style,level` pairs with the list separator of whoever wrote
            it: where that is `;`, a comma belongs to a style's name. */
            let separator = if arg.contains(';') { ';' } else { ',' };
            let parts: Vec<&str> = arg.split(separator).map(str::trim).collect();
            for pair in parts.chunks(2) {
                let Some(name) = pair.first() else {
                    continue;
                };
                if name.is_empty() {
                    continue;
                }
                let lvl = pair.get(1).and_then(|l| l.parse::<u8>().ok()).unwrap_or(1);
                custom_styles.push((name.to_string(), lvl.clamp(1, 9)));
            }
        }
        let captions = |switch: &str| {
            ins.switch_arg(switch).map(|label| TocCaptions {
                label: label.to_owned(),
                with_number: switch == "c",
            })
        };
        let separator = |switch: &str| {
            let sign = ins.switch_arg(switch)?.chars();
            Some(sign.take(MAX_TOC_SEPARATOR_CHARS).collect())
        };
        let marked = (ins.has_switch("f") || ins.has_switch("l")).then(|| TocMarked {
            list: ins.switch_arg("f").unwrap_or(CONTENTS_LIST).to_owned(),
            levels: parse_level_range(ins.switch_arg("l")).unwrap_or((1, 9)),
        });
        Self {
            captions: captions("c").or_else(|| captions("a")),
            outline_levels,
            hyperlinks: ins.has_switch("h"),
            hide_in_web: ins.has_switch("z"),
            use_outline_levels: ins.has_switch("u"),
            no_page_numbers,
            custom_styles,
            marked,
            bookmark: ins.switch_arg("b").map(str::to_owned),
            separator: separator("p"),
            sequence: ins.switch_arg("s").map(str::to_owned),
            sequence_separator: separator("d"),
            keep_tabs: ins.has_switch("w"),
            keep_breaks: ins.has_switch("x"),
        }
    }

    /// Render back to a Word-style instruction (`TOC \o "1-3" \h \z \u`).
    pub fn to_instruction(&self) -> String {
        let mut out = String::from("TOC");
        if let Some((a, b)) = self.outline_levels {
            out.push_str(&format!(" \\o \"{a}-{b}\""));
        }
        if self.hyperlinks {
            out.push_str(" \\h");
        }
        if self.hide_in_web {
            out.push_str(" \\z");
        }
        if let Some(c) = &self.captions {
            let switch = if c.with_number { 'c' } else { 'a' };
            let name = sequence_name(&c.label);
            out.push_str(&format!(" \\{switch} \"{name}\""));
        }
        if let Some((a, b)) = self.no_page_numbers {
            out.push_str(&format!(" \\n \"{a}-{b}\""));
        }
        if !self.custom_styles.is_empty() {
            let joined: Vec<String> = self
                .custom_styles
                .iter()
                .map(|(n, l)| format!("{n},{l}"))
                .collect();
            out.push_str(&format!(" \\t \"{}\"", joined.join(",")));
        }
        if let Some(m) = &self.marked {
            out.push_str(&format!(" \\f {}", m.list));
            if m.levels != (1, 9) {
                out.push_str(&format!(" \\l \"{}-{}\"", m.levels.0, m.levels.1));
            }
        }
        if let Some(name) = &self.bookmark {
            out.push_str(&format!(" \\b {name}"));
        }
        if let Some(separator) = &self.separator {
            out.push_str(&format!(" \\p \"{separator}\""));
        }
        if let Some(name) = &self.sequence {
            out.push_str(&format!(" \\s {}", sequence_name(name)));
        }
        if let Some(sign) = &self.sequence_separator {
            out.push_str(&format!(" \\d \"{sign}\""));
        }
        for (on, switch) in [(self.keep_tabs, 'w'), (self.keep_breaks, 'x')] {
            if on {
                out.push_str(&format!(" \\{switch}"));
            }
        }
        if self.use_outline_levels {
            out.push_str(" \\u");
        }
        out
    }

    /// `true` when entries at 1-based `level` carry a page number.
    pub fn shows_page_number(&self, level: u8) -> bool {
        !matches!(self.no_page_numbers, Some((a, b)) if level >= a && level <= b)
    }
}

impl Field {
    /// Parse the instruction (see [`FieldInstruction::parse`]).
    pub fn instruction_parsed(&self) -> FieldInstruction {
        FieldInstruction::parse(&self.instruction)
    }

    /// Dispatch the keyword into a [`TypedField`].
    pub fn typed(&self) -> TypedField {
        let ins = self.instruction_parsed();
        match ins.keyword.as_str() {
            "PAGE" | "NUMPAGES" | "SECTION" | "SECTIONPAGES" => match NumberLook::of(&ins) {
                Some(look) => match ins.keyword.as_str() {
                    "PAGE" => TypedField::Page { look },
                    "NUMPAGES" => TypedField::NumPages { look },
                    "SECTION" => TypedField::Section { look },
                    _ => TypedField::SectionPages { look },
                },
                /* In a way we do not have: the cached result stands. */
                None => TypedField::Other {
                    keyword: ins.keyword,
                },
            },
            "STYLEREF" => match StyleRef::of(&ins) {
                Some(code) => TypedField::StyleRef { code },
                None => TypedField::Other {
                    keyword: ins.keyword,
                },
            },
            /* Issue #827 — a calendar switch belongs to DATE, one of them
            to one field. What another combination shows is not known: the
            cached result stands, as for any unknown kind. */
            "DATE" | "TIME" | "CREATEDATE" | "SAVEDATE" | "PRINTDATE"
                if DateCalendar::BY_SWITCH
                    .iter()
                    .filter(|(s, _)| ins.has_switch(s))
                    .count()
                    > usize::from(ins.keyword != "TIME") =>
            {
                TypedField::Other {
                    keyword: ins.keyword,
                }
            }
            "DATE" | "CREATEDATE" | "SAVEDATE" | "PRINTDATE" => TypedField::Date {
                of: match ins.keyword.as_str() {
                    "CREATEDATE" => DateOf::Created,
                    "SAVEDATE" => DateOf::Saved,
                    "PRINTDATE" => DateOf::Printed,
                    _ => DateOf::Now,
                },
                picture: ins.switch_arg("@").map(str::to_string),
                calendar: DateCalendar::BY_SWITCH
                    .iter()
                    .find(|(s, _)| ins.has_switch(s))
                    .map_or(DateCalendar::Gregorian, |(_, c)| *c),
            },
            "TIME" => TypedField::Time {
                picture: ins.switch_arg("@").map(str::to_string),
            },
            "FILENAME" => TypedField::FileName {
                with_path: ins.has_switch("p"),
            },
            "AUTHOR" => TypedField::Author,
            "TOC" => TypedField::Toc {
                switches: TocSwitches::from_instruction(&ins),
            },
            other => TypedField::Other {
                keyword: other.to_string(),
            },
        }
    }

    /// Issue #697 — the field code `SetFieldInstruction` stores for this
    /// field: trimmed, Word's code-view spelling `{ CODE }` (what Alt+F9
    /// shows) unwrapped to `CODE`, and refused when the field's STRUCTURE
    /// cannot serve the new kind: a TOC's result is several paragraphs
    /// (a Head / Tail pair — Insert ▸ Table of Contents creates one), so a
    /// paragraph-local field cannot become one (it would never generate
    /// and F9 would call it current), and a TOC's Head cannot become
    /// another kind (its Head / Tail pair would be orphaned: no pass
    /// updates it).
    pub fn normalized_code(&self, instruction: &str) -> Result<String, FieldCodeRefusal> {
        let code = unwrap_code_view_braces(instruction.trim()).trim();
        if code.is_empty() {
            return Err(FieldCodeRefusal::Empty);
        }
        let new_is_toc = FieldInstruction::parse(code).keyword == "TOC";
        match self.span {
            None if new_is_toc => Err(FieldCodeRefusal::TocNeedsItsOwnParagraphs),
            Some(crate::FieldSpan::Head) if self.keyword() == "TOC" && !new_is_toc => {
                Err(FieldCodeRefusal::TocStaysToc)
            }
            _ => Ok(code.to_string()),
        }
    }

    /// Alt+F9 display form: `{ PAGE \* MERGEFORMAT }`.
    pub fn code_text(&self) -> String {
        format!("{{ {} }}", self.instruction)
    }

    /// Live result for `env`, or `None` when the environment cannot
    /// resolve this kind (the cached result stands). This is THE
    /// evaluator — the paginator, F9 and the save restamp all route
    /// through it ([`TypedField::evaluate_in`] for a caller that already
    /// dispatched the keyword).
    pub fn evaluate_in(&self, env: &FieldEnv) -> Option<String> {
        if self.is_locked() {
            return None;
        }
        self.typed().evaluate_in(env)
    }
}

impl TypedField {
    /// Whether it says something else on every page: a number, or the chapter
    /// the page is in.
    pub fn is_of_the_page(&self) -> bool {
        matches!(
            self,
            Self::Page { .. }
                | Self::NumPages { .. }
                | Self::Section { .. }
                | Self::SectionPages { .. }
                | Self::StyleRef { .. }
        )
    }

    /// [`Field::evaluate_in`] for an already-typed field, so a caller that
    /// dispatches on the kind does not tokenize the instruction twice.
    pub fn evaluate_in(&self, env: &FieldEnv) -> Option<String> {
        match self {
            TypedField::Page { look } => {
                let page = env.page.as_ref()?;
                let (number, shown) = page.current.as_ref()?;
                let own = match look {
                    NumberLook::Unsaid => shown.clone(),
                    look => look.write(*number, env.language),
                };
                Some(page.texts.numbered(&own))
            }
            TypedField::NumPages { look } => {
                let total = env.page.as_ref()?.total?;
                Some(look.write(total, env.language))
            }
            TypedField::Section { look } => {
                let (section, _) = env.page.as_ref()?.texts.section?;
                Some(look.write(section, env.language))
            }
            TypedField::SectionPages { look } => {
                let (_, pages) = env.page.as_ref()?.texts.section?;
                Some(look.write(pages, env.language))
            }
            TypedField::StyleRef { code } => {
                let styled = &env.page.as_ref()?.texts.styled;
                let own = styled.iter().find(|(asked, _)| **asked == *code);
                own.map(|(_, text)| text.to_string())
            }
            /* Issue #695 — `None` when the picture needs an input the
            environment lacks (a DATE picture with seconds and no clock):
            the cached result stands rather than a half-rendered one. */
            TypedField::Date {
                of,
                picture,
                calendar,
            } => {
                let env = env.at(*of)?;
                let env = &*env;
                /* Issue #1068 — a date of the file has its time with it. */
                let usual = match of {
                    DateOf::Now => "M/d/yyyy",
                    _ => "M/d/yyyy h:mm:ss AM/PM",
                };
                let picture = picture.as_deref().unwrap_or(usual);
                let unknown = match env.language.tag() {
                    /* In Hebrew text `\h` is the Hebrew calendar (ECMA-376
                    §17.16.5.13). */
                    "he" => *calendar == DateCalendar::Hijri,
                    /* Word writes the weekdays of these calendars in a
                    spelling of its own (`AlKhamis`, `Bruhaspathivara`), of
                    which the standard shows three. */
                    "en" => *calendar != DateCalendar::Gregorian && names_a_weekday(picture),
                    _ => false,
                };
                (!unknown)
                    .then(|| render_date_time_picture(picture, *calendar, env))
                    .flatten()
            }
            TypedField::Time { picture } => render_date_time_picture(
                picture.as_deref().unwrap_or("h:mm am/pm"),
                DateCalendar::Gregorian,
                env,
            ),
            TypedField::FileName { .. } => env.document_name.clone(),
            TypedField::Author => env.author.clone(),
            /* The TOC result is regenerated structurally (several
            paragraphs), never as a string — see `crate::toc`. */
            TypedField::Toc { .. } | TypedField::Other { .. } => None,
        }
    }
}

/// The markup around a result of `instruction`, every run marked `<w:rtl/>`.
fn right_to_left_code(instruction: &str, locked: bool) -> crate::FieldSource {
    let run = |content: &str| format!("<w:r><w:rPr><w:rtl/></w:rPr>{content}</w:r>");
    let mark = |kind: &str| run(&format!("<w:fldChar w:fldCharType=\"{kind}\"/>"));
    let begin = match locked {
        true => run("<w:fldChar w:fldCharType=\"begin\" w:fldLock=\"1\"/>"),
        false => mark("begin"),
    };
    let mut code = String::from("<w:instrText xml:space=\"preserve\">");
    crate::html::escape_text_into(instruction, &mut code);
    code.push_str("</w:instrText>");
    crate::FieldSource {
        instruction: instruction.to_string(),
        open: [begin, run(&code), mark("separate")].concat().into_bytes(),
        close: mark("end").into_bytes(),
        locked,
        by_hand: false,
    }
}

/// The runs `xml`, each of them saying `<w:rtl/>` (§17.3.2.30) or whatever
/// else it says about its direction.
fn marked_right_to_left(xml: &[u8]) -> Vec<u8> {
    /* What stands behind it in a `<w:rPr>` (§17.3.2.28). */
    const BEHIND: [&[u8]; 7] = [
        b"cs",
        b"em",
        b"lang",
        b"eastAsianLayout",
        b"specVanish",
        b"oMath",
        b"rPrChange",
    ];
    const MARK: &str = "<w:rtl/>";
    struct Run {
        node: usize,
        properties: Option<usize>,
        says: bool,
        next: Option<usize>,
    }
    let h = Head::of_field(xml);
    let mut runs: Vec<Run> = Vec::new();
    for (i, node) in h.nodes.iter().enumerate() {
        match (h.name(i), runs.last_mut()) {
            (b"r", _) if h.prefix(i) == b"w:" && !node.empty => runs.push(Run {
                node: i,
                properties: None,
                says: false,
                next: None,
            }),
            (b"rPr", Some(run)) if node.parent == Some(run.node) => run.properties = Some(i),
            (name, Some(run)) if node.parent.is_some() && node.parent == run.properties => {
                run.says |= name == b"rtl";
                if BEHIND.contains(&name) {
                    run.next.get_or_insert(i);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::with_capacity(xml.len() + 32 * runs.len());
    let mut done = 0;
    for run in runs.iter().filter(|run| !run.says) {
        let whole = format!("<w:rPr>{MARK}</w:rPr>");
        let (at, mark) = match run.properties.map(|i| &h.nodes[i]) {
            None => {
                let at = h.nodes[run.node].tag.end;
                (at..at, whole)
            }
            Some(own) if own.empty => (own.tag.clone(), whole),
            Some(own) => {
                let end_tag = xml[..own.end].iter().rposition(|&b| b == b'<');
                let at = run.next.map(|i| h.nodes[i].tag.start).or(end_tag);
                let at = at.unwrap_or(own.end);
                (at..at, MARK.to_owned())
            }
        };
        out.extend_from_slice(&xml[done..at.start]);
        out.extend_from_slice(mark.as_bytes());
        done = at.end;
    }
    out.extend_from_slice(&xml[done..]);
    out
}

/// Issue #697 — why [`Field::normalized_code`] refuses a field code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldCodeRefusal {
    /// Nothing but whitespace (or an empty `{ }`).
    Empty,
    /// A paragraph-local field cannot become a `TOC`.
    TocNeedsItsOwnParagraphs,
    /// A table of contents cannot become another kind of field.
    TocStaysToc,
}

impl std::fmt::Display for FieldCodeRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            FieldCodeRefusal::Empty => "the field code is empty",
            FieldCodeRefusal::TocNeedsItsOwnParagraphs => {
                "a table of contents needs paragraphs of its own — insert one \
                 with Insert > Table of Contents"
            }
            FieldCodeRefusal::TocStaysToc => {
                "a table of contents cannot be turned into another kind of field"
            }
        })
    }
}

/// `CODE` for Word's code-view spelling `{ CODE }`: one outer brace pair
/// that encloses the whole text (`{ A } x { B }` is left alone — its
/// first brace closes early).
fn unwrap_code_view_braces(text: &str) -> &str {
    let Some(inner) = text.strip_prefix('{').and_then(|t| t.strip_suffix('}')) else {
        return text;
    };
    let mut depth = 0i32;
    for ch in inner.chars() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth < 0 {
                    return text;
                }
            }
            _ => {}
        }
    }
    if depth == 0 { inner } else { text }
}

/* ================================================================
2. Evaluation environment
================================================================ */

/// Page context the paginator supplies while flushing a page.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PageContext {
    /// The page's number, and how its section writes it (`pgNumType`) —
    /// `None` outside a page flush.
    pub current: Option<(u32, String)>,
    /// Total page count — only known after the whole document has
    /// paginated (`Paginator::finish`).
    pub total: Option<u32>,
    pub texts: PageTexts,
}

/// Issue #1317 — what a page can say of itself only once the pages around it
/// are laid out.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PageTexts {
    /// The section the page is in, from 1, and how many pages that has.
    pub section: Option<(u32, u32)>,
    /// What the `STYLEREF` codes of the headers and footers show on it.
    pub styled: Vec<(Arc<StyleRef>, Arc<str>)>,
    /// Issue #1194 — the number of its chapter and what stands behind it, `2-`,
    /// in a section that counts its pages in chapters
    /// ([`crate::PageNumType::chapter`]).
    pub chapter: Option<Arc<str>>,
}

impl PageTexts {
    /// `number`, that of the page, with the one of its chapter.
    pub fn numbered(&self, number: &str) -> String {
        format!("{}{number}", self.chapter.as_deref().unwrap_or_default())
    }

    pub fn is_empty(&self) -> bool {
        self.section.is_none() && self.styled.is_empty() && self.chapter.is_none()
    }

    /// Those that a field in the text shows too: the title of a page belongs to
    /// its header and its footer.
    pub fn of_the_text(&self) -> Self {
        Self {
            section: self.section,
            styled: Vec::new(),
            chapter: self.chapter.clone(),
        }
    }
}

/// Everything a field evaluation can depend on. Fully owned so it can
/// be stored on a paginator / engine and cloned into a page flush.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FieldEnv {
    pub page: Option<PageContext>,
    /// Render date `(year, month, day)` — shell-injected; the engine
    /// core never reads a wall clock.
    pub date: Option<(i32, u32, u32)>,
    /// Render clock `(hour 0–23, minute)`.
    pub clock: Option<(u32, u32)>,
    /// Issue #695 — the render clock's seconds (`s` / `ss`), `None` when
    /// the shell did not send them (a picture that needs them then keeps
    /// its cached result).
    pub second: Option<u32>,
    /// Document name as opened / to be saved (`FILENAME`).
    pub document_name: Option<String>,
    /// `docProps/core.xml` `dc:creator` (`AUTHOR`).
    pub author: Option<String>,
    /// Issue #1068 — when the file was made, saved and printed last.
    pub file: FileTimes,
    /// Issue #782 — the language DATE / TIME write their names in. A
    /// property of the FIELD, not of the document: every caller sets it
    /// per field ([`Self::with_language`], from
    /// [`crate::StyleCascade::field_language`]). Until then it is the
    /// document's, which a page number in words is written in (issue #889).
    pub language: DateLanguage,
}

/// Whose time a date field shows (issue #1068).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DateOf {
    /// `DATE`: the clock's.
    #[default]
    Now,
    /// `CREATEDATE`: when the file was made.
    Created,
    /// `SAVEDATE`: when it was saved last.
    Saved,
    /// `PRINTDATE`: when it was printed last.
    Printed,
}

/// The times a file says of itself, on the user's clock. `None`: not known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FileTimes {
    pub created: Option<WallClock>,
    pub saved: Option<WallClock>,
    pub printed: Option<WallClock>,
}

impl FieldEnv {
    /// `self` at the time `of` tells. `None` when that is not known: the
    /// cached result stands.
    fn at(&self, of: DateOf) -> Option<Cow<'_, FieldEnv>> {
        let time = match of {
            DateOf::Now => return Some(Cow::Borrowed(self)),
            DateOf::Created => self.file.created,
            DateOf::Saved => self.file.saved,
            DateOf::Printed => self.file.printed,
        };
        let (day, [hour, minute, second]) = time?;
        Some(Cow::Owned(FieldEnv {
            date: Some(day),
            clock: Some((hour, minute)),
            second: Some(second),
            ..self.clone()
        }))
    }

    /// Whether both tell the fields the same, but for the times of the file:
    /// every save moves one of them (issue #1068), and few documents show any
    /// ([`DocumentTree::shows_file_times`]).
    pub fn same_but_for_the_file(&self, other: &Self) -> bool {
        let Self {
            page,
            date,
            clock,
            second,
            document_name,
            author,
            file: _,
            language,
        } = self;
        *page == other.page
            && *date == other.date
            && *clock == other.clock
            && *second == other.second
            && *document_name == other.document_name
            && *author == other.author
            && *language == other.language
    }

    /// Copy of `self` with the page context replaced.
    pub fn with_page(&self, current: Option<(u32, String)>, total: Option<u32>) -> FieldEnv {
        let mut env = self.clone();
        env.page = Some(PageContext {
            current,
            total,
            texts: PageTexts::default(),
        });
        env
    }

    /// Issue #1317 — copy of `self` for a page that has these texts.
    pub fn with_texts(&self, texts: PageTexts) -> FieldEnv {
        let mut env = self.clone();
        env.page.get_or_insert_default().texts = texts;
        env
    }

    /// Issue #782 — copy of `self` for a field that writes its names in
    /// `language`.
    pub fn with_language(&self, language: DateLanguage) -> FieldEnv {
        FieldEnv {
            language,
            ..self.clone()
        }
    }
}

/// Day of the week of a proleptic-Gregorian date, `0` = Sunday
/// (Sakamoto's method). `None` for a month outside `1..=12`.
pub(crate) fn weekday_of(year: i32, month: u32, day: u32) -> Option<usize> {
    const T: [i64; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let t = *T.get(usize::try_from(month.checked_sub(1)?).ok()?)?;
    let y = i64::from(year) - i64::from(month < 3);
    let w = (y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + t + i64::from(day))
        .rem_euclid(7);
    usize::try_from(w).ok()
}

/// One item of the date-time picture language.
#[derive(Clone, Copy)]
enum PictureItem {
    /// `d` / `dd` / `ddd` / `dddd` (or `D`), `M` / `MM` / `MMM` / `MMMM`.
    Day(u8),
    Month(u8),
    /// `yy` / `yyyy` (or `Y`, `B`).
    Year(u8),
    /// `bb` / `bbbb`: the year of the Buddhist era.
    BuddhistYear(u8),
    /// `H` / `HH` (24-hour), `h` / `hh` (12-hour).
    Hour24(u8),
    Hour12(u8),
    /// `m` / `mm`.
    Minute(u8),
    /// `s` / `ss`.
    Second(u8),
    /// `am/pm` (`false`) / `AM/PM` (`true`).
    AmPm(bool),
    /// An era or a Japanese numeral (`e`, `E`, `g`, `G`, `n`, `O`, `A`),
    /// which the engine does not know.
    EastAsian,
}

/// The picture item spelled at the start of `rest` and its byte length,
/// longest first. Case-sensitive per Word: `M` = month, `m` = minute,
/// `H` = 24-hour, `h` = 12-hour; a day and a year have either case.
fn picture_item(rest: &str) -> Option<(PictureItem, usize)> {
    if rest.starts_with("am/pm") {
        return Some((PictureItem::AmPm(false), 5));
    }
    if rest.starts_with("AM/PM") {
        return Some((PictureItem::AmPm(true), 5));
    }
    let first = *rest.as_bytes().first()?;
    let run = rest.bytes().take_while(|&b| b == first).count();
    let (item, len) = match first {
        b'd' | b'D' => (PictureItem::Day(run.min(4) as u8), run.min(4)),
        b'M' => (PictureItem::Month(run.min(4) as u8), run.min(4)),
        b'y' | b'Y' | b'B' if run >= 4 => (PictureItem::Year(4), 4),
        b'y' | b'Y' => (PictureItem::Year(2), run.min(2)),
        b'B' if run >= 2 => (PictureItem::Year(2), 2),
        b'b' if run >= 4 => (PictureItem::BuddhistYear(4), 4),
        b'b' if run >= 2 => (PictureItem::BuddhistYear(2), 2),
        b'H' => (PictureItem::Hour24(run.min(2) as u8), run.min(2)),
        b'h' => (PictureItem::Hour12(run.min(2) as u8), run.min(2)),
        b'm' => (PictureItem::Minute(run.min(2) as u8), run.min(2)),
        b's' => (PictureItem::Second(run.min(2) as u8), run.min(2)),
        b'e' | b'E' | b'g' | b'G' | b'n' | b'O' | b'A' => (PictureItem::EastAsian, 1),
        _ => return None,
    };
    Some((item, len))
}

/// A picture, piece by piece.
enum PicturePiece<'a> {
    Item(PictureItem),
    /// Written as it is: text in single quotes (an unterminated quote runs to
    /// the end) and every character that starts no item.
    Text(&'a str),
}

fn picture_pieces(picture: &str) -> impl Iterator<Item = PicturePiece<'_>> {
    let mut rest = picture;
    std::iter::from_fn(move || {
        let ch = rest.chars().next()?;
        if ch == '\'' {
            let body = &rest[1..];
            let close = body.find('\'').unwrap_or(body.len());
            rest = body.get(close + 1..).unwrap_or("");
            return Some(PicturePiece::Text(&body[..close]));
        }
        let (piece, len) = match picture_item(rest) {
            Some((item, len)) => (PicturePiece::Item(item), len),
            None => (PicturePiece::Text(&rest[..ch.len_utf8()]), ch.len_utf8()),
        };
        rest = &rest[len..];
        Some(piece)
    })
}

fn names_a_weekday(picture: &str) -> bool {
    picture_pieces(picture).any(|p| matches!(p, PicturePiece::Item(PictureItem::Day(3 | 4))))
}

/// Render a date/time through Word's date-time picture language
/// (ECMA-376 §17.16.4.1, the `\@` switch) — issue #695:
///
/// - `d` / `dd` day of the month (`dd` zero-padded), `ddd` / `dddd` the
///   weekday's abbreviated / full name (`D` the same);
/// - `M` / `MM` month number, `MMM` / `MMMM` its abbreviated / full name;
/// - `yy` / `yyyy` two- / four-digit year (`y`, `Y` and `BB` the same), `bb` /
///   `bbbb` the year of the Buddhist era;
/// - `h` / `hh` 12-hour, `H` / `HH` 24-hour clock, `m` / `mm` minutes,
///   `s` / `ss` seconds, `am/pm` / `AM/PM` the meridiem in that case;
/// - text in single quotes is literal (`d 'de' MMMM`; an unterminated
///   quote runs to the end), and every other character is literal.
///
/// Longest match at each position (`ddddd` = weekday + day). Date items
/// need `env.date`, clock items `env.clock`, seconds `env.second`: `None`
/// when a picture uses an item whose input is absent, or one the engine does
/// not know (an East Asian era) — the caller then keeps the cached result
/// instead of writing a half-rendered one. The day, the month and the year
/// are those of `calendar` (issue #827). Names and the meridiem are written
/// in `env.language` (issue #782); digits are ASCII in every language
/// ([`crate::date_language`]).
pub fn render_date_time_picture(
    picture: &str,
    calendar: DateCalendar,
    env: &FieldEnv,
) -> Option<String> {
    let (clock, second) = (env.clock, env.second);
    let date = env.date.and_then(|d| calendar.date(d));
    let with_day =
        picture_pieces(picture).any(|p| matches!(p, PicturePiece::Item(PictureItem::Day(1 | 2))));
    let mut out = String::with_capacity(picture.len() + 8);
    let h12 = |h: u32| -> u32 {
        let r = h % 12;
        if r == 0 { 12 } else { r }
    };
    let pad = |v: u32, width: u8| -> String {
        if width >= 2 {
            format!("{v:02}")
        } else {
            v.to_string()
        }
    };
    let year = |y: i32, width: u8| match width {
        4 => format!("{y:04}"),
        _ => format!("{:02}", y.rem_euclid(100)),
    };
    for piece in picture_pieces(picture) {
        let item = match piece {
            PicturePiece::Item(item) => item,
            PicturePiece::Text(text) => {
                out.push_str(text);
                continue;
            }
        };
        match item {
            PictureItem::Day(n @ (1 | 2)) => out.push_str(&pad(date?.2, n)),
            PictureItem::Day(n) => {
                let (y, m, d) = env.date?;
                let day = weekday_of(y, m, d)?;
                out.push_str(env.language.weekday_name(day, n == 3)?);
            }
            PictureItem::Month(n @ (1 | 2)) => out.push_str(&pad(date?.1, n)),
            PictureItem::Month(n) => {
                let form = match (n, with_day) {
                    (3, _) => MonthForm::Short,
                    (_, true) => MonthForm::WithDay,
                    (_, false) => MonthForm::Alone,
                };
                out.push_str(calendar.month_name(date?.1, env.language, form)?);
            }
            PictureItem::Year(n) => out.push_str(&year(date?.0, n)),
            PictureItem::BuddhistYear(n) => {
                out.push_str(&year(env.date?.0.saturating_add(543), n));
            }
            PictureItem::Hour24(n) => out.push_str(&pad(clock?.0, n)),
            PictureItem::Hour12(n) => out.push_str(&pad(h12(clock?.0), n)),
            PictureItem::Minute(n) => out.push_str(&pad(clock?.1, n)),
            PictureItem::Second(n) => out.push_str(&pad(second?, n)),
            PictureItem::AmPm(upper) => {
                out.push_str(env.language.meridiem(clock?.0 >= 12, upper));
            }
            PictureItem::EastAsian => return None,
        }
    }
    Some(out)
}

/* ================================================================
3. Field-code view + 4. atomic ranges — paragraph helpers
================================================================ */

impl Paragraph {
    /// Field whose result range strictly contains `off`
    /// (`start < off < end`).
    pub fn field_strictly_containing(&self, off: u32) -> Option<&Field> {
        self.fields
            .iter()
            .find(|f| f.is_local() && f.start < off && off < f.end)
    }

    /// Issue #81 — the code-view variant of
    /// [`Self::field_strictly_containing`]: also matches a
    /// multi-paragraph field's Head (whose first-paragraph portion the
    /// field-code view replaces with `{ TOC … }`).
    pub fn code_span_strictly_containing(&self, off: u32) -> Option<&Field> {
        self.code_view_field_indices()
            .into_iter()
            .map(|i| &self.fields[i])
            .find(|f| f.start < off && off < f.end)
    }

    /// Indices of the overlays the field-code view displays as
    /// `{ INSTRUCTION }`: every local field and a multi-paragraph Head —
    /// except a local field nested inside a Head's range (a TOC entry's
    /// `PAGEREF`), which the Head's code text already replaces.
    fn code_view_field_indices(&self) -> Vec<usize> {
        let heads: Vec<(u32, u32)> = self
            .fields
            .iter()
            .filter(|f| f.span == Some(crate::FieldSpan::Head))
            .map(|f| (f.start, f.end))
            .collect();
        (0..self.fields.len())
            .filter(|&i| {
                let f = &self.fields[i];
                shows_code(f)
                    && !(f.is_local() && heads.iter().any(|&(s, e)| s <= f.start && f.end <= e))
            })
            .collect()
    }

    /// Index of the field a caret at `off` addresses: strictly inside
    /// wins, then the field ending exactly at `off` (caret just after
    /// it), then the field starting at `off`. One that is deleted in review
    /// mode is no field any more (issue #1095).
    pub fn field_index_at(&self, off: u32) -> Option<usize> {
        let at = |is_there: &dyn Fn(&Field) -> bool| {
            self.fields.iter().position(|f| {
                f.is_local()
                    && f.start < f.end
                    && is_there(f)
                    && !self.live_ranges(f.start, f.end).is_empty()
            })
        };
        at(&|f| f.start < off && off < f.end)
            .or_else(|| at(&|f| f.end == off))
            .or_else(|| at(&|f| f.start == off))
            /* Issue #81 — a caret anywhere in a TOC's first paragraph
            addresses the TOC (Update TOC / edit switches). */
            .or_else(|| {
                self.fields.iter().position(|f| {
                    f.span == Some(crate::FieldSpan::Head) && f.start <= off && off <= f.end
                })
            })
    }

    /// Field whose result range is exactly `[lo, hi)`.
    pub fn field_exactly(&self, lo: u32, hi: u32) -> Option<&Field> {
        self.fields.iter().find(|f| f.start == lo && f.end == hi)
    }

    /// Push an offset strictly inside a result out to the field's
    /// boundary — `forward` picks the end, otherwise the start.
    pub fn snap_offset_out_of_fields(&self, off: u32, forward: bool) -> u32 {
        match self.field_strictly_containing(off) {
            Some(f) if forward => f.end,
            Some(f) => f.start,
            None => off,
        }
    }

    /// Push an offset strictly inside a result out to the NEARER
    /// boundary (ties go to the start).
    pub fn snap_offset_nearest(&self, off: u32) -> u32 {
        match self.field_strictly_containing(off) {
            Some(f) if off - f.start > f.end - off => f.end,
            Some(f) => f.start,
            None => off,
        }
    }

    /// Widen `[lo, hi)` so it never partially covers a field.
    pub fn expand_range_over_fields(&self, lo: u32, hi: u32) -> (u32, u32) {
        let mut lo = lo;
        let mut hi = hi;
        for f in self.fields.iter().filter(|f| f.is_local()) {
            if f.start < lo && lo < f.end {
                lo = f.start;
            }
            if f.start < hi && hi < f.end {
                hi = f.end;
            }
        }
        (lo, hi)
    }

    /// Derived display paragraph for the field-code view: every result
    /// range replaced by [`Field::code_text`], with the overlays
    /// remapped by [`Paragraph::with_spliced_range`] (the field's own
    /// range covers the code text exactly).
    pub fn with_field_codes(&self) -> Paragraph {
        if self.fields.is_empty() {
            return self.clone();
        }
        let mut order: Vec<usize> = self.code_view_field_indices();
        crate::sort::by_key(&mut order, |&i| std::cmp::Reverse(self.fields[i].start));
        let mut para = self.clone();
        for i in order {
            let f = &self.fields[i];
            let code = f.code_text();
            para = para.with_spliced_range(f.start, f.end, &code);
        }
        para
    }

    /// Replace the instruction of the `index`-th field. The cached
    /// result is untouched (Word keeps the stale result until the next
    /// update); the paragraph is dirtied so the writer re-emits the
    /// `<w:instrText>`.
    pub fn with_field_instruction(&self, index: usize, instruction: &str) -> Paragraph {
        let mut para = self.clone();
        if let Some(f) = para.fields.get_mut(index) {
            f.instruction = instruction.trim().to_string();
            para.dirty = true;
            para.source_xml = None;
        }
        para
    }

    /// Cumulative byte delta of the code view relative to the source
    /// text, walked in field order. Used by the two offset mappers.
    fn code_view_deltas(&self) -> Vec<(u32, u32, u32)> {
        /* (source_start, source_end, code_len) sorted by start. */
        let mut v: Vec<(u32, u32, u32)> = self
            .code_view_field_indices()
            .into_iter()
            .map(|i| &self.fields[i])
            .filter(|f| f.start < f.end)
            /* `code_text()` is `{ ` + instruction + ` }` — its length,
            without building it on every caret mapping (issue #697). */
            .map(|f| (f.start, f.end, f.instruction.len() as u32 + 4))
            .collect();
        crate::sort::by_key(&mut v, |t| t.0);
        v
    }

    /// Map an offset in the SOURCE (result) text to the field-code
    /// view. Offsets strictly inside a result land on the code span's
    /// end (the atomic invariant makes the interior unreachable).
    pub fn source_offset_to_code_view(&self, off: u32) -> u32 {
        let mut acc: i64 = 0;
        for (s, e, c) in self.code_view_deltas() {
            if off <= s {
                break;
            }
            if off < e {
                return (s as i64 + acc + c as i64) as u32;
            }
            acc += c as i64 - (e - s) as i64;
        }
        (off as i64 + acc).max(0) as u32
    }

    /// Map an offset in the field-code view back to the source text.
    /// Offsets strictly inside a code span land on the field's end.
    pub fn code_view_offset_to_source(&self, off: u32) -> u32 {
        let mut acc: i64 = 0;
        for (s, e, c) in self.code_view_deltas() {
            let ds = s as i64 + acc;
            if (off as i64) <= ds {
                break;
            }
            if (off as i64) < ds + c as i64 {
                return e;
            }
            acc += c as i64 - (e - s) as i64;
        }
        (off as i64 - acc).max(0) as u32
    }
}

/// `true` when the field-code view displays `{ INSTRUCTION }` for this
/// overlay: every local field and a multi-paragraph field's Head (never
/// its instruction-less Tail).
fn shows_code(f: &Field) -> bool {
    f.span != Some(crate::FieldSpan::Tail)
}

/* ================================================================
5. Update pass — document helpers
================================================================ */

/// Which story a field site lives in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldStory<'a> {
    Body,
    Header(&'a str),
    Footer(&'a str),
    /// A text box, wherever it is anchored.
    TextBox(&'a StoryRef),
    /// A footnote or an endnote.
    Note(&'a StoryRef),
}

impl FieldStory<'_> {
    /// Whether this is a header or a footer, or a text box in one.
    pub fn is_in_band(&self) -> bool {
        use crate::StoryRoot;
        match self {
            Self::Header(_) | Self::Footer(_) => true,
            Self::Body | Self::Note(_) => false,
            Self::TextBox(at) => matches!(at.root, StoryRoot::Header(_) | StoryRoot::Footer(_)),
        }
    }

    /// Whether this is a header or footer no edit has reached: a save leaves
    /// its part as the file has it.
    pub fn is_untouched_part(&self, doc: &DocumentTree) -> bool {
        match self {
            Self::Header(rid) => !doc.hf_dirty.headers.contains(*rid),
            Self::Footer(rid) => !doc.hf_dirty.footers.contains(*rid),
            Self::Body | Self::TextBox(_) | Self::Note(_) => false,
        }
    }
}

/// One field visited by [`DocumentTree::with_field_results`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct StoryField<'a> {
    pub story: &'a StoryRef,
    pub path: &'a BlockPath,
    pub index: usize,
    pub field: &'a Field,
    pub paragraph: &'a Paragraph,
}

/// One field visited by [`DocumentTree::restamp_fields`].
#[derive(Debug, Clone)]
pub struct FieldSite<'a> {
    pub story: FieldStory<'a>,
    /// Story-rooted path of the owning paragraph (body paths for
    /// `Body`, part-block paths for header/footer parts).
    pub path: &'a BlockPath,
    /// Index into `paragraph.fields`.
    pub index: usize,
    pub field: &'a Field,
    pub paragraph: &'a Paragraph,
}

impl DocumentTree {
    /// `true` when any paragraph [`Self::restamp_fields`] visits (body,
    /// cells, referenced or unreferenced parts, notes, text boxes) carries a
    /// field overlay.
    pub fn has_any_fields(&self) -> bool {
        self.has_field(&|_| true)
    }

    /// Issue #1068 — whether one of them shows when the file was made, saved or
    /// printed: a save moves that, and nothing else the pages show.
    pub fn shows_file_times(&self) -> bool {
        self.has_field(&|f| matches!(f.typed(), TypedField::Date { of, .. } if of != DateOf::Now))
    }

    fn has_field(&self, asked: &dyn Fn(&Field) -> bool) -> bool {
        let mut found = false;
        for_each_paragraph_deep(&self.blocks, &mut |_, p| found |= holds_field(p, asked));
        let notes = self.footnote_stories.values();
        let notes = notes.chain(self.endnote_stories.values());
        let notes = notes.map(|story| &story.body);
        let parts = self.headers.values().chain(self.footers.values());
        for blocks in parts.chain(notes) {
            for_each_paragraph_deep_slice(blocks, &mut |_, p| found |= holds_field(p, asked));
        }
        found
    }

    /// Derived document for the field-code view — every paragraph in
    /// the body, in table cells, in every part, in the notes and in text
    /// boxes swapped for [`Paragraph::with_field_codes`]: the geometry of
    /// every story is read back from the codes. Layout + geometry run on this
    /// tree while Alt+F9 is on; it is never stored or saved. The field
    /// overlays survive, remapped over the code text (see
    /// [`Self::map_paragraphs`] for a caller that wants them stripped
    /// so the paginator does not re-evaluate the displayed codes).
    pub fn to_code_view(&self) -> DocumentTree {
        self.map_paragraphs(&|p| p.with_field_codes())
    }

    /// Structural map over every paragraph (body, table cells, every
    /// header and footer part, and since issue #1425 the notes and the text
    /// boxes of all of them). Block structure and paths are preserved
    /// exactly, so a path into `self` addresses the mapped paragraph in
    /// the result. Doc-wide resources (styles, numbering, media,
    /// settings) are shared.
    pub fn map_paragraphs(&self, f: &impl Fn(&Paragraph) -> Paragraph) -> DocumentTree {
        let mut next = self.clone();
        next.blocks = map_paragraphs_deep(&self.blocks, f);
        for (_, blocks) in next.headers.iter_mut() {
            *blocks = map_paragraphs_deep_slice(blocks, f);
        }
        for (_, blocks) in next.footers.iter_mut() {
            *blocks = map_paragraphs_deep_slice(blocks, f);
        }
        for kind in [crate::NoteKind::Footnote, crate::NoteKind::Endnote] {
            for story in next.note_stories_mut(kind).values_mut() {
                story.body = map_paragraphs_deep_slice(&story.body, f);
            }
        }
        next
    }

    /// Replace the instruction of the field a caret at `at` addresses
    /// (see [`Paragraph::field_index_at`]). `None` when `at` addresses
    /// no field or [`Field::normalized_code`] refuses the instruction.
    pub fn set_field_instruction(&self, at: LogicalPos, instruction: &str) -> Option<Self> {
        let para = self.paragraph_at_path(&at.path)?;
        let index = para.field_index_at(at.offset)?;
        /* Issue #697 — normalised / refused by the field's structure. */
        let code = para.fields[index].normalized_code(instruction).ok()?;
        let mut blocks = self.blocks.clone();
        crate::mutate_paragraph_in_top(&mut blocks, &at.path, |p| {
            *p = p.with_field_instruction(index, &code);
        })?;
        let mut next = self.clone();
        next.blocks = blocks;
        Some(next.with_field_code_spelled(&at.path, index))
    }

    /// Issue #827 — the code of a field made or changed here is saved as Word
    /// writes one: in right-to-left text its runs say `<w:rtl/>`. A result
    /// Word updates takes the formatting of the code, and that is what makes
    /// the names of a date come from `w:lang w:bidi`. Issue #274 — a field with
    /// a source keeps it, its runs marked: the writer puts the code into them.
    pub(crate) fn with_field_code_spelled(mut self, path: &BlockPath, index: usize) -> Self {
        let right_to_left = self.paragraph_at_path(path).is_some_and(|p| {
            p.fields.get(index).is_some_and(|f| {
                let current = |s: &crate::FieldSource| s.is_current(&f.instruction);
                f.span.is_none()
                    && !f.source.as_deref().is_some_and(current)
                    && self.field_language(p, f).is_right_to_left()
            })
        });
        if right_to_left {
            crate::mutate_paragraph_in_top(&mut self.blocks, path, |p| {
                if let Some(f) = p.fields.get_mut(index) {
                    let locked = f.is_locked();
                    match f.source.as_deref_mut().filter(|s| !s.open.is_empty()) {
                        Some(source) => {
                            for runs in [&mut source.open, &mut source.close] {
                                *runs = marked_right_to_left(runs);
                            }
                        }
                        None => {
                            f.source = Some(Box::new(right_to_left_code(&f.instruction, locked)))
                        }
                    }
                }
            });
        }
        self
    }

    /// Index-addressed variant of [`Self::set_field_instruction`] for
    /// callers that resolved the field against a DERIVED paragraph (the
    /// field-code view) — indices are stable across
    /// [`Paragraph::with_field_codes`], offsets are not. `None` when
    /// `path` addresses no paragraph, `index` no field, or
    /// [`Field::normalized_code`] refuses the instruction.
    pub fn set_field_instruction_at(
        &self,
        path: &BlockPath,
        index: usize,
        instruction: &str,
    ) -> Option<Self> {
        let para = self.paragraph_at_path(path)?;
        /* Issue #697 — normalised / refused by the field's structure. */
        let code = para.fields.get(index)?.normalized_code(instruction).ok()?;
        let mut blocks = self.blocks.clone();
        crate::mutate_paragraph_in_top(&mut blocks, path, |p| {
            *p = p.with_field_instruction(index, &code);
        })?;
        let mut next = self.clone();
        next.blocks = blocks;
        Some(next.with_field_code_spelled(path, index))
    }

    /// The positional update pass. Visits every field site in document
    /// order (the text boxes and the notes, then the body, then header parts,
    /// then footer parts — parts in rid order) and asks `resolve` for a new
    /// result; a `Some`
    /// that differs from the cached result is spliced between the
    /// sentinels (the paragraph is dirtied, the part marked for
    /// re-emission). Paragraphs whose every field resolves to its
    /// cached value are left untouched — byte-stable for the writer.
    pub fn restamp_fields(
        &self,
        resolve: &mut impl FnMut(FieldSite<'_>) -> Option<String>,
    ) -> DocumentTree {
        /* Issue #1006 — the text boxes first: a result in one moves nothing
        outside it, one in the paragraph it hangs on moves its anchor. Issue
        #1151 — and the notes, stories of their own like them. */
        let boxes = self.with_field_results(NewResult::Unasked, |site| {
            let story = match (&site.story.root, site.story.boxes.is_empty()) {
                (_, false) => FieldStory::TextBox(site.story),
                (crate::StoryRoot::Note(..), true) => FieldStory::Note(site.story),
                _ => return None,
            };
            resolve(FieldSite {
                story,
                path: site.path,
                index: site.index,
                field: site.field,
                paragraph: site.paragraph,
            })
        });
        boxes
            .as_ref()
            .unwrap_or(self)
            .restamp_outside_boxes(resolve)
    }

    /// [`Self::restamp_fields`] of the body, the headers and the footers.
    fn restamp_outside_boxes(
        &self,
        resolve: &mut impl FnMut(FieldSite<'_>) -> Option<String>,
    ) -> DocumentTree {
        let mut next = self.clone();
        let mut body_edits = Vec::new();
        let body = restamp_blocks(
            &self.blocks,
            &mut |path, index, field, para| {
                resolve(FieldSite {
                    story: FieldStory::Body,
                    path,
                    index,
                    field,
                    paragraph: para,
                })
            },
            NewResult::Unasked,
            &mut body_edits,
        );
        if let Some(body) = body {
            next.blocks = body;
        }
        /* Issue #252 — a restamped result is a text replacement: the body's
        comment anchors follow it (the markup was remapped with the text). */
        for (path, edit) in &body_edits {
            next.remap_text_edit_record(path, *edit);
        }
        let mut header_rids: Vec<&String> = self.headers.keys().collect();
        crate::sort::natural(&mut header_rids);
        for rid in header_rids {
            let blocks = &self.headers[rid];
            let src: Vector<Block> = blocks.iter().cloned().collect();
            /* Parts carry no comment anchors; only the markup remap matters. */
            let changed = restamp_blocks(
                &src,
                &mut |path, index, field, para| {
                    resolve(FieldSite {
                        story: FieldStory::Header(rid),
                        path,
                        index,
                        field,
                        paragraph: para,
                    })
                },
                NewResult::Unasked,
                &mut Vec::new(),
            );
            if let Some(changed) = changed {
                next = next.with_updated_header_part(rid, changed.into_iter().collect());
            }
        }
        let mut footer_rids: Vec<&String> = self.footers.keys().collect();
        crate::sort::natural(&mut footer_rids);
        for rid in footer_rids {
            let blocks = &self.footers[rid];
            let src: Vector<Block> = blocks.iter().cloned().collect();
            /* Parts carry no comment anchors; only the markup remap matters. */
            let changed = restamp_blocks(
                &src,
                &mut |path, index, field, para| {
                    resolve(FieldSite {
                        story: FieldStory::Footer(rid),
                        path,
                        index,
                        field,
                        paragraph: para,
                    })
                },
                NewResult::Unasked,
                &mut Vec::new(),
            );
            if let Some(changed) = changed {
                next = next.with_updated_footer_part(rid, changed.into_iter().collect());
            }
        }
        next
    }

    /// Issue #866 — the results `value` gives to the local fields of every
    /// story, notes and text boxes included; `None` when each field already
    /// shows its own. The fields that refer to each other (`SEQ`, `REF`)
    /// update through it: a reference stands in a footnote as well. `how`
    /// they get them: issue #1095.
    pub(crate) fn with_field_results(
        &self,
        how: NewResult<'_>,
        mut value: impl FnMut(StoryField<'_>) -> Option<String>,
    ) -> Option<DocumentTree> {
        let mut out: Option<DocumentTree> = None;
        /* Backwards: a text box is addressed by its anchor's byte in the
        host, which a new result in the host moves. */
        for (story, blocks) in self.stories().into_iter().rev() {
            let has_field = {
                let mut found = false;
                for_each_paragraph_nested(blocks.iter().copied(), &mut |_, p| {
                    found |= !p.fields.is_empty();
                });
                found
            };
            if !has_field {
                continue;
            }
            /* From the tree edited so far: a text box inside this story may
            have changed. */
            let base = out.as_ref().unwrap_or(self);
            let blocks: Vector<Block> = match story.is_body() {
                true => base.blocks.clone(),
                false => match base.story_blocks(&story) {
                    Some(blocks) => blocks.into(),
                    None => continue,
                },
            };
            let mut edits = Vec::new();
            let Some(changed) = restamp_blocks(
                &blocks,
                &mut |path, index, field, paragraph| {
                    value(StoryField {
                        story: &story,
                        path,
                        index,
                        field,
                        paragraph,
                    })
                },
                how,
                &mut edits,
            ) else {
                continue;
            };
            if story.is_body() {
                let mut next = base.with_blocks(changed);
                for (path, edit) in &edits {
                    next.remap_text_edit_record(path, *edit);
                }
                out = Some(next);
            } else if let Some(next) = base.with_story_blocks(&story, changed.into_iter().collect())
            {
                out = Some(next);
            }
        }
        out
    }

    /// Convenience: [`Self::restamp_fields`] with every non-page kind
    /// resolved against `env` and page kinds left alone.
    pub fn restamp_fields_with_env(&self, env: &FieldEnv) -> DocumentTree {
        let mut env = env.clone();
        env.page = None;
        self.restamp_fields(&mut |site| {
            let language = self.field_language(site.paragraph, site.field);
            site.field.evaluate_in(&env.with_language(language))
        })
    }
}

/// Restamp every paragraph in `blocks` — top level and table cells at
/// every nesting depth (issue #697: a field in a nested table used to be
/// skipped), bounded by [`crate::MAX_TABLE_NESTING`] like every
/// other nested walk. Returns `None` when nothing changed. Every text
/// replacement is appended to `edits` (in application order) for the
/// caller's comment-anchor remap (issue #252).
fn restamp_blocks(
    blocks: &Vector<Block>,
    resolve: &mut impl FnMut(&BlockPath, usize, &Field, &Paragraph) -> Option<String>,
    how: NewResult<'_>,
    edits: &mut Vec<(BlockPath, TextEdit)>,
) -> Option<Vector<Block>> {
    let changed = restamp_block_list(blocks.iter(), &mut Vec::new(), 0, resolve, how, edits);
    if changed.is_empty() {
        return None;
    }
    /* The others stay the very same blocks. */
    let mut out = blocks.clone();
    for (at, block) in changed {
        out.set(at, block);
    }
    Some(out)
}

/// The blocks of one block list that change, with their places (`steps` = the
/// path into it).
fn restamp_block_list<'a>(
    blocks: impl Iterator<Item = &'a Block>,
    steps: &mut Vec<PathStep>,
    depth: u32,
    resolve: &mut impl FnMut(&BlockPath, usize, &Field, &Paragraph) -> Option<String>,
    how: NewResult<'_>,
    edits: &mut Vec<(BlockPath, TextEdit)>,
) -> Vec<(usize, Block)> {
    let mut out = Vec::new();
    for (bi, block) in blocks.enumerate() {
        steps.push(PathStep::Block(bi as u32));
        let changed = match block {
            Block::Paragraph(p) => {
                let path = BlockPath {
                    steps: steps.clone(),
                };
                restamp_paragraph(p, &path, resolve, how, edits).map(Block::Paragraph)
            }
            Block::Table(t) if depth < crate::MAX_TABLE_NESTING => {
                restamp_table(t, steps, depth, resolve, how, edits).map(Block::Table)
            }
            Block::Table(_) => None,
        };
        steps.pop();
        out.extend(changed.map(|block| (bi, block)));
    }
    out
}

/// The cells of `t` restamped; a table whose content changed (at any
/// depth inside it) is dirtied so the writer regenerates it.
fn restamp_table(
    t: &crate::Table,
    steps: &mut Vec<PathStep>,
    depth: u32,
    resolve: &mut impl FnMut(&BlockPath, usize, &Field, &Paragraph) -> Option<String>,
    how: NewResult<'_>,
    edits: &mut Vec<(BlockPath, TextEdit)>,
) -> Option<crate::Table> {
    let mut table: Option<crate::Table> = None;
    for (ri, row) in t.rows.iter().enumerate() {
        for (ci, cell) in row.cells.iter().enumerate() {
            steps.push(PathStep::Cell {
                row: ri as u32,
                col: ci as u32,
            });
            let changed =
                restamp_block_list(cell.blocks.iter(), steps, depth + 1, resolve, how, edits);
            steps.pop();
            for (at, block) in changed {
                table.get_or_insert_with(|| t.clone()).rows[ri].cells[ci].blocks[at] = block;
            }
        }
    }
    table.map(|mut t| {
        t.dirty = true;
        t.source_xml = None;
        t
    })
}

/// Issue #697 — the substitutions `(start, end, value)` of one
/// paragraph's field results that splicing highest-start-first can apply:
/// pairwise DISJOINT. A field nested in another one's result is replaced
/// with the outer result (Word: updating a field replaces its whole
/// result, nested fields included), so a substitution inside a kept one is
/// dropped; a range that crosses a kept one (no proper nesting — never
/// written by Word) is dropped too. Returned in splice order (highest
/// start first). The ONE rule for every result splice: the F9 / save
/// restamp and the layout-clone substitution.
pub fn field_splice_order<T>(mut subs: Vec<(u32, u32, T)>) -> Vec<(u32, u32, T)> {
    crate::sort::by_key(&mut subs, |(s, e, _)| (*s, std::cmp::Reverse(*e)));
    let mut keep: Vec<(u32, u32, T)> = Vec::with_capacity(subs.len());
    for sub in subs {
        if !keep.iter().any(|(s, e, _)| sub.0 < *e && *s < sub.1) {
            keep.push(sub);
        }
    }
    keep.reverse();
    keep
}

fn restamp_paragraph(
    p: &Paragraph,
    path: &BlockPath,
    resolve: &mut impl FnMut(&BlockPath, usize, &Field, &Paragraph) -> Option<String>,
    how: NewResult<'_>,
    edits: &mut Vec<(BlockPath, TextEdit)>,
) -> Option<Paragraph> {
    if p.fields.is_empty() {
        return None;
    }
    /* Resolve against the ORIGINAL paragraph (stable indices + ranges). */
    let mut subs: Vec<(u32, u32, String)> = Vec::new();
    /* Issue #81 — multi-paragraph fields regenerate structurally
    (`DocumentTree::regenerate_tocs`), never by a string splice. */
    for (i, f) in p.live_fields() {
        if f.start >= f.end {
            continue;
        }
        let Some(shown) = how.shown(p, f) else {
            continue;
        };
        if let Some(v) = resolve(path, i, f, p)
            && shown != v
        {
            subs.push((f.start, f.end, v));
        }
    }
    if subs.is_empty() {
        return None;
    }
    /* Issue #697 — the splices below are only valid for DISJOINT ranges
    (each one is applied to the text the previous ones left): see
    [`field_splice_order`]. The overlay of a field nested in a replaced
    result goes with that result. */
    let keep = field_splice_order(subs);
    let outers: Vec<(u32, u32)> = keep.iter().map(|(s, e, _)| (*s, *e)).collect();
    let mut para = p.clone();
    if !matches!(how, NewResult::Recorded(_)) {
        para.fields.retain(|f| {
            !(f.is_local()
                && outers
                    .iter()
                    .any(|&(s, e)| s <= f.start && f.end <= e && (s, e) != (f.start, f.end)))
        });
    }
    for (start, end, v) in keep {
        /* Issues #250 / #252 / #697 — the text, the source markup and (via
        `edits`) the comment anchors follow ONE snapped replacement. */
        let s = para.snap_offset(start);
        let e = para.snap_offset(end).max(s);
        let done = how.put(&mut para, s, e, &v);
        edits.extend(done.into_iter().map(|edit| (path.clone(), edit)));
    }
    para.dirty = true;
    para.source_xml = None;
    Some(para)
}

/// Depth-first visit of every paragraph in `blocks` — top level and
/// table cells at every nesting depth (issue #697; it stopped after one
/// cell level), with its story-rooted path. The walk is
/// [`crate::for_each_paragraph_nested`]'s.
pub fn for_each_paragraph_deep(blocks: &Vector<Block>, f: &mut impl FnMut(BlockPath, &Paragraph)) {
    crate::for_each_paragraph_nested(blocks.iter(), &mut |path, p| f(path, p));
}

fn for_each_paragraph_deep_slice(blocks: &[Block], f: &mut impl FnMut(BlockPath, &Paragraph)) {
    crate::for_each_paragraph_nested(blocks.iter(), &mut |path, p| f(path, p));
}

impl Field {
    /// Where this end of a field over several paragraphs stands; `None`: a
    /// field within its paragraph.
    pub fn place(&self) -> Option<u32> {
        Some(match self.span? {
            crate::FieldSpan::Head => self.start,
            crate::FieldSpan::Tail => self.end,
        })
    }

    /// This end, standing at `place`.
    pub(crate) fn moved_to(self, place: u32) -> Field {
        let start = match self.span {
            Some(crate::FieldSpan::Tail) => 0,
            _ => place,
        };
        Field {
            start,
            end: place,
            ..self
        }
    }
}

/// `fields` by where each begins, an end of one over several paragraphs by
/// where it stands. The order of two at one place says something and stays
/// ([`Paragraph::field_ends`]).
pub(crate) fn sort_fields(fields: &mut [Field]) {
    crate::sort::by_key(fields, |f| f.place().unwrap_or(f.start));
}

impl Paragraph {
    /// The ends of fields over several paragraphs, `(where, index)`, in
    /// document order. Issue #1171 — of two at one place the one that comes
    /// first in `fields` comes first: a list may begin where another ends.
    pub fn field_ends(&self) -> Vec<(u32, usize)> {
        let ends = self.fields.iter().enumerate();
        let mut ends: Vec<_> = ends.filter_map(|(i, f)| Some((f.place()?, i))).collect();
        crate::sort::natural(&mut ends);
        ends
    }

    /// Where text at the byte `at` stands among the ends there, as an index in
    /// `fields`: behind the ends, in front of the first beginning.
    pub(crate) fn slot_for_text(&self, at: u32) -> usize {
        let begins = |f: &Field| f.span == Some(crate::FieldSpan::Head) && f.start == at;
        let begin = self.fields.iter().position(begins);
        begin.unwrap_or(self.fields.len())
    }

    /// `len` bytes, text or an object, went in at `at`: the fields follow, and
    /// a result it went into is by hand from now on (#1132).
    pub(crate) fn make_room_in_fields(&mut self, at: u32, len: u32) {
        let slot = self.slot_for_text(at);
        for (i, f) in self.fields.iter_mut().enumerate() {
            /* Issue #984 — the end of a multi-paragraph field is a point,
            and text typed at it follows it: below the entries of a table of
            contents it is the document's own. */
            if f.span == Some(crate::FieldSpan::Tail) {
                if f.end > at || f.end == at && i >= slot {
                    f.end += len;
                }
            } else if f.start >= at {
                f.start += len;
                f.end += len;
            } else if f.end > at {
                f.end += len;
                if f.is_local() {
                    f.note_by_hand();
                }
            }
        }
    }

    /// Of the fields that begin at the byte `at` and do not end there, the one
    /// around the others.
    pub fn outer_head(&self, at: u32) -> Option<usize> {
        let here = |f: &Field, span| f.span == Some(span) && f.place() == Some(at);
        let ended = |f| here(f, crate::FieldSpan::Tail);
        let behind = self.fields.iter().rposition(ended).map_or(0, |i| i + 1);
        let begun = |f| here(f, crate::FieldSpan::Head);
        let first = self.fields[behind..].iter().position(begun);
        first.map(|i| behind + i)
    }

    /// Adds the beginning of a field whose end a reader has just found: it is
    /// around those that began at the same place and ended before.
    pub fn add_outer_head(&mut self, head: Field) {
        let at = self.outer_head(head.start).unwrap_or(self.fields.len());
        self.fields.insert(at, head);
    }

    /// Issue #1205 — the local fields whose value is worked out, by index:
    /// not one that is locked, and none in the result of a locked one, which
    /// stays as it is (ECMA-376 §17.16.18).
    pub fn live_fields(&self) -> impl Iterator<Item = (usize, &Field)> {
        let locked = self.fields.iter().filter(|f| f.is_local() && f.is_locked());
        let mut locked: Vec<(u32, u32)> = locked.map(|f| (f.start, f.end)).collect();
        /* Of ranges inside each other the outermost, in order. */
        crate::sort::by_key(&mut locked, |&(start, end)| (start, std::cmp::Reverse(end)));
        locked.dedup_by(|next, kept| next.1 <= kept.1);
        self.fields.iter().enumerate().filter(move |(_, f)| {
            let outer = locked.partition_point(|&(start, _)| start <= f.start);
            let within = outer.checked_sub(1).is_some_and(|i| f.end <= locked[i].1);
            f.is_local() && !within
        })
    }

    /// Where the byte `offset` is in `updated`, the same paragraph with other
    /// results in its fields: as far behind the last field in front of it, and
    /// in a result as far from its beginning, if it is that long.
    pub fn offset_after_update(&self, updated: &Paragraph, offset: u32) -> u32 {
        let all = |p: &Paragraph| p.fields.iter().map(|f| (f.start, f.end)).collect();
        let (mut was, mut is): (Vec<_>, Vec<_>) = (all(self), all(updated));
        if was.len() != is.len() {
            /* Those inside a result went with it. */
            (was, is) = (self.outer_results(), updated.outer_results());
        }
        if was.len() != is.len() {
            return updated.snap_offset(offset);
        }
        let pairs = || was.iter().zip(&is);
        let in_front = pairs().filter(|(was, _)| was.1 <= offset);
        let last = in_front.max_by_key(|(was, _)| was.1);
        let at = last.map_or(offset, |(was, is)| is.1 + (offset - was.1));
        let around = pairs().filter(|(was, _)| was.0 < offset && offset < was.1);
        let ends = around.map(|(_, is)| is.1);
        updated.snap_offset(ends.fold(at, u32::min))
    }

    /// The results of the local fields that stand in no other one's, in order.
    fn outer_results(&self) -> Vec<(u32, u32)> {
        let local = self.fields.iter().filter(|f| f.is_local());
        let mut out: Vec<(u32, u32)> = local.map(|f| (f.start, f.end)).collect();
        crate::sort::by_key(&mut out, |&(start, end)| (start, std::cmp::Reverse(end)));
        out.dedup_by(|next, kept| next.1 <= kept.1);
        out
    }
}

/// Whether `p` has a field that is `asked` for, or a text box anchored in it
/// does. A box stands in a box as deep as the readers let it.
fn holds_field(p: &Paragraph, asked: &dyn Fn(&Field) -> bool) -> bool {
    let in_box = |io: &InlineObject| match &io.kind {
        InlineKind::TextBox { story, .. } => {
            let mut found = false;
            for_each_paragraph_deep_slice(&story.body, &mut |_, p| found |= holds_field(p, asked));
            found
        }
        _ => false,
    };
    p.fields.iter().any(asked) || p.inline_objects.iter().any(in_box)
}

fn map_paragraphs_deep(
    blocks: &Vector<Block>,
    f: &impl Fn(&Paragraph) -> Paragraph,
) -> Vector<Block> {
    blocks.iter().map(|b| map_block(b, f, 0)).collect()
}

fn map_paragraphs_deep_slice(blocks: &[Block], f: &impl Fn(&Paragraph) -> Paragraph) -> Vec<Block> {
    blocks.iter().map(|b| map_block(b, f, 0)).collect()
}

/// `f` of a paragraph, and of those in the text boxes anchored in it. A box
/// stands in a box as deep as the readers let it.
fn map_paragraph(p: &Paragraph, f: &impl Fn(&Paragraph) -> Paragraph) -> Paragraph {
    let mut next = f(p);
    for object in next.inline_objects.iter_mut() {
        for story in object.stories_mut() {
            story.body = map_paragraphs_deep_slice(&story.body, f);
        }
    }
    next
}

/// Structural map of one block — table cells at every nesting depth
/// (issue #697), bounded like the other nested walks.
fn map_block(block: &Block, f: &impl Fn(&Paragraph) -> Paragraph, depth: u32) -> Block {
    match block {
        Block::Paragraph(p) => Block::Paragraph(map_paragraph(p, f)),
        Block::Table(t) if depth < crate::MAX_TABLE_NESTING => {
            let mut table = t.clone();
            for row in table.rows.iter_mut() {
                for cell in row.cells.iter_mut() {
                    for nested in cell.blocks.iter_mut() {
                        *nested = map_block(nested, f, depth + 1);
                    }
                }
            }
            Block::Table(table)
        }
        Block::Table(t) => Block::Table(t.clone()),
    }
}

#[cfg(test)]
#[path = "field_code_tests.rs"]
mod field_code_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn render_date_time_picture(picture: &str, env: &FieldEnv) -> Option<String> {
        super::render_date_time_picture(picture, DateCalendar::Gregorian, env)
    }

    fn field(start: u32, end: u32, instr: &str) -> Field {
        Field {
            start,
            end,
            instruction: instr.into(),
            span: None,
            source: None,
        }
    }

    #[test]
    fn instruction_parser_tokenizes_keyword_args_and_switches() {
        let ins = FieldInstruction::parse(" PAGE \\* MERGEFORMAT ");
        assert_eq!(ins.keyword, "PAGE");
        assert!(ins.args.is_empty());
        assert_eq!(ins.switch_arg("*"), Some("MERGEFORMAT"));

        let ins = FieldInstruction::parse("DATE \\@ \"d MMMM yyyy\" \\* MERGEFORMAT");
        assert_eq!(ins.keyword, "DATE");
        assert_eq!(ins.switch_arg("@"), Some("d MMMM yyyy"));
        assert_eq!(ins.switch_arg("*"), Some("MERGEFORMAT"));

        let ins = FieldInstruction::parse("TOC \\o \"1-3\" \\h \\z \\u");
        assert_eq!(ins.keyword, "TOC");
        assert_eq!(ins.switch_arg("o"), Some("1-3"));
        assert!(ins.has_switch("h"));
        assert!(ins.has_switch("z"));
        assert_eq!(ins.switch("u").and_then(|s| s.arg.clone()), None);

        let ins = FieldInstruction::parse("REF my_bookmark \\h");
        assert_eq!(ins.args, vec!["my_bookmark".to_string()]);

        let ins = FieldInstruction::parse("=SUM(ABOVE) \\# \"0.00\"");
        assert_eq!(ins.keyword, "=");
        assert_eq!(ins.args, vec!["SUM(ABOVE)".to_string()]);
        assert_eq!(ins.switch_arg("#"), Some("0.00"));

        let ins = FieldInstruction::parse("filename \\p");
        assert_eq!(ins.keyword, "FILENAME");
        assert!(ins.has_switch("p"));
    }

    /// Issue #1068 — each in the picture and the calendar it asks for; what
    /// the file does not say leaves the cached result alone.
    #[test]
    fn a_date_of_the_file_shows_the_time_the_file_says() {
        let env = FieldEnv {
            date: Some((2027, 1, 1)),
            clock: Some((8, 0)),
            second: Some(0),
            file: FileTimes {
                created: Some(((2026, 12, 24), [19, 30, 5])),
                saved: Some(((2026, 12, 25), [0, 4, 9])),
                printed: None,
            },
            ..FieldEnv::default()
        };
        let shown = |code: &str| field(0, 1, code).typed().evaluate_in(&env);
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(shown("CREATEDATE"), some("12/24/2026 7:30:05 PM"));
        assert_eq!(
            shown("CREATEDATE \\@ \"d MMMM yyyy, HH:mm\" \\* MERGEFORMAT"),
            some("24 December 2026, 19:30")
        );
        assert_eq!(shown("SAVEDATE \\@ \"dd/MM/yyyy\""), some("25/12/2026"));
        assert_eq!(shown("savedate \\h \\@ \"dd/MM/yyyy\""), some("16/07/1448"));
        assert_eq!(shown("PRINTDATE \\@ \"yyyy\""), None);
        assert_eq!(shown("DATE \\@ \"yyyy\""), some("2027"), "the clock's");
        let two = field(0, 1, "CREATEDATE \\h \\u").typed();
        assert!(matches!(two, TypedField::Other { .. }), "{two:?}");
    }

    /// Issue #1068 — DATE asks the clock, the other three the file, wherever
    /// they stand.
    #[test]
    fn a_document_shows_a_time_of_the_file_when_a_field_asks_for_one() {
        let holding = |code: &str| {
            Block::Paragraph(Paragraph {
                text: "x".into(),
                fields: vec![field(0, 1, code)],
                ..Default::default()
            })
        };
        let mut doc = DocumentTree::from_text("x");
        assert!(!doc.shows_file_times());
        doc.blocks[0] = holding("DATE \\@ \"yyyy\"");
        assert!(doc.has_any_fields() && !doc.shows_file_times());
        for code in ["CREATEDATE", "savedate \\@ \"yyyy\"", "PRINTDATE"] {
            let doc = doc.with_updated_header_part("rH", vec![holding(code)]);
            assert!(doc.shows_file_times(), "{code}");
        }
    }

    #[test]
    fn typed_dispatch_and_code_text() {
        let look = NumberLook::Unsaid;
        assert_eq!(field(0, 1, "PAGE").typed(), TypedField::Page { look });
        assert_eq!(
            field(0, 1, "NUMPAGES \\* Arabic").typed(),
            TypedField::NumPages {
                look: NumberLook::Format(crate::PageNumFormat::Decimal)
            }
        );
        assert_eq!(
            field(0, 1, "DATE \\@ \"yyyy\"").typed(),
            TypedField::Date {
                of: DateOf::Now,
                picture: Some("yyyy".into()),
                calendar: DateCalendar::Gregorian,
            }
        );
        assert_eq!(
            field(0, 1, "TIME").typed(),
            TypedField::Time { picture: None }
        );
        assert_eq!(
            field(0, 1, "FILENAME \\p").typed(),
            TypedField::FileName { with_path: true }
        );
        assert_eq!(field(0, 1, "AUTHOR").typed(), TypedField::Author);
        assert_eq!(
            field(0, 1, "TOC \\o \"1-3\"").typed(),
            TypedField::Toc {
                switches: TocSwitches {
                    outline_levels: Some((1, 3)),
                    hyperlinks: false,
                    hide_in_web: false,
                    use_outline_levels: false,
                    ..Default::default()
                }
            }
        );
        assert_eq!(
            field(0, 1, "PAGE \\* MERGEFORMAT").code_text(),
            "{ PAGE \\* MERGEFORMAT }"
        );
    }

    #[test]
    fn evaluate_in_resolves_every_kind_from_the_environment() {
        let env = FieldEnv {
            page: Some(PageContext {
                current: Some((4, "iv".into())),
                total: Some(12),
                texts: PageTexts::default(),
            }),
            date: Some((2026, 9, 1)),
            clock: Some((14, 5)),
            second: None,
            document_name: Some("report.docx".into()),
            author: Some("Ibrahim".into()),
            language: DateLanguage::English,
            file: Default::default(),
        };
        assert_eq!(field(0, 1, "PAGE").evaluate_in(&env).as_deref(), Some("iv"));
        assert_eq!(
            field(0, 1, "NUMPAGES").evaluate_in(&env).as_deref(),
            Some("12")
        );
        assert_eq!(
            field(0, 1, "DATE").evaluate_in(&env).as_deref(),
            Some("9/1/2026")
        );
        assert_eq!(
            field(0, 1, "TIME").evaluate_in(&env).as_deref(),
            Some("2:05 pm")
        );
        assert_eq!(
            field(0, 1, "TIME \\@ \"HH:mm\"")
                .evaluate_in(&env)
                .as_deref(),
            Some("14:05")
        );
        assert_eq!(
            field(0, 1, "FILENAME").evaluate_in(&env).as_deref(),
            Some("report.docx")
        );
        assert_eq!(
            field(0, 1, "AUTHOR").evaluate_in(&env).as_deref(),
            Some("Ibrahim")
        );
        assert_eq!(field(0, 1, "REF x").evaluate_in(&env), None);

        /* Missing inputs leave the cached result standing. */
        let empty = FieldEnv::default();
        assert_eq!(field(0, 1, "PAGE").evaluate_in(&empty), None);
        assert_eq!(field(0, 1, "DATE").evaluate_in(&empty), None);
        assert_eq!(field(0, 1, "TIME").evaluate_in(&empty), None);
        assert_eq!(field(0, 1, "FILENAME").evaluate_in(&empty), None);
        assert_eq!(field(0, 1, "AUTHOR").evaluate_in(&empty), None);
    }

    /// An English environment holding only a date / clock.
    fn at(
        date: Option<(i32, u32, u32)>,
        clock: Option<(u32, u32)>,
        second: Option<u32>,
    ) -> FieldEnv {
        FieldEnv {
            date,
            clock,
            second,
            ..Default::default()
        }
    }

    #[test]
    fn date_time_picture_tokens() {
        let d = Some((2026, 7, 5));
        let c = Some((9, 7));
        let r = |pic: &str, d, c| render_date_time_picture(pic, &at(d, c, None));
        assert_eq!(r("h:mm am/pm", d, c).as_deref(), Some("9:07 am"));
        assert_eq!(
            r("hh:mm AM/PM", d, Some((0, 0))).as_deref(),
            Some("12:00 AM")
        );
        assert_eq!(r("H:m", d, Some((23, 9))).as_deref(), Some("23:9"));
        assert_eq!(r("d/M/yyyy H:mm", d, c).as_deref(), Some("5/7/2026 9:07"));
        /* Issue #695 — a picture whose input is absent renders nothing
        (the cached result stands): time items without a clock, date
        items without a date. */
        assert_eq!(r("d/M/yyyy HH:mm", d, None), None);
        assert_eq!(r("yyyy h", None, c), None);
        /* A picture with no items needs no input at all. */
        assert_eq!(r("'Today'", None, None).as_deref(), Some("Today"));
    }

    /// Issue #695 — every ECMA-376 §17.16.4.1 item, table-driven. Sun 5
    /// Jul 2026 and Fri 27 Nov 2026, 00:46:07 / 13:05:09.
    #[test]
    fn date_time_picture_items_table_issue_695() {
        let jul = Some((2026, 7, 5));
        let nov = Some((2026, 11, 27));
        let night = (Some((0, 46)), Some(7));
        let noon = (Some((13, 5)), Some(9));
        #[allow(clippy::type_complexity)]
        let rows: &[(
            &str,
            Option<(i32, u32, u32)>,
            (Option<(u32, u32)>, Option<u32>),
            &str,
        )] = &[
            /* Day: number, padded number, weekday abbreviation / name. */
            ("d", jul, night, "5"),
            ("dd", jul, night, "05"),
            ("ddd", jul, night, "Sun"),
            ("dddd", jul, night, "Sunday"),
            ("ddddd", nov, night, "Friday27"),
            /* Month: number, padded number, abbreviation / name. */
            ("M", jul, night, "7"),
            ("MM", jul, night, "07"),
            ("MMM", jul, night, "Jul"),
            ("MMMM", jul, night, "July"),
            ("MMMM d, yyyy", nov, night, "November 27, 2026"),
            ("d MMM yyyy", nov, night, "27 Nov 2026"),
            ("dddd, d MMMM", nov, night, "Friday, 27 November"),
            /* Year. */
            ("yy", jul, night, "26"),
            ("yyyy", jul, night, "2026"),
            ("y", jul, night, "26"),
            ("D MMMM YYYY", nov, night, "27 November 2026"),
            ("BB / BBBB", nov, night, "26 / 2026"),
            ("bb / bbbb", nov, night, "69 / 2569"),
            /* Hours (12 / 24), minutes, seconds, meridiem. */
            ("h", jul, noon, "1"),
            ("hh", jul, noon, "01"),
            ("H", jul, noon, "13"),
            ("HH", jul, night, "00"),
            ("m", jul, noon, "5"),
            ("mm", jul, noon, "05"),
            ("s", jul, noon, "9"),
            ("ss", jul, noon, "09"),
            ("h:mm:ss am/pm", nov, night, "12:46:07 am"),
            ("HH:mm:ss AM/PM", nov, noon, "13:05:09 PM"),
            ("h:mm am/pm", nov, noon, "1:05 pm"),
            /* Quoted literals: letters inside are not items; an
            unterminated quote runs to the end. */
            ("d 'de' MMMM", nov, night, "27 de November"),
            ("'Day' d", nov, night, "Day 27"),
            ("d 'of MMMM", nov, night, "27 of MMMM"),
            /* Everything else is literal. */
            ("yyyy-MM-dd", nov, night, "2026-11-27"),
            ("dd.MM.yy", nov, night, "27.11.26"),
            ("[d] ~ Q", nov, night, "[27] ~ Q"),
        ];
        for (picture, date, (clock, second), want) in rows {
            assert_eq!(
                render_date_time_picture(picture, &at(*date, *clock, *second)).as_deref(),
                Some(*want),
                "picture {picture:?}"
            );
        }
        /* Seconds need the clock's seconds. */
        assert_eq!(
            render_date_time_picture("h:mm:ss", &at(nov, Some((1, 2)), None)),
            None
        );
        /* A month outside 1..=12 (an env that bypassed the door) never
        panics: names are refused, numbers print. */
        assert_eq!(
            render_date_time_picture("MMMM", &at(Some((2026, 13, 1)), None, None)),
            None
        );
        assert_eq!(
            render_date_time_picture("dddd", &at(Some((2026, 0, 1)), None, None)),
            None
        );
    }

    /// Issue #695 — the audit's rows: month / weekday names and quoted
    /// literals (ECMA-376 §17.16.4.1). 27 Nov 2026 is a Friday.
    #[test]
    fn date_picture_names_and_quoted_literals_issue_695() {
        let env = FieldEnv {
            date: Some((2026, 11, 27)),
            clock: Some((0, 46)),
            ..Default::default()
        };
        let rows: &[(&str, &str)] = &[
            ("DATE \\@ \"MMMM d, yyyy\"", "November 27, 2026"),
            ("DATE \\@ \"d MMM yyyy\"", "27 Nov 2026"),
            ("DATE \\@ \"dddd, d MMMM\"", "Friday, 27 November"),
            ("DATE \\@ \"d 'de' MMMM\"", "27 de November"),
            ("DATE \\@ \"ddd dd/MM/yy\"", "Fri 27/11/26"),
        ];
        for (instruction, want) in rows {
            assert_eq!(
                field(0, 1, instruction).evaluate_in(&env).as_deref(),
                Some(*want),
                "{instruction}"
            );
        }
    }

    #[test]
    fn atomic_snapping_and_range_expansion() {
        let p = Paragraph {
            text: "Page 12 of 34".into(),
            fields: vec![field(5, 7, "PAGE"), field(11, 13, "NUMPAGES")],
            ..Default::default()
        };
        assert_eq!(p.field_strictly_containing(6).map(|f| f.start), Some(5));
        assert!(p.field_strictly_containing(5).is_none());
        assert!(p.field_strictly_containing(7).is_none());
        assert_eq!(p.snap_offset_out_of_fields(6, true), 7);
        assert_eq!(p.snap_offset_out_of_fields(6, false), 5);
        assert_eq!(p.snap_offset_out_of_fields(3, true), 3);
        assert_eq!(p.snap_offset_nearest(12), 11);
        assert_eq!(p.expand_range_over_fields(6, 12), (5, 13));
        assert_eq!(p.expand_range_over_fields(0, 5), (0, 5));
        assert_eq!(p.field_index_at(6), Some(0));
        assert_eq!(p.field_index_at(7), Some(0));
        assert_eq!(p.field_index_at(11), Some(1));
        assert_eq!(p.field_index_at(2), None);
        assert!(p.field_exactly(5, 7).is_some());
        assert!(p.field_exactly(5, 8).is_none());
    }

    #[test]
    fn code_view_derivation_and_offset_maps_are_inverse_outside_fields() {
        let p = Paragraph {
            text: "Page 12 of 34".into(),
            fields: vec![field(5, 7, "PAGE"), field(11, 13, "NUMPAGES")],
            ..Default::default()
        };
        let cv = p.with_field_codes();
        assert_eq!(cv.text, "Page { PAGE } of { NUMPAGES }");
        assert_eq!((cv.fields[0].start, cv.fields[0].end), (5, 13));
        assert_eq!((cv.fields[1].start, cv.fields[1].end), (17, 29));
        for off in [0u32, 3, 5, 7, 8, 11, 13] {
            let d = p.source_offset_to_code_view(off);
            assert_eq!(p.code_view_offset_to_source(d), off, "round trip at {off}");
        }
        assert_eq!(p.source_offset_to_code_view(7), 13);
        assert_eq!(p.source_offset_to_code_view(13), 29);
        assert_eq!(p.code_view_offset_to_source(17), 11);
        /* Strictly-inside offsets land on the far boundary. */
        assert_eq!(p.source_offset_to_code_view(6), 13);
        assert_eq!(p.code_view_offset_to_source(9), 7);
        /* A field-free paragraph is the identity. */
        let plain = Paragraph {
            text: "abc".into(),
            ..Default::default()
        };
        assert_eq!(plain.with_field_codes().text, "abc");
        assert_eq!(plain.source_offset_to_code_view(2), 2);
    }

    #[test]
    fn restamp_pass_visits_body_and_parts_and_stays_byte_stable_when_unchanged() {
        let mut doc = DocumentTree::from_text("Page 9 end");
        doc.blocks[0] = Block::Paragraph(Paragraph {
            text: "Page 9 end".into(),
            fields: vec![field(5, 6, "PAGE")],
            source_xml: Some(b"<w:p/>".to_vec()),
            ..Default::default()
        });
        let doc = doc.with_updated_footer_part(
            "rF",
            vec![Block::Paragraph(Paragraph {
                text: "by X".into(),
                fields: vec![field(3, 4, "AUTHOR")],
                ..Default::default()
            })],
        );
        let mut visited: Vec<String> = Vec::new();
        let out = doc.restamp_fields(&mut |site| {
            visited.push(format!("{:?}/{}", site.story, site.index));
            match site.field.keyword().as_str() {
                "PAGE" => Some("9".into()), /* unchanged → no dirtying */
                "AUTHOR" => Some("Ibrahim".into()),
                _ => None,
            }
        });
        assert_eq!(visited, vec!["Body/0", "Footer(\"rF\")/0"]);
        let body = out.paragraph_at_path(&BlockPath::top(0)).unwrap();
        assert_eq!(body.text, "Page 9 end");
        assert!(
            !body.dirty,
            "an unchanged result must not dirty the paragraph"
        );
        assert!(body.source_xml.is_some());
        let Block::Paragraph(fp) = &out.footers["rF"][0] else {
            panic!()
        };
        assert_eq!(fp.text, "by Ibrahim");
        assert_eq!((fp.fields[0].start, fp.fields[0].end), (3, 10));
        assert!(fp.dirty);

        /* Environment convenience: FILENAME/AUTHOR/DATE resolve, PAGE is left alone. */
        let env = FieldEnv {
            author: Some("Zed".into()),
            ..Default::default()
        };
        let out2 = doc.restamp_fields_with_env(&env);
        let Block::Paragraph(fp2) = &out2.footers["rF"][0] else {
            panic!()
        };
        assert_eq!(fp2.text, "by Zed");
        assert_eq!(
            out2.paragraph_at_path(&BlockPath::top(0)).unwrap().text,
            "Page 9 end"
        );
    }

    #[test]
    fn set_field_instruction_replaces_code_and_keeps_result() {
        let mut doc = DocumentTree::from_text("Page 9 end");
        doc.blocks[0] = Block::Paragraph(Paragraph {
            text: "Page 9 end".into(),
            fields: vec![field(5, 6, "PAGE")],
            ..Default::default()
        });
        let at = LogicalPos::new(BlockPath::top(0), 6);
        let out = doc
            .set_field_instruction(at.clone(), " NUMPAGES ")
            .expect("field at caret");
        let p = out.paragraph_at_path(&BlockPath::top(0)).unwrap();
        assert_eq!(p.text, "Page 9 end");
        assert_eq!(p.fields[0].instruction, "NUMPAGES");
        assert!(p.dirty);
        assert!(doc.set_field_instruction(at.clone(), "   ").is_none());
        assert!(
            doc.set_field_instruction(LogicalPos::new(BlockPath::top(0), 2), "X")
                .is_none()
        );
    }

    #[test]
    fn set_field_instruction_at_is_index_addressed() {
        let mut doc = DocumentTree::from_text("Page 9 of 12");
        doc.blocks[0] = Block::Paragraph(Paragraph {
            text: "Page 9 of 12".into(),
            fields: vec![field(5, 6, "PAGE"), field(10, 12, "NUMPAGES")],
            ..Default::default()
        });
        let out = doc
            .set_field_instruction_at(&BlockPath::top(0), 1, "NUMPAGES \\* Arabic")
            .expect("second field");
        let p = out.paragraph_at_path(&BlockPath::top(0)).unwrap();
        assert_eq!(p.fields[0].instruction, "PAGE");
        assert_eq!(p.fields[1].instruction, "NUMPAGES \\* Arabic");
        assert_eq!(p.text, "Page 9 of 12");
        assert!(
            doc.set_field_instruction_at(&BlockPath::top(0), 2, "X")
                .is_none()
        );
        assert!(
            doc.set_field_instruction_at(&BlockPath::top(0), 0, " ")
                .is_none()
        );
        assert!(
            doc.set_field_instruction_at(&BlockPath::top(3), 0, "X")
                .is_none()
        );
    }

    #[test]
    fn to_code_view_transforms_body_and_parts() {
        let mut doc = DocumentTree::from_text("p 1");
        doc.blocks[0] = Block::Paragraph(Paragraph {
            text: "p 1".into(),
            fields: vec![field(2, 3, "PAGE")],
            ..Default::default()
        });
        let doc = doc.with_updated_header_part(
            "rH",
            vec![Block::Paragraph(Paragraph {
                text: "of 3".into(),
                fields: vec![field(3, 4, "NUMPAGES")],
                ..Default::default()
            })],
        );
        assert!(doc.has_any_fields());
        let cv = doc.to_code_view();
        assert_eq!(
            cv.paragraph_at_path(&BlockPath::top(0)).unwrap().text,
            "p { PAGE }"
        );
        let Block::Paragraph(hp) = &cv.headers["rH"][0] else {
            panic!()
        };
        assert_eq!(hp.text, "of { NUMPAGES }");
        assert!(!DocumentTree::from_text("plain").has_any_fields());
    }

    /// Issue #1425 — the codes stand in the notes and in the text boxes too:
    /// the geometry of these stories is read back from codes like any other.
    #[test]
    fn to_code_view_transforms_notes_and_text_boxes() {
        use crate::{InlineKind, InlineObject, NoteKind, TextBoxStory};
        let numbered = |text: &str| {
            let end = text.len() as u32;
            Block::Paragraph(Paragraph {
                text: text.into(),
                fields: vec![field(end - 1, end, "PAGE")],
                ..Default::default()
            })
        };
        let boxed = |body: Vec<Block>| {
            let story = TextBoxStory {
                body,
                ..Default::default()
            };
            Block::Paragraph(Paragraph {
                text: "\u{FFFC}".into(),
                inline_objects: vec![InlineObject {
                    at: 0,
                    kind: InlineKind::TextBox {
                        story: Box::new(story),
                        width_emu: 914_400,
                        height_emu: 914_400,
                    },
                    anchor: None,
                    source_xml: None,
                    drawing: None,
                    look: None,
                }],
                ..Default::default()
            })
        };
        let in_box = |block: &Block| {
            let object = &block.as_paragraph().expect("text").inline_objects[0];
            object.stories().next().expect("a text box").body.clone()
        };
        let said = |block: &Block| block.as_paragraph().expect("text").text.clone();

        let mut doc = DocumentTree::from_text("text");
        doc.blocks[0] = boxed(vec![numbered("box 1"), boxed(vec![numbered("inner 2")])]);
        doc.set_note_story(NoteKind::Footnote, 1, vec![numbered("foot 3")]);
        doc.set_note_story(NoteKind::Endnote, 1, vec![numbered("end 4")]);
        let view = doc.to_code_view();
        let outer = in_box(&view.blocks[0]);
        assert_eq!(said(&outer[0]), "box { PAGE }");
        assert_eq!(said(&in_box(&outer[1])[0]), "inner { PAGE }");
        for (kind, codes) in [
            (NoteKind::Footnote, "foot { PAGE }"),
            (NoteKind::Endnote, "end { PAGE }"),
        ] {
            assert_eq!(said(&view.note_stories(kind)[&1].body[0]), codes);
        }
        assert_eq!(said(&in_box(&doc.blocks[0])[0]), "box 1", "the document");
    }
}
