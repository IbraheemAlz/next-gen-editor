//! Issue #680 — the text a reader extracts from an export is exactly the
//! source text: multi-glyph clusters (Arabic letter + harakat), glyphs
//! shared by different text (an `fi` ligature vs U+FB01, U+002D vs
//! U+2010), Kashida tatweels. Decoded the way a viewer does — the codes
//! through each font's own `/ToUnicode`, an `/ActualText` span replacing
//! the glyphs it encloses (`test_support::extracted_pieces`). Plus the
//! issue #681 / #711 export notes.

use super::test_support::{
    content_streams, decode_codes, extracted_pieces, extracted_text, searchable_text, text_blocks,
    to_unicode_cmaps,
};
use super::*;
use layout::{Margins, ParagraphConfig, Size, StyleSpan, layout_paragraph};
use std::sync::Arc;
use text_pipeline::{Alignment, ShapingDirection};

pub(super) fn stack() -> FontStack {
    let mut faces: HashMap<String, Arc<LoadedFont>> = HashMap::new();
    for (id, bytes) in [
        (
            "liberation",
            &include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf")[..],
        ),
        (
            "amiri",
            &include_bytes!("../../../ts/fonts/Amiri-Regular.ttf")[..],
        ),
        /* Its `fi` ligature glyph is also U+FB01's. */
        (
            "carlito",
            &include_bytes!("../../../ts/public/fonts/Carlito-Regular.ttf")[..],
        ),
        /* One glyph draws U+0020 and U+00A0. */
        (
            "noto-naskh",
            &include_bytes!("../../../ts/fonts/NotoNaskhArabic-Regular.ttf")[..],
        ),
    ] {
        let face = LoadedFont::parse(id.into(), bytes.to_vec()).expect("parse font");
        faces.insert(id.to_string(), Arc::new(face));
    }
    FontStack::from_faces(faces, "liberation")
}

pub(super) fn span(text: &str, family: &str) -> StyleSpan {
    StyleSpan {
        start: 0,
        end: text.len() as u32,
        px_size: 20.0,
        color: [0, 0, 0, 255],
        bold: false,
        italic: false,
        underline: engine::UnderlineStyle::None,
        strike: false,
        bg_color: None,
        font_family: Some(family.into()),
        caps_transform: false,
        baseline_shift_px: 0.0,
        cs: None,
        fx: Default::default(),
    }
}

/// One paragraph to lay out: text, face id, bold and italic, direction,
/// alignment, width.
pub(super) struct Para<'a> {
    pub(super) text: &'a str,
    pub(super) face: &'a str,
    pub(super) style: (bool, bool),
    pub(super) rtl: bool,
    pub(super) justify: bool,
    pub(super) width: f32,
}

impl<'a> Para<'a> {
    pub(super) fn ltr(text: &'a str) -> Self {
        Self {
            text,
            face: "liberation",
            style: (false, false),
            rtl: false,
            justify: false,
            width: 451.0,
        }
    }

    pub(super) fn arabic(text: &'a str) -> Self {
        Self {
            text,
            face: "amiri",
            style: (false, false),
            rtl: true,
            justify: false,
            width: 451.0,
        }
    }
}

/// One A4 page holding `paras`, stacked; paragraph `i` has source id `i`.
pub(super) fn page(stack: &FontStack, paras: &[Para<'_>]) -> PageBox {
    page_with(stack, paras, |p| {
        let mut span = span(p.text, p.face);
        (span.bold, span.italic) = p.style;
        vec![span]
    })
}

/// [`page`] with each paragraph in the `spans` of its own.
pub(super) fn page_with(
    stack: &FontStack,
    paras: &[Para<'_>],
    spans: impl Fn(&Para<'_>) -> Vec<StyleSpan>,
) -> PageBox {
    let mut blocks = Vec::new();
    let mut y = 0.0_f32;
    for (i, p) in paras.iter().enumerate() {
        let mut para = layout_paragraph(ParagraphConfig {
            text: p.text,
            fonts: stack,
            spans: &spans(p),
            base_direction: if p.rtl {
                ShapingDirection::Rtl
            } else {
                ShapingDirection::Ltr
            },
            max_width: p.width,
            line_height: 30.0,
            line_height_exact: false,
            alignment: if p.justify {
                Alignment::Justify
            } else {
                Alignment::Start
            },
            indent_start_px: 0.0,
            indent_end_px: 0.0,
            first_line_indent_px: 0.0,
            hanging_indent_px: 0.0,
            marker_text: None,
            px_size_for_marker: 20.0,
            inline_objects: &[],
            tab_stops_px: &[],
            default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
            font_line: None,
            hyphenation: None,
            breaks: Default::default(),
        });
        para.source_paragraph_id = i as u32;
        para.origin.y = y;
        y += para.size.height + 10.0;
        blocks.push(LayoutBlock::Paragraph(para));
    }
    PageBox {
        size: Size {
            width: 595.0,
            height: 842.0,
        },
        margins: Margins::uniform(72.0),
        scale: 1.0,
        blocks,
        header: None,
        footer: None,
        header_offset: 36.0,
        footer_offset: 36.0,
        footnotes: layout::NoteBand::default(),
        endnotes: layout::NoteBand::default(),
        hf_role: layout::HeaderRole::Default,
        page_number: 1,
        floats: Vec::new(),
        decor: Default::default(),
    }
}

pub(super) fn export(
    page: &PageBox,
    stack: &FontStack,
    paras: &[Para<'_>],
    profile: PdfProfile,
) -> Vec<u8> {
    let texts: Vec<&str> = paras.iter().map(|p| p.text).collect();
    let mut out = Vec::new();
    export_pdf(std::slice::from_ref(page), stack, &texts, profile, &mut out).expect("export");
    out
}

/// The page's text objects as extracted pieces, one `Vec` per text object
/// (`BT` … `ET`), in content order.
fn objects(pdf: &[u8]) -> Vec<Vec<String>> {
    let pieces = extracted_pieces(pdf).into_iter().next().expect("one page");
    pieces
        .split(|p| p == "\n")
        .filter(|o| !o.is_empty())
        .map(<[String]>::to_vec)
        .collect()
}

/// The logical text of one single-direction text object.
fn logical(pieces: &[String], rtl: bool) -> String {
    if rtl {
        pieces.iter().rev().map(String::as_str).collect()
    } else {
        pieces.concat()
    }
}

/// How many `/ActualText` spans the page's content streams carry.
pub(super) fn spans(pdf: &[u8]) -> usize {
    content_streams(pdf)
        .iter()
        .map(|s| String::from_utf8_lossy(s).matches("/ActualText").count())
        .sum()
}

const HARAKAT: &str = "بَ تَ كَتَبَ الْوَلَدُ";

/// The issue's own acceptance test: `بَ تَ` — two clusters of a base glyph
/// and the SAME fatha glyph — decodes to the source through the font's
/// `/ToUnicode` alone (no glyph carries its whole cluster any more), so
/// even a reader that ignores `/ActualText` gets it right.
#[test]
fn vocalised_arabic_decodes_through_to_unicode_alone() {
    let stack = stack();
    let paras = [Para::arabic("بَ تَ")];
    let page = page(&stack, &paras);
    let pdf = export(&page, &stack, &paras, PdfProfile::A2u);
    let block = content_streams(&pdf)
        .iter()
        .flat_map(|s| text_blocks(s))
        .next()
        .expect("one text object");
    assert!(block.len() >= 5, "base + mark glyphs: {block:?}");
    let cmaps = to_unicode_cmaps(&pdf);
    assert_eq!(cmaps.len(), 1, "Amiri only");
    /* One code per glyph, visual order: decode each, read RTL. */
    let pieces: Vec<String> = block
        .iter()
        .map(|&c| decode_codes(&[c], &cmaps[0]))
        .collect();
    assert_eq!(logical(&pieces, true), "بَ تَ");
    assert_eq!(spans(&pdf), 0, "nothing left for /ActualText to fix");
}

/// Arabic with harakat (marks on joined letters, sukun, damma, tanween),
/// an `fi` ligature beside the precomposed U+FB01 that shares its glyph,
/// and Arabic whose NO-BREAK SPACE shares the space glyph: every paragraph
/// extracts as exactly its source, under every profile — tagged included.
#[test]
fn arabic_harakat_and_fi_ligature_extract_exactly() {
    let stack = stack();
    let latin = "fine fish \u{FB01}le";
    let nbsp = "بَيْتٌ\u{A0}كَبِيرٌ جَمِيلٌ";
    let paras = [
        Para::arabic(HARAKAT),
        Para {
            face: "carlito",
            ..Para::ltr(latin)
        },
        Para {
            face: "noto-naskh",
            ..Para::arabic(nbsp)
        },
    ];
    let page = page(&stack, &paras);
    let carlito = stack.face("carlito").expect("carlito");
    let fi = text_pipeline::shape_text(carlito, "fi", ShapingDirection::Ltr, 20.0);
    assert_eq!(
        fi.glyphs
            .iter()
            .map(|g| g.glyph_id as u16)
            .collect::<Vec<_>>(),
        vec![carlito.glyph_id('\u{FB01}').expect("U+FB01")],
        "precondition: `fi` shapes to U+FB01's glyph"
    );
    let naskh = stack.face("noto-naskh").expect("noto-naskh");
    assert_eq!(
        naskh.glyph_id(' '),
        naskh.glyph_id('\u{A0}'),
        "precondition: one glyph draws U+0020 and U+00A0"
    );
    for profile in [
        PdfProfile::Plain,
        PdfProfile::A1b,
        PdfProfile::A2u,
        PdfProfile::X3,
        PdfProfile::Ua1,
    ] {
        let pdf = export(&page, &stack, &paras, profile);
        let objs = objects(&pdf);
        assert_eq!(objs.len(), 3, "{profile:?}: {objs:?}");
        assert_eq!(logical(&objs[0], true), HARAKAT, "{profile:?}");
        assert_eq!(logical(&objs[1], false), latin, "{profile:?}");
        assert_eq!(logical(&objs[2], true), nbsp, "{profile:?}");
        /* Exactly one shared glyph's second meaning needs a span: U+FB01
        (the ligature's `fi` came first). The NBSP or the space, whichever
        the harvest met second, stands in Arabic text: it has a code of its
        own (`moved_glyphs::joined`). */
        assert_eq!(spans(&pdf), 1, "{profile:?}");
    }
}

/// The ligature is real: `fi` shapes to ONE glyph whose decode is both
/// letters, so it needs no span.
#[test]
fn a_ligature_glyph_decodes_to_every_character_it_consumed() {
    let stack = stack();
    let paras = [Para {
        face: "carlito",
        ..Para::ltr("fi")
    }];
    let page = page(&stack, &paras);
    let pdf = export(&page, &stack, &paras, PdfProfile::A2u);
    let block = content_streams(&pdf)
        .iter()
        .flat_map(|s| text_blocks(s))
        .next()
        .expect("one text object");
    assert_eq!(block.len(), 1, "one ligature glyph");
    assert_eq!(decode_codes(&block, &to_unicode_cmaps(&pdf)[0]), "fi");
    assert_eq!(spans(&pdf), 0);
}

/// Kashida-justified Arabic extracts as its source text: the tatweels
/// layout inserted are part of the letter they stretch (`moved_glyphs::joined`).
#[test]
fn kashida_tatweels_stay_out_of_the_extracted_text() {
    let stack = stack();
    let text = "الحمد لله الذي جعل السلام طريقا للتفاهم بين الأمم وجعل التسامح أساسا للتعايش المشترك";
    let paras = [Para {
        justify: true,
        width: 300.0,
        ..Para::arabic(text)
    }];
    let page = page(&stack, &paras);
    let LayoutBlock::Paragraph(p) = &page.blocks[0] else {
        unreachable!("one paragraph")
    };
    assert!(p.lines.len() >= 2, "wraps, so a justified line exists");
    let tatweel = stack.face("amiri").unwrap().glyph_id('\u{0640}').unwrap();
    assert!(
        p.lines
            .iter()
            .flat_map(|l| &l.runs)
            .flat_map(|r| &r.glyphs)
            .any(|g| g.synthetic && g.id == tatweel),
        "precondition: the justified line carries injected tatweels"
    );
    let pdf = export(&page, &stack, &paras, PdfProfile::A2u);
    /* The paragraph is ONE text object and each line reads right to left
    on its own, so the reversed pieces spell the lines last-first. */
    let expected: String = p
        .lines
        .iter()
        .rev()
        .map(|l| {
            let start = l.runs.iter().map(|r| r.source_range.start).min().unwrap();
            let end = l.runs.iter().map(|r| r.source_range.end).max().unwrap();
            &text[start as usize..end as usize]
        })
        .collect();
    let got = logical(&objects(&pdf)[0], true);
    assert_eq!(got, expected);
    assert!(!got.contains('\u{0640}'), "no tatweel in the text: {got}");
    assert_eq!(spans(&pdf), 0, "nothing has to be explained");
}

/// The kashida paragraph's text (justified, so tatweels are injected).
const KASHIDA: &str =
    "الحمد لله الذي جعل السلام طريقا للتفاهم بين الأمم وجعل التسامح أساسا للتعايش المشترك";

/// Issue #680 — the `tools/pdf-validate --native` text-layer document:
/// vocalised Arabic, an `fi` ligature beside U+FB01, an NBSP sharing the
/// space glyph, Kashida-justified Arabic. Returns the stack, the page and
/// the paragraph texts (each the exact text a reader must extract).
pub(super) fn text_layer_fixture() -> (FontStack, PageBox, Vec<&'static str>) {
    let stack = stack();
    let paras = [
        Para::arabic(HARAKAT),
        Para {
            face: "carlito",
            ..Para::ltr("fine fish \u{FB01}le")
        },
        Para {
            face: "noto-naskh",
            ..Para::arabic("بَيْتٌ\u{A0}كَبِيرٌ جَمِيلٌ")
        },
        Para {
            justify: true,
            width: 300.0,
            ..Para::arabic(KASHIDA)
        },
    ];
    let page = page(&stack, &paras);
    let texts = paras.iter().map(|p| p.text).collect();
    (stack, page, texts)
}

/* ================================================================
Issue #861 — colour emoji: pictures on the page, text in the layer.
================================================================ */

const EMOJI: &str = "Hi \u{1F600} \u{1F44D}\u{1F3FD} \u{2764}\u{FE0F} \
    \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} 1\u{FE0F}\u{20E3}!";

/// The `tools/pdf-validate --native` emoji document: one line, and its text.
pub(super) fn emoji_fixture() -> (FontStack, PageBox, Vec<&'static str>) {
    let mut faces: HashMap<String, Arc<LoadedFont>> = HashMap::new();
    let latin = "../../ts/fonts/LiberationSans-Regular.ttf";
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(latin);
    let latin = (
        "liberation".to_string(),
        std::fs::read(path).expect("font file"),
    );
    for (id, bytes) in text_pipeline::test_fonts::emoji_faces()
        .into_iter()
        .chain([latin])
    {
        let face = LoadedFont::parse(id.clone(), bytes).expect("parse font");
        faces.insert(id, Arc::new(face));
    }
    let stack = FontStack::from_faces(faces, "liberation");
    let page = page(&stack, &[Para::ltr(EMOJI)]);
    (stack, page, vec![EMOJI])
}

#[test]
fn emoji_are_pictures_that_read_as_their_text() {
    let (stack, page, texts) = emoji_fixture();
    for profile in [
        PdfProfile::Plain,
        PdfProfile::A1b,
        PdfProfile::A2u,
        PdfProfile::X3,
        PdfProfile::Ua1,
    ] {
        let mut pdf = Vec::new();
        let report = export_pdf_with_media(
            std::slice::from_ref(&page),
            &stack,
            &texts,
            &HashMap::new(),
            profile,
            &mut pdf,
        )
        .expect("export");
        assert_eq!(report, PdfExportReport::default(), "{profile:?}");
        assert_eq!(extracted_text(&pdf)[0], format!("{EMOJI}\n"), "{profile:?}");
        let content = content_streams(&pdf).concat();
        let painted = |name: &str| {
            let op = format!("/{name} Do");
            content
                .windows(op.len())
                .filter(|w| *w == op.as_bytes())
                .count()
        };
        for i in 0..5 {
            assert_eq!(painted(&format!("Em{i}")), 1, "{profile:?}: Em{i}");
        }
        /* The megabytes of the face stay out; PDF/A-1 and X-3 have no
        transparency. */
        assert!(pdf.len() < 200_000, "{profile:?}: {} bytes", pdf.len());
        let masks = searchable_text(&pdf).matches("/SMask").count();
        let opaque = matches!(profile, PdfProfile::A1b | PdfProfile::X3);
        assert_eq!(masks, if opaque { 0 } else { 5 }, "{profile:?}");
    }
}

/// Issue #855 — a scaled run's emoji are as wide as its letters (they used to
/// keep their width and cover the text behind them).
#[test]
fn an_emoji_in_a_scaled_run_is_scaled_too() {
    let (stack, page, texts) = emoji_fixture();
    let mut narrow = page.clone();
    for b in &mut narrow.blocks {
        let layout::LayoutBlock::Paragraph(p) = b else {
            continue;
        };
        for run in p.lines.iter_mut().flat_map(|l| &mut l.runs) {
            run.attrs.fx.x_scale = 0.5;
        }
    }
    /* `w 0 0 h x y cm` right before the picture. */
    let size = |page: &PageBox| {
        let (pdf, _) = export_report(page, &stack, &texts);
        let content = String::from_utf8_lossy(&content_streams(&pdf).concat()).into_owned();
        let (before, _) = content.split_once("/Em0 Do").expect("the first emoji");
        let matrix = before.trim_end().lines().last().expect("its matrix");
        let n: Vec<f32> = matrix.split(' ').flat_map(str::parse).collect();
        (n[0], n[3])
    };
    let ((w, h), (narrow_w, narrow_h)) = (size(&page), size(&narrow));
    assert!((narrow_w - w / 2.0).abs() < 0.01, "{narrow_w} of {w}");
    assert_eq!(narrow_h, h);
}

/* ================================================================
Issue #681 — text that cannot reach the page is reported, never
silently dropped; a non-finite operand never reaches a stream.
================================================================ */

fn export_report(page: &PageBox, stack: &FontStack, texts: &[&str]) -> (Vec<u8>, PdfExportReport) {
    let mut out = Vec::new();
    let report = export_pdf_with_media(
        std::slice::from_ref(page),
        stack,
        texts,
        &HashMap::new(),
        PdfProfile::A2u,
        &mut out,
    )
    .expect("export");
    (out, report)
}

#[test]
fn characters_without_a_glyph_are_reported() {
    let stack = stack();
    /* Liberation Sans has no CJK: one cluster draws the stand-in (issue
    #861) and is reported. A FORM FEED (the engine's page break) is never a
    missing glyph, and neither is a box the author typed. */
    let text = "a\u{6F22}b\u{25A1}\u{C}";
    let paras = [Para::ltr(text)];
    let page = page(&stack, &paras);
    let (pdf, report) = export_report(&page, &stack, &[text]);
    assert_eq!(
        report.warnings,
        [PdfWarning::MissingGlyphs {
            count: 1,
            characters: vec!["\u{6F22}".into()],
        }]
    );
    assert_eq!(
        extracted_text(&pdf)[0],
        "a\u{6F22}b\u{25A1}\n",
        "the stand-in reads as the character it stands for"
    );
}

/// Issue #1025 — the report names what is not drawn, each character once, and
/// stays short whatever the document holds.
#[test]
fn a_report_names_a_few_of_the_characters_that_are_not_drawn() {
    let stack = stack();
    let named = |text: &str| {
        let page = page(&stack, &[Para::ltr(text)]);
        let (_, report) = export_report(&page, &stack, &[text]);
        match &report.warnings[..] {
            [PdfWarning::MissingGlyphs { count, characters }] => (*count, characters.clone()),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(
        named("\u{4E2D}a\u{6587}\u{4E2D}"),
        (3, vec!["\u{4E2D}".to_string(), "\u{6587}".to_string()])
    );
    let many: String = ('\u{4E00}'..'\u{4E20}').collect();
    let (count, names) = named(&many);
    assert_eq!((count, names.len()), (32, 9));
    assert_eq!(names[7], "\u{4E07}");
    assert_eq!(names[8], "\u{2026}");
    let marked = format!("\u{4E2D}{}", "\u{301}".repeat(500));
    let (_, names) = named(&marked);
    assert_eq!(names[0].chars().count(), 16);
}

/// Issue #861 — text no face draws: every box extracts as its own cluster's
/// text (one `/ToUnicode` decode cannot say it for a glyph that stands for
/// four different clusters), an emoji sequence whole, a run in either
/// direction.
#[test]
fn stand_ins_extract_as_the_text_they_stand_for() {
    let stack = stack();
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    let ltr = format!("ok \u{2714} \u{4E2D}\u{6587} {family}!");
    let rtl = "\u{062F} \u{2714} \u{0631}";
    let export = |para: Para<'_>, text: &str| {
        let page = page(&stack, &[para]);
        let (pdf, report) = export_report(&page, &stack, &[text]);
        let count = report.warnings.iter().find_map(|w| match w {
            PdfWarning::MissingGlyphs { count, .. } => Some(*count),
            _ => None,
        });
        (extracted_pieces(&pdf).concat(), count)
    };
    let (pieces, count) = export(Para::ltr(&ltr), &ltr);
    assert_eq!(pieces.concat(), format!("{ltr}\n"));
    assert_eq!(count, Some(4));
    /* Pieces are in visual order: a right-to-left line reads backwards. */
    let (mut pieces, count) = export(Para::arabic(rtl), rtl);
    pieces.reverse();
    assert_eq!(pieces.concat().trim(), rtl);
    assert_eq!(count, Some(1));
}

/// Issue #790 — a letter borrowed from another loaded face is embedded with
/// that face and extracts as itself; nothing is missing.
#[test]
fn text_borrowed_from_another_face_extracts() {
    let stack = stack();
    /* Carlito has no Hebrew; Liberation Sans does. */
    let text = "a \u{05D0}\u{05D1} b";
    let page = page(
        &stack,
        &[Para {
            face: "carlito",
            ..Para::ltr(text)
        }],
    );
    let (pdf, report) = export_report(&page, &stack, &[text]);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(to_unicode_cmaps(&pdf).len(), 2, "both faces are embedded");
    /* The Hebrew word is a right-to-left run: visual order. */
    assert_eq!(extracted_text(&pdf)[0], "a \u{05D1}\u{05D0} b\n");
}

#[test]
fn non_finite_geometry_is_dropped_and_reported() {
    let stack = stack();
    let text = "abc def";
    let paras = [Para::ltr(text)];
    let mut page = page(&stack, &paras);
    let LayoutBlock::Paragraph(p) = &mut page.blocks[0] else {
        unreachable!()
    };
    p.lines[0].runs[0].glyphs[1].x_offset = f32::NAN;
    p.lines[0].runs[0].glyphs[2].y_offset = f32::INFINITY;
    let (pdf, report) = export_report(&page, &stack, &[text]);
    assert!(
        report
            .warnings
            .contains(&PdfWarning::NonFiniteGeometry { count: 2 }),
        "{:?}",
        report.warnings
    );
    let content = String::from_utf8_lossy(&content_streams(&pdf)[0]).into_owned();
    assert!(
        !content.contains("NaN") && !content.contains("inf"),
        "{content}"
    );
    assert_eq!(extracted_text(&pdf)[0], "a def\n");
    /* A run whose size is not a number shows nothing at all. */
    let mut page = self::page(&stack, &paras);
    let LayoutBlock::Paragraph(p) = &mut page.blocks[0] else {
        unreachable!()
    };
    p.lines[0].runs[0].attrs.px_size = f32::NAN;
    let shown = p.lines[0].runs[0].glyphs.len();
    let (pdf, report) = export_report(&page, &stack, &[text]);
    assert!(
        report
            .warnings
            .contains(&PdfWarning::NonFiniteGeometry { count: shown }),
        "{:?}",
        report.warnings
    );
    let content = String::from_utf8_lossy(&content_streams(&pdf)[0]).into_owned();
    assert!(!content.contains("NaN"), "{content}");
}

#[test]
fn a_run_whose_font_is_not_embedded_is_reported() {
    let stack = stack();
    let paras = [Para::ltr("lost")];
    let page = page(&stack, &paras);
    /* The resource table lacks the run's face. */
    let objs: Vec<(String, FontObj)> = Vec::new();
    let (_, notes) = build_content_noted(&page, &objs, &stack);
    assert_eq!(
        notes.into_warnings().collect::<Vec<_>>(),
        vec![PdfWarning::FontMissing {
            font: "liberation".into(),
            glyphs: 4
        }]
    );
}

/// Astral characters (an emoji, CJK Extension B) round-trip through the
/// `/ToUnicode` CMap as UTF-16 surrogate pairs.
#[test]
fn astral_characters_round_trip_through_to_unicode() {
    let mut map = text_map::UnicodeMap::new();
    map.insert(1, vec!['\u{1F600}']);
    map.insert(2, vec!['a', '\u{20000}', 'b']);
    let cmap = build_unicode_cmap(Some(&map));
    let text = String::from_utf8_lossy(&cmap);
    assert!(text.contains("<0001> <D83DDE00>"), "{text}");
    assert!(text.contains("<0002> <0061D840DC000062>"), "{text}");
    let parsed = super::test_support::parse_bfchar(&cmap);
    assert_eq!(parsed[&1], "\u{1F600}");
    assert_eq!(parsed[&2], "a\u{20000}b");
}
