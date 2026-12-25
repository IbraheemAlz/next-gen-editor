//! Issue #329 — which font substitutions the open document's layout makes.
//!
//! The font stack substitutes a family the document names but the engine
//! does not have (`text_pipeline::FontStack::resolve_family`, the
//! `SUBSTITUTIONS` table). This module reports those substitutions to the
//! shell — `Event::DocumentLoaded.substituted` / `Event::FontLoaded.
//! substituted`, the Dev HUD's list and the telemetry count — by walking
//! the document's style spans exactly the way layout resolves them: every
//! shaped piece (script class × span, over text that reads one way) asks the
//! stack for the span's family in that piece's script slot, and a
//! `FamilyMatch::Substituted` answer is one (family, slot) entry.

use super::*;
use layout::boxes::SpanFace;
use std::collections::BTreeMap;
use text_pipeline::{
    FamilyMatch, Script, ScriptClass, Substitution, family_key, segment_by_script_class,
};

impl Engine {
    /// Issue #329 — the substitutions layout makes for the current
    /// document with the faces loaded now, sorted by (slot, family).
    /// Empty while no face is loaded.
    pub(crate) fn font_substitutions(&self) -> Vec<bridge::FontSubstitution> {
        if !self.has_faces() {
            return Vec::new();
        }
        let primary = self.layout_cfg.as_ref().map_or("", |c| c.font_id.as_str());
        let stack = self.font_stack(primary);
        document_font_substitutions(self.undo.current(), &stack)
    }
}

/// Issue #329 — the (family, script slot) substitutions `stack` makes for
/// the text of `doc`.
pub(crate) fn document_font_substitutions(
    doc: &DocumentTree,
    stack: &FontStack,
) -> Vec<bridge::FontSubstitution> {
    let mut found: BTreeMap<(u8, String), bridge::FontSubstitution> = BTreeMap::new();
    visit_document_faces(doc, &mut |script, face| {
        let style = (face.bold, face.italic);
        let entry = face
            .font_family
            .and_then(|family| stand_in(stack, family, script, style));
        if let Some(entry) = entry {
            let slot_order = (entry.slot == bridge::FontSlot::ComplexScript) as u8;
            found
                .entry((slot_order, entry.family.clone()))
                .or_insert(entry);
        }
    });
    found.into_values().collect()
}

/// Every piece of text a page of `doc` can show, as the script it is shaped
/// in and the face its run names: of the body (table cells included, nested
/// tables down to [`MAX_TABLE_LAYOUT_DEPTH`]), of every header / footer, of
/// every footnote / endnote and of the text boxes and shapes in them.
pub(crate) fn visit_document_faces(
    doc: &DocumentTree,
    visit: &mut impl FnMut(Script, SpanFace<'_>),
) {
    let sctx = StyleContext::of(doc);
    /* Issue #356 — a table cell's paragraphs resolve their fonts under
    the cell's table-style layer, as layout shapes them. */
    let mut each = |para: &engine::Paragraph, layer: Option<&engine::TableCellLayer>| {
        let sctx = sctx.in_cell(layer);
        let spans = build_style_spans(para, sctx, 11.0, 1.0);
        let pieces = spans
            .chunk_by(|a, b| a.fx.order == b.fx.order)
            .flat_map(|run| {
                let from = run[0].start as usize;
                let text = para.text.get(from..run[run.len() - 1].end as usize);
                let classes = segment_by_script_class(text.unwrap_or(""));
                classes
                    .into_iter()
                    .flat_map(move |(range, script, complex)| {
                        let within = move |s: &&StyleSpan| {
                            from + range.start < s.end as usize
                                && (s.start as usize) < from + range.end
                        };
                        run.iter()
                            .filter(within)
                            .map(move |s| (script, s.face_for(complex)))
                    })
            });
        for (script, face) in pieces {
            visit(script, face);
        }
    };
    visit_document(doc, &mut each);
}

/// Every paragraph of `doc` a page can show: the body (table cells included),
/// the header / footer stories, the note stories, and the stories of the text
/// boxes and shapes anchored in them.
pub(crate) fn visit_document(
    doc: &DocumentTree,
    visit: &mut impl FnMut(&engine::Paragraph, Option<&engine::TableCellLayer>),
) {
    let styles = &doc.table_styles;
    visit_blocks(doc.blocks.iter(), 0, styles, None, visit);
    let mut stories: Vec<(&String, &Vec<engine::Block>)> =
        doc.headers.iter().chain(doc.footers.iter()).collect();
    engine::sort::by(&mut stories, |a, b| a.0.cmp(b.0));
    for (_, blocks) in stories {
        visit_blocks(blocks.iter(), 0, styles, None, visit);
    }
    for story in doc
        .footnote_stories
        .values()
        .chain(doc.endnote_stories.values())
    {
        visit_blocks(story.body.iter(), 0, styles, None, visit);
    }
}

/// What `stack` draws `script` text named `family` with, bold and italic as
/// `style` says; `None` for a family that is there, and for one nothing stands
/// in for.
pub(crate) fn stand_in(
    stack: &FontStack,
    family: &str,
    script: Script,
    (bold, italic): (bool, bool),
) -> Option<bridge::FontSubstitution> {
    let r = stack.resolve_family(family, script, bold, italic)?;
    let FamilyMatch::Substituted(row) = r.matched else {
        return None;
    };
    Some(substitution_entry(row, stack.regular_face(r.id), r.face))
}

/// The wire entry for a substitution `row` served by the family of the
/// loaded face `id`.
fn substitution_entry(row: &Substitution, id: &str, face: &LoadedFont) -> bridge::FontSubstitution {
    /* The row's own spelling of the substitute that matched (by id or by
    the face's `name`-table family), else the face's first family name. */
    let id_key = family_key(id);
    let substitute = row
        .substitutes
        .iter()
        .find(|name| {
            let key = family_key(name);
            key == id_key || face.family_names().iter().any(|n| family_key(n) == key)
        })
        .map(|name| name.to_string())
        .or_else(|| face.family_names().first().cloned())
        .unwrap_or_else(|| id.to_string());
    bridge::FontSubstitution {
        family: row.family.to_string(),
        slot: match row.class {
            ScriptClass::Latin => bridge::FontSlot::Latin,
            ScriptClass::ComplexScript => bridge::FontSlot::ComplexScript,
        },
        substitute,
        substitute_id: id.to_string(),
        metric_compatible: row.metric_compatible,
    }
}

/// Depth-first visit of every paragraph in `blocks`, descending into table
/// cells and text boxes (bounded like table layout, issue #318). Issue #356
/// — each paragraph comes with the table-style layer of its innermost cell
/// (`layer` for `blocks` themselves; a nested table resolves its own, a text
/// box takes none from the cell it is anchored in).
fn visit_blocks<'a>(
    blocks: impl Iterator<Item = &'a engine::Block>,
    depth: u32,
    styles: &HashMap<String, engine::TableStyle>,
    layer: Option<&engine::TableCellLayer>,
    f: &mut impl FnMut(&engine::Paragraph, Option<&engine::TableCellLayer>),
) {
    for block in blocks {
        match block {
            engine::Block::Paragraph(p) => {
                f(p, layer);
                if depth < MAX_TABLE_LAYOUT_DEPTH {
                    for story in p.inline_objects.iter().flat_map(|o| o.stories()) {
                        visit_blocks(story.body.iter(), depth + 1, styles, None, f);
                    }
                }
            }
            engine::Block::Table(t) if depth < MAX_TABLE_LAYOUT_DEPTH => {
                let format = engine::resolve_table_layers(t, styles);
                for (ri, row) in t.rows.iter().enumerate() {
                    for (ci, cell) in row.cells.iter().enumerate() {
                        visit_blocks(
                            cell.blocks.iter(),
                            depth + 1,
                            styles,
                            format.layer(ri, ci),
                            f,
                        );
                    }
                }
            }
            engine::Block::Table(_) => {}
        }
    }
}
