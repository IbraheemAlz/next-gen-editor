//! Issue #865 — a drop cap made, changed and taken away by command, built the
//! way Word builds one: the paragraph's first letter, or its first word when
//! that is selected, moves into a paragraph of its own right in front of it,
//! framed (`<w:framePr w:dropCap w:lines>`, ECMA-376 §17.3.1.11), on one line
//! exactly as tall as the lines it stands beside, in a letter large enough to
//! fill them. Everything the paragraph is (style, direction, indents, …) goes
//! to both.
//!
//! Taking it away is the exact way back: the letter returns to the front of
//! its paragraph, which keeps its own properties and formatting; of what the
//! cap gave the letter only the size, the position and the font go.
//!
//! How large the letter must be depends on the faces, which the model does not
//! know: the caller measures ([`DropCapSize`]).

use crate::hidden_text::{HiddenText, SeamSide};
use crate::page_decor::{drop_cap_from_bag, replace_in_bag};
use crate::{
    Block, BlockPath, CharAdvanced, DocumentTree, DropCap, DropCapKind, GrabBag, LineHeight,
    LogicalPos, ParaProperties, Paragraph, PathStep, SpanStyle,
    text_input::{OBJECT_SENTINEL, is_space_or_break},
};
use std::ops::Range;

/// What a drop cap is made of.
#[derive(Debug, Clone, PartialEq)]
pub struct DropCapSettings {
    pub cap: DropCap,
    /// The letter's own font (the font fields of a style, `default()` for the
    /// font of the text).
    pub font: SpanStyle,
}

/// How large it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DropCapSize {
    /// The frame's one line, twips: `w:lines` lines of the paragraph.
    pub height_twips: i32,
    /// The letter, half-points.
    pub half_points: u32,
    /// How far the letter is lowered (`w:position`), half-points, so that it
    /// stands on the paragraph's line `w:lines`.
    pub lowered: i32,
}

/// Where a paragraph's drop cap is, or would go.
#[derive(Debug, Clone, PartialEq)]
pub struct DropCapSite {
    /// The body block that holds the letter: the frame, or the paragraph that
    /// has none yet.
    pub block: u32,
    /// The letter's bytes, from the block's start.
    pub letter: u32,
    /// What the paragraph has now.
    pub current: Option<DropCapSettings>,
}

impl DropCapSite {
    /// Where `pos`, a position in the document before the change, is after it
    /// (`capped`: the paragraph has a drop cap then): at the same character,
    /// in the text rather than in the frame.
    pub fn moved(&self, pos: &LogicalPos, capped: bool) -> LogicalPos {
        let (was, is) = (u32::from(self.current.is_some()), u32::from(capped));
        let mut pos = pos.clone();
        let Some(PathStep::Block(n)) = pos.path.steps.first_mut() else {
            return pos;
        };
        if *n > self.block + was {
            *n = *n + is - was;
        } else if *n >= self.block {
            let in_text = *n > self.block;
            let offset = pos.offset + if in_text { self.letter } else { 0 };
            *n = self.block + is;
            pos.offset = offset.saturating_sub(if capped { self.letter } else { 0 });
        }
        pos
    }
}

/// `true` for a mark that opens a text (`“`, `(`, `«`): it goes with the
/// letter it stands before.
fn opens_text(c: char) -> bool {
    use icu_properties::CodePointMapData;
    use icu_properties::props::GeneralCategory;
    matches!(c, '"' | '\'')
        || matches!(
            CodePointMapData::<GeneralCategory>::new().get(c),
            GeneralCategory::OpenPunctuation | GeneralCategory::InitialPunctuation
        )
}

/// More letters than this are wider than a column in the size of a cap.
const MAX_LETTERS: usize = 20;

/// The bytes a new drop cap takes from `p`: its first letter (or digit, or
/// sign: a whole grapheme cluster) and an opening mark in front of it, or what
/// `selected` holds of its first word (issue #1268: the letters of an Arabic
/// word are joined, one of them alone tears it in two). A selection of the
/// whole paragraph means the paragraph. `None` when the text does not begin
/// with a letter, or nothing follows it. The text is the one a reader sees:
/// hidden text (issue #857) in front of the letter goes with it.
fn first_letters(
    p: &Paragraph,
    hidden: &HiddenText<'_>,
    selected: Option<Range<u32>>,
) -> Option<u32> {
    let seen = hidden.visible(p);
    let start: usize = seen
        .text
        .chars()
        .take_while(|&c| opens_text(c))
        .map(char::len_utf8)
        .sum();
    let ends_word = |c: char| is_space_or_break(c) || c == OBJECT_SENTINEL;
    if ends_word(seen.text[start..].chars().next()?) {
        return None;
    }
    let text = seen.paragraph(p);
    let letter = text.next_offset(start as u32);
    let word = seen.text.find(ends_word).unwrap_or(seen.text.len()) as u32;
    let all = seen.text.trim_end_matches(ends_word).len() as u32;
    let taken = selected
        .map(|s| seen.to_visible(s.start)..seen.to_visible(s.end))
        .filter(|s| s.start == 0 && s.end < all)
        .map_or(letter, |s| s.end.min(word));
    let letters = std::iter::successors(Some(letter), |&at| Some(text.next_offset(at)));
    let several = letters.take(MAX_LETTERS).find(|&at| at >= taken);
    [several, Some(letter)]
        .into_iter()
        .flatten()
        .find_map(|end| {
            let goes_on = end < seen.text.len() as u32;
            let end = seen.to_stored(end, SeamSide::Before);
            /* A field, and a content control in the line, are in one paragraph. */
            let cuts = p.fields.iter().any(|f| f.span.is_some() || f.start < end)
                || crate::content_control::begins_in_control(p, end);
            (goes_on && !cuts).then_some(end)
        })
}

/// The font fields of `style`.
fn font_of(style: &SpanStyle) -> SpanStyle {
    SpanStyle {
        font_family: style.font_family.clone(),
        font_family_cs: style.font_family_cs.clone(),
        raw_font_family: style.raw_font_family.clone(),
        font_theme: style.font_theme.clone(),
        ..SpanStyle::default()
    }
}

/// `style` in the cap's own font.
fn in_font(style: SpanStyle, font: &SpanStyle) -> SpanStyle {
    if *font == SpanStyle::default() {
        return style;
    }
    /* The four fields name ONE font: none of the old ones may stay. */
    SpanStyle {
        font_family: None,
        font_family_cs: None,
        raw_font_family: None,
        font_theme: None,
        ..style
    }
    .merged_with(font.clone())
}

/// The letter's formatting in the frame.
fn as_cap(mut style: SpanStyle, size: DropCapSize) -> SpanStyle {
    let pt = size.half_points as f32 / 2.0;
    style.font_size = Some(pt);
    style.font_size_cs = Some(pt);
    style.vert_align = None;
    style.advanced.position_half_pt = (size.lowered != 0).then_some(-size.lowered);
    style
}

/// ... and back in the text that begins with `like`.
fn as_text(style: SpanStyle, like: &SpanStyle) -> SpanStyle {
    let font = font_of(like);
    SpanStyle {
        font_size: like.font_size,
        font_size_cs: like.font_size_cs,
        font_family: font.font_family,
        font_family_cs: font.font_family_cs,
        raw_font_family: font.raw_font_family,
        font_theme: font.font_theme,
        vert_align: like.vert_align,
        advanced: CharAdvanced {
            position_half_pt: like.advanced.position_half_pt,
            ..style.advanced
        },
        ..style
    }
}

/// The `<w:framePr>` Word writes for a drop cap. In the margin it is placed
/// from the page's edge, in the text from the text's.
fn frame_element(cap: &DropCap) -> String {
    let (kind, anchor) = match cap.kind {
        DropCapKind::Drop => ("drop", "text"),
        DropCapKind::Margin => ("margin", "page"),
    };
    let h_space = (cap.h_space_pt * 20.0).round() as i32;
    let h_space = if h_space > 0 {
        format!(" w:hSpace=\"{h_space}\"")
    } else {
        String::new()
    };
    format!(
        "<w:framePr w:dropCap=\"{kind}\" w:lines=\"{}\"{h_space} w:wrap=\"around\" \
         w:vAnchor=\"text\" w:hAnchor=\"{anchor}\"/>",
        cap.lines
    )
}

/// The frame's own properties, on top of the paragraph's: kept with it, one
/// line of an exact height, nothing below, no indent of its first line.
fn make_frame(props: &mut ParaProperties, cap: &DropCap, size: DropCapSize) {
    props.keep_next = Some(true);
    props.line_height = Some(LineHeight::Exact {
        twips: size.height_twips,
    });
    props.set_space_after(0);
    props.indent.first_line_twips = 0;
    props.indent.hanging_twips = 0;
    for (name, element) in [
        ("w:framePr", frame_element(cap).as_str()),
        ("w:textAlignment", "<w:textAlignment w:val=\"baseline\"/>"),
    ] {
        replace_in_bag(&mut props.grab_bag, name, Some(element.as_bytes()));
    }
}

impl DocumentTree {
    fn body_paragraph(&self, block: u32) -> Option<&Paragraph> {
        self.blocks.get(block as usize)?.as_paragraph()
    }

    /// The drop cap frame in body block `block`: a paragraph of the same
    /// section follows it.
    fn drop_cap_frame(&self, block: u32) -> Option<(&Paragraph, DropCap)> {
        let frame = self.body_paragraph(block)?;
        let anchor = self.blocks.get(block as usize + 1)?;
        (matches!(anchor, Block::Paragraph(_)) && frame.section_end.is_none())
            .then(|| drop_cap_from_bag(&frame.props.grab_bag))
            .flatten()
            .map(|cap| (frame, cap))
    }

    /// The drop cap of the body paragraph at `path` (or of the one `path` is
    /// the frame of), or where it would go. `None` where there can be none: in
    /// a table or a story, in a list item or another frame, and where the text
    /// does not begin with a letter that something follows.
    pub fn drop_cap_site(&self, path: &BlockPath) -> Option<DropCapSite> {
        self.drop_cap_site_of(path, None)
    }

    /// The same with these bytes of the paragraph selected: a new drop cap
    /// takes what they hold of its first word.
    pub fn drop_cap_site_of(
        &self,
        path: &BlockPath,
        selected: Option<Range<u32>>,
    ) -> Option<DropCapSite> {
        let [PathStep::Block(at)] = path.steps[..] else {
            return None;
        };
        for block in [Some(at), at.checked_sub(1)].into_iter().flatten() {
            let Some((frame, cap)) = self.drop_cap_frame(block) else {
                continue;
            };
            let own = font_of(&frame.style_at(0));
            let text = font_of(&self.body_paragraph(block + 1)?.style_at(0));
            return Some(DropCapSite {
                block,
                letter: frame.text.len() as u32,
                current: Some(DropCapSettings {
                    cap,
                    font: if own == text {
                        SpanStyle::default()
                    } else {
                        own
                    },
                }),
            });
        }
        let p = self.body_paragraph(at)?;
        let framed = GrabBag::fragments_of(&p.props.grab_bag)
            .iter()
            .any(|f| f.starts_with(b"<w:framePr"));
        if p.list_item.is_some() || framed {
            return None;
        }
        Some(DropCapSite {
            block: at,
            letter: first_letters(p, &self.hidden_text(), selected)?,
            current: None,
        })
    }

    /// The drop cap whose letter and text the key at `caret` would join:
    /// Backspace before the text, Delete (`forward`) behind the letter. To
    /// the reader they are one paragraph already, so the key puts the letter
    /// back ([`Self::without_drop_cap`]) instead of pulling the text into the
    /// frame.
    pub fn drop_cap_joined_at(&self, caret: &LogicalPos, forward: bool) -> Option<DropCapSite> {
        let site = self
            .drop_cap_site(&caret.path)
            .filter(|s| s.current.is_some())?;
        let seam = if forward {
            LogicalPos::new(BlockPath::top(site.block), site.letter)
        } else {
            LogicalPos::new(BlockPath::top(site.block + 1), 0)
        };
        (*caret == seam).then_some(site)
    }

    /// How large the drop cap at `site` is, where its frame says so the way
    /// [`Self::try_set_drop_cap`] writes it.
    pub fn drop_cap_size(&self, site: &DropCapSite) -> Option<DropCapSize> {
        site.current.as_ref()?;
        let frame = self.body_paragraph(site.block)?;
        let Some(LineHeight::Exact { twips }) = frame.props.line_height else {
            return None;
        };
        let letter = frame.style_at(0);
        Some(DropCapSize {
            height_twips: twips,
            half_points: (letter.font_size? * 2.0).round() as u32,
            lowered: -letter.advanced.position_half_pt.unwrap_or(0),
        })
    }

    /// Give the paragraph at `site` the drop cap `want`, or take its own away.
    /// `measure` gets the paragraph with its letter in the text, and the
    /// letter alone in the cap's font. `None` when that is what it has
    /// already.
    pub fn try_set_drop_cap(
        &self,
        site: &DropCapSite,
        want: Option<&DropCapSettings>,
        measure: impl FnOnce(&Paragraph, &Paragraph) -> DropCapSize,
    ) -> Option<Self> {
        if site.current.as_ref() == want {
            return None;
        }
        let plain = match site.current {
            Some(_) => self.without_drop_cap(site)?,
            None => self.clone(),
        };
        let Some(want) = want else {
            return Some(plain);
        };
        let text = plain.body_paragraph(site.block)?;
        let (letter, _) = text.split_at(site.letter);
        let letter = letter.restyle_with(0, site.letter, |s| in_font(s, &want.font));
        let size = measure(text, &letter);
        let frame = BlockPath::top(site.block);
        let mut next = plain.split_paragraph(LogicalPos::new(frame.clone(), site.letter));
        mutate_top(&mut next, &frame, |p| {
            *p = p.restyle_with(0, site.letter, |s| as_cap(in_font(s, &want.font), size));
            for props in [&mut p.props, &mut p.direct_overrides] {
                make_frame(props, &want.cap, size);
            }
        });
        Some(next)
    }

    /// The letter of the drop cap at `site` back in front of its text.
    pub fn without_drop_cap(&self, site: &DropCapSite) -> Option<Self> {
        let block = site.block;
        let text = self.body_paragraph(block + 1)?.clone();
        let like = text.style_at(0);
        let frame = BlockPath::top(block);
        let mut next = self.clone();
        mutate_top(&mut next, &frame, |p| {
            *p = p.restyle_with(0, p.text.len() as u32, |s| as_text(s, &like));
        });
        next.merge_paragraph_with_next(&[], block);
        mutate_top(&mut next, &frame, |p| {
            p.style_id = text.style_id;
            p.props = text.props;
            p.direct_overrides = text.direct_overrides;
            p.list_item = text.list_item;
            p.mark_style = text.mark_style;
            if let (Some(own), Some(of_text)) = (p.source_markup.as_deref_mut(), text.source_markup)
            {
                own.ppr = of_text.ppr;
            }
            /* One run again where the letter reads like its text. */
            *p = p.restyle_with(0, p.text.len() as u32, |s| s);
            let seam = 1..=site.letter;
            if !p
                .spans
                .iter()
                .any(|s| seam.contains(&s.start) || seam.contains(&s.end))
                && let Some(own) = p.source_markup.as_deref_mut()
            {
                own.join_run_at(site.letter);
            }
        });
        Some(next)
    }
}

fn mutate_top(doc: &mut DocumentTree, path: &BlockPath, f: impl FnOnce(&mut Paragraph)) {
    let _ = crate::mutate_paragraph_in_top(&mut doc.blocks, path, f);
}
