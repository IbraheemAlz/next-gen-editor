//! What a person sets by hand, and what stays of it in the document (issues
//! #1143, #1146, #1199).
//!
//! **One question decides ([`settled`]): what would it show without a value of
//! its own?**
//! - It shows what was asked for as it is: nothing is touched, no undo step.
//! - It would show it without a value: its own goes. Ctrl+I twice leaves the
//!   text as if nothing had happened, and a style chosen or changed later
//!   reaches it.
//! - Else the value is written, "off" too: over a style that says "on" it is
//!   the only thing that says so.
//!
//! "Without" is everything below the value: the document's defaults, the style
//! of the table around it, the paragraph's style, the character style, the
//! list. Only what a command names is asked about; whatever else a file says
//! stays as it says it. Text goes through [`Look::set_by_hand`], a paragraph
//! through [`crate::ParagraphPatch`]. A look the file does not say, only a
//! program assumes, answers nothing: what is asked for is written (issue
//! #1480, [`DocumentTree::look_is_assumed`]).
//!
//! What "off" is, in the model and in the file:
//!
//! | property | model | file |
//! |---|---|---|
//! | bold, italic, strikethrough, capitals, hidden | `Some(false)` | `w:val="0"` |
//! | underline; super / subscript | `None`; `Baseline` | `none`; `baseline` |
//! | character spacing, scale, position | 0, 100, 0 | the number |
//! | highlight; shading behind text or a paragraph | [`NO_COLOR`] | `none`; `clear`, both `auto` |
//! | colour of text | [`AUTOMATIC`] | `auto` |
//! | page break before, keep with next, keep lines, widow control, no space between one style, no line numbers, no hyphens | `Some(false)` | `w:val="0"` |
//! | alignment; direction | `Start`; `Ltr` | `left`; `w:val="0"` |
//! | outline level | 9 | `9` |
//! | line spacing | 240 | `240`, `auto` |
//! | gaps, indents, part by part | an explicit zero | `0` |
//! | a border | a `none` stroke ([`crate::direct_borders`]) | `none` |
//! | a tab stop | `TabKind::Clear` ([`crate::tab_stops`]) | `clear` |
//! | a list | `numId` 0 ([`StyleCascade::bind_list`]) | `0` |
//! | the style | none, for the default one | no `<w:pStyle>` |
//!
//! [`AUTOMATIC`]: crate::text_ground::AUTOMATIC

use crate::table_style::CellCascades;
use crate::text_ground::{NO_COLOR, painted};
use crate::theme::{FontBinding, RunFontBindings};
use crate::tracked_format::Look;
use crate::{
    DocumentTree, FontFamily, LogicalPos, Shade, SpanStyle, StyleCascade, mutate_format_in_top,
    order_positions,
};

/// What becomes of the value something has of its own.
pub(crate) enum Own {
    /// It stays as it is.
    Stays,
    /// It goes, and what lies beneath shows.
    Goes,
    /// It is what was asked for.
    Is,
}

/// The rule (module docs) for something that shows `shown`, and `beneath`
/// without a value of its own.
pub(crate) fn settled<T: PartialEq>(want: &T, shown: &T, beneath: &T) -> Own {
    if want == shown {
        Own::Stays
    } else if want == beneath {
        Own::Goes
    } else {
        Own::Is
    }
}

/// A font by its name: a tool says it in lower case with hyphens, a file as its
/// author spelled it.
fn name_of(font: &FontFamily) -> String {
    crate::slugify_font_name(font.display_name())
}

/// The font a level names for Latin text; `None` where it leaves that to the
/// theme (the same face today, another one with another theme).
fn latin_name(s: &SpanStyle) -> Option<(Option<String>, &Option<String>)> {
    let slots = s.font_bindings.as_deref();
    let slots = slots.map(|b| [&b.ascii, &b.h_ansi]);
    let by_theme = s.font_theme.is_some() || slots.is_some_and(|b| b.into_iter().any(is_theme));
    (!by_theme).then(|| (s.font_family.as_ref().map(name_of), &s.raw_font_family))
}

/// [`latin_name`] for complex-script text.
fn complex_name(s: &SpanStyle) -> Option<String> {
    let by_theme = s.font_bindings.as_deref().is_some_and(|b| is_theme(&b.cs));
    let named = s.font_family_cs.as_ref().filter(|_| !by_theme);
    named.map(name_of)
}

fn is_theme(slot: &Option<FontBinding>) -> bool {
    matches!(slot, Some(FontBinding::Theme(_)))
}

/// `out` with the font slots `take` names as `from` has them.
fn slots_of(
    out: &mut SpanStyle,
    from: &SpanStyle,
    take: fn(&mut RunFontBindings, RunFontBindings),
) {
    let mut slots = out.font_bindings.take().map(|b| *b).unwrap_or_default();
    take(
        &mut slots,
        from.font_bindings.as_deref().cloned().unwrap_or_default(),
    );
    out.font_bindings = (!slots.is_empty()).then(|| Box::new(slots));
}

impl Look<'_> {
    /// What text that says `own` for itself says after a person gave it
    /// `patch`: property by property as the module docs have it.
    pub(crate) fn set_by_hand(&self, mut own: SpanStyle, patch: &SpanStyle) -> SpanStyle {
        /* Every property is asked about below, but for what no hand sets as a
        value of its own: the name of a style, the mark of the direction
        (`run_direction`), the language (it goes to its own letters,
        `text_language`), what the reader keeps as it was. */
        let SpanStyle {
            font_size: _,
            font_size_cs: _,
            color: _,
            color_theme: _,
            bold: _,
            bold_cs: _,
            italic: _,
            italic_cs: _,
            underline: _,
            strike: _,
            bg_color: _,
            bg_pattern: _,
            highlight: _,
            font_family: _,
            raw_font_family: _,
            font_theme: _,
            font_bindings: _,
            font_family_cs: _,
            caps: _,
            small_caps: _,
            vert_align: _,
            vanish: _,
            advanced: _,
            letters: _,
            char_style: _,
            rtl: _,
            lang: _,
            typography: _,
            grab_bag: _,
        } = patch;
        let mut out = own.clone().formatted_with(patch.clone());
        let named = out.char_style.clone();
        let in_style = |s: SpanStyle| SpanStyle {
            char_style: named.clone(),
            ..s
        };
        let shown = self.said_of(&in_style(own.clone()));
        let beneath = self.said_of(&in_style(SpanStyle::default()));
        macro_rules! settle {
            ($($($f:ident).+;)*) => { $(
                if patch.$($f).+.is_some() {
                    match settled(&out.$($f).+, &shown.$($f).+, &beneath.$($f).+) {
                        Own::Stays => out.$($f).+ = own.$($f).+.take(),
                        Own::Goes => out.$($f).+ = None,
                        Own::Is => {}
                    }
                }
            )* };
        }
        settle! {
            font_size; font_size_cs;
            bold; bold_cs; italic; italic_cs; strike; caps; small_caps; vanish;
            underline; vert_align;
            advanced.spacing_twips; advanced.scale_pct; advanced.position_half_pt;
            letters.double_strike; letters.border; letters.emphasis;
            letters.outline; letters.shadow; letters.emboss; letters.imprint;
            typography.kern_from_half_pt; typography.ligatures;
            highlight;
        }
        if patch.letters.says_line_color() {
            let said = |s: &SpanStyle| (s.letters.line_color, s.letters.line_color_theme.clone());
            let own = &mut own.letters;
            let set = match settled(&said(&out), &said(&shown), &said(&beneath)) {
                Own::Stays => Some((own.line_color, own.line_color_theme.take())),
                Own::Goes => Some((None, None)),
                Own::Is => None,
            };
            if let Some(set) = set {
                (out.letters.line_color, out.letters.line_color_theme) = set;
            }
        }
        /* The colour is the line's: it goes with it. */
        let taken = patch.underline.is_some_and(|line| !line.is_visible());
        if taken && !patch.letters.says_line_color() {
            (out.letters.line_color, out.letters.line_color_theme) = (None, None);
        }
        /* `<w:u>` says the colour beside the kind: a line of its own colour stays
        its own, also where the style has one of that kind. */
        if out.letters.says_line_color() && out.underline.is_none() {
            let line = patch.underline.or(shown.underline);
            out.underline = line.or(Some(crate::UnderlineStyle::None));
        }
        if patch.bg_color.is_some() || patch.bg_pattern.is_some() {
            let said = |s: &SpanStyle| (s.bg_color, s.bg_pattern.clone());
            match settled(&said(&out), &said(&shown), &said(&beneath)) {
                Own::Stays => {
                    (out.bg_color, out.bg_pattern) = (own.bg_color, own.bg_pattern.take())
                }
                Own::Goes => (out.bg_color, out.bg_pattern) = (None, None),
                Own::Is => {}
            }
        }
        if patch.says_color() {
            let said = |s: &SpanStyle| (s.color, s.color_theme.clone());
            match settled(&said(&out), &said(&shown), &said(&beneath)) {
                Own::Stays => (out.color, out.color_theme) = (own.color, own.color_theme.take()),
                Own::Goes => (out.color, out.color_theme) = (None, None),
                Own::Is => {}
            }
        }
        let latin = (patch.font_bindings.is_none() && patch.names_latin_family()).then(|| {
            settled(
                &latin_name(&out),
                &latin_name(&shown),
                &latin_name(&beneath),
            )
        });
        let complex =
            (patch.font_bindings.is_none() && patch.font_family_cs.is_some()).then(|| {
                settled(
                    &complex_name(&out),
                    &complex_name(&shown),
                    &complex_name(&beneath),
                )
            });
        let nothing = SpanStyle::default();
        let font = |ends: Option<Own>| match ends {
            Some(Own::Stays) => Some(&own),
            Some(Own::Goes) => Some(&nothing),
            Some(Own::Is) | None => None,
        };
        if let Some(from) = font(latin) {
            slots_of(&mut out, from, |to, from| {
                (to.ascii, to.h_ansi) = (from.ascii, from.h_ansi);
            });
            out.font_family = from.font_family.clone();
            out.raw_font_family = from.raw_font_family.clone();
            out.font_theme = from.font_theme.clone();
        }
        if let Some(from) = font(complex) {
            slots_of(&mut out, from, |to, from| to.cs = from.cs);
            out.font_family_cs = from.font_family_cs.clone();
        }
        if !patch.typography.is_unset() {
            out.drop_stale_typography();
        }
        out
    }
}

impl StyleCascade<'_> {
    /// The style a paragraph names to be in `style_id`: none for the default
    /// one, which it is in without a word (Word writes no `<w:pStyle>` then).
    pub fn named_style(&self, style_id: Option<String>) -> Option<String> {
        let default = self.default_style().map(|s| s.id.as_str());
        style_id.filter(|id| default != Some(id))
    }
}

impl DocumentTree {
    /// Set the shading (`<w:shd>`) of every paragraph the range reaches by
    /// hand; `None` or a transparent colour is "No Color". `None` when each of
    /// them shows it already (issue #783). It is asked of the colour one sees,
    /// so the colour of the theme a paragraph names stays its own; a colour
    /// picked takes the place of a pattern, as Word's shading button does it.
    pub fn try_set_paragraph_shading(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        color: Option<[u8; 4]>,
    ) -> Option<Self> {
        let want = painted(color);
        let theme = self.theme.as_deref();
        let (start, end) = order_positions(start, end);
        let paths = self.range_paragraph_paths(&start, &end);
        let cascade = self.style_cascade();
        let mut places = CellCascades::of(self);
        let mut blocks = self.blocks.clone();
        mutate_format_in_top(&mut blocks, &paths, |k, para| {
            let here = places.at(&paths[k]);
            let defaults = &self.style_defaults;
            let shown = here.cell_props(para, defaults);
            let shown = shown.as_ref().unwrap_or(&para.props).shade(theme);
            let beneath = here.para(defaults, para.style_id.as_deref()).shade(theme);
            let own = match settled(&want.map(Shade::from), &shown, &beneath) {
                Own::Stays => return,
                Own::Goes => None,
                Own::Is => Some(want.unwrap_or(NO_COLOR)),
            };
            let direct = &mut para.direct_overrides;
            (direct.shading, direct.shading_pattern) = (own, None);
            cascade.recompute(para, defaults);
        })
        .then(|| self.with_blocks(blocks))
    }
}
