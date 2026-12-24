//! Issue #860 — Word's watermark: one line of text behind the whole page,
//! stretched to a frame that stands on the middle of the margins.
//!
//! Word keeps it in the header, as a floating VML shape with a text path
//! (`<v:shape type="#_x0000_t136"><v:textpath string="DRAFT"/></v:shape>`),
//! so a watermark is an in-line object of a header paragraph
//! ([`crate::InlineKind::Watermark`]) whose place rides
//! [`crate::InlineObject::anchor`] like a floating picture's. It takes no
//! room in the header's text.
//!
//! Issue #934 - the other kind is a picture, an ordinary floating one that has
//! the name Word gives it ([`PICTURE_WATERMARK_NAME`]).

use crate::media::mint_media_key;
use crate::{
    Block, BlockPath, DocumentTree, FloatAlign, FloatAnchor, FloatOffset, HPosition, HRelativeFrom,
    HeaderFooterRole, ImageBlob, ImageFraming, InlineKind, InlineObject, LogicalPos,
    MAX_DRAWING_EMU, Paragraph, Section, VPosition, VRelativeFrom, natural_extent_emu, pixel_size,
    resolve_hf_inheritance, splice_inline_object, upright_framing,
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

/// A picture behind every page: what Word's "Picture watermark" asks for.
#[derive(Debug, Clone)]
pub struct PictureWatermark {
    pub picture: ImageBlob,
    /// Its own size in EMU, before a turn.
    pub size: (i64, i64),
    /// How large it stands, 1 being its own size; `None` as large as the text
    /// area lets it be (Word's "Auto").
    pub scale: Option<f64>,
    /// Pale, so that the text on it can be read.
    pub washout: bool,
}

impl PictureWatermark {
    /// The frame, before its turn, behind a text area of `w` x `h` points.
    fn frame(&self, framing: &ImageFraming, w: f32, h: f32) -> (i64, i64) {
        let (width, height) = framing.seen_sides(self.size);
        let (width, height) = (width.max(1) as f64, height.max(1) as f64);
        let room = |pt: f32| f64::from(pt.max(36.0)) * crate::EMU_PER_PT as f64;
        let scale = self
            .scale
            .unwrap_or((room(w) / width).min(room(h) / height))
            .min(MAX_DRAWING_EMU as f64 / width.max(height));
        /* In hundredths of a point, as the file says it: opened again the
        picture has the same size. */
        let side = |v: f64| (v * scale / 127.0).round().max(1.0) as i64 * 127;
        framing.seen_sides((side(width), side(height)))
    }

    /// The object behind a text area of `w` x `h` points; its picture is `key`
    /// in [`DocumentTree::media`]. A photo stands upright, as anywhere.
    fn object(&self, key: &str, w: f32, h: f32) -> (InlineKind, FloatAnchor) {
        let framing = ImageFraming {
            washout: self.washout,
            ..upright_framing(&self.picture.data)
        };
        let (width_emu, height_emu) = self.frame(&framing, w, h);
        let kind = InlineKind::Image {
            rel_id: key.to_string(),
            width_emu,
            height_emu,
            media_key: None,
            framing,
        };
        let name = format!("<wp:docPr id=\"1\" name=\"{PICTURE_WATERMARK_NAME}1\"/>");
        let anchor = FloatAnchor {
            doc_pr_xml: Some(name),
            ..watermark_anchor()
        };
        (kind, anchor)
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
    Picture(&'a InlineObject),
}

/// The watermark `o` is: what Word's "Remove Watermark" takes away.
pub fn as_watermark(o: &InlineObject) -> Option<WatermarkRef<'_>> {
    match &o.kind {
        InlineKind::Watermark(w) if !w.word_art => Some(WatermarkRef::Text(w)),
        InlineKind::Image { .. } => {
            let name = PICTURE_WATERMARK_NAME.as_bytes();
            let named = |xml: &[u8]| xml.windows(name.len()).any(|w| w == name);
            /* One made here has no source bytes yet, its anchor names it. */
            let anchor = o.anchor.as_ref()?.doc_pr_xml.as_deref().map(str::as_bytes);
            [o.source_xml.as_deref(), anchor]
                .into_iter()
                .flatten()
                .any(named)
                .then_some(WatermarkRef::Picture(o))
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
        WatermarkRef::Picture(_) => None,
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
            WatermarkRef::Picture(_) => None,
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
        self.shown_with_its_section(sections).map(|(mark, _)| mark)
    }

    fn shown_with_its_section<'a>(
        &self,
        sections: &'a [Section],
    ) -> Option<(WatermarkRef<'_>, &'a Section)> {
        if self.headers.values().all(|b| watermarks_of(b).is_empty()) {
            return None;
        }
        let refs = resolve_hf_inheritance(sections);
        sections.iter().zip(&refs).find_map(|(s, (h, _))| {
            let mark = header_roles(s.title_pg, self.settings.even_and_odd_headers)
                .into_iter()
                .filter_map(|role| h.resolve(role))
                .find_map(|rid| watermarks_of(self.headers.get(rid)?).into_iter().next())?;
            Some((mark, s))
        })
    }

    /// Issue #1347 - the picture watermark the pages of `sections` show, told
    /// as [`Self::try_set_picture_watermark`] takes it. A picture whose own
    /// size its bytes do not say counts as standing in it.
    pub fn picture_watermark_in(&self, sections: &[Section]) -> Option<PictureWatermark> {
        let (WatermarkRef::Picture(o), section) = self.shown_with_its_section(sections)? else {
            return None;
        };
        let InlineKind::Image {
            width_emu,
            height_emu,
            framing,
            ..
        } = &o.kind
        else {
            return None;
        };
        let picture = self.media.get(o.kind.image_media_key()?)?.clone();
        let own = pixel_size(&picture.data).map(|(w, h)| natural_extent_emu(&picture.data, w, h));
        let mut mark = PictureWatermark {
            picture,
            size: own.unwrap_or((*width_emu, *height_emu)),
            scale: None,
            washout: framing.washout,
        };
        let g = section.geometry;
        let area = (g.content_width(), g.height - g.margin_top - g.margin_bottom);
        let (auto, _) = mark.frame(framing, area.0, area.1);
        /* Files round their sizes, each program in its way. */
        if (auto - width_emu).abs() * 200 > auto {
            mark.scale = Some(*width_emu as f64 / mark.size.0.max(1) as f64);
        }
        Some(mark)
    }

    /// Issue #1412 — `new`, what a dialog says of the watermark, with what the
    /// dialog does not show as the one that is there has it: its weight, how
    /// far it shows through, its angle and the size of its letters. One with
    /// another text AND another font or colour is a new one, as a stock
    /// watermark of the menu is.
    pub fn as_the_watermark_there(&self, new: Watermark) -> Watermark {
        let sections = self.effective_sections();
        let Some((WatermarkRef::Text(old), section)) = self.shown_with_its_section(&sections)
        else {
            return new;
        };
        let same_font = old.font.is_empty() || new.font == old.font;
        let same_look = same_font && new.color[..3] == old.color[..3];
        if new.text != old.text.trim() && !same_look {
            return new;
        }
        let mut next = Watermark {
            bold: old.bold,
            italic: old.italic,
            ..new
        };
        if (next.color[3] < 255) == (old.color[3] < 255) {
            next.color[3] = old.color[3];
        }
        if (next.rotation == 0) == (old.rotation == 0) {
            next.rotation = old.rotation;
        }
        /* One that fills the margins (Word's "Auto") goes on doing so, in every
        section: it gets no size here. Each program rounds in its way. */
        let g = section.geometry;
        let area = (g.content_width(), g.height - g.margin_top - g.margin_bottom);
        let auto = old.clone().sized_for(area.0, area.1);
        let near = |a: i64, b: i64| (a as f64 - b as f64).abs() * 50.0 <= b as f64;
        if !near(old.width_emu, auto.width_emu) || !near(old.height_emu, auto.height_emu) {
            let letters = |text: &str| text.trim().chars().count().max(1) as f64;
            let width = old.width_emu as f64 * letters(&next.text) / letters(&old.text);
            next.width_emu = width.round().min(MAX_DRAWING_EMU as f64) as i64;
            next.height_emu = old.height_emu;
        }
        next
    }

    /// Put `watermark` behind every page (or take the one there is away,
    /// `None`), as Word does: it goes into the default, the first-page and
    /// the even-page header of every section, also into one no page uses yet
    /// ("Different first page" can be ticked later). A section without one
    /// gets an empty header for it, and the text of a header stays. The
    /// frame is sized for each section's own text area unless it has a size.
    /// `None` when nothing changes.
    pub fn try_set_watermark(&self, watermark: Option<&Watermark>) -> Option<Self> {
        let watermark = watermark.filter(|w| !w.text.trim().is_empty());
        let object = watermark.map(|w| {
            move |width: f32, height: f32| {
                let sized = if w.width_emu > 0 && w.height_emu > 0 {
                    w.clone()
                } else {
                    w.clone().sized_for(width, height)
                };
                (InlineKind::Watermark(Box::new(sized)), watermark_anchor())
            }
        });
        self.with_watermark(self.clone(), object.as_ref().map(|o| o as &NewMark<'_>))
    }

    /// Issue #934 - the same with a picture.
    pub fn try_set_picture_watermark(&self, watermark: &PictureWatermark) -> Option<Self> {
        let mut next = self.clone();
        let key = mint_media_key(next.media.len(), |k| next.media.contains_key(k));
        next.media.insert(key.clone(), watermark.picture.clone());
        let object = |width: f32, height: f32| watermark.object(&key, width, height);
        self.with_watermark(next, Some(&object))
    }

    /// `next`, a copy of this document, with `mark` for its watermark.
    fn with_watermark(&self, mut next: Self, mark: Option<&NewMark<'_>>) -> Option<Self> {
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
        let Some(mark) = mark else {
            return changed.then_some(next);
        };
        let sections = next.effective_sections();
        let mut refs = resolve_hf_inheritance(&sections);
        for (i, section) in sections.iter().enumerate() {
            let g = section.geometry;
            let object = mark(g.content_width(), g.height - g.margin_top - g.margin_bottom);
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
                insert_watermark(blocks, object.clone());
                next.hf_dirty.headers.insert(rid);
                changed = true;
            }
        }
        /* The one there is, chosen again. */
        fn marks(d: &DocumentTree) -> std::collections::BTreeMap<&str, Vec<Shown<'_>>> {
            let shown = |b| watermarks_of(b).into_iter().map(|w| Shown::of(d, w));
            d.headers
                .iter()
                .map(|(rid, b)| (rid.as_str(), shown(b).collect()))
                .collect()
        }
        let changed = changed && marks(&next) != marks(self);
        changed.then_some(next)
    }
}

/// The object of a new watermark, for a text area this wide and high (points).
type NewMark<'a> = dyn Fn(f32, f32) -> (InlineKind, FloatAnchor) + 'a;

/// What the reader sees of a watermark. The key of a picture is not part of it.
#[derive(PartialEq)]
enum Shown<'a> {
    Text(&'a Watermark),
    Picture(Option<&'a [u8]>, (i64, i64), ImageFraming),
}

impl<'a> Shown<'a> {
    fn of(doc: &'a DocumentTree, mark: WatermarkRef<'a>) -> Self {
        match mark {
            WatermarkRef::Text(w) => Self::Text(w),
            WatermarkRef::Picture(o) => match &o.kind {
                InlineKind::Image {
                    rel_id,
                    width_emu,
                    height_emu,
                    media_key,
                    framing,
                } => {
                    let blob = doc.media.get(media_key.as_ref().unwrap_or(rel_id));
                    let frame = (*width_emu, *height_emu);
                    Self::Picture(blob.map(|b| &b.data[..]), frame, *framing)
                }
                _ => Self::Picture(None, (0, 0), ImageFraming::default()),
            },
        }
    }
}

/// Anchor a watermark at the start of the part's first paragraph, before its
/// text like Word does.
fn insert_watermark(blocks: &mut Vec<Block>, (kind, anchor): (InlineKind, FloatAnchor)) {
    let first = blocks.iter().position(|b| matches!(b, Block::Paragraph(_)));
    let at = first.unwrap_or_else(|| {
        blocks.insert(0, Block::Paragraph(Paragraph::default()));
        0
    });
    let Some(Block::Paragraph(p)) = blocks.get_mut(at) else {
        return;
    };
    splice_inline_object(p, 0, kind);
    if let Some(o) = p.inline_objects.iter_mut().find(|o| o.at == 0) {
        o.anchor = Some(Box::new(anchor));
    }
}
