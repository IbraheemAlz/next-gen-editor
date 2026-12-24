//! What is drawn at letters, how they stand, and one that is none, over files
//! built in memory.

use engine::{BorderStyle, EmphasisMark, Paragraph, SpanStyle, UnderlineStyle};
use format_docx::run_properties_xml;

use crate::describe::{assert_survives_a_save, saved_style};
use crate::test_builder::{DocSpec, Para, StyleSheetSpec, StyleSpec, build, run, sprm};
use crate::{NotImported, read_doc};

/// The first paragraph of a document of the one paragraph `p`, after a save.
#[track_caller]
fn saved(p: Para) -> Paragraph {
    let import = read_doc(&build(&DocSpec::new(vec![p]))).expect("the built document imports");
    assert_eq!(import.not_imported, Vec::<NotImported>::new());
    let d = assert_survives_a_save(&import.document);
    d.blocks[0].as_paragraph().expect("a paragraph").clone()
}

/// What each run of `p` with a look says of it in a `.docx`.
fn looks(p: &Paragraph) -> Vec<String> {
    let xml = p.spans.iter().map(|s| run_properties_xml(&s.style));
    let bare = |xml: String| xml.replace("<w:rPr>", "").replace("</w:rPr>", "");
    xml.map(bare).filter(|xml| !xml.is_empty()).collect()
}

/// An outline, a shadow, relief and a double strike are the XML a `.docx` has
/// for them.
#[test]
fn letters_with_an_effect_keep_it() {
    let all = [0x2A53, 0x0838, 0x0839, 0x0858, 0x0854];
    let on: Vec<u8> = all.iter().flat_map(|op| sprm::toggle(*op, 1)).collect();
    let off = sprm::toggle(0x0839, 0);
    let p = saved(Para::new(
        vec![run("all", on), run("off", off), run("none", Vec::new())],
        Vec::new(),
    ));
    let all = "<w:dstrike/><w:outline/><w:shadow/><w:emboss/><w:imprint/>";
    assert_eq!(looks(&p), [all, "<w:shadow w:val=\"0\"/>"]);
    let letters = &p.spans[0].style.letters;
    assert_eq!(
        (letters.double_strike, letters.shadow),
        (Some(true), Some(true))
    );
}

/// Issue #1208 — every kind of line under text, its own colour, and a box
/// around the text in both spellings of a border.
#[test]
fn lines_and_boxes_come_over() {
    let kul = |kul: u8| sprm::toggle(0x2A3E, kul);
    let color = |cv: [u8; 4]| [&[0x77, 0x68][..], &cv].concat();
    let boxed = |op: u16, border: &[u8]| {
        let size: &[u8] = if op == 0xCA72 { &[8] } else { &[] };
        [&op.to_le_bytes()[..], size, border].concat()
    };
    let red_wave = [kul(0x0B), color([0xFF, 0, 0, 0])].concat();
    let own = [kul(0x01), color([0, 0, 0, 0xFF])].concat();
    let p = saved(Para::new(
        vec![
            run("red wave", red_wave),
            run("words", kul(0x02)),
            run("thick dots", kul(0x14)),
            run("two waves", kul(0x2B)),
            run("its own", own),
            /* Brc80: a double line of 6/8 pt in blue (Ico 2). */
            run("old box", boxed(0x6865, &[6, 3, 2, 1])),
            /* Brc: a single line of 4/8 pt in #008000. */
            run("new box", boxed(0xCA72, &[0, 0x80, 0, 0, 4, 1, 1, 0])),
        ],
        Vec::new(),
    ));
    let line = |val: &str| format!("<w:u w:val=\"{val}\"/>");
    let said = looks(&p);
    assert_eq!(said[0], "<w:u w:val=\"wave\" w:color=\"FF0000\"/>");
    assert_eq!(said[1..4], ["words", "dottedHeavy", "wavyDouble"].map(line));
    assert_eq!(said[4], "<w:u w:val=\"single\" w:color=\"auto\"/>");
    assert_eq!(
        p.spans[2].style.underline,
        Some(UnderlineStyle::DottedHeavy)
    );
    let border = |i: usize| p.spans[i].style.letters.border.as_deref().expect("a box");
    assert_eq!(border(5).style, BorderStyle::Double);
    assert_eq!(
        (border(5).size_eighth_pt, border(5).color),
        (6, Some([0, 0, 255, 255]))
    );
    assert_eq!(border(6).style, BorderStyle::Single);
    assert_eq!(
        (border(6).size_eighth_pt, border(6).color),
        (4, Some([0, 128, 0, 255]))
    );
}

/// Issue #1365 — the same said by a paragraph style, by one based on it and by
/// a character style: the file saved from the `.doc` says it in the style, and
/// so does the one saved after the style was changed.
#[test]
fn a_style_with_an_effect_keeps_it() {
    let on = |op: u16| sprm::toggle(op, 1);
    let all: Vec<u8> = [0x2A53, 0x0838, 0x0839, 0x0858, 0x0854]
        .into_iter()
        .flat_map(on)
        .collect();
    let calm = [sprm::toggle(0x0839, 0), sprm::toggle(0x2A34, 1)].concat();
    let styles = vec![
        StyleSpec::paragraph(0, "Normal", 0xFFF, Vec::new(), Vec::new()),
        StyleSpec::paragraph(62, "Title", 0, Vec::new(), all),
        StyleSpec::paragraph(74, "Subtitle", 1, Vec::new(), calm),
        StyleSpec::character(87, "Strong", 0xFFF, on(0x0838)),
    ];
    let runs = vec![
        run("raised", on(0x0858)),
        run("strong", sprm::char_style(3)),
        run("as its style", Vec::new()),
    ];
    let mut spec = DocSpec::new(vec![
        Para::new(runs, Vec::new()).styled(1),
        Para::plain("calm").styled(2),
    ]);
    spec.styles = Some(StyleSheetSpec::new(styles.into_iter().map(Some).collect()));
    let import = read_doc(&build(&spec)).expect("the built document imports");
    assert_eq!(import.not_imported, Vec::<NotImported>::new());

    let bold = SpanStyle {
        bold: Some(true),
        ..SpanStyle::default()
    };
    let edited = import
        .document
        .try_modify_char_style("Strong", Some(bold), None, None)
        .expect("a change");
    for document in [&import.document, &edited] {
        let d = assert_survives_a_save(document);
        let title = saved_style(&d, "Title");
        let all = "<w:strike/><w:dstrike/><w:outline/><w:shadow/><w:emboss/><w:imprint/>";
        assert!(title.contains(all), "{title}");
        let calm = saved_style(&d, "Subtitle");
        for says in ["<w:shadow w:val=\"0\"/>", "<w:em w:val=\"dot\"/>"] {
            assert!(calm.contains(says), "{calm}");
        }
        assert!(!calm.contains("<w:outline"), "its base says that: {calm}");
        assert!(saved_style(&d, "Strong").contains("<w:outline/>"));
        /* The text says only what is its own. */
        let p = d.blocks[0].as_paragraph().expect("a paragraph");
        assert_eq!(looks(p), ["<w:emboss/>", "<w:rStyle w:val=\"Strong\"/>"]);
    }
}

/// The character that stands for an object in the model is dropped where the
/// file has it as text.
#[test]
fn an_object_that_is_none_is_no_text() {
    let p = saved(Para::plain("a\u{FFFC}b"));
    assert_eq!((p.text.as_str(), p.inline_objects.len()), ("ab", 0));
}

/// Issue #912 — from which size on pairs of letters are kerned, and the marks
/// Word puts over or under each letter: said by the text or by its style.
#[test]
fn kerning_and_emphasis_marks_come_over() {
    let kern = |from: u16| [&[0x4B, 0x48][..], &from.to_le_bytes()].concat();
    let mark = |kcd: u8| sprm::toggle(0x2A34, kcd);
    let marked = [kern(32), mark(3)].concat();
    let heading = StyleSpec::paragraph(1, "heading 1", 0, Vec::new(), marked);
    let normal = StyleSpec::paragraph(0, "Normal", 0xFFF, Vec::new(), Vec::new());
    let runs = vec![
        run("from 14 pt", kern(28)),
        run("never", kern(0)),
        run("out of range", kern(3277)),
        run("dots", mark(1)),
        run("below", [kern(2), mark(4)].concat()),
        run("no such mark", mark(9)),
        run("plain", Vec::new()),
    ];
    let mut spec = DocSpec::new(vec![Para::new(runs, Vec::new()).styled(1)]);
    spec.styles = Some(StyleSheetSpec::new(vec![Some(normal), Some(heading)]));
    let import = read_doc(&build(&spec)).expect("the built document imports");
    let d = assert_survives_a_save(&import.document);
    let p = d.blocks[0].as_paragraph().expect("a paragraph");
    let said = |text: &str| {
        let at = p.text.find(text).expect("the text") as u32;
        let span = p.spans.iter().find(|s| (s.start..s.end).contains(&at));
        span.map(|s| run_properties_xml(&s.style))
            .unwrap_or_default()
    };
    assert!(said("from 14 pt").contains("<w:kern w:val=\"28\"/>"));
    assert!(said("never").contains("<w:kern w:val=\"0\"/>"));
    assert!(said("dots").contains("<w:em w:val=\"dot\"/>"));
    let below = said("below");
    assert!(below.contains("<w:kern w:val=\"2\"/>"), "{below}");
    assert!(below.contains("<w:em w:val=\"underDot\"/>"), "{below}");
    for bare in ["out of range", "no such mark", "plain"] {
        let said = said(bare);
        assert!(!said.contains("w:kern") && !said.contains("w:em"), "{said}");
    }
    let style = &d.styles[p.style_id.as_deref().expect("a heading")].run;
    assert_eq!(style.typography.kern_from_half_pt, Some(32));
    assert_eq!(style.letters.emphasis, Some(EmphasisMark::Circle));
    /* A file that says nothing of it kerns nothing. */
    assert!(!d.style_run_defaults.typography.kerns(36.0));
}
