//! Issue #1189 — the small text over a word (`<w:ruby>`) on the page and in
//! the PDF: where it stands, wherever its word does, and what an edit leaves of
//! it.

use super::kept_markup_tests::type_at;
use super::own_formatting_tests::{apply, load_font, open, part, save};
use super::*;
use format_docx::test_fixtures::{docx_of, docx_with_styles};
use format_pdf::test_support::{extracted_text, searchable_text};
use render::scene::DisplayCmd;

const STYLES: &str = "<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val=\"40\"/>\
    <w:szCs w:val=\"40\"/></w:rPr></w:rPrDefault></w:docDefaults>";

fn run(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

/// `word` of 20 points with `small` over it, its letters 10 points high and
/// 18 points above.
fn over(small: &str, word: &str, align: &str) -> String {
    format!(
        "<w:r><w:ruby><w:rubyPr><w:rubyAlign w:val=\"{align}\"/><w:hps w:val=\"20\"/>\
         <w:hpsRaise w:val=\"36\"/><w:hpsBaseText w:val=\"40\"/><w:lid w:val=\"en-US\"/>\
         </w:rubyPr><w:rt><w:r><w:rPr><w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/></w:rPr>\
         <w:t>{small}</w:t></w:r></w:rt><w:rubyBase>{}</w:rubyBase></w:ruby></w:r>",
        run(word)
    )
}

fn para(inner: &str) -> String {
    format!("<w:p>{inner}</w:p>")
}

fn body(paras: &str) -> Engine {
    open(docx_with_styles(paras, STYLES))
}

/// The letters of one run on the page: the place of each, from left to right,
/// and the line they stand on.
#[derive(Debug, Clone, PartialEq)]
struct Painted {
    text: String,
    x: Vec<f64>,
    y: f64,
    px: f32,
    color: Option<[u8; 4]>,
}

/// Every run of the pages in the order it is painted. A letter that is not of
/// ASCII is a `*`.
fn painted(e: &Engine) -> Vec<Painted> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    let face = &e.fonts["test-latin"];
    let letter = |id: u16| {
        let mut all = (' '..='~').filter(|&c| face.glyph_id(c) == Some(id));
        all.next().unwrap_or('*')
    };
    let list = render::scene::build_document_scene(&pages, 0.0);
    let runs = list.cmds.iter().filter_map(|c| match c {
        DisplayCmd::DrawGlyphRun(run) => Some(run),
        _ => None,
    });
    let read = runs.map(|run| Painted {
        text: run.glyphs.iter().map(|g| letter(g.glyph_id)).collect(),
        x: run.glyphs.iter().map(|g| g.x).collect(),
        y: run.glyphs.first().map_or(0.0, |g| g.y),
        px: run.px_size,
        color: run.paint.solid_rgba8(),
    });
    read.collect()
}

/// The small texts among them.
fn small(e: &Engine) -> Vec<Painted> {
    let all = painted(e).into_iter();
    all.filter(|run| run.px <= 10.0).collect()
}

fn small_texts(e: &Engine) -> Vec<String> {
    small(e).into_iter().map(|run| run.text).collect()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.25
}

/// Bytes `from..to` of the first paragraph are selected; the caret stands at
/// the end of them.
fn select(e: &mut Engine, from: u32, to: u32) {
    let caret = bpos_top(0, to);
    let range = BridgeLogicalRange {
        start: bpos_top(0, from),
        end: caret.clone(),
    };
    apply(e, Command::SetSelection { range, caret });
}

/// The page Word makes of the same lines, measured in its PDF: Arial of 20
/// points, small letters of 10. For each line where the first and the last
/// small letter begin, where `A` and the last letter of the word do, and where
/// the text goes on behind it.
#[test]
fn the_letters_stand_where_word_puts_them() {
    let wide = "abcdefghijklmnop";
    let lines: [(&str, &str, &str, [f64; 5]); 9] = [
        (
            "xyz",
            "ABCDEFGH",
            "center",
            [159.1, 169.1, 111.1, 207.6, 222.1],
        ),
        (
            "xyz",
            "ABCDEFGH",
            "distributeLetter",
            [111.1, 217.1, 111.1, 207.6, 222.1],
        ),
        (
            "xyz",
            "ABCDEFGH",
            "distributeSpace",
            [127.1, 201.1, 111.1, 207.6, 222.1],
        ),
        (
            "xyz",
            "ABCDEFGH",
            "left",
            [111.1, 121.1, 111.1, 207.6, 222.1],
        ),
        (
            "xyz",
            "ABCDEFGH",
            "right",
            [207.1, 217.1, 111.1, 207.6, 222.1],
        ),
        (wide, "AB", "center", [111.1, 183.0, 136.6, 149.8, 188.7]),
        (
            wide,
            "AB",
            "distributeLetter",
            [111.1, 183.0, 111.1, 175.5, 188.7],
        ),
        (
            wide,
            "AB",
            "distributeSpace",
            [111.1, 183.0, 123.8, 162.6, 188.7],
        ),
        (wide, "AB", "left", [111.1, 183.0, 111.1, 124.4, 188.7]),
    ];
    let paras: String = lines
        .iter()
        .map(|(up, word, align, _)| para(&(run("1 aa") + &over(up, word, align) + &run("bb"))))
        .collect();
    let e = body(&paras);
    let all = painted(&e);
    let mut first_line: Option<f64> = None;
    for (i, small) in all.iter().filter(|run| run.px == 10.0).enumerate() {
        let (up, word, align, [first, last, a, z, behind]) = lines[i];
        assert_eq!(small.text, up, "line {i}");
        assert!(near(small.x[0], first), "{align}, {i}: {small:?}");
        assert!(near(small.x[up.len() - 1], last), "{align}, {i}: {small:?}");
        let on_line = |run: &&Painted| run.px == 20.0 && near(run.y, small.y + 18.0);
        let letters: Vec<(char, f64)> = all
            .iter()
            .filter(on_line)
            .flat_map(|run| run.text.chars().zip(run.x.iter().copied()))
            .collect();
        let text: String = letters.iter().map(|(c, _)| *c).collect();
        assert_eq!(text, format!("1 aa{word}bb"));
        assert!(near(letters[4].1, a), "{align}, {i}: {letters:?}");
        assert!(
            near(letters[3 + word.len()].1, z),
            "{align}, {i}: {letters:?}"
        );
        assert!(
            near(letters[4 + word.len()].1, behind),
            "{align}, {i}: {letters:?}"
        );
        /* The lines are 31.62 points apart, not 23, each on a whole pixel. */
        let top = *first_line.get_or_insert(small.y);
        let down = small.y - top - 31.62 * i as f64;
        assert!(down.abs() < 1.0, "{align}, {i}: {down}");
    }
    assert_eq!(small_texts(&e).len(), lines.len());
}

/// In a table, a header, a footer, a footnote and a text box, and in a
/// paragraph that is read from the right.
#[test]
fn a_small_text_stands_wherever_its_word_does() {
    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let line = |name: &str| para(&(run("in ") + &over(name, "WORD", "center")));
    let ns = format!(
        "xmlns:w=\"{W}\" xmlns:r=\"{REL}\" \
         xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
         xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
         xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\""
    );
    let text_box = format!(
        "<w:p><w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
         <wp:extent cx=\"2540000\" cy=\"1270000\"/><wp:docPr id=\"9\" name=\"box\"/><a:graphic>\
         <a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\">\
         <wps:wsp><wps:cNvSpPr txBox=\"1\"/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/>\
         <a:ext cx=\"2540000\" cy=\"1270000\"/></a:xfrm><a:prstGeom prst=\"rect\"/></wps:spPr>\
         <wps:txbx><w:txbxContent>{}</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp>\
         </a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>",
        line("box")
    );
    let table = format!(
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr><w:tc><w:tcPr>\
         <w:tcW w:w=\"4000\" w:type=\"dxa\"/></w:tcPr>{}</w:tc></w:tr></w:tbl>",
        line("cell")
    );
    let rtl = format!(
        "<w:p><w:pPr><w:bidi/></w:pPr>{}{}</w:p>",
        run("in "),
        over("rtl", "WORD", "left")
    );
    let note = "<w:p><w:r><w:t>noted</w:t></w:r><w:r><w:footnoteReference w:id=\"2\"/></w:r></w:p>";
    let document = format!(
        "<w:document {ns}><w:body>{}{table}{text_box}{rtl}{note}<w:sectPr>\
         <w:headerReference w:type=\"default\" r:id=\"rId2\"/>\
         <w:footerReference w:type=\"default\" r:id=\"rId3\"/>\
         <w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" \
         w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/>\
         </w:sectPr></w:body></w:document>",
        line("body")
    );
    let styles = format!("<w:styles {ns}>{STYLES}</w:styles>");
    let header = format!("<w:hdr {ns}>{}</w:hdr>", line("header"));
    let footer = format!("<w:ftr {ns}>{}</w:ftr>", line("footer"));
    let notes = format!(
        "<w:footnotes {ns}><w:footnote w:id=\"2\">{}</w:footnote></w:footnotes>",
        line("note")
    );
    let file = docx_of(
        &document,
        &[
            ("word/styles.xml", styles.as_bytes()),
            ("word/header1.xml", header.as_bytes()),
            ("word/footer1.xml", footer.as_bytes()),
            ("word/footnotes.xml", notes.as_bytes()),
        ],
        &[
            ("rId1", &format!("{REL}/styles"), "styles.xml"),
            ("rId2", &format!("{REL}/header"), "header1.xml"),
            ("rId3", &format!("{REL}/footer"), "footer1.xml"),
            ("rId4", &format!("{REL}/footnotes"), "footnotes.xml"),
        ],
    );
    let mut e = open(file);
    let all = painted(&e);
    let places = ["body", "cell", "box", "rtl", "header", "footer", "note"];
    for place in places {
        let up = all.iter().filter(|run| run.text == place);
        let up: Vec<_> = up.collect();
        assert_eq!(up.len(), 1, "{place}: {all:?}");
        let words = all.iter().filter(|run| run.text.ends_with("WORD"));
        let mut words = words.filter(|run| near(run.y, up[0].y + 18.0));
        let word = words.next().unwrap_or_else(|| panic!("{place}: {all:?}"));
        let from = word.x[word.x.len() - 4];
        assert!(from <= up[0].x[0] + 0.01, "{place}: {word:?} {up:?}");
        if place == "rtl" {
            assert!(near(up[0].x[0], from), "at the left end of its word");
            assert!(from > 300.0, "and the word at the right of the page");
        }
    }
    /* In the PDF each is text, behind its word. */
    let pdf = match e.do_export_pdf(format_pdf::PdfProfile::A2u) {
        Event::PdfExported { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    };
    let text = extracted_text(&pdf).concat();
    for place in places {
        assert_eq!(
            text.matches(&format!("WORD{place}")).count(),
            1,
            "{place}: {text}"
        );
    }
    let untouched = save(&mut e);
    for name in ["word/header1.xml", "word/footer1.xml", "word/footnotes.xml"] {
        assert!(part(&untouched, name).contains("<w:ruby>"), "{name}");
    }
    assert!(part(&untouched, "word/document.xml").contains(&line("body")));
}

/// Its size is that of its run, else the one the guide names, else half of its
/// word's; the rest is that of its run and its paragraph.
#[test]
fn a_small_text_looks_as_the_file_says() {
    let guide = |look: &str, own: &str, word: &str| {
        format!(
            "<w:p><w:r><w:ruby><w:rubyPr>{look}</w:rubyPr><w:rt><w:r>{own}<w:t>up</w:t></w:r>\
             </w:rt><w:rubyBase><w:r><w:rPr>{word}</w:rPr><w:t>WORD</w:t></w:r></w:rubyBase>\
             </w:ruby></w:r></w:p>"
        )
    };
    let red = "<w:rPr><w:color w:val=\"FF0000\"/><w:sz w:val=\"14\"/></w:rPr>";
    let hidden = "<w:rPr><w:vanish/></w:rPr>";
    for (look, own, word, px, raise) in [
        (
            "<w:hps w:val=\"12\"/><w:hpsRaise w:val=\"30\"/>",
            "",
            "",
            6.0,
            15.0,
        ),
        ("<w:hps w:val=\"12\"/>", red, "", 7.0, 19.0),
        ("", "", "", 10.0, 19.0),
        ("", "", "<w:sz w:val=\"24\"/>", 6.0, 11.0),
        ("<w:hpsRaise w:val=\"0\"/>", "", "", 10.0, 0.0),
    ] {
        let all = painted(&body(&guide(look, own, word)));
        let [on, up] = &all[..] else {
            panic!("{look}: {all:?}");
        };
        assert_eq!((&up.text[..], up.px), ("up", px), "{look}");
        assert!(near(on.y - up.y, raise), "{look}: {all:?}");
        let red = own.contains("FF0000");
        assert_eq!(up.color == Some([255, 0, 0, 255]), red, "{look}");
    }
    assert_eq!(painted(&body(&guide("", hidden, ""))).len(), 1);
}

/// A link and a change around the word are around its small text.
#[test]
fn a_small_text_goes_with_its_word() {
    let word = over("up", "WORD", "center");
    let gone = "<w:del w:id=\"1\" w:author=\"A\" w:date=\"2026-01-01T00:00:00Z\">";
    let deleted = word.replace("<w:t", "<w:delText");
    let deleted = format!("{gone}{}</w:del>", deleted.replace("/w:t>", "/w:delText>"));
    let deleted = body(&para(&(run("x ") + &deleted)));
    let mut linked = body(&para(&(run("x ") + &word)));
    select(&mut linked, 2, 6);
    let url = "https://example.org/".to_string();
    let target = Some(bridge::LinkAddress::Url { url });
    apply(&mut linked, Command::SetLink { target, text: None });
    for e in [&deleted, &linked] {
        let all = painted(e);
        let of = |text: &str| all.iter().find(|run| run.text == text).expect("painted");
        assert_eq!(of("up").color, of("WORD").color, "{all:?}");
        assert_ne!(of("up").color, of("x ").color, "{all:?}");
    }
    /* The link is around the guide, which is all that is allowed. */
    let saved = part(&save(&mut linked), "word/document.xml");
    let (link, guide) = (saved.find("<w:hyperlink"), saved.find("<w:ruby>"));
    assert!(link.is_some() && link < guide, "{saved}");
}

/// Typing in front of a word, in it and behind it, taking letters away, one
/// step back after the other: the small text stays over what is left of its
/// word and goes with the last letter.
#[test]
fn an_edit_leaves_the_small_text_over_its_word() {
    let source = para(&(run("ab ") + &over("up", "WORD", "center") + &run(" cd")));
    let mut e = body(&source);
    let first = painted(&e);
    let place = |e: &Engine| {
        let up = small(e);
        assert_eq!(up.len(), 1, "{up:?}");
        (up[0].x[0], up[0].y)
    };
    let (x, y) = place(&e);
    type_at(&mut e, bpos_top(0, 0), "mmm");
    assert!(place(&e).0 > x + 40.0, "it moves with its word");
    type_at(&mut e, bpos_top(0, 8), "XX");
    let all = painted(&e);
    let text: String = all
        .iter()
        .filter(|r| r.px == 20.0)
        .map(|r| &r.text[..])
        .collect();
    assert_eq!(text, "mmmab WOXXRD cd");
    let undo = |e: &mut Engine| apply(e, Command::Undo);
    undo(&mut e);
    undo(&mut e);
    assert_eq!(painted(&e), first);
    /* The word, letter by letter from its end. */
    let back = || Command::DeleteAtCaret {
        forward: false,
        by_word: false,
    };
    select(&mut e, 7, 7);
    for left in ["WOR", "WO", "W"] {
        apply(&mut e, back());
        let all = painted(&e);
        assert!(all.iter().any(|r| r.text == left), "{left}: {all:?}");
        assert_eq!(small_texts(&e), ["up"], "{left}");
        assert_eq!(place(&e).1, y, "{left}: the line stays as high");
    }
    apply(&mut e, back());
    assert_eq!(small_texts(&e), Vec::<String>::new());
    for _ in 0..4 {
        undo(&mut e);
    }
    assert_eq!(painted(&e), first);
    assert!(part(&save(&mut e), "word/document.xml").contains(&source));
}

/// Enter inside a word, and the two halves joined again.
#[test]
fn a_word_cut_in_two_paragraphs_is_whole_again_when_they_meet() {
    let source = para(&(run("ab ") + &over("up", "WORD", "center") + &run(" cd")));
    let mut e = body(&source);
    select(&mut e, 5, 5);
    apply(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(e.undo.current().to_plain_text().trim_end(), "ab WO\nRD cd");
    let cut = save(&mut e);
    let mut again = open(cut);
    assert_eq!(
        again.undo.current().to_plain_text().trim_end(),
        "ab WO\nRD cd"
    );
    small_texts(&again);
    save(&mut again);
    let back = Command::DeleteAtCaret {
        forward: false,
        by_word: false,
    };
    apply(&mut e, back);
    assert_eq!(e.undo.current().to_plain_text().trim_end(), "ab WORD cd");
    assert_eq!(small_texts(&e), ["up"]);
}

/// While changes are recorded the small text stays with the word that is
/// struck out; accepted it is gone, rejected the file is what it was.
#[test]
fn a_recorded_change_takes_the_small_text_along() {
    let source = para(&(run("ab ") + &over("up", "WORD", "center") + &run(" cd")));
    for accept in [true, false] {
        let mut e = body(&source);
        apply(&mut e, Command::ToggleTrackChanges { enabled: true });
        select(&mut e, 3, 7);
        let back = Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        };
        apply(&mut e, back);
        assert_eq!(small_texts(&e), ["up"], "struck out with its word");
        let kept = save(&mut e);
        assert_eq!(small_texts(&open(kept)), ["up"], "in the file too");
        if accept {
            apply(&mut e, Command::AcceptAllRevisions);
            assert_eq!(small_texts(&e), Vec::<String>::new());
        } else {
            apply(&mut e, Command::RejectAllRevisions);
            assert!(part(&save(&mut e), "word/document.xml").contains(&source));
        }
    }
}

/// A field whose value has another length than the file says, in front of the
/// word and under it.
#[test]
fn a_field_beside_a_word_leaves_the_small_text_over_it() {
    let field = |stored: &str| {
        let mark = |kind: &str| format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>");
        format!(
            "{}<w:r><w:instrText> PAGE </w:instrText></w:r>{}{}{}",
            mark("begin"),
            mark("separate"),
            run(stored),
            mark("end")
        )
    };
    let word = over("up", "WORD", "left");
    let e = body(&para(&(field("99999") + &run(" ") + &word)));
    let all = painted(&e);
    let of = |text: &str| all.iter().find(|run| run.text == text);
    let (Some(up), Some(on)) = (of("up"), of("WORD")) else {
        panic!("{all:?}");
    };
    assert!(near(up.x[0], on.x[0]), "{all:?}");
    assert!(!all.iter().any(|run| run.text.contains('9')), "{all:?}");
    let mut e = e;
    type_at(&mut e, bpos_top(0, 6), "Q");
    assert_eq!(small_texts(&e), ["up"]);
}

/// The word counts, is found and is walked over as text; its small text is
/// none of it.
#[test]
fn only_the_word_is_text() {
    let mut e = body(&para(
        &(run("a") + &over("up", "WORD", "center") + &run("b")),
    ));
    select(&mut e, 0, 0);
    for step in 1..=6 {
        let next = Command::MoveCaret {
            direction: bridge::MoveDirection::Right,
            extend: false,
        };
        apply(&mut e, next);
        let at = e.selection.as_ref().expect("a caret").caret.offset;
        assert_eq!(at, step);
    }
    assert_eq!(e.undo.current().to_plain_text().trim_end(), "aWORDb");
    let runs = a11y_runs(
        e.undo.current().blocks[0].as_paragraph().expect("text"),
        &[],
        None,
        &[],
    );
    let said: Vec<_> = runs
        .iter()
        .map(|r| (&r.text[..], r.guide.as_ref().map(|g| (g.word, &g.text[..]))))
        .collect();
    assert_eq!(said, [("a", None), ("WORD", Some((0, "up"))), ("b", None)]);
}

/// A caret stands beside the letters of a word that was spread for its small
/// text, and a press there finds it again.
#[test]
fn a_press_finds_the_letters_of_a_spread_word() {
    let mut e = body(&para(&over("abcdefghijklmnop", "AB", "distributeSpace")));
    let all = painted(&e);
    let word = all.iter().find(|run| run.text == "AB").expect("painted");
    for (x, offset) in [
        (word.x[0] + 1.0, 0),
        (word.x[1] + 1.0, 1),
        (word.x[1] + 16.0, 2),
    ] {
        let at = BridgePoint {
            x: x as f32,
            y: word.y as f32 - 4.0,
        };
        apply(&mut e, Command::PlaceCaretAtPoint { page: 0, at });
        let caret = e.selection.as_ref().expect("a caret").caret.offset;
        assert_eq!(caret, offset, "{x}");
    }
}

/// No line of a page and no column of a table that fits its text is narrower
/// than a guided word.
#[test]
fn a_word_of_several_stays_on_one_line_in_a_narrow_cell() {
    let word = over("up", "one two", "center");
    let table = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"600\"/></w:tblGrid><w:tr><w:tc><w:tcPr>\
         <w:tcW w:w=\"600\" w:type=\"dxa\"/></w:tcPr>{}</w:tc></w:tr></w:tbl><w:p/>",
        para(&word)
    );
    let all = painted(&body(&table));
    let texts: Vec<_> = all.iter().map(|run| &run.text[..]).collect();
    assert_eq!(texts, ["one two", "up"]);
}

/// The element a PDF has for a word and its small text.
#[test]
fn a_tagged_pdf_names_the_word_and_its_small_text() {
    let e = body(&para(
        &(run("a ") + &over("up", "WORD", "center") + &run(" b")),
    ));
    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::Ua1) else {
        panic!("an export");
    };
    let pdf = searchable_text(&bytes);
    for role in ["/S /Ruby", "/S /RB", "/S /RT"] {
        assert_eq!(pdf.matches(role).count(), 1, "{role}");
    }
    assert_eq!(extracted_text(&bytes).concat().trim_end(), "a WORDup b");
}

/// After a crash the page is what it was.
#[test]
fn a_restored_document_has_its_small_texts() {
    let mut e = body(&para(&(run("ab ") + &over("up", "WORD", "center"))));
    type_at(&mut e, bpos_top(0, 0), "x");
    let mut again = assemble_engine(None, None);
    load_font(&mut again);
    again
        .restore(&e.snapshot().expect("snapshot"))
        .expect("restore");
    assert_eq!(painted(&again), painted(&e));
    assert_eq!(small_texts(&again), ["up"]);
}

/// The two flavours of a copy, and its plain text.
struct Copied {
    text: String,
    html: String,
    docx: Vec<u8>,
}

fn copy(e: &mut Engine, from: u32, to: u32) -> Copied {
    select(e, from, to);
    let include_docx = Some(true);
    match apply(e, Command::GetSelectionAsClipboard { include_docx }) {
        Event::ClipboardPayload {
            plain,
            html,
            docx_fragment,
            ..
        } => Copied {
            text: plain,
            html,
            docx: docx_fragment,
        },
        other => panic!("{other:?}"),
    }
}

/// A copy of the word is the word for a program that takes text, `<ruby>` for
/// one that takes a page, and for this one the guide as the file has it: in
/// another document, in the same one, in a table and under a header.
#[test]
fn a_copied_word_brings_its_small_text() {
    let look = "<w:rPr><w:rFonts w:ascii=\"Arial\"/><w:i/><w:color w:val=\"00B050\"/>\
                <w:sz w:val=\"16\"/><w:szCs w:val=\"16\"/></w:rPr>";
    let guide = over("up &amp; on", "WORD", "distributeLetter").replace(
        "<w:rPr><w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/></w:rPr>",
        look,
    );
    let mut e = body(&para(&(run("ab ") + &guide + &run(" cd"))));
    let copied = copy(&mut e, 0, 10);
    assert_eq!(copied.text, "ab WORD cd");
    let page = &copied.html;
    let foreign = "<rt lang=\"en-US\" style=\"font-size:10pt\">up &amp; on</rt></ruby>";
    assert!(page.contains("<ruby data-nge-ruby="), "{page}");
    assert!(page.contains(&format!("WORD{foreign}")), "{page}");
    let opener = &guide[..guide.find("<w:rubyBase>").expect("a base")];
    let whole = part(&copied.docx, "word/document.xml");
    assert!(whole.contains(opener), "{whole}");

    let mut other = body(&para(&run("one")));
    type_at(&mut other, bpos_top(0, 1), "");
    let html = copied.html.clone();
    apply(
        &mut other,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    assert_eq!(
        other.undo.current().to_plain_text().trim_end(),
        "oab WORD cdne"
    );
    let up = small(&other);
    assert_eq!(up.len(), 1, "{up:?}");
    assert_eq!((up[0].px, up[0].color), (8.0, Some([0, 176, 80, 255])));
    let saved = part(&save(&mut other), "word/document.xml");
    assert!(saved.contains(opener), "{saved}");
    apply(&mut other, Command::Undo);
    assert!(small(&other).is_empty());

    /* Beside itself: two guides, each with ends of its own. */
    let word = copy(&mut e, 3, 7);
    assert_eq!(word.text, "WORD");
    select(&mut e, 7, 7);
    apply(
        &mut e,
        Command::PasteHtml {
            html: word.html,
            media: Vec::new(),
        },
    );
    assert_eq!(small(&e).len(), 2);
    let saved = save(&mut e);
    assert_eq!(part(&saved, "word/document.xml").matches(opener).count(), 2);
    assert_eq!(small(&open(saved)).len(), 2);

    /* A part of the word is text. */
    let part_of = copy(&mut e, 3, 5);
    assert!(!part_of.html.contains("ruby"), "{}", part_of.html);
}

/// `<ruby>` of a web page.
#[test]
fn ruby_of_a_page_is_pasted_as_a_guide() {
    let mut e = body(&para(&run("ab")));
    type_at(&mut e, bpos_top(0, 1), "");
    let html = "<p>see <ruby>WORD<rp>(</rp><rt>up</rt><rp>)</rp></ruby>!</p>".to_string();
    apply(
        &mut e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    assert_eq!(e.undo.current().to_plain_text().trim_end(), "asee WORD!b");
    let up = small(&e);
    assert_eq!(up.len(), 1, "{:?}", painted(&e));
    assert_eq!((&up[0].text[..], up[0].px), ("up", 10.0));
    let saved = save(&mut e);
    let xml = part(&saved, "word/document.xml");
    assert!(
        xml.contains("<w:hps w:val=\"20\"/><w:hpsRaise w:val=\"38\"/>"),
        "{xml}"
    );
    let mut again = open(saved);
    assert_eq!(painted(&again), painted(&e));
    assert_eq!(part(&save(&mut again), "word/document.xml"), xml);
    /* One undo step. */
    apply(&mut e, Command::Undo);
    assert_eq!(e.undo.current().to_plain_text().trim_end(), "ab");
}

/// What our own attribute says is read like any other bytes of the clipboard.
#[test]
fn a_forged_guide_is_read_as_far_as_it_is_one() {
    let word = over("up", "", "center");
    let main = |inner: &str| {
        format!(
            "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
             xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
             <w:body><w:p>{inner}</w:p></w:body></w:document>"
        )
    };
    let bare = word.replace(&run(""), "");
    let forged = [
        String::new(),
        "x".into(),
        main(""),
        main(&run("text")),
        main(&(bare.clone() + &bare)),
        main(&bare.replace("<w:rubyBase>", "<w:rubyBase><w:r><w:t>more</w:t></w:r>")),
        main(&bare.replace(
            "<w:t>up</w:t>",
            "<w:t>up</w:t><w:drawing/><w:instrText>X</w:instrText>\
             <w:commentReference w:id=\"1\"/><w:footnoteReference w:id=\"1\"/>",
        )),
        main(&bare.replace(
            "<w:rt>",
            "<w:rt><w:ins w:id=\"1\"/><w:hyperlink r:id=\"rId9\"/>",
        )),
        main(&"<w:r><w:ruby>".repeat(5_000)),
    ];
    for markup in forged {
        let mut e = body(&para(&run("ab")));
        type_at(&mut e, bpos_top(0, 1), "");
        let html = format!(
            "<p><ruby data-nge-ruby=\"{}\">WORD<rt>up</rt></ruby></p>",
            engine::base64::encode(markup.as_bytes())
        );
        apply(
            &mut e,
            Command::PasteHtml {
                html,
                media: Vec::new(),
            },
        );
        assert_eq!(e.undo.current().to_plain_text().trim_end(), "aWORDb");
        assert_eq!(small_texts(&e), ["up"], "{markup:.200}");
        let xml = part(&save(&mut e), "word/document.xml");
        for foreign in [
            "drawing",
            "instrText",
            "Reference",
            "w:ins",
            "hyperlink",
            "more",
        ] {
            assert!(!xml.contains(foreign), "{foreign}: {xml}");
        }
        small_texts(&open(save(&mut e)));
    }
}
