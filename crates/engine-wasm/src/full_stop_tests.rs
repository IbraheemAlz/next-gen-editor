//! Issue #508 — "when adding a period, the text appears above the period
//! instead of beside it": a full stop and what stands beside it are on ONE
//! line and on ONE baseline, whatever is typed in front of it and behind it,
//! in every face the editor ships, in every place text is typed in
//! ([`PLACES`]), letter by letter, at any zoom and while it changes, also when
//! a face arrives late. A mark that stands at its word goes to the next line
//! alone only when it has no room beside it on a line of their own; one behind
//! a space goes alone, as in Word (issue #1311).

use super::*;
use crate::composition_page_tests::on_the_pages;
use crate::review_record_tests::open;
use crate::story_tab_tests::apply as send;
use crate::varied_documents::Rng;
use format_docx::test_fixtures as fixtures;
use std::collections::BTreeSet;
use std::sync::OnceLock;

pub(super) type Face = (&'static str, Vec<u8>, Arc<LoadedFont>);

/// The faces of `ts/public/fonts.json`: the three a page starts with, then the
/// ones that stand in for the faces of other programs.
pub(super) fn faces() -> &'static [Face] {
    static FACES: OnceLock<Vec<Face>> = OnceLock::new();
    FACES.get_or_init(|| {
        [
            ("liberation", "LiberationSans"),
            ("amiri", "Amiri"),
            ("noto-naskh", "NotoNaskhArabic"),
            ("cairo", "Cairo"),
            ("carlito", "Carlito"),
            ("caladea", "Caladea"),
            ("liberation-serif", "LiberationSerif"),
            ("liberation-mono", "LiberationMono"),
            ("gelasio", "Gelasio"),
            ("selawik", "Selawik"),
            ("scheherazade-new", "ScheherazadeNew"),
        ]
        .into_iter()
        .map(|(id, file)| {
            let root = env!("CARGO_MANIFEST_DIR");
            let path = format!("{root}/../../ts/public/fonts/{file}-Regular.ttf");
            let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
            let font = LoadedFont::parse(id.to_string(), bytes.clone()).expect("a face");
            (id, bytes, Arc::new(font))
        })
        .collect()
    })
}

/// The document as the shell shows it, with the first `loaded` faces.
pub(super) fn shell(mut e: Engine, loaded: usize) -> Engine {
    e.fonts.clear();
    for (id, _, font) in &faces()[..loaded] {
        e.fonts.insert(id.to_string(), font.clone());
    }
    let ids = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();
    e.font_priority = HashMap::from([
        (text_pipeline::Script::Latin, ids(&["liberation"])),
        (text_pipeline::Script::Arabic, ids(&["amiri", "noto-naskh"])),
        (
            text_pipeline::Script::Common,
            ids(&["liberation", "carlito"]),
        ),
    ]);
    e.layout_cfg = Some(RenderConfig {
        font_id: "liberation".to_string(),
        ..RenderConfig::shell_default()
    });
    e
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Paragraph,
    RightToLeftParagraph,
    CellAsWideAsItsWords,
    NarrowCell,
    NarrowParagraph,
    RightToLeftCell,
    NarrowRightToLeftCell,
    ListItem,
    RightToLeftListItem,
    TextBox,
    Header,
    Footer,
    Footnote,
}

pub(super) const PLACES: [Place; 13] = [
    Place::Paragraph,
    Place::RightToLeftParagraph,
    Place::CellAsWideAsItsWords,
    Place::NarrowCell,
    Place::NarrowParagraph,
    Place::RightToLeftCell,
    Place::NarrowRightToLeftCell,
    Place::ListItem,
    Place::RightToLeftListItem,
    Place::TextBox,
    Place::Header,
    Place::Footer,
    Place::Footnote,
];

/// Empty paragraphs whose mark says `family` and `half_points`, on a page 300
/// points wide: the places of the body in order.
pub(super) fn document(family: &str, half_points: u32) -> Vec<u8> {
    let look = format!(
        "<w:rPr><w:rFonts w:ascii=\"{family}\" w:hAnsi=\"{family}\" w:cs=\"{family}\"/>\
         <w:sz w:val=\"{half_points}\"/><w:szCs w:val=\"{half_points}\"/></w:rPr>"
    );
    let empty = |more: &str| format!("<w:p><w:pPr>{more}{look}</w:pPr></w:p>");
    let table = |layout: &str, width: u32, more: &str| {
        let cell = |p: String| {
            let width = match width {
                0 => String::new(),
                w => format!("<w:tcPr><w:tcW w:w=\"{w}\" w:type=\"dxa\"/></w:tcPr>"),
            };
            format!("<w:tc>{width}{p}</w:tc>")
        };
        let (a, b) = (cell(empty(more)), cell("<w:p/>".to_string()));
        format!(
            "<w:tbl><w:tblPr>{layout}</w:tblPr><w:tblGrid><w:gridCol w:w=\"{width}\"/>\
             <w:gridCol w:w=\"{width}\"/></w:tblGrid><w:tr>{a}{b}</w:tr></w:tbl>"
        )
    };
    let body = [
        empty(""),
        empty("<w:bidi/>"),
        table("", 0, ""),
        table("<w:tblLayout w:type=\"fixed\"/>", 1100, ""),
        empty("<w:ind w:left=\"3400\"/>"),
        table("<w:bidiVisual/>", 0, "<w:bidi/>"),
        table(
            "<w:bidiVisual/><w:tblLayout w:type=\"fixed\"/>",
            1100,
            "<w:bidi/>",
        ),
    ]
    .concat();
    let sect = "<w:sectPr><w:pgSz w:w=\"7400\" w:h=\"9000\"/><w:pgMar w:top=\"700\" \
         w:right=\"700\" w:bottom=\"700\" w:left=\"700\" w:header=\"300\" w:footer=\"300\" \
         w:gutter=\"0\"/></w:sectPr>";
    fixtures::settings_docx(&body, sect, "", "")
}

fn apply(e: &mut Engine, cmd: Command) {
    let evt = send(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

/// The caret into the empty paragraph of `place`, for text in `family` and
/// `half_points`.
pub(super) fn go(e: &mut Engine, place: Place, family: &str, half_points: u32) {
    let cell = |block| BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                bridge::PathStep::Block { idx: block },
                bridge::PathStep::Cell { row: 0, col: 0 },
                bridge::PathStep::Block { idx: 0 },
            ],
        },
        offset: 0,
    };
    let at = match place {
        Place::RightToLeftParagraph | Place::RightToLeftListItem => bpos_top(1, 0),
        Place::CellAsWideAsItsWords => cell(2),
        Place::NarrowCell => cell(3),
        Place::NarrowParagraph => bpos_top(4, 0),
        Place::RightToLeftCell => cell(5),
        Place::NarrowRightToLeftCell => cell(6),
        _ => bpos_top(0, 0),
    };
    let (start, end, caret) = (at.clone(), at.clone(), at);
    let range = BridgeLogicalRange { start, end };
    apply(e, Command::SetSelection { range, caret });
    let band = |area| Command::EnterHeaderFooter {
        page: 0,
        area,
        slot: None,
    };
    let enter = match place {
        Place::TextBox => Command::InsertTextBox {
            at: None,
            width_emu: 1_300_000,
            height_emu: 1_900_000,
        },
        Place::Header => band(bridge::HeaderFooterArea::Header),
        Place::Footer => band(bridge::HeaderFooterArea::Footer),
        Place::Footnote => Command::InsertFootnote { at: None },
        Place::ListItem | Place::RightToLeftListItem => {
            let kind = bridge::ListKind::Number;
            return apply(e, Command::ToggleList { range: None, kind });
        }
        _ => return,
    };
    apply(e, enter);
    let attrs = bridge::TextAttrsPatch {
        font_family: Some(family.to_string()),
        font_size: Some(half_points as f32 / 2.0),
        ..Default::default()
    };
    apply(e, Command::ApplyFormatting { range: None, attrs });
}

/// The room at the start of a line of `place`, in points.
fn indent(place: Place) -> f32 {
    match place {
        Place::NarrowParagraph => 170.0,
        Place::ListItem | Place::RightToLeftListItem => 36.0,
        _ => 0.0,
    }
}

/// The text of the paragraph the caret is in.
fn paragraph_text(e: &Engine) -> String {
    let caret = e.selection.as_ref().expect("a caret").caret.clone();
    let path = bridge_to_engine_path(caret.path);
    let story = e.story_doc();
    let tree = story.as_ref().unwrap_or(e.undo.current());
    tree.paragraph_at_path(&path)
        .expect("a paragraph")
        .text
        .clone()
}

/// Every paragraph of `blocks`, those in cells too.
fn paragraphs<'a>(blocks: &'a [LayoutBlock], out: &mut Vec<&'a layout::ParagraphBox>) {
    for block in blocks {
        match block {
            LayoutBlock::Paragraph(p) => out.push(p),
            LayoutBlock::Table(t) => {
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    paragraphs(&cell.content, out);
                }
            }
        }
    }
}

const MARKS: [char; 9] = [
    '.', ',', '\u{60c}', '\u{61f}', '\u{61b}', '!', '\u{2026}', ')', ':',
];

/// How far from the paragraph's edge the text of `line` begins.
fn begins_at(p: &layout::ParagraphBox, line: &layout::LineBox) -> f32 {
    match p.direction {
        ShapingDirection::Ltr => line.origin.x,
        ShapingDirection::Rtl => p.size.width - line.origin.x - line.width,
    }
}

/// No mark of the paragraph `pieces` (a page may cut it) begins a line when it
/// has room beside what it belongs to.
#[track_caller]
fn marks_stand_at_their_words<'a>(
    pieces: &[&'a layout::ParagraphBox],
    typed: &str,
    indent: f32,
    what: &str,
) {
    // Where a line may end: a mark belongs to the word it stands at.
    let units = text_pipeline::break_opportunities(typed);
    let of_piece = |p: &&'a layout::ParagraphBox| {
        let p = *p;
        p.lines.iter().map(move |l| (p, l))
    };
    let lines: Vec<_> = pieces.iter().flat_map(of_piece).collect();
    for (p, line) in &lines {
        let at = line.source_start as usize;
        let (Some(front), Some(rest)) = (typed.get(..at), typed.get(at..)) else {
            continue;
        };
        let starts_with_mark = rest.starts_with(MARKS);
        if at == 0 || !starts_with_mark || front.ends_with(char::is_whitespace) {
            continue;
        }
        let start = *units.iter().rfind(|&&b| b < at).expect("the start");
        let end = *units.iter().find(|&&b| b > at).expect("the end");
        let end = start + typed[start..end].trim_end().len();
        let word: f32 = lines
            .iter()
            .flat_map(|(_, l)| l.runs.iter())
            .flat_map(|r| {
                let glyphs = r.glyphs.iter();
                glyphs.map(move |g| (r.source_range.start + g.cluster, g))
            })
            .filter(|(at, _)| (start..end).contains(&(*at as usize)))
            .map(|(_, g)| g.x_advance)
            .sum();
        // A word that begins a line is cut where that line ends (one behind a
        // wide number has less room); any other goes on to the next line whole.
        let begins = lines.iter().find(|(_, l)| l.source_start as usize == start);
        let room = p.size.width - begins.map_or(indent, |(p, l)| begins_at(p, l));
        assert!(
            word > room - 0.05,
            "{what}: {:?} is {word} wide, has {room}, and its {:?} stands alone",
            &typed[start..end],
            rest.chars().next()
        );
    }
}

/// What the pages show of `typed` right now.
#[track_caller]
fn check(e: &Engine, typed: &str, place: Place, what: &str) {
    let snap = e.layout_snapshot.borrow();
    let pages = &snap.as_ref().expect("laid out").pages;
    let has_ink = |l: &&layout::LineBox| l.runs.iter().any(|r| !r.glyphs.is_empty());
    // The one paragraph with text, over all pages; a header is on each of them.
    let (mut in_text, mut in_notes) = (Vec::new(), Vec::new());
    for page in pages {
        let mut all = Vec::new();
        paragraphs(&page.blocks, &mut all);
        for f in &page.floats {
            if let Some(frame) = f.text_box.as_deref() {
                paragraphs(&frame.blocks, &mut all);
            }
        }
        in_text.extend(all.iter().copied());
        let mut notes = Vec::new();
        for note in &page.footnotes.entries {
            paragraphs(&note.blocks, &mut notes);
        }
        in_notes.extend(notes.iter().copied());
        let mut bands = Vec::new();
        for band in [&page.header, &page.footer].into_iter().flatten() {
            paragraphs(&band.blocks, &mut bands);
        }
        marks_stand_at_their_words(&bands, typed, 0.0, what);

        all.extend(notes);
        all.extend(bands);
        let lines = all.iter().flat_map(|p| &p.lines).filter(has_ink).count();
        // One height for every glyph of a line. The number of a note is raised.
        let numbers = usize::from(place == Place::Footnote);
        let scene = render::scene::build_single_page_scene(page);
        let heights: BTreeSet<i64> = scene
            .cmds
            .iter()
            .filter_map(|c| match c {
                render::scene::DisplayCmd::DrawGlyphRun(run) => Some(&run.glyphs),
                _ => None,
            })
            .flatten()
            .map(|g| (g.y * 1000.0).round() as i64)
            .collect();
        assert!(
            heights.len() <= lines + numbers,
            "{what}: {lines} lines, letters at the heights {heights:?} in {typed:?}"
        );
    }
    let indent = indent(place) * e.scale();
    marks_stand_at_their_words(&in_text, typed, indent, what);
    marks_stand_at_their_words(&in_notes, typed, indent, what);
}

/// What the owner may have typed: words of two scripts, numbers, signs and
/// full stops in any order, a full stop first in an empty paragraph too.
fn something(rng: &mut Rng) -> String {
    let words = [
        "word",
        "Hello",
        "\u{645}\u{631}\u{62d}\u{628}\u{627}",
        "\u{627}\u{644}\u{639}\u{627}\u{644}\u{645}",
        "123",
        "3.14",
        "e.g",
        "\u{663}\u{664}",
        "internationalisation",
        "\u{1f600}",
        "e\u{301}",
        "\u{65e5}\u{672c}",
    ];
    let mut out = String::new();
    for _ in 0..3 + rng.below(6) {
        match rng.below(8) {
            0 | 1 => out.push('.'),
            2 => out.push(*rng.pick(&MARKS)),
            3 | 4 => out.push(' '),
            _ => out.push_str(rng.pick::<&str>(&words)),
        }
    }
    out.push('.');
    if rng.chance(50) {
        out.push_str(rng.pick::<&str>(&words));
    }
    out
}

#[test]
fn a_full_stop_stands_beside_its_word() {
    /* `SEEDS=300`, or `SEEDS=300..600` for one of several runs side by side. */
    let seeds = std::env::var("SEEDS").unwrap_or("16".to_string());
    let (from, to) = seeds.split_once("..").unwrap_or(("0", &seeds));
    let seeds = from.parse::<u64>().expect("a number")..to.parse().expect("a number");
    let families = [
        "Liberation Sans",
        "Amiri",
        "Noto Naskh Arabic",
        "Cairo",
        "Carlito",
        "Caladea",
        "Liberation Serif",
        "Liberation Mono",
        "Gelasio",
        "Selawik",
        "Scheherazade New",
        "Arial",
        "Calibri",
        "Times New Roman",
        "Simplified Arabic",
        "No Such Face",
    ];
    let boot = 3;
    for seed in seeds {
        let mut rng = Rng::new(seed);
        let family = families[seed as usize % families.len()];
        let half_points = *rng.pick(&[16, 21, 22, 24, 28, 36, 52]);
        let place = PLACES[(seed as usize / families.len() + seed as usize) % PLACES.len()];
        let zooms = [0.9_f32, 1.0, 1.1, 1.33];
        let mut zoom = *rng.pick(&zooms);
        let text = something(&mut rng);
        let late = rng.chance(40).then(|| rng.below(text.chars().count()));
        let bytes = document(family, half_points);
        let loaded = if late.is_some() { boot } else { faces().len() };
        let mut e = shell(open(&bytes), loaded);
        apply(&mut e, Command::SetZoom { scale: zoom });
        go(&mut e, place, family, half_points);
        let pt = half_points as f32 / 2.0;
        let mut what = format!("seed {seed}: {family}, {pt} pt, {zoom}, {place:?}");
        // A note begins with its number.
        let mut typed = paragraph_text(&e);
        for (i, c) in text.chars().enumerate() {
            if late == Some(i) {
                for (id, bytes, _) in &faces()[boot..] {
                    let (id, bytes) = (id.to_string(), bytes.clone());
                    apply(&mut e, Command::LoadFont { id, bytes });
                }
            }
            if rng.chance(8) {
                zoom = *rng.pick(&zooms);
                what += &format!(", {zoom} from letter {i} on");
                apply(&mut e, Command::SetZoom { scale: zoom });
            }
            typed.push(c);
            let (at, text) = (None, c.to_string());
            apply(&mut e, Command::InsertText { at, text });
            check(&e, &typed, place, &what);
        }
        // As typed is as laid out afresh.
        let mut fresh = shell(
            tests::test_engine_with_doc(e.undo.current().clone()),
            faces().len(),
        );
        apply(&mut fresh, Command::SetZoom { scale: zoom });
        let laid_out = |e: &Engine| {
            let (pages, ..) = e.build_pages(e.scale(), false, None).expect("layout");
            on_the_pages(&pages)
        };
        assert_eq!(laid_out(&e), laid_out(&fresh), "{what}: {typed:?}");
    }
}
