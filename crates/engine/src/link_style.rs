//! Issue #846 — what makes a link LOOK like a link.
//!
//! Word dresses a link's text in the character style `Hyperlink` (the theme's
//! link colour and a single underline) and in nothing else; a link the reader
//! has followed is saved in `FollowedHyperlink`. A span holds a character
//! style's properties folded together with the run's own, next to the style id
//! ([`SpanStyle::char_style`]), so putting the look on and taking it off again
//! needs to know what the style itself gives: [`LinkStyle`], read from the
//! document's `styles.xml`, or Word's own definition when the document has
//! none yet (issue #785's rule for the built-in paragraph styles). Making a
//! link then writes that definition into `styles.xml`, as Word does.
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

use serde::{Deserialize, Serialize};

use crate::{DocumentTree, LogicalPos, Paragraph, SpanStyle, ThemeColorRef, UnderlineStyle};

/// The colour of a link where no theme names one (`Hyperlink` in Word's
/// built-in definition, and the colour a link without formatting is painted
/// in).
pub const LINK_COLOR: [u8; 4] = [0x05, 0x63, 0xC1, 0xFF];

/// A character style links are shown in.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct LinkStyle {
    /// `w:styleId`: `Hyperlink`, or what this document calls it.
    pub id: String,
    /// What the style gives: its `basedOn` chain folded root-first, without
    /// the document defaults, no unmodeled children.
    pub run: SpanStyle,
    /// The style of a link that was already followed (`FollowedHyperlink`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub followed: bool,
}

impl LinkStyle {
    /// `text` as link text: the look over it, the rest of its formatting kept.
    pub(crate) fn put_on(&self, text: SpanStyle) -> SpanStyle {
        SpanStyle {
            char_style: Some(self.id.clone()),
            ..text.merged_with(self.run.clone())
        }
    }

    /// `text` (a run in this style) without what the style gives it. What the
    /// run sets differently — bold, another colour — is its own and stays.
    fn take_off(&self, text: &SpanStyle) -> SpanStyle {
        let mut out = text.clone();
        macro_rules! drop_given {
            ($($field:ident),+ $(,)?) => { $(
                if self.run.$field.is_some() && out.$field == self.run.$field {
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
            bg_color: _,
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
            vanish: _,
            advanced,
        } = &self.run;
        out.advanced = out.advanced.beyond(*advanced);
        drop_given!(
            font_size,
            font_size_cs,
            bold,
            bold_cs,
            italic,
            italic_cs,
            underline,
            strike,
            bg_color,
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
        /* `w:val` and the theme reference are ONE colour. */
        if (color.is_some() || color_theme.is_some())
            && (&out.color, &out.color_theme) == (color, color_theme)
        {
            out.color = None;
            out.color_theme = None;
        }
        out.char_style = None;
        out
    }
}

impl DocumentTree {
    /// The style this document's links are shown in, when it has one.
    pub fn link_style(&self) -> Option<&LinkStyle> {
        self.link_styles.iter().find(|s| !s.followed)
    }

    /// The tree with a link style, and that style: the document's own, else
    /// Word's built-in definition, added.
    pub fn with_link_style(&self) -> (Self, LinkStyle) {
        if let Some(style) = self.link_style() {
            return (self.clone(), style.clone());
        }
        let theme_color = ThemeColorRef {
            color: "hyperlink".into(),
            ..Default::default()
        };
        /* `w:val` is what a reader without theme support shows: the colour
        the theme gives. */
        let color = self
            .theme
            .as_deref()
            .and_then(|t| t.resolve_color(&theme_color))
            .unwrap_or(LINK_COLOR);
        /* Style ids are unique across every kind of style. */
        let mut id = String::from("Hyperlink");
        let mut n = 0;
        while self.styles.contains_key(&id)
            || self.table_styles.contains_key(&id)
            || self.link_styles.iter().any(|s| s.id == id)
        {
            n += 1;
            id = format!("Hyperlink{n}");
        }
        let style = LinkStyle {
            id,
            run: SpanStyle {
                color: Some(color),
                color_theme: Some(Box::new(theme_color)),
                underline: Some(UnderlineStyle::Single),
                ..Default::default()
            },
            followed: false,
        };
        let mut out = self.clone();
        out.link_styles.push(style.clone());
        out.styles_dirty = true;
        (out, style)
    }

    /// The formatting text typed at `at` gets, before any sticky formatting
    /// ([`Paragraph::typing_style_beside_links`]).
    pub fn typing_style_at(&self, at: &LogicalPos) -> SpanStyle {
        self.paragraph_at_path(&at.path)
            .map_or_else(SpanStyle::default, |p| {
                p.typing_style_beside_links(at.offset, &self.link_styles)
            })
    }
}

/// The link style (followed or not) a run's formatting names.
pub(crate) fn link_look_of<'a>(
    text: &SpanStyle,
    link_styles: &'a [LinkStyle],
) -> Option<&'a LinkStyle> {
    let id = text.char_style.as_deref()?;
    link_styles.iter().find(|s| s.id == id)
}

impl Paragraph {
    /// `text` — the formatting of a character of the link `[start, end)` — as
    /// text that is not in the link has it (module docs). `link_styles` are
    /// the document's ([`DocumentTree::link_styles`]).
    pub(crate) fn unlinked_style(
        &self,
        (start, end): (u32, u32),
        text: SpanStyle,
        link_styles: &[LinkStyle],
    ) -> SpanStyle {
        if let Some(look) = link_look_of(&text, link_styles) {
            return look.take_off(&text);
        }
        let underlined = text.underline.is_some_and(|u| u != UnderlineStyle::None);
        let colored = text.color.is_some() || text.color_theme.is_some();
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
    pub fn unlinked_style_at(&self, at: u32, link_styles: &[LinkStyle]) -> SpanStyle {
        let style = self.style_at(at);
        match self.link_over(at) {
            Some(link) => self.unlinked_style(link, style, link_styles),
            None => style,
        }
    }

    /// [`Self::typing_style_at`], and at either end of a link — where typed
    /// text is not part of it — without the link's look.
    pub fn typing_style_beside_links(&self, offset: u32, link_styles: &[LinkStyle]) -> SpanStyle {
        let style = self.typing_style_at(offset);
        match self.link_left_behind(offset) {
            Some(link) => self.unlinked_style(link, style, link_styles),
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

    /// The link the character at byte `at` is in.
    pub fn link_over(&self, at: u32) -> Option<(u32, u32)> {
        let links = self.links().into_iter();
        let mut over = links.filter(|l| l.start <= at && at < l.end);
        over.next().map(|l| (l.start, l.end))
    }

    /// The link whose formatting text typed at `offset` would continue
    /// without being in it: the donor character (the one before `offset`, at
    /// the paragraph start the one after it) is in a link, the insertion point
    /// is at its edge.
    pub(crate) fn link_left_behind(&self, offset: u32) -> Option<(u32, u32)> {
        let at = self.snap_offset(offset);
        let before = self.text[..at as usize].chars().next_back();
        let donor = before.map_or(0, |c| at - c.len_utf8() as u32);
        self.link_over(donor)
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
