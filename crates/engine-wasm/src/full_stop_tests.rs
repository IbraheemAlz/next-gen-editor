//! Issue #508 — "when adding a period, the text appears above the period
//! instead of beside it": a full stop and what stands beside it are on ONE
//! line and on ONE baseline, whatever is typed in front of it and behind it,
//! in every face the editor ships, in the body, a right-to-left paragraph,
//! table cells and a text box, letter by letter, at any zoom, also when a face
//! arrives late. A mark goes to the next line alone only when it has no room
//! beside its word on a line of their own.

use super::*;
use crate::composition_page_tests::on_the_pages;
use crate::review_record_tests::open;
use crate::story_tab_tests::apply as send;
use crate::varied_documents::Rng;
use format_docx::test_fixtures as fixtures;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Face = (&'static str, Vec<u8>, Arc<LoadedFont>);

/// The faces of `ts/public/fonts.json`: the three a page starts with, then the
/// ones that stand in for the faces of other programs.
fn faces() -> &'static [Face] {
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
fn shell(mut e: Engine, loaded: usize) -> Engine {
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

const PLACES: [&str; 6] = [
    "a paragraph",
    "a right-to-left paragraph",
    "a cell as wide as its words",
    "a narrow cell",
    "a narrow paragraph",
    "a text box",
];

/// Empty paragraphs whose mark says `family` and `half_points`, on a page 300
/// points wide: [`PLACES`] in order, the text box being put in later.
fn document(family: &str, half_points: u32) -> Vec<u8> {
    let look = format!(
        "<w:rPr><w:rFonts w:ascii=\"{family}\" w:hAnsi=\"{family}\" w:cs=\"{family}\"/>\
         <w:sz w:val=\"{half_points}\"/><w:szCs w:val=\"{half_points}\"/></w:rPr>"
    );
    let empty = |more: &str| format!("<w:p><w:pPr>{more}{look}</w:pPr></w:p>");
    let table = |layout: &str, width: u32| {
        let cell = |p: String| {
            let width = match width {
                0 => String::new(),
                w => format!("<w:tcPr><w:tcW w:w=\"{w}\" w:type=\"dxa\"/></w:tcPr>"),
            };
            format!("<w:tc>{width}{p}</w:tc>")
        };
        let (a, b) = (cell(empty("")), cell("<w:p/>".to_string()));
        format!(
            "<w:tbl><w:tblPr>{layout}</w:tblPr><w:tblGrid><w:gridCol w:w=\"{width}\"/>\
             <w:gridCol w:w=\"{width}\"/></w:tblGrid><w:tr>{a}{b}</w:tr></w:tbl>"
        )
    };
    let body = [
        empty(""),
        empty("<w:bidi/>"),
        table("", 0),
        table("<w:tblLayout w:type=\"fixed\"/>", 1100),
        empty("<w:ind w:left=\"3400\"/>"),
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

/// The caret into the empty paragraph of `PLACES[place]`.
fn go(e: &mut Engine, place: usize) {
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
        0 | 5 => bpos_top(0, 0),
        1 => bpos_top(1, 0),
        2 | 3 => cell(place as u32),
        _ => bpos_top(4, 0),
    };
    let (start, end, caret) = (at.clone(), at.clone(), at);
    let range = BridgeLogicalRange { start, end };
    apply(e, Command::SetSelection { range, caret });
    if place == 5 {
        apply(
            e,
            Command::InsertTextBox {
                at: None,
                width_emu: 1_300_000,
                height_emu: 1_900_000,
            },
        );
    }
}

/// Every paragraph on the page with the width its lines have: body, cells,
/// text boxes.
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

/// What the page shows of `typed` right now.
#[track_caller]
fn check(e: &Engine, typed: &str, indent: f32, what: &str) {
    let snap = e.layout_snapshot.borrow();
    let pages = &snap.as_ref().expect("laid out").pages;
    // Where a line may end: a mark belongs to its word, over a space too.
    let units = text_pipeline::break_opportunities(typed);
    for page in pages {
        let mut all = Vec::new();
        paragraphs(&page.blocks, &mut all);
        for f in &page.floats {
            if let Some(frame) = f.text_box.as_deref() {
                paragraphs(&frame.blocks, &mut all);
            }
        }
        let inked = |l: &&layout::LineBox| l.runs.iter().any(|r| !r.glyphs.is_empty());
        let lines = all.iter().flat_map(|p| &p.lines).filter(inked).count();
        // One height for every glyph of a line.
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
            heights.len() <= lines,
            "{what}: {lines} lines, letters at the heights {heights:?} in {typed:?}"
        );
        // No mark begins a line when it has room beside what it belongs to.
        for p in all {
            for line in &p.lines {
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
                let word: f32 = p
                    .lines
                    .iter()
                    .flat_map(|l| l.runs.iter())
                    .flat_map(|r| {
                        r.glyphs
                            .iter()
                            .map(move |g| (r.source_range.start + g.cluster, g))
                    })
                    .filter(|(at, _)| (start..end).contains(&(*at as usize)))
                    .map(|(_, g)| g.x_advance)
                    .sum();
                let room = p.size.width - indent;
                assert!(
                    word > room - 0.05,
                    "{what}: {:?} is {word} wide, has {room}, and its {:?} stands alone",
                    &typed[start..end],
                    rest.chars().next()
                );
            }
        }
    }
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
    let seeds = std::env::var("SEEDS").ok().and_then(|n| n.parse().ok());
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
    for seed in 0..seeds.unwrap_or(16) {
        let mut rng = Rng::new(seed);
        let family = families[seed as usize % families.len()];
        let half_points = *rng.pick(&[16, 21, 22, 24, 28, 36, 52]);
        let place = rng.below(PLACES.len());
        let zoom = *rng.pick(&[0.9_f32, 1.0, 1.1, 1.33]);
        let text = something(&mut rng);
        let late = rng.chance(40).then(|| rng.below(text.chars().count()));
        let bytes = document(family, half_points);
        let loaded = if late.is_some() { boot } else { faces().len() };
        let mut e = shell(open(&bytes), loaded);
        apply(&mut e, Command::SetZoom { scale: zoom });
        go(&mut e, place);
        let what = format!(
            "seed {seed}: {family}, {} pt, {zoom}, {}",
            half_points as f32 / 2.0,
            PLACES[place]
        );
        let indent = if place == 4 { 170.0 * e.scale() } else { 0.0 };
        let mut typed = String::new();
        for (i, c) in text.chars().enumerate() {
            if late == Some(i) {
                for (id, bytes, _) in &faces()[boot..] {
                    let (id, bytes) = (id.to_string(), bytes.clone());
                    apply(&mut e, Command::LoadFont { id, bytes });
                }
            }
            typed.push(c);
            let (at, text) = (None, c.to_string());
            apply(&mut e, Command::InsertText { at, text });
            check(&e, &typed, indent, &what);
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
