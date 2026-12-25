//! Issue #1306 — the fonts the open document brings along (Word: "Embed fonts
//! in the file").
//!
//! They come with the document, through the one door every document passes
//! ([`Engine::install_undo_stack`]: an open, a recovery), so they are there
//! before its first page is laid out, and go with it. Their ids serve only the
//! text that names them (`text_pipeline::serves_its_name`). A file that is no
//! font, or one its maker does not let travel, is not used, and the shell is
//! told (`Event::DocumentFonts`).

use super::*;
use bridge::{FontRefusal, RefusedFont};
use text_pipeline::family_key;

#[derive(Default)]
pub(crate) struct DocumentFonts {
    /// The file they were read from.
    package: Option<Arc<engine::SourcePackage>>,
    families: Vec<String>,
    refused: Vec<RefusedFont>,
    /// The names in its font table, as it spells them.
    listed: Vec<String>,
    /// What the table says of them.
    pub(crate) table: Arc<text_pipeline::FontTable>,
    /// The shell has not been told yet.
    news: bool,
}

impl DocumentFonts {
    /// The document's own spelling of `family`, which layout knows by its id.
    pub(crate) fn spelled(&self, family: String) -> String {
        let key = family_key(&family);
        let listed = self.listed.iter().find(|name| family_key(name) == key);
        listed.cloned().unwrap_or(family)
    }
}

/// The id of the face of `family` with this weight and slant.
fn face_id(family: &str, bold: bool, italic: bool) -> String {
    text_pipeline::style_id(&format!("doc:{family}"), bold, italic)
}

impl Engine {
    /// A font that a file was loaded as, and the other styles its axes hold
    /// (issue #1329): each is a face like one with a file of its own, which
    /// comes before it. So are its weights that have a name (issue #1479); a
    /// document's font has the names of its table and no others.
    fn take_face(&mut self, face: LoadedFont) {
        let weights = match face.id().starts_with("doc:") {
            true => Vec::new(),
            false => face.named_weights(),
        };
        for style in face.other_styles().into_iter().chain(weights) {
            let held = self.fonts.get(style.id());
            if held.is_none_or(|held| held.style_of().is_some()) {
                self.fonts.insert(style.id().to_string(), Arc::new(style));
            }
        }
        self.fonts.insert(face.id().to_string(), Arc::new(face));
    }

    /// The font `id` goes, with the styles that were made from it.
    pub(crate) fn drop_face(&mut self, id: &str) {
        self.fonts.remove(id);
        self.fonts.retain(|_, face| face.style_of() != Some(id));
    }

    /// The current document's own fonts instead of the last one's.
    pub(crate) fn take_document_fonts(&mut self) {
        let package = self.undo.current().source_package.clone();
        let same = match (&self.document_fonts.package, &package) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        if same {
            return;
        }
        let read = package
            .as_deref()
            .map(format_docx::parts::embedded_fonts::embedded_fonts)
            .unwrap_or_default();
        let mut listed = Vec::with_capacity(read.listed.len());
        let mut table = text_pipeline::FontTable::default();
        for font in read.listed {
            let facts = text_pipeline::FontFacts {
                other_name: font.other_name,
                charset: font.charset,
                roman: font.roman,
            };
            table.entry(family_key(&font.name)).or_insert(facts);
            listed.push(font.name);
        }
        let before = std::mem::replace(
            &mut self.document_fonts,
            DocumentFonts {
                package,
                listed,
                table: Arc::new(table),
                ..DocumentFonts::default()
            },
        );
        /* Issue #1288 — a font nobody has may have another stand-in here. */
        if before.table != self.document_fonts.table {
            self.layout_cache.get_mut().clear();
            self.invalidate_layout_snapshot();
        }
        if !before.families.is_empty() {
            self.fonts.retain(|id, _| !id.starts_with("doc:"));
        }
        let now = &mut self.document_fonts;
        let mut refuse = |family: &str, reason| {
            if now.refused.iter().all(|r| r.family != family) {
                now.refused.push(RefusedFont {
                    family: family.to_string(),
                    reason,
                });
            }
        };
        let mut faces = Vec::new();
        for font in read.fonts {
            let family = font.names[0].clone();
            let id = face_id(&family, font.bold, font.italic);
            match LoadedFont::parse(id, font.data) {
                Ok(face) if face.rights().may_travel => {
                    let face = face.listed_as(font.names, font.bold, font.italic);
                    faces.push((family, face));
                }
                Ok(_) => refuse(&family, FontRefusal::Restricted),
                Err(_) => refuse(&family, FontRefusal::Unreadable),
            }
        }
        for family in &read.left_out {
            refuse(family, FontRefusal::Unreadable);
        }
        let mut taken = Vec::new();
        for (family, face) in faces {
            taken.push(face);
            if !now.families.contains(&family) {
                now.families.push(family);
            }
        }
        now.news = before.news || now.families != before.families || now.refused != before.refused;
        let changed = !(now.families.is_empty() && before.families.is_empty());
        for face in taken {
            self.take_face(face);
        }
        if changed {
            self.faces_changed();
        }
    }

    /// The faces under some ids are others now: what was laid out, painted or
    /// reported with the old ones goes.
    pub(crate) fn faces_changed(&mut self) {
        self.forget_reported_glyphs();
        /* The font set feeds layout; stale boxes must not survive. */
        self.layout_cache.get_mut().clear();
        self.invalidate_layout_snapshot();
        /* Issue #497 — nor stale pixels: a face reloaded under the same id
        draws an unchanged scene differently. The masks are kept by id too. */
        self.forget_painted_pages();
        self.atlas = GlyphAtlas::new();
    }

    /// `Event::DocumentFonts` when the document's fonts changed since the last
    /// call.
    pub(crate) fn document_fonts_event(&mut self) -> Option<Event> {
        let fonts = &mut self.document_fonts;
        std::mem::take(&mut fonts.news).then(|| Event::DocumentFonts {
            families: fonts.families.clone(),
            refused: fonts.refused.clone(),
        })
    }

    /// `Command::LoadFont`: the font `id` from its file, or gone without one.
    pub(crate) fn do_load_font(&mut self, id: String, bytes: Vec<u8>) -> Event {
        let mut metrics = BridgeMetrics::default();
        let mut face = None;
        if bytes.is_empty() {
            self.drop_face(&id);
        } else {
            let font = match LoadedFont::parse(id.clone(), bytes) {
                Ok(font) => font,
                Err(e) => {
                    return Event::error_kind(
                        bridge::ErrorKind::Internal,
                        format!("LoadFont: {e}"),
                    );
                }
            };
            let m = font.metrics(1.0);
            metrics = BridgeMetrics {
                units_per_em: m.units_per_em,
                ascent: m.ascent,
                descent: m.descent,
                leading: m.leading,
                cap_height: m.cap_height,
                x_height: m.x_height,
            };
            face = font.family_name().map(|family| bridge::LoadedFace {
                family: family.to_string(),
                bold: font.is_bold(),
                italic: font.is_italic(),
            });
            self.drop_face(&id);
            self.take_face(font);
        }
        self.faces_changed();
        Event::FontLoaded {
            id,
            metrics,
            /* Issue #329 — another set of faces can serve another family of
            the open document. */
            substituted: self.font_substitutions(),
            face,
        }
    }

    /// `Command::ExportPdf`. A PDF takes its fonts along; one that may not go
    /// (issue #1307) or that no PDF can hold (issue #632) stays here: the file
    /// is laid out without it, and the answer names it.
    /// Without `page_background` (issue #937) as if the page had no colour.
    pub(crate) fn export_pdf(
        &mut self,
        profile: format_pdf::PdfProfile,
        page_background: bool,
    ) -> Event {
        let export = |e: &Self| {
            if page_background {
                e.do_export_pdf(profile)
            } else {
                e.export_pdf_on_white(profile)
            }
        };
        let stays = |face: &LoadedFont| {
            /* What a colour face draws goes as pictures, never as a font. */
            let held = face.is_color() || format_pdf::can_embed(face);
            !(held && face.rights().may_travel)
        };
        if !self.fonts.values().any(|face| stays(face)) {
            return export(self);
        }
        let used = self.families_drawn_by(&stays);
        let fonts = self.fonts.clone();
        let cache = std::mem::replace(&mut self.layout_cache, new_layout_cache());
        let told = layout::take_missing_text();
        self.fonts.retain(|_, face| !stays(face));
        let mut event = export(self);
        /* What the page on the screen lacks is what it lacked. */
        layout::put_missing_text(told);
        self.fonts = fonts;
        self.layout_cache = cache;
        if let Event::PdfExported { notes, .. } = &mut event
            && !used.is_empty()
        {
            notes.push(bridge::ExportNote {
                kind: bridge::ExportNoteKind::FontNotEmbeddable,
                count: used.len() as u32,
                formats: Vec::new(),
                characters: Vec::new(),
                fonts: used,
            });
        }
        event
    }

    /// The families of the open document's text that a face of this `kind`
    /// draws, each once.
    fn families_drawn_by(&self, kind: &dyn Fn(&LoadedFont) -> bool) -> Vec<String> {
        let primary = self.layout_cfg.as_ref().map_or("", |c| c.font_id.as_str());
        let stack = self.font_stack(primary);
        let mut found: Vec<String> = Vec::new();
        font_substitution::visit_document_faces(self.undo.current(), &mut |script, face| {
            let Some(family) = face.font_family else {
                return;
            };
            let drawn = stack.resolve_detailed(script, Some(family), face.bold, face.italic);
            if let Some(name) = drawn
                .filter(|r| kind(r.face))
                .and_then(|r| r.face.family_name())
                && !found.iter().any(|f| f == name)
            {
                found.push(name.to_string());
            }
        });
        found
    }

    /// Whether the editor's own faces are there. A document's fonts come with
    /// it, in a recovery before any of them: alone they lay out nothing.
    pub(crate) fn has_faces(&self) -> bool {
        let mut ids = self.fonts.keys();
        ids.any(|id| !text_pipeline::serves_its_name(id))
    }
}
