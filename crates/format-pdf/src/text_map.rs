//! Issue #680 — the text a PDF reader extracts for every glyph the export
//! shows: the per-font `/ToUnicode` map and, where one map cannot say it,
//! a cluster's `/ActualText`.
//!
//! A `/ToUnicode` CMap maps a content-stream CODE to text, once per font,
//! and the exporter shows one code per glyph. Three document shapes defeat
//! a per-glyph map on its own:
//!
//! 1. **A cluster shaped to several glyphs** — a vocalised Arabic letter
//!    (a base glyph + a mark glyph), a decomposition. Giving every glyph
//!    the cluster's whole text (the pre-#680 harvest) extracted `بَ` as
//!    `بَبَ`.
//! 2. **One glyph standing for different text** — the fatha mark glyph
//!    after any letter, a face drawing U+002D and U+2010 (or U+0020 and
//!    U+00A0) with one glyph, an `fi` ligature glyph that is also U+FB01's.
//!    A font-wide map holds ONE decode per glyph.
//! 3. **A glyph standing for no source character** — the Kashida tatweels
//!    layout inserts to justify Arabic (issue #258 maps them to U+0640,
//!    because PDF/A requires every shown glyph to map to Unicode).
//!
//! The model:
//!
//! - [`run_clusters`] groups a run's glyphs into CLUSTERS — consecutive
//!   glyphs sharing a source offset — with the text each stands for. It is
//!   the ONE grouping the `/ToUnicode` harvest and the content emitter
//!   (`show_run`) share.
//! - [`harvest`] picks one decode per glyph id per font, in tiers, from
//!   the glyphs that are SHOWN (a leadered tab is not, and its glyph is
//!   the space glyph in most faces: its `\t` used to become the decode of
//!   every real space). A glyph that is its cluster's only glyph takes the
//!   cluster's text (the first one seen in document order wins; an
//!   invisible-formatting decode yields to a visible one, issue #335) —
//!   the pre-#680 rule, so most documents keep their CMap byte for byte.
//!   A glyph seen only inside multi-glyph clusters then takes the cluster
//!   character the face's own `cmap` draws with it (the fatha mark glyph is
//!   U+064E's), else whatever of the cluster's text its other glyphs'
//!   decodes leave over.
//! - [`actual_text`] is the emitter's check: when a cluster's shown glyphs,
//!   decoded through that map in LOGICAL order, do not spell the cluster's
//!   text, `show_run` wraps them in a `/Span << /ActualText (text) >> BDC
//!   … EMC` marked-content sequence (ISO 32000-1 §14.9.4), which replaces
//!   the decoded glyphs in a reader's extraction (poppler's `pdftotext`,
//!   which `tools/pdf-validate` runs, honours it). Copy, search and a
//!   screen reader then get exactly the source text: a real U+2010, `fi`
//!   where the text has U+FB01. Firefox does not know it and cuts the line
//!   there, which puts right-to-left text in the wrong order: a letter of
//!   such text gets ONE code instead (`moved_glyphs::joined`), its
//!   tatweels and all.
//!
//! A SYMBOL run (issue #764: a `<w:sym>`, or one code of a run set in
//! Symbol / Wingdings that no loaded face answers to) draws the Unicode
//! character its code stands for while its source bytes are the private-use
//! code (U+F0B7) or the U+FFFC anchor: `VisualRun::reads_as` carries that
//! character, and the cluster's text is exactly it — the `/ToUnicode`
//! decode of its glyph, and (when a shared glyph decodes otherwise, or a
//! face drew the `□` stand-in) its `/ActualText` — so a copied Word bullet
//! is `•`, never `U+F0B7`. A run showing a field's value of its page (issue
//! #784: PAGE, NUMPAGES, DATE) carries the text it was laid out from the same
//! way, or every footer would extract as the one number the document stores.
//!
//! An object placeholder (a U+FFFC segment no run reads otherwise; a note
//! reference shows its own marker text instead) keeps its glyphs'
//! `/ToUnicode` decode instead of an `/ActualText`. A layout-inserted break
//! hyphen (issues #326 / #335) is its own cluster: it copies as the hyphen it
//! draws, outside any span.

use layout::{LineBox, PageBox, ParagraphBox, PositionedGlyph, ReadsAs, VisualRun};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use text_pipeline::{FontStack, LoadedFont, ShapingDirection, needs_glyph};

/// One font's glyph id → Unicode decode (the `/ToUnicode` CMap before it
/// is re-keyed by subset code).
pub(crate) type UnicodeMap = BTreeMap<u16, Vec<char>>;

/// Where a run's glyph clusters point: the text they index and the bounds
/// the run covers in it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RunSource<'a> {
    text: &'a str,
    /// Byte offset of cluster 0 in `text`.
    base: usize,
    /// End of the run's bytes in `text` (clamped to it).
    end: usize,
    /// The synthetic break hyphen of a hyphenated line's last run.
    hyphen: Option<u16>,
}

impl<'a> RunSource<'a> {
    /// A line run of a paragraph whose source text is `text`.
    pub(crate) fn body(text: &'a str, line: &LineBox, run: &VisualRun, fonts: &FontStack) -> Self {
        Self {
            text,
            base: run.source_range.start as usize,
            end: (run.source_range.end as usize).min(text.len()),
            hyphen: break_hyphen(line, run, fonts),
        }
    }

    /// A `run` of a line that is shaped from a text of its own: a list item's
    /// number or a line's, the small text over a word.
    pub(crate) fn own(text: &'a str, run: &VisualRun) -> Self {
        Self {
            text,
            base: run.source_range.start as usize,
            end: (run.source_range.end as usize).min(text.len()),
            hyphen: None,
        }
    }
}

/// The source text a laid-out paragraph's clusters index: its
/// `source_paragraph_id` entry of `para_texts` (`""` when unset).
pub(crate) fn paragraph_text<'a>(para: &ParagraphBox, para_texts: &[&'a str]) -> &'a str {
    if para.source_paragraph_id == ParagraphBox::NO_SOURCE_ID {
        return "";
    }
    para_texts
        .get(para.source_paragraph_id as usize)
        .copied()
        .unwrap_or("")
}

/// Issues #335 / #326 — the glyph id of the synthetic break hyphen a
/// hyphenated line appended to `run` (`layout::hyphen::append_break_hyphen`),
/// if this run carries it.
fn break_hyphen(line: &LineBox, run: &VisualRun, fonts: &FontStack) -> Option<u16> {
    if line.hyphen.is_none() {
        return None;
    }
    let face = fonts.face(&run.font)?;
    let (gid, _, _) = layout::hyphen::hyphen_glyph(face, run.attrs.px_size)?;
    run.glyphs
        .iter()
        .any(|g| g.synthetic && g.leader.is_none() && g.id == gid)
        .then_some(gid)
}

/// `true` for a glyph `show_run` puts in a `Tj`: not `.notdef` (PDF/A
/// forbids it in any text-showing operator), not a floating or inline
/// object's sentinel (the object paints as an XObject), not a leadered
/// tab (its fill is painted in a separate pass).
pub(crate) fn shows(g: &PositionedGlyph) -> bool {
    g.id != 0 && g.float.is_none() && g.inline_picture.is_none() && g.leader.is_none()
}

/// One cluster of a run: glyphs that share a source offset.
#[derive(Debug, Clone)]
pub(crate) struct Cluster<'a> {
    /// The cluster's glyphs, as indices into `run.glyphs` (run order —
    /// visual, so an RTL cluster's glyphs come logical-last first).
    pub(crate) glyphs: Range<usize>,
    /// Where its text begins in the text the run was shaped from.
    pub(crate) at: u32,
    /// Nothing of the run is read behind it.
    pub(crate) last: bool,
    /// The text a reader must extract for the cluster, when it is known
    /// exactly: its source segment, or a note reference's own marker.
    /// `None` keeps the glyphs' `/ToUnicode` decode (module docs).
    pub(crate) text: Option<Cow<'a, str>>,
    /// The raw source segment — what the `/ToUnicode` harvest falls back
    /// to when `text` is `None` (a `<w:sym>` glyph's U+FFFC decode,
    /// issue #357).
    segment: Option<Cow<'a, str>>,
    /// A note reference (issue #80): its continuation glyphs are
    /// `synthetic` only for the caret, they are the marker's characters.
    note_marker: bool,
}

/// One glyph of a cluster that is not written as it was laid out.
pub(crate) struct Piece {
    /// Where it stands and what it takes.
    pub(crate) glyph: PositionedGlyph,
    /// Invisible, and so many times as wide as the glyph is.
    pub(crate) narrow: Option<f32>,
    /// The glyph of the embedded program, where it is not that one.
    pub(crate) id: Option<u16>,
}

impl Piece {
    pub(crate) fn of(glyph: PositionedGlyph) -> Self {
        Self {
            glyph,
            narrow: None,
            id: None,
        }
    }
}

impl<'a> Cluster<'a> {
    /// The text the cluster stands for, exact or not: [`Self::text`], else
    /// its raw source segment.
    pub(crate) fn source_text(&self) -> Option<&str> {
        self.text.as_deref().or(self.segment.as_deref())
    }
}

/// Split `run`'s glyphs into clusters, in run order (the ranges partition
/// `0..run.glyphs.len()`). A cluster's segment runs from its offset to the
/// next larger offset of a non-synthetic glyph (or the run's end), so a
/// ligature's segment holds every character it consumed.
pub(crate) fn run_clusters<'a>(run: &'a VisualRun, src: &RunSource<'a>) -> Vec<Cluster<'a>> {
    let glyphs = &run.glyphs;
    /* A run with a field's live value reads its own text. */
    let live = match &run.reads_as {
        Some(ReadsAs::Live(live)) => Some(&**live),
        _ => None,
    };
    let src = &live.map_or(*src, |live| RunSource {
        text: &live.text,
        base: 0,
        end: live.text.len(),
        hyphen: src.hyphen,
    });
    let cluster_of = |i: usize| {
        live.and_then(|live| live.clusters.get(i).copied())
            .unwrap_or(glyphs[i].cluster)
    };
    let mut bounds: Vec<usize> = (0..glyphs.len())
        .filter(|&i| !glyphs[i].synthetic)
        .map(|i| src.base + cluster_of(i) as usize)
        .collect();
    bounds.sort_unstable();
    bounds.dedup();
    let segment = |start: usize| -> Option<&'a str> {
        let end = bounds
            .iter()
            .copied()
            .find(|&b| b > start)
            .unwrap_or(src.end)
            .min(src.end);
        if start >= end {
            return None;
        }
        src.text.get(start..end)
    };
    let is_hyphen = |g: &PositionedGlyph| {
        src.hyphen
            .is_some_and(|h| g.synthetic && g.leader.is_none() && g.id == h)
    };

    let mut out = Vec::new();
    let mut i = 0;
    while i < glyphs.len() {
        let cluster = cluster_of(i);
        let mut j = i + 1;
        while j < glyphs.len() && cluster_of(j) == cluster {
            j += 1;
        }
        let start = src.base + cluster as usize;
        let note_marker = glyphs[i].inline_footnote_marker.is_some();
        let seg = if glyphs[i..j].iter().all(|g| g.synthetic) {
            None
        } else {
            segment(start)
        };
        let text = match glyphs[i].inline_footnote_marker.as_deref() {
            Some(marker) => Some(marker).filter(|m| !m.is_empty()),
            None => seg.filter(|s| !s.contains('\u{FFFC}')),
        };
        /* Issue #764 — a symbol run (a `<w:sym>`, or one code of a run in a
        symbol font no loaded face answers to) draws the Unicode character
        its code stands for while its source bytes are the private-use code
        / the U+FFFC anchor: the cluster's text IS that character, exactly
        (a stand-in glyph drawn for a character no face has still extracts
        as the character). */
        let (seg, text) = match &run.reads_as {
            Some(ReadsAs::Symbol(reads_as)) if !glyphs[i..j].iter().all(|g| g.synthetic) => {
                let reads_as: Cow<'a, str> = Cow::Owned(reads_as.to_string());
                (Some(reads_as.clone()), Some(reads_as))
            }
            _ => (seg.map(Cow::Borrowed), text.map(Cow::Borrowed)),
        };
        /* The break hyphen sits at its cluster's run-order edge (after an
        LTR cluster, before an RTL one): split it off. */
        let mut body = i..j;
        let mut hyphen_at = None;
        if body.len() > 1 && is_hyphen(&glyphs[body.start]) {
            hyphen_at = Some(body.start);
            body.start += 1;
        } else if body.len() > 1 && is_hyphen(&glyphs[body.end - 1]) {
            hyphen_at = Some(body.end - 1);
            body.end -= 1;
        }
        let last = bounds.last() == Some(&start);
        let hyphen = hyphen_at.map(|h| Cluster {
            glyphs: h..h + 1,
            at: start as u32,
            last,
            text: None,
            segment: None,
            note_marker: false,
        });
        let rest = Cluster {
            glyphs: body.clone(),
            at: start as u32,
            last,
            text,
            segment: seg,
            note_marker,
        };
        match hyphen {
            Some(h) if h.glyphs.start < body.start => out.extend([h, rest]),
            Some(h) => out.extend([rest, h]),
            None => out.push(rest),
        }
        i = j;
    }
    out
}

/// `run.glyphs[range]` in logical order (an RTL run stores them visually).
pub(crate) fn logical<'r>(
    run: &'r VisualRun,
    range: Range<usize>,
) -> Box<dyn Iterator<Item = &'r PositionedGlyph> + 'r> {
    let glyphs = &run.glyphs[range];
    match run.direction {
        ShapingDirection::Ltr => Box::new(glyphs.iter()),
        ShapingDirection::Rtl => Box::new(glyphs.iter().rev()),
    }
}

/// The `/ActualText` cluster `c` of `run` needs: its text, when the
/// cluster's shown glyphs decoded through `map` (logical order) do not
/// spell it. `None` when they do, when nothing shows, or when the
/// cluster's exact text is unknown.
pub(crate) fn actual_text<'c>(
    run: &VisualRun,
    c: &'c Cluster<'_>,
    map: Option<&UnicodeMap>,
) -> Option<&'c str> {
    let text = c.text.as_deref()?;
    let mut decoded = String::new();
    let mut any = false;
    for g in logical(run, c.glyphs.clone()).filter(|g| shows(g)) {
        any = true;
        match map.and_then(|m| m.get(&g.id)) {
            Some(chars) => decoded.extend(chars),
            None => return Some(text),
        }
    }
    (any && !same_text(&decoded, text)).then_some(text)
}

/// Are these the same text? The vowel signs of one letter may stand in another
/// order: each has a combining class of its own, so every order of them is
/// canonically equivalent (UAX #15). The shaper puts a shadda in front of the
/// vowel, whichever the document has first.
pub(crate) fn same_text(a: &str, b: &str) -> bool {
    let sorted = |text: &str| {
        let mut all: Vec<char> = text.chars().collect();
        for signs in all.chunk_by_mut(|a, b| is_vowel_sign(*a) && is_vowel_sign(*b)) {
            signs.sort_unstable();
        }
        all
    };
    a == b || sorted(a) == sorted(b)
}

pub(crate) fn is_vowel_sign(c: char) -> bool {
    matches!(c, '\u{064B}'..='\u{0652}' | '\u{0670}')
}

/// `true` when every character of a glyph's decode is invisible
/// formatting — issue #335: soft hyphen, bidi controls, zero-width
/// joiners / spaces, word joiner, BOM — or (issue #357) the U+FFFC object
/// placeholder a `<w:sym>` glyph's cluster points at. Such a decode
/// yields to any real one for the same glyph id.
pub(crate) fn is_weak_decode(chars: &[char]) -> bool {
    chars.iter().all(|&c| {
        matches!(
            c,
            '\u{00AD}'
                | '\u{061C}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FEFF}'
                | '\u{FFFC}'
        )
    })
}

/// Issues #681 / #861 — `true` when the page does not show what cluster `c`
/// of `run` says: a character meant to be seen (`text_pipeline::
/// needs_glyph` — a FORM FEED page break never is) shaped to `.notdef`, or
/// layout drew the visible stand-in (`stand_in`, the run face's glyph for
/// `UNKNOWN_SYMBOL`) for a character no loaded face has. The cluster's text
/// extracts either way; the ink is what the report tells about.
pub(crate) fn text_not_drawn(
    run: &VisualRun,
    c: &Cluster<'_>,
    face: Option<&LoadedFont>,
    stand_in: Option<u16>,
) -> bool {
    let missing = run.glyphs[c.glyphs.clone()].iter().any(|g| {
        let own_ink = g.float.is_none() && g.inline_picture.is_none() && g.leader.is_none();
        own_ink && !g.synthetic && (g.id == 0 || Some(g.id) == stand_in)
    });
    missing
        && c.source_text().is_some_and(|text| {
            text.chars().any(needs_glyph)
                && !text
                    .chars()
                    .any(|ch| stand_in.is_some() && face.and_then(|f| f.glyph_id(ch)) == stand_in)
        })
}

/// The pre-#680 rule for a glyph that is its cluster's only glyph: the
/// first decode seen wins, an invisible-formatting one yields to a
/// visible one.
fn insert_first_seen(map: &mut UnicodeMap, gid: u16, chars: Vec<char>) {
    if chars.is_empty() {
        return;
    }
    match map.entry(gid) {
        std::collections::btree_map::Entry::Vacant(v) => {
            v.insert(chars);
        }
        std::collections::btree_map::Entry::Occupied(mut o) => {
            if is_weak_decode(o.get()) && !is_weak_decode(&chars) {
                o.insert(chars);
            }
        }
    }
}

/// The document-wide harvest: per-font maps plus the multi-glyph clusters
/// resolved once every single-glyph decode is known.
#[derive(Default)]
struct Harvest {
    maps: HashMap<String, UnicodeMap>,
    deferred: Vec<Deferred>,
}

/// A cluster of several glyphs.
struct Deferred {
    font: String,
    /// In logical order: the glyph's id, and whether it takes room on the line.
    /// A vowel sign takes none.
    glyphs: Vec<(u16, bool)>,
    text: Vec<char>,
}

impl Harvest {
    /// A line that is shaped from a text of its own ([`RunSource::own`]).
    fn own_text(&mut self, line: &LineBox, text: &str) {
        for run in &line.runs {
            self.run(run, &RunSource::own(text, run));
        }
    }

    fn run(&mut self, run: &VisualRun, src: &RunSource<'_>) {
        let map = self.maps.entry(run.font.clone()).or_default();
        for c in run_clusters(run, src) {
            let Some(text) = c.source_text() else {
                continue;
            };
            /* Only a glyph that reaches a `Tj` has a decode worth
            keeping: a leadered tab's glyph (often the space glyph) must
            not decide what every real space extracts as. */
            let glyphs: Vec<(u16, bool)> = logical(run, c.glyphs.clone())
                .filter(|g| shows(g) && (c.note_marker || !g.synthetic))
                .map(|g| (g.id, g.x_advance != 0.0))
                .collect();
            let text = text.chars().collect();
            match glyphs.as_slice() {
                [] => {}
                [(gid, _)] => insert_first_seen(map, *gid, text),
                _ => self.deferred.push(Deferred {
                    font: run.font.clone(),
                    glyphs,
                    text,
                }),
            }
        }
    }

    fn finish(mut self, fonts: &FontStack) -> HashMap<String, UnicodeMap> {
        for Deferred { font, glyphs, text } in std::mem::take(&mut self.deferred) {
            let face = fonts.face(&font);
            let map = self.maps.entry(font).or_default();
            /* Tier 2 — the character the face's own cmap draws with the
            glyph (a mark glyph is its combining character's). */
            for &(gid, _) in &glyphs {
                if map.get(&gid).is_some_and(|d| !is_weak_decode(d)) {
                    continue;
                }
                if let Some(face) = face
                    && let Some(&c) = text.iter().find(|&&c| face.glyph_id(c) == Some(gid))
                {
                    map.insert(gid, vec![c]);
                }
            }
            /* Tier 3 — what of the cluster's text its decoded glyphs do
            not account for goes to the first glyph still without one;
            any further one takes the whole text (its clusters carry an
            `/ActualText` anyway). Of a letter and its vowel signs, the
            signs go to the glyphs that take no room (issue #797). */
            let mut rest = text.clone();
            for (gid, _) in &glyphs {
                for ch in map.get(gid).into_iter().flatten() {
                    if let Some(p) = rest.iter().position(|r| r == ch) {
                        rest.remove(p);
                    }
                }
            }
            let mut open = glyphs;
            open.retain(|(gid, _)| !map.contains_key(gid));
            let mut without_room = open.iter().filter(|g| !g.1).count();
            let mut signs = Vec::new();
            if open.len() > 1 && without_room > 0 {
                (signs, rest) = rest.into_iter().partition(|&c| is_vowel_sign(c));
            }
            for (gid, takes_room) in open {
                if map.contains_key(&gid) {
                    continue;
                }
                let mut decode = if !takes_room && !signs.is_empty() {
                    let own = if without_room > 1 { 1 } else { signs.len() };
                    signs.drain(..own).collect()
                } else {
                    std::mem::take(&mut rest)
                };
                without_room -= usize::from(!takes_room);
                if decode.is_empty() {
                    decode.clone_from(&text);
                }
                map.insert(gid, decode);
            }
        }
        self.maps
    }
}

/// Harvest a glyph-id → Unicode map, per font, from every laid-out page
/// (body, header / footer bands, note bands, text-box stories, the text of
/// drawings, line numbers). Paragraphs look up their source text by
/// `ParagraphBox::source_paragraph_id` — split paragraphs share an id, so
/// both halves resolve against the same text; a drawing brings its own table.
pub(crate) fn harvest(
    pages: &[PageBox],
    para_texts: &[&str],
    fonts: &FontStack,
) -> HashMap<String, UnicodeMap> {
    let mut h = Harvest::default();
    for page in pages {
        let mut collect_from = |para: &ParagraphBox, texts: &[&str]| {
            let text = paragraph_text(para, texts);
            for line in &para.lines {
                for run in &line.runs {
                    h.run(run, &RunSource::body(text, line, run, fonts));
                    let map = h.maps.entry(run.font.clone()).or_default();
                    add_leader_mappings(run, fonts, map);
                    add_kashida_mappings(run, fonts, map);
                    add_hyphen_mappings(line, run, fonts, map);
                    crate::formula::add_mappings(run, &mut h.maps);
                }
            }
            /* Issue #360 (found by veraPDF on a tagged list) — the list
            marker's glyphs map through the marker's own text, after the
            line runs, so a glyph the body already mapped keeps its
            entry. Without it a marker glyph that shows nowhere else ("2."
            in a list whose body never types a 2) had no `/ToUnicode`
            entry — a PDF/A-2u §6.2.11.7.2 / PDF/UA-1 §7.21.7 failure. */
            if let Some(marker) = &para.marker {
                h.own_text(&marker.line, &marker.text);
            }
            /* Issue #1189 — and the small texts over words through theirs. */
            for guide in para.lines.iter().flat_map(|l| l.runs.guides()) {
                h.own_text(&guide.line, &guide.text);
            }
        };
        let mut collect = |para: &ParagraphBox| collect_from(para, para_texts);
        crate::for_each_paragraph(&page.blocks, &mut collect);
        /* Issue #71 — band + footnote glyphs need `/ToUnicode` coverage
        too (a header-only character otherwise copies as nothing).
        `source_paragraph_id` for band paragraphs indexes the SAME
        `para_texts` table — engine-wasm appends part texts after the
        body walk. */
        if let Some(hf) = &page.header {
            crate::for_each_paragraph(&hf.blocks, &mut collect);
        }
        if let Some(hf) = &page.footer {
            crate::for_each_paragraph(&hf.blocks, &mut collect);
        }
        page.footnotes.for_each_paragraph(&mut collect);
        page.endnotes.for_each_paragraph(&mut collect);
        for f in &page.floats {
            if let Some(tb) = f.text_box.as_deref() {
                /* Issue #165 — nested stories too. */
                tb.for_each_story_blocks(&mut |blocks| {
                    crate::for_each_paragraph(blocks, &mut collect);
                });
            }
        }
        crate::for_each_drawing(page, &mut |d| {
            for t in d.texts() {
                let texts: Vec<&str> = t.texts.iter().map(String::as_str).collect();
                crate::for_each_paragraph(&t.blocks, &mut |p| collect_from(p, &texts));
            }
        });
        /* Issue #328 — a line number maps through its own text. */
        for n in &page.decor.line_numbers {
            h.own_text(&n.line, &n.text);
        }
    }
    for page in pages {
        crate::color_glyphs::for_each_run(page, &mut |run| {
            crate::color_glyphs::add_mappings(run, fonts, &mut h.maps);
        });
    }
    h.finish(fonts)
}

/// Issues #335 / #326 — a hyphenated line ends with a synthetic break
/// hyphen (`layout::hyphen::append_break_hyphen`): no source cluster.
/// Map its glyph id to the character it draws (U+002D, or U+2010 when the
/// face has no hyphen-minus) so PDF/A text extraction holds and copying
/// the line yields the hyphen Word's own export shows.
fn add_hyphen_mappings(line: &LineBox, run: &VisualRun, fonts: &FontStack, map: &mut UnicodeMap) {
    if break_hyphen(line, run, fonts).is_none() {
        return;
    }
    let Some(face) = fonts.face(&run.font) else {
        return;
    };
    if let Some((gid, _, ch)) = layout::hyphen::hyphen_glyph(face, run.attrs.px_size) {
        map.entry(gid).or_insert_with(|| vec![ch]);
    }
}

/// Issue #144 — a leadered tab glyph shows a REPEATED FILL CHARACTER (see
/// `emit_tab_leader_glyphs`), synthesized on the fly rather than shaped by
/// the layout pass, so it carries no source cluster. Map its glyph id
/// straight to the fill character so text extraction returns the
/// dots / hyphens / underscores, matching what a viewer copies out of a
/// real Word TOC. A no-op for `Heavy` / `MiddleDot` (`leader_fill_char`
/// returns `None`) or a font that can't shape the fill character —
/// `emit_tab_leader_rule` paints those as plain ink instead.
fn add_leader_mappings(run: &VisualRun, fonts: &FontStack, map: &mut UnicodeMap) {
    for glyph in &run.glyphs {
        let Some(kind) = glyph.leader else {
            continue;
        };
        let Some(ch) = crate::leader_fill_char(kind) else {
            continue;
        };
        let Some(face) = fonts.face(&run.font) else {
            continue;
        };
        let Some(gid) = face.glyph_id(ch) else {
            continue;
        };
        map.entry(gid).or_insert_with(|| vec![ch]);
    }
}

/// Issue #258 (found via the `tools/pdf-validate` tier-a Arabic-Kashida
/// corpus fixture — veraPDF flagged it under PDF/A-2u, ISO 19005-2
/// §6.2.11.7.2, "glyph can not be mapped to Unicode") — `inject_kashida`
/// (`crates/layout/src/paragraph.rs`) synthesizes a real Tatweel glyph
/// (U+0640) to elongate a justified Arabic line; it is `synthetic` (no
/// source cluster of its own), so the cluster harvest skips it. Map every
/// synthetic occurrence of the face's Tatweel glyph to `'\u{0640}'` — the
/// character the glyph draws, which PDF/A's every-glyph-maps rule needs.
/// Issue #680: it is not in the extracted text, which is the source text: it
/// is part of its letter's code, or under its cluster's `/ActualText`.
fn add_kashida_mappings(run: &VisualRun, fonts: &FontStack, map: &mut UnicodeMap) {
    let Some(face) = fonts.face(&run.font) else {
        return;
    };
    let Some(tatweel_gid) = face.glyph_id('\u{0640}') else {
        return;
    };
    for glyph in &run.glyphs {
        if glyph.synthetic && glyph.leader.is_none() && glyph.id == tatweel_gid {
            map.entry(glyph.id).or_insert_with(|| vec!['\u{0640}']);
        }
    }
}
