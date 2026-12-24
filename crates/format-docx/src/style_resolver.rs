//! Style cascade resolver (Phase 3 / OOXML §17.7.2).
//!
//! Folds the paragraph + run cascade described by [`crate::parts::styles`]
//! into the engine's flat `ParaProperties` / `SpanStyle`. The reader applies
//! this once per `<w:p>` and `<w:r>`; the engine never sees a `pStyle` /
//! `rStyle` reference.
//!
//! ## Cascade order (root-first)
//!
//! 1. `<w:docDefaults>/<w:pPrDefault>` / `<w:rPrDefault>`.
//! 2. The paragraph style chain — walked from the most-distant ancestor
//!    toward the leaf via repeated `<w:basedOn>` hops, then folded
//!    leaf-last so the child overrides the parent. The leaf is the
//!    paragraph's `<w:pStyle>`, or — issue #556 — the DEFAULT paragraph
//!    style (`w:default="1"`, usually `Normal`) when it names none or
//!    one the part does not define ([`StyleTable::applied_paragraph_style`]).
//! 3. (Runs only) The character style chain, applied on top of the
//!    paragraph style's run formatting: the run's `<w:rStyle>`, or — issue
//!    #558 — the DEFAULT character style (`w:default="1"`, Word's
//!    `DefaultParagraphFont`) when it names none. The default one is not
//!    folded into spans: the engine applies it at span-materialize time
//!    (`DocumentTree::default_char_style`,
//!    [`StyleResolver::default_character_style`]), so a regenerated run
//!    never writes it as direct formatting.
//! 4. Direct `<w:pPr>` (paragraph) / `<w:rPr>` (run).
//!
//! ## Cycle protection
//!
//! `<w:basedOn>` chains are capped at [`MAX_CHAIN`] entries and tracked with
//! a visited-id set: a self-loop or any cycle aborts at the first repeat,
//! and depth overflow is clamped silently. Malicious or corrupted
//! stylesheets cannot loop the parser.

use crate::parts::styles::{StyleDef, StyleKind, StyleTable};
use engine::{LinkStyle, ParaProperties, SpanStyle};
use std::collections::HashSet;

/// Cap on `<w:basedOn>` chain depth. Matches the ECMA-376 §17.7.4.5
/// implementation guidance ("no more than 10 levels"). Anything beyond is
/// almost certainly a malformed stylesheet; we silently clamp.
pub const MAX_CHAIN: usize = 10;

pub struct StyleResolver<'a> {
    table: &'a StyleTable,
}

impl<'a> StyleResolver<'a> {
    pub fn new(table: &'a StyleTable) -> Self {
        Self { table }
    }

    /// Resolve the **paragraph** cascade for a `<w:p>` carrying optional
    /// `pStyle` / direct `<w:pPr>`. Returns:
    ///
    /// - the effective `ParaProperties` (doc defaults + para-style chain +
    ///   direct `<w:pPr>`),
    /// - the **baseline** `SpanStyle` runs inherit from this paragraph (doc
    ///   defaults + para-style's `<w:rPr>` chain). Pass it into
    ///   [`Self::resolve_run`] for a run's full cascade.
    ///
    /// Issue #369 — the paragraph mark's `<w:pPr>/<w:rPr>` is deliberately
    /// NOT an input: Word applies it to the mark (the pilcrow) only, never
    /// to the paragraph's runs, so it cannot be part of their baseline.
    /// The reader models it as `Paragraph::mark_style` instead.
    pub fn resolve_paragraph(
        &self,
        p_style: Option<&str>,
        direct_ppr: ParaProperties,
    ) -> (ParaProperties, SpanStyle) {
        let mut run = self.table.defaults.run.clone();
        /* Issue #556 — a paragraph naming no (defined) paragraph style is
        formatted with the DEFAULT paragraph style: it is the chain's leaf
        exactly like an explicit `pStyle`, never a second fold. */
        let chain = self
            .table
            .applied_paragraph_style(p_style)
            .map(|id| self.collect_chain(id, StyleKind::Paragraph))
            .unwrap_or_default();
        /* Chain is leaf-first; reverse so the most distant ancestor
        applies first and the leaf overrides last. */
        for s in chain.iter().rev() {
            run = run.merged_with(s.run.clone());
        }
        /* Direct `<w:pPr>` is the highest specificity for paragraph
        properties. Issue #395 — one direction-aware cascade: borders
        fold per edge, and every level's logical `<w:start>` / `<w:end>`
        edge lands on the side the paragraph's FINAL direction (the
        cascaded `<w:bidi>`) names. */
        let para = ParaProperties::cascade(
            std::iter::once(&self.table.defaults.para)
                .chain(chain.iter().rev().map(|s| &s.para))
                .chain(std::iter::once(&direct_ppr)),
        );
        (para, run)
    }

    /// Resolve the **run** cascade for a `<w:r>` inside a paragraph.
    ///
    /// `baseline` is the second tuple value from
    /// [`Self::resolve_paragraph`]. `r_style` is the optional `<w:rStyle>`
    /// reference; `direct_rpr` is the `<w:rPr>` directly on this run.
    /// A run with no `rStyle` takes no character style HERE: the DEFAULT
    /// character style ([`Self::default_character_style`]) is applied by
    /// the engine at span-materialize time (issue #558), never baked into
    /// the span the reader stores.
    pub fn resolve_run(
        &self,
        baseline: SpanStyle,
        r_style: Option<&str>,
        direct_rpr: SpanStyle,
    ) -> SpanStyle {
        let mut run = baseline;
        if let Some(id) = r_style {
            let chain = self.collect_chain(id, StyleKind::Character);
            for s in chain.iter().rev() {
                run = run.merged_with(s.run.clone());
            }
        }
        run.merged_with(direct_rpr)
    }

    /// Issue #487 — the run formatting of a built-in CHARACTER style the
    /// engine needs outside any run (`LineNumber`: the line-number
    /// gutter's), its `basedOn` chain folded root-first and WITHOUT the
    /// docDefaults (the caller folds `defaults → this`). The style is
    /// found by its `w:styleId` (`id`, Word's own spelling) first, else
    /// by its `<w:name>` (`name`, compared ASCII case-insensitively —
    /// a localized id keeps Word's English built-in name); a name shared
    /// by several styles resolves to the smallest id so the answer never
    /// depends on map order. `None` when the document defines none.
    pub fn builtin_character_style(&self, id: &str, name: &str) -> Option<SpanStyle> {
        self.builtin_character_def(id, name)
            .map(|def| self.character_run(&def.id))
    }

    /// Issue #846 — the character styles links are shown in, under the ids
    /// this document gives them; none it does not define.
    pub fn link_styles(&self) -> Vec<LinkStyle> {
        [("Hyperlink", false), ("FollowedHyperlink", true)]
            .into_iter()
            .filter_map(|(name, followed)| {
                let def = self.builtin_character_def(name, name)?;
                Some(LinkStyle {
                    id: def.id.clone(),
                    run: self.character_run(&def.id),
                    followed,
                })
            })
            .collect()
    }

    /// The definition behind [`Self::builtin_character_style`].
    fn builtin_character_def(&self, id: &str, name: &str) -> Option<&StyleDef> {
        let by_id = self
            .table
            .by_id
            .get(id)
            .filter(|d| d.kind == StyleKind::Character);
        by_id.or_else(|| {
            self.table
                .by_id
                .values()
                .filter(|d| {
                    d.kind == StyleKind::Character
                        && d.name
                            .as_deref()
                            .is_some_and(|n| n.eq_ignore_ascii_case(name))
                })
                .min_by(|a, b| a.id.cmp(&b.id))
        })
    }

    /// What character style `id` gives a run: its `basedOn` chain folded
    /// root-first, WITHOUT the docDefaults.
    fn character_run(&self, id: &str) -> SpanStyle {
        let chain = self.collect_chain(id, StyleKind::Character);
        chain.iter().rev().fold(SpanStyle::default(), |run, s| {
            run.merged_with(s.run.clone())
        })
    }

    /// Issue #558 — the run formatting of the DEFAULT character style
    /// (`<w:style w:type="character" w:default="1">`, the part's last
    /// claimant — Word's `DefaultParagraphFont`), its `basedOn` chain
    /// folded root-first and WITHOUT the docDefaults (the engine folds
    /// `docDefaults → pStyle chain → this → the run`,
    /// `engine::StyleCascade::text_style`). It formats every run that
    /// names no character style (ECMA-376 §17.7.4.17); a run naming an
    /// undefined one keeps no character style, as before. `None` when the
    /// part defines no default character style or it formats nothing
    /// (Word's own carries no `<w:rPr>`), so such a document's model and
    /// layout are unchanged.
    pub fn default_character_style(&self) -> Option<SpanStyle> {
        let id = self.table.default_character.as_deref()?;
        let mut run = self.character_run(id);
        /* A style's `<w:rPr>` names no character style of its own. */
        run.char_style = None;
        (run != SpanStyle::default()).then_some(run)
    }

    /// Walk the `<w:basedOn>` chain leaf → root. Stops on cycle (visited),
    /// missing parent, kind mismatch, or [`MAX_CHAIN`] depth. Returns
    /// **leaf-first**; callers reverse for cascade application.
    fn collect_chain(&self, leaf_id: &str, kind: StyleKind) -> Vec<&StyleDef> {
        let mut chain: Vec<&StyleDef> = Vec::new();
        let mut visited: HashSet<&str> = HashSet::new();
        let mut current: Option<&str> = Some(leaf_id);
        while let Some(id) = current {
            if chain.len() >= MAX_CHAIN {
                break;
            }
            if !visited.insert(id) {
                /* Cycle. The chain so far is still safe to apply because
                the visited entry has already contributed once. */
                break;
            }
            let Some(def) = self.table.by_id.get(id) else {
                /* Dangling parent reference — Word tolerates these. */
                break;
            };
            /* Kind mismatch (e.g. paragraph style basedOn a table style) is
            illegal per spec; defensively stop the walk. */
            if def.kind != kind {
                break;
            }
            chain.push(def);
            current = def.based_on.as_deref();
        }
        chain
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::styles::{DocDefaults, StyleDef, StyleKind, StyleTable};
    use engine::{Alignment, SpanStyle};

    fn pstyle(id: &str, based_on: Option<&str>, run: SpanStyle) -> StyleDef {
        StyleDef {
            table: None,
            id: id.into(),
            name: None,
            kind: StyleKind::Paragraph,
            based_on: based_on.map(String::from),
            next: None,
            para: ParaProperties::default(),
            run,
            gallery: Default::default(),
        }
    }

    fn table_with(styles: Vec<StyleDef>, defaults: DocDefaults) -> StyleTable {
        let mut t = StyleTable {
            defaults,
            ..Default::default()
        };
        for s in styles {
            t.by_id.insert(s.id.clone(), s);
        }
        t
    }

    #[test]
    fn doc_defaults_apply_when_no_style_referenced() {
        let mut defaults = DocDefaults::default();
        defaults.para.alignment = Some(Alignment::Center);
        let t = table_with(vec![], defaults);
        let r = StyleResolver::new(&t);
        let (p, _) = r.resolve_paragraph(None, ParaProperties::default());
        assert_eq!(p.alignment, Some(Alignment::Center));
    }

    #[test]
    fn based_on_chain_folds_root_first() {
        /* Base sets bold; Child sets italic basedOn Base. Resolved style
        carries both, with Child winning on any conflict. */
        let base = pstyle(
            "Base",
            None,
            SpanStyle {
                bold: Some(true),
                ..Default::default()
            },
        );
        let child = pstyle(
            "Child",
            Some("Base"),
            SpanStyle {
                italic: Some(true),
                ..Default::default()
            },
        );
        let t = table_with(vec![base, child], DocDefaults::default());
        let r = StyleResolver::new(&t);
        let (_, run) = r.resolve_paragraph(Some("Child"), ParaProperties::default());
        assert_eq!(run.bold, Some(true));
        assert_eq!(run.italic, Some(true));
    }

    #[test]
    fn child_overrides_parent_on_conflict() {
        let base = pstyle(
            "Base",
            None,
            SpanStyle {
                bold: Some(true),
                ..Default::default()
            },
        );
        let child = pstyle(
            "Child",
            Some("Base"),
            SpanStyle {
                bold: Some(false),
                ..Default::default()
            },
        );
        let t = table_with(vec![base, child], DocDefaults::default());
        let r = StyleResolver::new(&t);
        let (_, run) = r.resolve_paragraph(Some("Child"), ParaProperties::default());
        assert_eq!(run.bold, Some(false));
    }

    #[test]
    fn cycle_does_not_loop_forever() {
        /* A → B → A. Both contribute once; resolver stops on the second
        visit. */
        let a = pstyle(
            "A",
            Some("B"),
            SpanStyle {
                bold: Some(true),
                ..Default::default()
            },
        );
        let b = pstyle(
            "B",
            Some("A"),
            SpanStyle {
                italic: Some(true),
                ..Default::default()
            },
        );
        let t = table_with(vec![a, b], DocDefaults::default());
        let r = StyleResolver::new(&t);
        let (_, run) = r.resolve_paragraph(Some("A"), ParaProperties::default());
        assert_eq!(run.bold, Some(true));
        assert_eq!(run.italic, Some(true));
    }

    #[test]
    fn self_cycle_is_safe() {
        let self_ref = pstyle(
            "X",
            Some("X"),
            SpanStyle {
                bold: Some(true),
                ..Default::default()
            },
        );
        let t = table_with(vec![self_ref], DocDefaults::default());
        let r = StyleResolver::new(&t);
        let (_, run) = r.resolve_paragraph(Some("X"), ParaProperties::default());
        assert_eq!(run.bold, Some(true));
    }

    #[test]
    fn dangling_parent_reference_is_tolerated() {
        let leaf = pstyle(
            "Leaf",
            Some("Missing"),
            SpanStyle {
                italic: Some(true),
                ..Default::default()
            },
        );
        let t = table_with(vec![leaf], DocDefaults::default());
        let r = StyleResolver::new(&t);
        let (_, run) = r.resolve_paragraph(Some("Leaf"), ParaProperties::default());
        assert_eq!(run.italic, Some(true));
    }

    #[test]
    fn direct_rpr_wins_over_style() {
        let style = pstyle(
            "S",
            None,
            SpanStyle {
                bold: Some(true),
                ..Default::default()
            },
        );
        let t = table_with(vec![style], DocDefaults::default());
        let r = StyleResolver::new(&t);
        let direct = SpanStyle {
            bold: Some(false),
            ..Default::default()
        };
        let (_, baseline) = r.resolve_paragraph(Some("S"), ParaProperties::default());
        let resolved = r.resolve_run(baseline, None, direct);
        assert_eq!(resolved.bold, Some(false));
    }

    #[test]
    fn character_style_overlays_paragraph_baseline() {
        let pstyle_def = pstyle(
            "P",
            None,
            SpanStyle {
                bold: Some(true),
                ..Default::default()
            },
        );
        let cstyle = StyleDef {
            table: None,
            id: "Emph".into(),
            name: None,
            kind: StyleKind::Character,
            based_on: None,
            next: None,
            para: ParaProperties::default(),
            run: SpanStyle {
                italic: Some(true),
                ..Default::default()
            },
            gallery: Default::default(),
        };
        let t = table_with(vec![pstyle_def, cstyle], DocDefaults::default());
        let r = StyleResolver::new(&t);
        let (_, baseline) = r.resolve_paragraph(Some("P"), ParaProperties::default());
        let resolved = r.resolve_run(baseline, Some("Emph"), SpanStyle::default());
        assert_eq!(resolved.bold, Some(true));
        assert_eq!(resolved.italic, Some(true));
    }

    #[test]
    fn chain_depth_capped_at_max() {
        let mut styles = Vec::new();
        for i in 0..30 {
            let parent = if i + 1 < 30 {
                Some(format!("S{}", i + 1))
            } else {
                None
            };
            styles.push(StyleDef {
                table: None,
                id: format!("S{i}"),
                name: None,
                kind: StyleKind::Paragraph,
                based_on: parent,
                next: None,
                para: ParaProperties::default(),
                run: SpanStyle::default(),
                gallery: Default::default(),
            });
        }
        let t = table_with(styles, DocDefaults::default());
        let r = StyleResolver::new(&t);
        let chain = r.collect_chain("S0", StyleKind::Paragraph);
        assert_eq!(chain.len(), MAX_CHAIN);
    }

    /// Issue #178 — a style's `<w:keepNext>` ON must be overridable by a
    /// paragraph's own explicit `w:val="0"`. Before #178 (`keep_next: bool`
    /// merged with `||`), a direct `false` could never win against an
    /// inherited `true`; `merged_with`'s `Option::or` now lets the direct
    /// override (applied last, highest specificity) win whenever it set
    /// the field at all.
    #[test]
    fn direct_keep_next_and_keep_lines_off_override_style_on() {
        let heading = StyleDef {
            table: None,
            id: "Heading".into(),
            name: None,
            kind: StyleKind::Paragraph,
            based_on: None,
            next: None,
            para: ParaProperties {
                keep_next: Some(true),
                keep_lines: Some(true),
                ..Default::default()
            },
            run: SpanStyle::default(),
            gallery: Default::default(),
        };
        let t = table_with(vec![heading], DocDefaults::default());
        let r = StyleResolver::new(&t);
        let direct_off = ParaProperties {
            keep_next: Some(false),
            keep_lines: Some(false),
            ..Default::default()
        };
        let (para, _) = r.resolve_paragraph(Some("Heading"), direct_off);
        assert_eq!(para.keep_next, Some(false));
        assert_eq!(para.keep_lines, Some(false));
        assert!(!para.keep_next_on());
        assert!(!para.keep_lines_on());

        /* Control: no direct override at all still inherits the style's
        ON, proving the cascade (not just the default) is exercised. */
        let (inherited, _) = r.resolve_paragraph(Some("Heading"), ParaProperties::default());
        assert!(inherited.keep_next_on());
        assert!(inherited.keep_lines_on());
    }

    /// Issue #556 — the DEFAULT paragraph style is the leaf of a
    /// paragraph that names no style (or one the part does not define):
    /// its pPr and rPr reach the paragraph and its run baseline, under
    /// the direct pPr; a style not based on it never sees it.
    #[test]
    fn the_default_paragraph_style_formats_unstyled_paragraphs() {
        let normal = StyleDef {
            para: ParaProperties {
                direction: Some(engine::TextDirection::Rtl),
                spacing: engine::Spacing {
                    before_twips: 120,
                    after_twips: 240,
                },
                ..Default::default()
            },
            ..pstyle(
                "Normal",
                None,
                SpanStyle {
                    font_size: Some(14.0),
                    ..Default::default()
                },
            )
        };
        let plain = pstyle("Plain", None, SpanStyle::default());
        let mut defaults = DocDefaults::default();
        defaults.para.spacing.after_twips = 160;
        let mut t = table_with(vec![normal, plain], defaults);
        t.default_paragraph = Some("Normal".into());
        let r = StyleResolver::new(&t);

        for p_style in [None, Some("Missing")] {
            let (p, run) = r.resolve_paragraph(p_style, ParaProperties::default());
            assert_eq!(p.direction, Some(engine::TextDirection::Rtl), "{p_style:?}");
            assert_eq!(p.spacing.after_twips, 240, "Normal over docDefaults");
            assert_eq!(run.font_size, Some(14.0), "the run baseline");
        }
        let direct_ltr = ParaProperties {
            direction: Some(engine::TextDirection::Ltr),
            ..Default::default()
        };
        let (p, _) = r.resolve_paragraph(None, direct_ltr);
        assert_eq!(p.direction, Some(engine::TextDirection::Ltr), "direct wins");
        assert_eq!(p.spacing.after_twips, 240);

        let (p, run) = r.resolve_paragraph(Some("Plain"), ParaProperties::default());
        assert_eq!(p.direction, None, "no Normal under a style not based on it");
        assert_eq!(p.spacing.after_twips, 160);
        assert_eq!(run.font_size, None);

        /* Issue #558 — the default CHARACTER style is not applied (yet):
        a run without rStyle folds only its baseline and direct rPr. */
        let resolved = r.resolve_run(SpanStyle::default(), None, SpanStyle::default());
        assert_eq!(resolved, SpanStyle::default());
    }
}
