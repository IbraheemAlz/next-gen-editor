//! The number (or bullet) of a list item as the layout takes it (issues #885 /
//! #886 / #916): what a reader sees of it, in its look, with what its level
//! puts behind it. Every [`ParagraphConfig`] of a paragraph (body, cells,
//! notes, text boxes, bands, the IME previews) takes it from here, and the
//! layout key hashes the same answers. The rules themselves are the model's
//! (`engine::list_look`), where it stands is the layout's (`layout::marker`).

use super::*;

impl<'a> StyleContext<'a> {
    /// The list level `para` is an item of.
    pub(crate) fn list_level(
        &self,
        para: &engine::Paragraph,
    ) -> Option<&'a engine::numbering::LvlDef> {
        self.lists?.level_of(para)
    }

    /// Issue #886 — how the number in front of `para` looks, over the run
    /// baseline of the paragraph ([`StyleContext::run_base`]).
    pub(crate) fn marker_look(
        &self,
        para: &engine::Paragraph,
        run_base: &engine::SpanStyle,
    ) -> engine::SpanStyle {
        self.cascade
            .marker_style(run_base, para, self.list_level(para))
    }

    /// Issue #1288 — the symbol font the number in front of `para` is a letter
    /// of. Its look leaves that font out, for the text is read through the
    /// font's table already; the line is as high as in it all the same.
    pub(crate) fn marker_symbol_font(&self, para: &engine::Paragraph) -> Option<&'static str> {
        let font = self.list_level(para)?.marker_font.as_deref()?;
        text_pipeline::SymbolFont::of_family(font)?;
        text_pipeline::published_family(font, text_pipeline::ScriptClass::Latin)
    }
}

/// What the layout gets of the number of `para`. `None` in front of a
/// paragraph of no list, and for a number that is hidden (issue #916).
///
/// Its look is the paragraph mark's, so in a right-to-left item, whose mark
/// says `<w:rtl/>` (issue #852), its digits take the size, weight and face of
/// the Arabic letters beside them. It stands on the paragraph's shading:
/// without a colour of its own it takes the one that shows there (#1019).
pub(crate) fn list_marker(
    para: &engine::Paragraph,
    cfg: &RenderConfig,
    scale: f32,
    sctx: StyleContext,
) -> Option<layout::ListMarker> {
    let text = sctx.hidden.marker(para)?.to_string();
    let run_base = sctx.run_base(para.style_id.as_deref());
    let look = sctx.marker_look(para, &run_base);
    let ground = sctx.on_paragraph(para);
    let whole = 0..text.len() as u32;
    let mut spans = Vec::new();
    push_run_spans(&text, &look, whole, ground, cfg.px_size, scale, &mut spans);
    let level = sctx.list_level(para);
    Some(layout::ListMarker {
        text,
        spans,
        suffix: level.map(|l| l.suffix).unwrap_or_default(),
        align: level.map(|l| l.align).unwrap_or_default(),
        lines_of: sctx.marker_symbol_font(para),
        tick: sctx.hidden.tick_box(para),
    })
}

#[cfg(test)]
#[path = "list_marker_tests.rs"]
mod tests;
