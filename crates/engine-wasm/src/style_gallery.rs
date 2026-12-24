//! Issues #658 / #801 — `Command::GetStyleGallery`: the paragraph and the
//! character styles the style menu lists, lowered from
//! `engine::DocumentTree::style_gallery` / `character_gallery` (which decide
//! membership, order and display names) onto the wire. Read-only.

use super::*;

impl Engine {
    /// `Command::GetStyleGallery` — the current document's gallery. The
    /// style table is document-wide, so the answer is the same whichever
    /// story is being edited.
    pub(crate) fn do_get_style_gallery(&self) -> Event {
        let doc = self.undo.current();
        let rows = |entries: Vec<engine::GalleryEntry>| {
            entries.into_iter().map(|e| on_the_wire(e, doc)).collect()
        };
        Event::StyleGallery {
            paragraph_styles: rows(doc.style_gallery()),
            character_styles: rows(doc.character_gallery()),
            part_of_paragraph: self
                .live_span()
                .is_some_and(|(start, end)| self.part_of_paragraph(&start, &end)),
        }
    }
}

fn on_the_wire(entry: engine::GalleryEntry, doc: &DocumentTree) -> bridge::StyleGalleryEntry {
    bridge::StyleGalleryEntry {
        preview: entry.preview.map(|run| bridge::StylePreview {
            font_size_pt: run.font_size,
            bold: run.bold.unwrap_or(false),
            italic: run.italic.unwrap_or(false),
            underline: run.underline.is_some_and(|u| u.is_visible()),
            strike: run.strike.unwrap_or(false),
            caps: run.caps.unwrap_or(false),
            small_caps: run.small_caps.unwrap_or(false),
            color: run
                .resolve_color(doc.theme.as_deref())
                .map(rgba_to_bridge_color),
        }),
        id: entry.id,
        name: entry.name,
        quick: entry.quick,
        latent: entry.latent,
        is_default: entry.is_default,
        own: entry.own,
        character_half: entry.character_half,
        builtin_id: entry.builtin_id.map(str::to_owned),
    }
}
