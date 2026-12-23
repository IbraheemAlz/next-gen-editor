//! Issue #658 — `Command::GetStyleGallery`: the paragraph styles the style
//! menu lists, lowered from `engine::DocumentTree::style_gallery` (which
//! decides membership, order and display names) onto the wire. Read-only.

use super::*;

impl Engine {
    /// `Command::GetStyleGallery` — the current document's gallery. The
    /// style table is document-wide, so the answer is the same whichever
    /// story is being edited.
    pub(crate) fn do_get_style_gallery(&self) -> Event {
        let paragraph_styles = self
            .undo
            .current()
            .style_gallery()
            .into_iter()
            .map(|entry| bridge::StyleGalleryEntry {
                preview: entry.preview.map(|run| bridge::StylePreview {
                    font_size_pt: run.font_size,
                    bold: run.bold.unwrap_or(false),
                    italic: run.italic.unwrap_or(false),
                    underline: run.underline.is_some_and(|u| u.is_visible()),
                    color: run.color.map(rgba_to_bridge_color),
                }),
                id: entry.id,
                name: entry.name,
                quick: entry.quick,
                latent: entry.latent,
                is_default: entry.is_default,
            })
            .collect();
        Event::StyleGallery { paragraph_styles }
    }
}
