//! Issue #1329 — bold and italic text of a variable font in a PDF: the letters,
//! widths and weight are those of the axes, in a file that has none.

use super::line_font_tests::{assert_ink, assert_widths_agree, laid_out, pieces};
use super::test_support::{embedded_font_names, extracted_text, inflated_streams};
use super::text_map_tests::{Para, export, page, page_with, span};
use super::*;
use layout::StyleSpan;
use rustybuzz::ttf_parser::{Face, GlyphId, OutlineBuilder, Tag};
use std::sync::Arc;
use text_pipeline::test_fonts::patched;

const CAIRO: &[u8] = include_bytes!("../../../ts/public/fonts/Cairo-Regular.ttf");
const PROFILES: [PdfProfile; 4] = [
    PdfProfile::Plain,
    PdfProfile::A1b,
    PdfProfile::A2u,
    PdfProfile::X3,
];

/// Cairo and its styles, as the engine holds them.
fn stack(file: Vec<u8>) -> FontStack {
    let cairo = LoadedFont::parse("cairo".into(), file).expect("a font");
    let mut faces: HashMap<String, Arc<LoadedFont>> = HashMap::new();
    let named = cairo.named_weights();
    for style in cairo.other_styles().into_iter().chain(named) {
        faces.insert(style.id().to_string(), Arc::new(style));
    }
    faces.insert("cairo".into(), Arc::new(cairo));
    FontStack::from_faces(faces, "cairo")
}

fn bold<'a>(text: &'a str, rtl: bool) -> Para<'a> {
    Para {
        face: "cairo",
        style: (true, false),
        rtl,
        ..Para::ltr(text)
    }
}

/// The font files in `pdf`.
fn font_files(pdf: &[u8]) -> Vec<Vec<u8>> {
    let mut files = inflated_streams(pdf);
    files.retain(|file| file.starts_with(&[0, 1, 0, 0]) && Face::parse(file, 0).is_ok());
    files
}

/// Where the points of an outline lie.
#[derive(Default)]
struct Points(Vec<[f32; 2]>);

impl OutlineBuilder for Points {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push([x, y]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.move_to(x, y);
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.move_to(a, b);
        self.move_to(x, y);
    }
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, x: f32, y: f32) {
        self.move_to(x, y);
    }
    fn close(&mut self) {}
}

/// Whether glyph `a` of the one face is glyph `b` of the other: a file has whole
/// units, the axes give parts of one.
fn alike((a, one): (&Face<'_>, u16), (b, other): (&Face<'_>, u16)) -> bool {
    let points = |face: &Face<'_>, glyph| {
        let mut points = Points::default();
        face.outline_glyph(GlyphId(glyph), &mut points);
        points.0
    };
    let (a, b) = (points(a, one), points(b, other));
    let near = |(a, b): (&[f32; 2], &[f32; 2])| (a[0] - b[0]).hypot(a[1] - b[1]) < 1.5;
    !a.is_empty() && a.len() == b.len() && a.iter().zip(&b).all(near)
}

#[test]
fn bold_text_is_in_the_file_as_the_axis_draws_it() {
    let stack = stack(CAIRO.to_vec());
    let paras = [bold("Hamburg", false), bold("السلام عليكم", true)];
    let laid = page(&stack, &paras);
    let style = stack.face("cairo:bold").expect("the bold");
    for profile in PROFILES {
        let pdf = export(&laid, &stack, &paras, profile);
        assert_eq!(embedded_font_names(&pdf), ["cairo:bold"], "{profile:?}");
        let text = extracted_text(&pdf).concat();
        assert!(text.contains("Hamburg"), "{profile:?}: {text}");
        let files = font_files(&pdf);
        let [file] = files.as_slice() else {
            panic!("{profile:?}: {} files", files.len());
        };
        let embedded = Face::parse(file, 0).expect("a font");
        assert!(!embedded.is_variable(), "{profile:?}");
        /* The subset numbers its glyphs as they are first shown: `H` is 1. */
        let h = style.glyph_id('H').expect("H");
        let known = style.face_rustybuzz();
        assert_eq!(embedded.glyph_hor_advance(GlyphId(1)), Some(667));
        assert_eq!(known.glyph_hor_advance(GlyphId(h)), Some(667));
        assert!(alike((&embedded, 1), (known, h)), "{profile:?}");
        let regular = stack.face("cairo").expect("plain").face_rustybuzz();
        assert!(!alike((&embedded, 1), (regular, h)), "{profile:?}");
        /* `/StemV` of weight 700, and the width the pages count with. */
        let said = String::from_utf8_lossy(&pdf);
        if profile == PdfProfile::A1b {
            assert!(said.contains("/StemV 140"), "the weight");
            assert!(said.contains("/W [0 [") && said.contains("667"));
        }
    }
}

/// Issue #1479 — text in "Cairo SemiBold" takes the outlines of weight 600 along.
#[test]
fn a_weight_with_a_name_is_in_the_file_as_its_place_draws_it() {
    let stack = stack(CAIRO.to_vec());
    let paras = ["Hamburg", "السلام عليكم"].map(|text| Para {
        face: "Cairo SemiBold",
        ..bold(text, text != "Hamburg")
    });
    let paras = paras.map(|para| Para {
        style: (false, false),
        ..para
    });
    let laid = page(&stack, &paras);
    let semi = stack.face("cairo:600").expect("the weight");
    for profile in PROFILES {
        let pdf = export(&laid, &stack, &paras, profile);
        assert_eq!(embedded_font_names(&pdf), ["cairo:600"], "{profile:?}");
        assert!(extracted_text(&pdf).concat().contains("Hamburg"));
        let files = font_files(&pdf);
        let embedded = Face::parse(&files[0], 0).expect("a font");
        let h = semi.glyph_id('H').expect("H");
        assert_eq!(embedded.glyph_hor_advance(GlyphId(1)), Some(673));
        let of = |id: &str| stack.face(id).expect("a face").face_rustybuzz();
        assert!(alike((&embedded, 1), (of("cairo:600"), h)), "{profile:?}");
        for other in ["cairo", "cairo:bold"] {
            assert!(!alike((&embedded, 1), (of(other), h)), "{profile:?}");
        }
    }
}

/// The لله of الله is one glyph here, cut up into its letters; a letter that is
/// lifted gets a glyph of its own. Both are made in the file.
#[test]
fn arabic_text_is_found_in_its_order() {
    const TEXT: &str = "بِسْمِ اللَّهِ الرَّحْمَٰنِ الرَّحِيمِ وزير شركة";
    let stack = stack(CAIRO.to_vec());
    for style in [(true, false), (false, true), (true, true)] {
        let paras = [Para {
            style,
            ..bold(TEXT, true)
        }];
        let laid = page(&stack, &paras);
        let plain = [Para {
            face: "cairo",
            ..Para::arabic(TEXT)
        }];
        let regular = page(&stack, &plain);
        for profile in [PdfProfile::Plain, PdfProfile::A1b, PdfProfile::Ua1] {
            let found = extracted_text(&export(&laid, &stack, &paras, profile)).concat();
            let wanted = extracted_text(&export(&regular, &stack, &plain, profile)).concat();
            assert_eq!(found, wanted, "{style:?} {profile:?}: like plain text");
        }
    }
}

/// A right-to-left line is written with one font (issue #1361), so the letters of
/// its bold word are taken into that of the plain ones: as the axis draws them.
#[test]
fn a_bold_word_in_an_arabic_line_keeps_its_letters() {
    const TEXT: &str = "المادة 25 من العقد الموقع";
    const WORD: &str = "العقد";
    let stack = stack(CAIRO.to_vec());
    let paras = [Para {
        face: "cairo",
        ..Para::arabic(TEXT)
    }];
    let word = TEXT.find(WORD).expect("the word");
    let cuts = [0, word, word + WORD.len(), TEXT.len()].map(|at| at as u32);
    let laid = page_with(&stack, &paras, |p| {
        let part = |i: usize| StyleSpan {
            start: cuts[i],
            end: cuts[i + 1],
            bold: i == 1,
            ..span(p.text, p.face)
        };
        [0, 1, 2].map(part).to_vec()
    });
    let line = &laid.blocks[0].as_paragraph().expect("a paragraph").lines[0];
    let fonts: BTreeSet<&str> = line.runs.iter().map(|run| run.font.as_str()).collect();
    assert_eq!(
        fonts.into_iter().collect::<Vec<_>>(),
        ["cairo", "cairo:bold"]
    );
    for profile in PROFILES {
        let pdf = export(&laid, &stack, &paras, profile);
        let about = format!("{profile:?}");
        assert_eq!(pieces(&pdf).len(), 1, "{about}: one font");
        assert_ink(&pdf, &laid_out(&laid, &stack), &about);
        assert_widths_agree(&pdf, &about);
    }
}

/// A font whose maker forbids that a part of it is embedded goes whole, in the
/// style of the text.
#[test]
fn a_font_that_goes_whole_goes_in_its_style() {
    let whole = patched(CAIRO, b"OS/2", 8, &0x0100_u16.to_be_bytes());
    let stack = stack(whole);
    let paras = [bold("Hamburg", false)];
    let pdf = export(&page(&stack, &paras), &stack, &paras, PdfProfile::A2u);
    assert_eq!(embedded_font_names(&pdf), ["cairo:bold"]);
    let files = font_files(&pdf);
    let embedded = Face::parse(&files[0], 0).expect("a font");
    let style = stack.face("cairo:bold").expect("the bold");
    assert_eq!(
        embedded.number_of_glyphs(),
        style.face_rustybuzz().number_of_glyphs()
    );
    let x = style.glyph_id('ض').expect("a letter that is not shown");
    assert!(alike((&embedded, x), (style.face_rustybuzz(), x)));
    assert!(
        embedded
            .raw_face()
            .table(Tag::from_bytes(b"gvar"))
            .is_none()
    );
    assert_eq!(extracted_text(&pdf).concat().trim(), "Hamburg");
}

/// Only what is shown is made: a page with one bold word does not grow by the
/// font.
#[test]
fn the_file_holds_the_letters_shown() {
    let stack = stack(CAIRO.to_vec());
    let paras = [bold("Hamburg", false)];
    let pdf = export(&page(&stack, &paras), &stack, &paras, PdfProfile::Plain);
    assert!(pdf.len() < 12_000, "{} bytes", pdf.len());
    assert_eq!(
        pdf,
        export(&page(&stack, &paras), &stack, &paras, PdfProfile::Plain),
        "the same bytes each time"
    );
}
