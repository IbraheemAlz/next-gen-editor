//! Issues #700 / #701 — Arabic shaping across clusters and style seams.
//!
//! * #700: a Kashida elongation is a JUNCTION between two shaped clusters.
//!   A cluster joins on its logical-start side through its first
//!   non-transparent character and on its logical-end side through its
//!   last one, so a lam-alef ligature never takes a tatweel after its
//!   alef and a haraka never gets separated from its base.
//! * #701: paint-only attributes (colour, underline, highlight, faux
//!   synthesis) never change the glyphs: one shaping buffer per stretch
//!   that shares the shaping inputs, split back into runs by cluster; a
//!   real face / size change shapes each side with its neighbours as
//!   context, so the letters keep their joined forms.

use super::*;
use crate::boxes::StyleSpan;
use crate::line_fill::ComposedLine;
use std::collections::HashMap;
use std::sync::Arc;
use text_pipeline::justify_kashida::{JoinRole, join_role, joint};

const PX: f32 = 24.0;
const RED: [u8; 4] = [255, 0, 0, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];

/// Every Arabic face of the application.
pub(crate) const SHIPPED: [&str; 5] = [
    "amiri",
    "noto-naskh",
    "noto-naskh-bold",
    "cairo",
    "scheherazade",
];

/// One Arabic face (and Liberation Sans for Latin) under the given id.
pub(crate) fn stack(arabic: &str) -> FontStack {
    let face = |id: &str, bytes: &[u8]| {
        Arc::new(text_pipeline::LoadedFont::parse(id.into(), bytes.to_vec()).expect("font"))
    };
    let mut faces = HashMap::new();
    faces.insert(
        "latin".to_string(),
        face(
            "latin",
            include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf"),
        ),
    );
    let bytes: &[u8] = match arabic {
        "amiri" => include_bytes!("../../../ts/fonts/Amiri-Regular.ttf"),
        "noto-naskh" => include_bytes!("../../../ts/fonts/NotoNaskhArabic-Regular.ttf"),
        "noto-naskh-bold" => {
            include_bytes!("../../../ts/public/fonts/NotoNaskhArabic-Bold.ttf")
        }
        "cairo" => include_bytes!("../../../ts/public/fonts/Cairo-Regular.ttf"),
        "scheherazade" => include_bytes!("../../../ts/public/fonts/ScheherazadeNew-Regular.ttf"),
        other => panic!("unknown face {other}"),
    };
    faces.insert(arabic.to_string(), face(arabic, bytes));
    FontStack::from_faces(faces, "latin")
        .with_priority(Script::Arabic, &[arabic.to_string()])
        .with_priority(Script::Latin, &["latin"])
}

const ARABIC_FACES: [&str; 2] = ["amiri", "noto-naskh"];

pub(crate) fn span(start: usize, end: usize) -> StyleSpan {
    StyleSpan {
        start: start as u32,
        end: end as u32,
        px_size: PX,
        color: BLACK,
        bold: false,
        italic: false,
        underline: engine::UnderlineStyle::None,
        strike: false,
        bg_color: None,
        font_family: None,
        caps_transform: false,
        baseline_shift_px: 0.0,
        cs: None,
        fx: Default::default(),
    }
}

/// Spans covering `text`, the `(start, end)` byte ranges in `red`
/// coloured red (each range its own span), every other stretch black.
fn coloured(text: &str, red: &[(usize, usize)]) -> Vec<StyleSpan> {
    let mut out = Vec::new();
    let mut at = 0;
    for &(start, end) in red {
        if start > at {
            out.push(span(at, start));
        }
        out.push(StyleSpan {
            color: RED,
            ..span(start, end)
        });
        at = end;
    }
    if at < text.len() {
        out.push(span(at, text.len()));
    }
    out
}

pub(crate) fn config<'a>(
    fonts: &'a FontStack,
    text: &'a str,
    spans: &'a [StyleSpan],
    alignment: Alignment,
    max_width: f32,
) -> ParagraphConfig<'a> {
    ParagraphConfig {
        text,
        fonts,
        inline_objects: &[],
        spans,
        base_direction: ShapingDirection::Rtl,
        max_width,
        line_height: 40.0,
        line_height_exact: false,
        alignment,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: PX,
        tab_stops_px: &[],
        default_tab_px: crate::tabs::DEFAULT_TAB_GRID_PT,
        font_line: None,
        hyphenation: None,
        breaks: Default::default(),
    }
}

/// `text` shaped as one line that wrapped, then drawn out by `extra` px.
fn justified(fonts: &FontStack, text: &str, extra: f32) -> LineBox {
    let spans = [span(0, text.len())];
    drawn_out(
        &config(fonts, text, &spans, Alignment::LowKashida, 10_000.0),
        extra,
    )
}

/// The text of `cfg` as one line that wrapped, with `extra` px of room.
pub(crate) fn drawn_out(cfg: &ParagraphConfig<'_>, extra: f32) -> LineBox {
    let bidi = paragraph_bidi(cfg);
    let line = build_line(cfg, &bidi, 0, cfg.text.len());
    let mut line = ComposedLine {
        broke: true,
        width: line.width + extra,
        line,
        to_margin: false,
        last_tab: None,
        squeezed: false,
        lead: 0.0,
        needs: None,
    };
    justify(&mut line, cfg, &bidi);
    line.line
}

/// Characters of the shaped cluster that `run.glyphs[gi]` belongs to.
fn cluster_text<'t>(run: &VisualRun, gi: usize, text: &'t str) -> (usize, &'t str) {
    let start = (run.source_range.start + run.glyphs[gi].cluster) as usize;
    let end = run
        .glyphs
        .iter()
        .filter(|g| !g.synthetic)
        .map(|g| (run.source_range.start + g.cluster) as usize)
        .filter(|&c| c > start)
        .min()
        .unwrap_or(run.source_range.end as usize);
    (start, &text[start..end])
}

/// One elongation found on a justified line: the clusters on either side
/// of a block of synthetic Tatweel glyphs, in LOGICAL order (`earlier`
/// reads first), each as `(source byte, cluster text)`.
#[derive(Debug)]
struct Site<'t> {
    earlier: (usize, &'t str),
    later: (usize, &'t str),
}

/// Every Tatweel block of an all-RTL `line`. The glyph right of the block
/// is logically earlier, the one left of it logically later.
fn kashida_sites<'t>(line: &LineBox, text: &'t str) -> Vec<Site<'t>> {
    /* Visual left-to-right list of (run, glyph) over every run. */
    let flat: Vec<(usize, usize)> = line
        .runs
        .iter()
        .enumerate()
        .flat_map(|(ri, r)| (0..r.glyphs.len()).map(move |gi| (ri, gi)))
        .collect();
    let synthetic = |i: usize| line.runs[flat[i].0].glyphs[flat[i].1].synthetic;
    let cluster_of = |i: usize| cluster_text(&line.runs[flat[i].0], flat[i].1, text);
    let mut sites = Vec::new();
    let mut i = 0;
    while i < flat.len() {
        if !synthetic(i) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < flat.len() && synthetic(j) {
            j += 1;
        }
        assert!(i > 0 && j < flat.len(), "a Tatweel block at a line edge");
        sites.push(Site {
            earlier: cluster_of(j),
            later: cluster_of(i - 1),
        });
        i = j;
    }
    sites
}

/// The glyph immediately right of the block — the first glyph of the
/// logically-earlier side — and the one left of it, as (run, glyph).
fn block_neighbours(line: &LineBox) -> Vec<((usize, usize), (usize, usize))> {
    let flat: Vec<(usize, usize)> = line
        .runs
        .iter()
        .enumerate()
        .flat_map(|(ri, r)| (0..r.glyphs.len()).map(move |gi| (ri, gi)))
        .collect();
    let synthetic = |i: usize| line.runs[flat[i].0].glyphs[flat[i].1].synthetic;
    let mut out = Vec::new();
    let mut i = 0;
    while i < flat.len() {
        if !synthetic(i) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < flat.len() && synthetic(j) {
            j += 1;
        }
        out.push((flat[i - 1], flat[j]));
        i = j;
    }
    out
}

fn first_non_mark(s: &str) -> char {
    s.chars()
        .find(|&c| join_role(c) != JoinRole::Transparent)
        .expect("a letter")
}

fn last_non_mark(s: &str) -> char {
    s.chars()
        .rev()
        .find(|&c| join_role(c) != JoinRole::Transparent)
        .expect("a letter")
}

/// Every elongation of `line` sits at a real cursive junction: between two
/// different clusters, after a letter that has a left connector and before
/// one that has a right connector (read off the cluster's characters, not
/// its first one).
fn assert_sites_are_junctions(line: &LineBox, text: &str, face: &str) {
    for site in kashida_sites(line, text) {
        assert_ne!(
            site.earlier.0, site.later.0,
            "{face}: a Tatweel inside one cluster: {site:?}"
        );
        let after = last_non_mark(site.earlier.1);
        let next = first_non_mark(site.later.1);
        assert!(
            joint(after, next, false).is_some(),
            "{face}: Tatweel after {after:?} (U+{:04X}) before {next:?}: {site:?}",
            after as u32
        );
        /* Logically adjacent: nothing is skipped between the two sides. */
        assert_eq!(
            site.earlier.0 + site.earlier.1.len(),
            site.later.0,
            "{face}: {site:?}"
        );
    }
}

/* ---------------------------------------------------------------- #700 */

/// `كلام` — kaf, then the lam-alef ligature, then meem. The ligature ends
/// in an alef, which has no left connector: the only elongation site is
/// the stroke after the kaf (or none, should a face ligate the kaf too),
/// never between the ligature and the meem.
#[test]
fn kashida_never_follows_the_alef_of_a_lam_alef_ligature() {
    let text = "كلام";
    for face in ARABIC_FACES {
        let fonts = stack(face);
        let line = justified(&fonts, text, 30.0);
        assert_sites_are_junctions(&line, text, face);
        for site in kashida_sites(&line, text) {
            assert_eq!(
                site.earlier.0, 0,
                "{face}: the only junction is after the kaf: {site:?}"
            );
        }
    }
}

/// `الأمر` — alef, lam + alef-hamza (ligature), meem, reh: the one stroke
/// that can stretch is meem → reh.
#[test]
fn kashida_in_al_amr_lands_between_meem_and_reh() {
    let text = "الأمر";
    let meem = text.find('م').unwrap();
    let reh = text.find('ر').unwrap();
    for face in ARABIC_FACES {
        let fonts = stack(face);
        let line = justified(&fonts, text, 30.0);
        assert_sites_are_junctions(&line, text, face);
        let sites = kashida_sites(&line, text);
        assert_eq!(sites.len(), 1, "{face}: {sites:?}");
        assert_eq!(sites[0].earlier.0, meem, "{face}: {sites:?}");
        assert_eq!(sites[0].later.0, reh, "{face}: {sites:?}");
    }
}

/// `الأول` — alef, lam + alef-hamza (ligature), waw, lam: every stroke
/// either leaves a right-joining letter (alef, alef-hamza, waw) or lies
/// inside the ligature, so the word takes no Tatweel at all.
#[test]
fn kashida_never_stretches_al_awwal() {
    let text = "الأول";
    for face in ARABIC_FACES {
        let fonts = stack(face);
        let line = justified(&fonts, text, 30.0);
        let sites = kashida_sites(&line, text);
        assert!(sites.is_empty(), "{face}: {sites:?}");
    }
}

/// `كَتَبَ` — every letter carries a fatha. A mark is never separated
/// from its base by the elongation and nothing stretches after the final
/// beh: the sites are kaf → teh and teh → beh.
#[test]
fn kashida_keeps_every_haraka_on_its_base() {
    let text = "كَتَبَ";
    for face in ARABIC_FACES {
        let fonts = stack(face);
        let line = justified(&fonts, text, 30.0);
        assert_sites_are_junctions(&line, text, face);
        let sites = kashida_sites(&line, text);
        assert_eq!(sites.len(), 2, "{face}: {sites:?}");
        let beh = text.find('ب').unwrap();
        assert!(
            sites.iter().all(|site| site.earlier.0 < beh),
            "{face}: a Tatweel after the final beh: {sites:?}"
        );
        /* The glyph right of the block (the logically earlier side's
        visual-left edge) is that cluster's mark or its base — never the
        later cluster's mark sitting on the far side of the gap. */
        for (left, right) in block_neighbours(&line) {
            let lc = cluster_text(&line.runs[left.0], left.1, text).0;
            let rc = cluster_text(&line.runs[right.0], right.1, text).0;
            assert_ne!(lc, rc, "{face}: Tatweel between a mark and its base");
        }
    }
}

/// A whole paragraph — several lines of the four words — keeps every
/// elongation on a junction (the `layout_paragraph` path).
#[test]
fn justified_paragraph_elongates_only_at_junctions() {
    let text = "كلام الأمر الأول كَتَبَ كلام الأمر الأول كَتَبَ كلام الأمر الأول كَتَبَ";
    for face in ARABIC_FACES {
        let fonts = stack(face);
        let spans = [span(0, text.len())];
        let para = layout_paragraph(config(&fonts, text, &spans, Alignment::LowKashida, 260.0));
        assert!(para.lines.len() > 1, "{face}: the text must wrap");
        let mut stretched = 0;
        for line in &para.lines {
            assert_sites_are_junctions(line, text, face);
            stretched += kashida_sites(line, text).len();
        }
        assert!(stretched > 0, "{face}: nothing was elongated");
    }
}

/* ---------------------------------------------------------------- #701 */

/// Visual glyph ids of a line across all its runs.
fn glyph_ids(line: &LineBox) -> Vec<u16> {
    line.runs
        .iter()
        .flat_map(|r| r.glyphs.iter().map(|g| g.id))
        .collect()
}

/// Visual (id, advance, x offset, y offset) of every glyph of a line.
fn glyph_geometry(line: &LineBox) -> Vec<(u16, i32, i32, i32)> {
    let q = |v: f32| (v * 64.0).round() as i32;
    line.runs
        .iter()
        .flat_map(|r| {
            r.glyphs
                .iter()
                .map(|g| (g.id, q(g.x_advance), q(g.x_offset), q(g.y_offset)))
        })
        .collect()
}

fn line_with(fonts: &FontStack, text: &str, spans: &[StyleSpan]) -> LineBox {
    let cfg = config(fonts, text, spans, Alignment::Start, 10_000.0);
    build_line(&cfg, &paragraph_bidi(&cfg), 0, text.len())
}

fn measured(fonts: &FontStack, text: &str, spans: &[StyleSpan]) -> f32 {
    measure_text(fonts, text, 0, spans, ShapingDirection::Rtl, &[], None)
}

/// The colour each source byte is painted in.
fn colour_at(line: &LineBox, at: usize) -> [u8; 4] {
    line.runs
        .iter()
        .find(|r| (r.source_range.start as usize..r.source_range.end as usize).contains(&at))
        .map(|r| r.attrs.color)
        .unwrap_or_else(|| panic!("no run covers byte {at}"))
}

/// `كتاب` with only the teh red shapes to exactly the glyphs of the plain
/// word — kaf initial, teh medial, alef final, beh isolated — and the teh
/// is painted red. The width probe agrees with the built line.
#[test]
fn a_colour_change_inside_a_word_keeps_its_joining_forms() {
    let text = "كتاب";
    let teh = text.find('ت').unwrap();
    for face in ARABIC_FACES {
        let fonts = stack(face);
        let plain = line_with(&fonts, text, &[span(0, text.len())]);
        let spans = coloured(text, &[(teh, teh + 2)]);
        let line = line_with(&fonts, text, &spans);
        assert_eq!(glyph_geometry(&line), glyph_geometry(&plain), "{face}");
        assert_eq!(colour_at(&line, teh), RED, "{face}");
        assert_eq!(colour_at(&line, 0), BLACK, "{face}");
        assert_eq!(colour_at(&line, teh + 2), BLACK, "{face}");
        let w = measured(&fonts, text, &spans);
        assert!(
            (w - line.width).abs() < 0.01,
            "{face}: {w} vs {}",
            line.width
        );
        assert!(
            (w - plain.width).abs() < 0.01,
            "{face}: {w} vs {}",
            plain.width
        );
    }
}

/// A lam-alef pair split by a style seam (`سلام`, the alef red) still
/// forms the obligatory ligature. The ligature is ONE glyph, so it takes
/// one colour: its cluster's first character's (the lam's) — the alef's
/// red is not painted.
#[test]
fn a_lam_alef_split_by_a_style_seam_still_ligates() {
    let text = "سلام";
    let alef = text.find('ا').unwrap();
    let lam = text.find('ل').unwrap();
    for face in ARABIC_FACES {
        let fonts = stack(face);
        let plain = line_with(&fonts, text, &[span(0, text.len())]);
        let spans = coloured(text, &[(alef, alef + 2)]);
        let line = line_with(&fonts, text, &spans);
        assert_eq!(glyph_ids(&line), glyph_ids(&plain), "{face}");
        assert_eq!(colour_at(&line, lam), BLACK, "{face}");
        /* Every run is cluster-aligned: no run starts inside a cluster. */
        for r in &line.runs {
            assert!(!r.glyphs.is_empty(), "{face}: an empty run {r:?}");
        }
        let w = measured(&fonts, text, &spans);
        assert!(
            (w - plain.width).abs() < 0.01,
            "{face}: {w} vs {}",
            plain.width
        );
    }
}

/// `كَتَبَ` with every fatha red: the marks keep their own colour AND
/// their attachment — the glyphs and their offsets are the plain word's.
#[test]
fn coloured_harakat_keep_their_base_and_their_colour() {
    let text = "كَتَبَ";
    let marks: Vec<(usize, usize)> = text
        .char_indices()
        .filter(|&(_, c)| c == '\u{064E}')
        .map(|(i, c)| (i, i + c.len_utf8()))
        .collect();
    for face in ARABIC_FACES {
        let fonts = stack(face);
        let plain = line_with(&fonts, text, &[span(0, text.len())]);
        let spans = coloured(text, &marks);
        let line = line_with(&fonts, text, &spans);
        assert_eq!(glyph_geometry(&line), glyph_geometry(&plain), "{face}");
        for &(mark, _) in &marks {
            assert_eq!(colour_at(&line, mark), RED, "{face}: fatha at {mark}");
            assert_eq!(colour_at(&line, mark - 2), BLACK, "{face}: base at {mark}");
        }
        let w = measured(&fonts, text, &spans);
        assert!(
            (w - plain.width).abs() < 0.01,
            "{face}: {w} vs {}",
            plain.width
        );
    }
}

/// The glyph `ch` takes alone — its ISOLATED form.
fn isolated(fonts: &FontStack, face: &str, ch: char) -> u16 {
    let font = fonts.face(face).expect("face");
    let run = shape_text(font, &ch.to_string(), ShapingDirection::Rtl, PX);
    assert_eq!(run.glyphs.len(), 1);
    run.glyphs[0].glyph_id as u16
}

/// The (non-synthetic) glyph shaped for the character at byte `at`.
fn glyph_at(line: &LineBox, at: usize) -> u16 {
    line.runs
        .iter()
        .flat_map(|r| r.glyphs.iter().map(move |g| (r, g)))
        .find(|(r, g)| !g.synthetic && (r.source_range.start + g.cluster) as usize == at)
        .map(|(_, g)| g.id)
        .unwrap_or_else(|| panic!("no glyph at {at}"))
}

/// A REAL shaping change inside a word — the teh of `كتاب` at twice the
/// size — still takes the joined forms: each side is shaped with its
/// neighbours as context, so the kaf is initial, the teh medial and the
/// alef final (none of them isolated, as each side shaped alone made
/// them). A face's contextual alternates across the seam (Amiri's `calt`)
/// only ever see one buffer, so the glyphs equal the plain word's only
/// where the face has none (Noto Naskh Arabic).
#[test]
fn a_size_change_inside_a_word_keeps_its_joining_forms() {
    let text = "كتاب";
    let teh = text.find('ت').unwrap();
    let alef = text.find('ا').unwrap();
    for face in ARABIC_FACES {
        let fonts = stack(face);
        let plain = line_with(&fonts, text, &[span(0, text.len())]);
        let spans = vec![
            span(0, teh),
            StyleSpan {
                px_size: PX * 2.0,
                ..span(teh, teh + 2)
            },
            span(teh + 2, text.len()),
        ];
        let line = line_with(&fonts, text, &spans);
        assert_eq!(line.runs.len(), 3, "{face}");
        for (at, ch) in [(0, 'ك'), (teh, 'ت'), (alef, 'ا')] {
            assert_ne!(
                glyph_at(&line, at),
                isolated(&fonts, face, ch),
                "{face}: {ch} shaped isolated"
            );
        }
        if face == "noto-naskh" {
            assert_eq!(glyph_ids(&line), glyph_ids(&plain), "{face}");
        }
        let w = measured(&fonts, text, &spans);
        assert!(
            (w - line.width).abs() < 0.01,
            "{face}: {w} vs {}",
            line.width
        );
    }
}

/// Latin too: a colour change between `A` and `V` keeps the pair kerned.
#[test]
fn a_colour_change_keeps_latin_kerning() {
    let fonts = stack("amiri");
    let text = "AVA";
    let plain = {
        let spans = [span(0, text.len())];
        let cfg = ParagraphConfig {
            base_direction: ShapingDirection::Ltr,
            ..config(&fonts, text, &spans, Alignment::Start, 10_000.0)
        };
        build_line(&cfg, &paragraph_bidi(&cfg), 0, text.len())
    };
    let spans = coloured(text, &[(1, 2)]);
    let cfg = ParagraphConfig {
        base_direction: ShapingDirection::Ltr,
        ..config(&fonts, text, &spans, Alignment::Start, 10_000.0)
    };
    let line = build_line(&cfg, &paragraph_bidi(&cfg), 0, text.len());
    assert_eq!(glyph_geometry(&line), glyph_geometry(&plain));
    assert_eq!(colour_at(&line, 1), RED);
}
