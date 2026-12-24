//! Issue #860 — Word's watermark: one line of text behind the whole page,
//! stretched to a frame that stands on the middle of the margins.
//!
//! Word keeps it in the header, as a floating VML shape with a text path
//! (`<v:shape type="#_x0000_t136"><v:textpath string="DRAFT"/></v:shape>`),
//! so a watermark is an in-line object of a header paragraph
//! ([`crate::InlineKind::Watermark`]) whose place rides
//! [`crate::InlineObject::anchor`] like a floating picture's. It takes no
//! room in the header's text.

use crate::{
    Block, BlockPath, DocumentTree, FloatAlign, FloatAnchor, FloatOffset, HPosition, HRelativeFrom,
    HeaderFooterRole, InlineKind, InlineObject, LogicalPos, Paragraph, Section, VPosition,
    VRelativeFrom, resolve_hf_inheritance, splice_inline_object,
};
use serde::{Deserialize, Serialize};

/// One text watermark. `width_emu` x `height_emu` is the frame before it
/// turns; the letters fill it whatever their font size would be.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
#[serde(default)]
pub struct Watermark {
    pub text: String,
    /// The font family; empty for the document's own.
    pub font: String,
    pub bold: bool,
    pub italic: bool,
    /// RGBA: the alpha is the shape's opacity.
    pub color: [u8; 4],
    pub width_emu: i64,
    pub height_emu: i64,
    /// Clockwise, in 60 000ths of a degree (`ImageFraming::rotation`'s unit).
    pub rotation: i32,
    /// WordArt somebody placed (a letterhead's name, say), not the document's
    /// watermark: it paints the same way, and the watermark commands leave
    /// it alone.
    pub word_art: bool,
}

/// `silver`, the colour Word's own watermarks have.
pub const WATERMARK_SILVER: [u8; 3] = [0xC0, 0xC0, 0xC0];

/// 315 degrees, bottom left to top right: Word's "Diagonal".
pub const WATERMARK_DIAGONAL: i32 = 315 * 60_000;

/// The longest text a watermark takes (Word's dialog stops far earlier).
pub const MAX_WATERMARK_CHARS: usize = 200;

impl Default for Watermark {
    fn default() -> Self {
        let [r, g, b] = WATERMARK_SILVER;
        Self {
            text: String::new(),
            font: String::new(),
            bold: false,
            italic: false,
            color: [r, g, b, 128],
            width_emu: 0,
            height_emu: 0,
            rotation: WATERMARK_DIAGONAL,
            word_art: false,
        }
    }
}

/// Where Word puts a watermark: in the middle of the margins, behind the
/// text.
pub fn watermark_anchor() -> FloatAnchor {
    FloatAnchor {
        position_h: HPosition {
            relative_from: HRelativeFrom::Margin,
            offset: FloatOffset::Align(FloatAlign::Center),
        },
        position_v: VPosition {
            relative_from: VRelativeFrom::Margin,
            offset: FloatOffset::Align(FloatAlign::Center),
        },
        relative_height: 0,
        behind_doc: true,
        layout_in_cell: false,
        ..Default::default()
    }
}

impl Watermark {
    /// Size the frame the way Word's "Auto" does for a text area `w` x `h`
    /// points: a third as many times wide as high as the text has
    /// characters, as large as the area lets it be. A diagonal one is
    /// measured by the box it fills when turned, which is `(w + h) / sqrt 2`
    /// both ways.
    pub fn sized_for(mut self, w: f32, h: f32) -> Self {
        let chars = self.text.chars().count().max(1) as f32;
        let ratio = (chars / 3.0).clamp(1.0, 12.0);
        let (w, h) = (w.max(36.0), h.max(36.0));
        let (width, height) = if self.rotation == 0 {
            let width = w.min(h * ratio);
            (width, width / ratio)
        } else {
            let both = w.min(h) * std::f32::consts::SQRT_2;
            (both * ratio / (ratio + 1.0), both / (ratio + 1.0))
        };
        let emu = |pt: f32| (f64::from(pt) * crate::EMU_PER_PT as f64).round() as i64;
        self.width_emu = emu(width);
        self.height_emu = emu(height);
        self
    }
}

/// What Word calls the shape of a text watermark, and of a picture one. Its
/// "Remove Watermark" goes by these names, so any other WordArt or picture of
/// a header stays.
pub const TEXT_WATERMARK_NAME: &str = "PowerPlusWaterMarkObject";
pub const PICTURE_WATERMARK_NAME: &str = "WordPictureWatermark";

/// The document's watermark, as the menu shows it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WatermarkRef<'a> {
    Text(&'a Watermark),
    Picture,
}

/// The watermark `o` is: what Word's "Remove Watermark" takes away.
pub fn as_watermark(o: &InlineObject) -> Option<WatermarkRef<'_>> {
    match &o.kind {
        InlineKind::Watermark(w) if !w.word_art => Some(WatermarkRef::Text(w)),
        InlineKind::Image { .. } => {
            let name = PICTURE_WATERMARK_NAME.as_bytes();
            let xml = o.source_xml.as_ref().filter(|_| o.anchor.is_some())?;
            xml.windows(name.len())
                .any(|w| w == name)
                .then_some(WatermarkRef::Picture)
        }
        _ => None,
    }
}

fn for_each_paragraph_mut(blocks: &mut [Block], f: &mut dyn FnMut(&mut Paragraph)) {
    for b in blocks {
        match b {
            Block::Paragraph(p) => f(p),
            Block::Table(t) => {
                for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                    for_each_paragraph_mut(&mut cell.blocks, f);
                }
            }
        }
    }
}

/// Every watermark of a header part, in its order.
fn collect_watermarks<'a>(blocks: &'a [Block], out: &mut Vec<WatermarkRef<'a>>) {
    for b in blocks {
        match b {
            Block::Paragraph(p) => out.extend(p.inline_objects.iter().filter_map(as_watermark)),
            Block::Table(t) => {
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    collect_watermarks(&cell.blocks, out);
                }
            }
        }
    }
}

fn watermarks_of(blocks: &[Block]) -> Vec<WatermarkRef<'_>> {
    let mut out = Vec::new();
    collect_watermarks(blocks, &mut out);
    out
}

/// The text watermark a header part shows (its first).
pub fn watermark_of(blocks: &[Block]) -> Option<&Watermark> {
    watermarks_of(blocks).into_iter().find_map(|w| match w {
        WatermarkRef::Text(w) => Some(w),
        WatermarkRef::Picture => None,
    })
}

/// Take every watermark out of a header part. `false` when it had none.
fn remove_watermarks(blocks: &mut [Block]) -> bool {
    let mut changed = false;
    for_each_paragraph_mut(blocks, &mut |p| {
        /* From the end, so an offset stays right after a removal. */
        let mut at: Vec<u32> = p
            .inline_objects
            .iter()
            .filter(|o| as_watermark(o).is_some())
            .map(|o| o.at)
            .collect();
        at.sort_unstable();
        for at in at.into_iter().rev() {
            *p = p.delete_text(at, at + '\u{FFFC}'.len_utf8() as u32);
            changed = true;
        }
    });
    changed
}

/// The slots a section's pages use.
fn header_roles(title_pg: bool, even_and_odd: bool) -> Vec<HeaderFooterRole> {
    let mut roles = vec![HeaderFooterRole::Default];
    if title_pg {
        roles.push(HeaderFooterRole::First);
    }
    if even_and_odd {
        roles.push(HeaderFooterRole::Even);
    }
    roles
}

impl DocumentTree {
    /// The text of the watermark the document shows
    /// ([`Self::shown_watermark`]).
    pub fn watermark(&self) -> Option<&Watermark> {
        match self.shown_watermark()? {
            WatermarkRef::Text(w) => Some(w),
            WatermarkRef::Picture => None,
        }
    }

    /// The watermark the document shows: the first one a header its pages
    /// use carries.
    pub fn shown_watermark(&self) -> Option<WatermarkRef<'_>> {
        self.shown_watermark_in(&self.effective_sections())
    }

    /// [`Self::shown_watermark`] over the sections the caller has: deriving
    /// them walks the whole body, and the menus ask after every key.
    pub fn shown_watermark_in(&self, sections: &[Section]) -> Option<WatermarkRef<'_>> {
        if self.headers.values().all(|b| watermarks_of(b).is_empty()) {
            return None;
        }
        let refs = resolve_hf_inheritance(sections);
        sections.iter().zip(&refs).find_map(|(s, (h, _))| {
            header_roles(s.title_pg, self.settings.even_and_odd_headers)
                .into_iter()
                .filter_map(|role| h.resolve(role))
                .find_map(|rid| watermarks_of(self.headers.get(rid)?).into_iter().next())
        })
    }

    /// Put `watermark` behind every page (or take the one there is away,
    /// `None`), as Word does: it goes into the default, the first-page and
    /// the even-page header of every section, also into one no page uses yet
    /// ("Different first page" can be ticked later). A section without one
    /// gets an empty header for it, and the text of a header stays. The
    /// frame is sized for each section's own text area unless it has a size.
    /// `None` when nothing changes.
    pub fn try_set_watermark(&self, watermark: Option<&Watermark>) -> Option<Self> {
        let mut next = self.clone();
        let mut changed = false;
        let mut parts: Vec<String> = next.headers.keys().cloned().collect();
        crate::sort::natural(&mut parts);
        for rid in parts {
            if let Some(blocks) = next.headers.get_mut(&rid)
                && remove_watermarks(blocks)
            {
                next.hf_dirty.headers.insert(rid);
                changed = true;
            }
        }
        let Some(watermark) = watermark.filter(|w| !w.text.trim().is_empty()) else {
            return changed.then_some(next);
        };
        let sections = next.effective_sections();
        let mut refs = resolve_hf_inheritance(&sections);
        for (i, section) in sections.iter().enumerate() {
            let g = section.geometry;
            let sized = if watermark.width_emu > 0 && watermark.height_emu > 0 {
                watermark.clone()
            } else {
                watermark
                    .clone()
                    .sized_for(g.content_width(), g.height - g.margin_top - g.margin_bottom)
            };
            let pos = LogicalPos {
                path: BlockPath::top(section.start_block),
                offset: 0,
            };
            for role in header_roles(true, true) {
                let used = refs.get(i).and_then(|(h, _)| h.resolve(role));
                let rid = match used.filter(|rid| next.headers.contains_key(*rid)) {
                    Some(rid) => rid.to_string(),
                    None => {
                        let rid = next.fresh_hf_rid();
                        let (doc, empty) = next.with_paragraph_styled("Header");
                        let seed = vec![Block::Paragraph(empty)];
                        next = doc
                            .with_updated_header_part(&rid, seed)
                            .set_section_hf_ref_at(pos.clone(), true, role, Some(&rid));
                        /* What the next sections inherit. */
                        refs = resolve_hf_inheritance(&next.effective_sections());
                        rid
                    }
                };
                let Some(blocks) = next.headers.get_mut(&rid) else {
                    continue;
                };
                /* A part several sections share takes one. */
                if !watermarks_of(blocks).is_empty() {
                    continue;
                }
                insert_watermark(blocks, sized.clone());
                next.hf_dirty.headers.insert(rid);
                changed = true;
            }
        }
        /* The one there is, chosen again. */
        fn marks(d: &DocumentTree) -> std::collections::BTreeMap<&str, Vec<WatermarkRef<'_>>> {
            d.headers
                .iter()
                .map(|(rid, b)| (rid.as_str(), watermarks_of(b)))
                .collect()
        }
        let changed = changed && marks(&next) != marks(self);
        changed.then_some(next)
    }
}

/// Anchor `w` at the start of the part's first paragraph, before its text
/// like Word does.
fn insert_watermark(blocks: &mut Vec<Block>, w: Watermark) {
    let first = blocks.iter().position(|b| matches!(b, Block::Paragraph(_)));
    let at = first.unwrap_or_else(|| {
        blocks.insert(0, Block::Paragraph(Paragraph::default()));
        0
    });
    let Some(Block::Paragraph(p)) = blocks.get_mut(at) else {
        return;
    };
    splice_inline_object(p, 0, InlineKind::Watermark(Box::new(w)));
    if let Some(o) = p
        .inline_objects
        .iter_mut()
        .find(|o| o.at == 0 && as_watermark(o).is_some())
    {
        o.anchor = Some(Box::new(watermark_anchor()));
    }
}
