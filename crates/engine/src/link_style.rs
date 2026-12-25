//! Issue #846 — what makes a link LOOK like a link.
//!
//! Word dresses a link's text in the character style `Hyperlink` (the theme's
//! link colour and a single underline) and in nothing else; a link the reader
//! has followed is saved in `FollowedHyperlink`. A run names its style and
//! holds nothing of it (issue #801, [`crate::char_styles`]), so the look goes
//! on by naming the style and taking what the run says itself about the same
//! properties out of its way, and comes off by naming none. The style is the
//! document's own, or Word's definition when it has none yet
//! ([`DocumentTree::with_char_style_for`]); making a link then writes that
//! definition into `styles.xml`, as Word does.
//!
//! Text can also be NEXT to a link: typed at either end of one it stays
//! outside the link (`text_remap`'s range rule), and once a link is removed
//! its text is plain text. Neither may keep looking like a link. The look is
//! the link style's when the run names it; Google Docs and web pages write a
//! link's colour and underline straight onto the run instead, and then both
//! come from the text beside the link ([`Paragraph::unlinked_style`]). A
//! document can also dress its links in a character style of another name
//! (LibreOffice's `Internet Link`): that style goes too, or the file gives the
//! text the look back.

use crate::char_styles::{CharacterStyle, CharacterStyles, fold_character_style};
use crate::{DocumentTree, LogicalPos, Paragraph, SpanStyle, UnderlineStyle};

/// Word's name of the style of a link, and of one that was followed: a
/// built-in keeps its English name whatever id the document gives it.
const LINK: &str = "Hyperlink";
const FOLLOWED_LINK: &str = "FollowedHyperlink";

/// The colour of a link where no theme names one (`Hyperlink` in Word's
/// built-in definition, and the colour a link without formatting is painted
/// in).
pub const LINK_COLOR: [u8; 4] = [0x05, 0x63, 0xC1, 0xFF];

/// The look a link's character style gives its text.
#[derive(Debug, Clone, Default)]
pub(crate) struct LinkLook {
    /// `w:styleId`: `Hyperlink`, or what this document calls it.
    id: String,
    /// What the style gives: its `basedOn` chain folded root-first, without
    /// the document defaults.
    run: SpanStyle,
    /// The look of a link that was already followed (`FollowedHyperlink`).
    pub(crate) followed: bool,
}

impl LinkLook {
    /// `text` as link text: the look over it, the rest of its formatting kept.
    pub(crate) fn put_on(&self, text: SpanStyle) -> SpanStyle {
        SpanStyle {
            char_style: Some(self.id.clone()),
            ..self.cleared(&text, false)
        }
    }

    /// `text` (a run in this style) out of it. What the run says itself is its
    /// own and stays — bold, another colour —, but for what only repeats the
    /// style, as some programs write every link.
    fn take_off(&self, text: &SpanStyle) -> SpanStyle {
        SpanStyle {
            char_style: None,
            ..self.cleared(text, true)
        }
    }

    /// `text` without its own word on the properties the style gives: on each
    /// of them, or only where it `repeats` the style.
    fn cleared(&self, text: &SpanStyle, repeats: bool) -> SpanStyle {
        let mut out = text.clone();
        macro_rules! drop_given {
            ($($field:ident),+ $(,)?) => { $(
                if self.run.$field.is_some() && (!repeats || out.$field == self.run.$field) {
                    out.$field = None;
                }
            )+ };
        }
        /* Exhaustive: a new `SpanStyle` field does not compile here until it
        is known to come off with the style. */
        let SpanStyle {
            font_size: _,
            font_size_cs: _,
            color,
            bold: _,
            bold_cs: _,
            italic: _,
            italic_cs: _,
            underline: _,
            strike: _,
            bg_color,
            bg_pattern,
            highlight: _,
            font_family: _,
            font_family_cs: _,
            char_style: _,
            caps: _,
            small_caps: _,
            vert_align: _,
            raw_font_family: _,
            font_theme: _,
            grab_bag: _,
            font_bindings: _,
            color_theme,
            lang: _,
            typography: _,
            vanish: _,
            advanced,
            letters,
            /* No character style says it (issue #852). */
            rtl: _,
        } = &self.run;
        out.advanced = out.advanced.beyond(*advanced);
        out.letters = out.letters.beyond(letters);
        drop_given!(
            font_size,
            font_size_cs,
            bold,
            bold_cs,
            italic,
            italic_cs,
            underline,
            strike,
            highlight,
            font_family,
            font_family_cs,
            caps,
            small_caps,
            vert_align,
            raw_font_family,
            font_theme,
            grab_bag,
            font_bindings,
            lang,
            vanish,
        );
        /* One `<w:shd>`. */
        if (bg_color.is_some() || bg_pattern.is_some())
            && (!repeats || (&out.bg_color, &out.bg_pattern) == (bg_color, bg_pattern))
        {
            out.bg_color = None;
            out.bg_pattern = None;
        }
        /* `w:val` and the theme reference are ONE colour. */
        if (color.is_some() || color_theme.is_some())
            && (!repeats || (&out.color, &out.color_theme) == (color, color_theme))
        {
            out.color = None;
            out.color_theme = None;
        }
        out
    }
}

/// The document's character style that is Word's built-in `name`: by its id,
/// else by its `<w:name>` (the smallest id of several).
fn builtin_in<'a>(styles: &'a CharacterStyles, name: &str) -> Option<&'a CharacterStyle> {
    styles.get(name).or_else(|| {
        let named = |s: &&CharacterStyle| s.name.eq_ignore_ascii_case(name);
        styles.values().filter(named).min_by(|a, b| a.id.cmp(&b.id))
    })
}

impl DocumentTree {
    /// The character style this document's links are shown in, when it has
    /// one.
    pub fn link_style(&self) -> Option<&CharacterStyle> {
        builtin_in(&self.char_styles, LINK)
    }

    /// The tree with a link style, and its look: the document's own, else
    /// Word's built-in definition, added.
    pub(crate) fn with_link_look(&self) -> (Self, LinkLook) {
        let (doc, id) = self.with_char_style_for(LINK);
        let look = look_of(&doc.char_styles, &id).unwrap_or_default();
        (doc, look)
    }

    /// The formatting text typed at `at` gets, before any sticky formatting
    /// ([`Paragraph::typing_style_beside_links`]).
    pub fn typing_style_at(&self, at: &LogicalPos) -> SpanStyle {
        self.paragraph_at_path(&at.path)
            .map_or_else(SpanStyle::default, |p| {
                p.typing_style_beside_links(at.offset, &self.char_styles)
            })
    }
}

/// The look of the character style `id`, when links are shown in it.
fn look_of(styles: &CharacterStyles, id: &str) -> Option<LinkLook> {
    let is = |name: &str| builtin_in(styles, name).is_some_and(|s| s.id == id);
    let followed = is(FOLLOWED_LINK);
    (followed || is(LINK)).then(|| LinkLook {
        id: id.to_owned(),
        run: fold_character_style(styles, id)
            .unwrap_or_default()
            .into_owned(),
        followed,
    })
}

/// The look (followed or not) of the link style a run's formatting names.
pub(crate) fn link_look_of(text: &SpanStyle, styles: &CharacterStyles) -> Option<LinkLook> {
    look_of(styles, text.char_style.as_deref()?)
}

impl Paragraph {
    /// `text` — the formatting of a character of the link `[start, end)` — as
    /// text that is not in the link has it (module docs). `styles` are the
    /// document's ([`DocumentTree::char_styles`]).
    pub(crate) fn unlinked_style(
        &self,
        (start, end): (u32, u32),
        text: SpanStyle,
        styles: &CharacterStyles,
    ) -> SpanStyle {
        if let Some(look) = link_look_of(&text, styles) {
            return look.take_off(&text);
        }
        let underlined = text.underline.is_some_and(|u| u != UnderlineStyle::None);
        let colored = text.named_color().is_some() || text.color_theme.is_some();
        if !(underlined && colored) {
            return text;
        }
        let beside = self.style_beside_link(start, end);
        /* Whether the look is the run's own or its character style's is not
        known here: a span holds both folded together. A style the text beside
        the link is in as well is not what makes a link of it. Without the
        style everything else it gave stays, as the text's own formatting. */
        let char_style = text
            .char_style
            .filter(|s| beside.char_style.as_ref() == Some(s));
        SpanStyle {
            color: beside.color,
            color_theme: beside.color_theme,
            underline: beside.underline,
            char_style,
            ..text
        }
    }

    /// The formatting of the character at byte `at` without the look of the
    /// link it is in: what text that takes its place has when it is in no
    /// link.
    pub fn unlinked_style_at(&self, at: u32, styles: &CharacterStyles) -> SpanStyle {
        let style = self.style_at(at);
        match self.link_over(at) {
            Some(link) => self.unlinked_style(link, style, styles),
            None => style,
        }
    }

    /// [`Self::typing_style_at`], and at either end of a link — where typed
    /// text is not part of it — without the link's look.
    pub fn typing_style_beside_links(&self, offset: u32, styles: &CharacterStyles) -> SpanStyle {
        let style = self.typing_style_at(offset);
        match self.link_left_behind(offset) {
            Some(link) => self.unlinked_style(link, style, styles),
            None => style,
        }
    }

    /// `true` when text inserted at `offset` becomes part of a link: only
    /// strictly inside one.
    pub fn typing_joins_link(&self, offset: u32) -> bool {
        self.links()
            .iter()
            .any(|l| l.start < offset && offset < l.end)
    }

    /// The link the character at byte `at` is in. The link of an object itself
    /// gives no character a look.
    pub fn link_over(&self, at: u32) -> Option<(u32, u32)> {
        let links = self.links().into_iter();
        let mut over = links.filter(|l| l.start <= at && at < l.end && !l.is_drawing());
        over.next().map(|l| (l.start, l.end))
    }

    /// The link whose formatting text typed at `offset` would continue
    /// without being in it: the donor character ([`Self::typing_donor`]) is
    /// in a link, the insertion point is not.
    pub(crate) fn link_left_behind(&self, offset: u32) -> Option<(u32, u32)> {
        let at = self.snap_offset(offset);
        self.link_over(self.typing_donor(at)?)
            .filter(|&(start, end)| at <= start || end <= at)
    }

    /// The formatting of the text next to the link `[start, end)`: the
    /// character after it, else the one before it. An object's or another
    /// link's formatting says nothing about plain text; with no text beside
    /// the link this is no formatting.
    fn style_beside_link(&self, start: u32, end: u32) -> SpanStyle {
        let links = self.links();
        let plain = |at: u32| {
            !links.iter().any(|l| l.start <= at && at < l.end)
                && !self.inline_objects.iter().any(|o| o.at == at)
        };
        let after = (end < self.text.len() as u32).then_some(end);
        let before = (start > 0).then(|| self.prev_offset(start));
        after
            .into_iter()
            .chain(before)
            .find(|&at| plain(at))
            .map_or_else(SpanStyle::default, |at| self.style_at(at))
    }
}
