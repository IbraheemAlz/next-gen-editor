//! Letters the model has no field for, and one that is none, over files built
//! in memory.

use engine::{GrabBag, Paragraph, SpanStyle};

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

/// An outline, a shadow, relief and a double strike are the XML a `.docx` has
/// for them; the strike is shown, once.
#[test]
fn letters_with_an_effect_keep_it() {
    let all = [0x2A53, 0x0838, 0x0839, 0x0858, 0x0854];
    let on: Vec<u8> = all.iter().flat_map(|op| sprm::toggle(*op, 1)).collect();
    let off = sprm::toggle(0x0839, 0);
    let p = saved(Para::new(
        vec![run("all", on), run("off", off), run("none", Vec::new())],
        Vec::new(),
    ));
    let bags: Vec<_> = p
        .spans
        .iter()
        .map(|s| GrabBag::fragments_of(&s.style.grab_bag).concat())
        .map(|b| String::from_utf8(b).expect("text"))
        .collect();
    let all = "<w:dstrike/><w:outline/><w:shadow/><w:emboss/><w:imprint/>";
    assert_eq!(bags, [all, "<w:shadow w:val=\"0\"/>"]);
    assert_eq!(p.spans[0].style.strike, Some(true));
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
        let bags: Vec<_> = p
            .spans
            .iter()
            .map(|s| GrabBag::fragments_of(&s.style.grab_bag).concat())
            .collect();
        assert_eq!(bags, [b"<w:emboss/>".to_vec(), Vec::new()]);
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
/// Word puts over or under each letter: said by the text or by its style, and
/// kept for the next save. The kerning is laid out as well.
#[test]
fn kerning_and_emphasis_marks_are_kept() {
    let kern = |from: u16| [&[0x4B, 0x48][..], &from.to_le_bytes()].concat();
    let mark = |kcd: u8| sprm::toggle(0x2A34, kcd);
    let heading = StyleSpec::paragraph(1, "heading 1", 0, Vec::new(), kern(32));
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
        span.map(|s| {
            let bag = GrabBag::fragments_of(&s.style.grab_bag).concat();
            let bag = String::from_utf8(bag).expect("text");
            (s.style.typography.kern_from_half_pt, bag)
        })
    };
    let kerned = |from: u16| (Some(from), format!("<w:kern w:val=\"{from}\"/>"));
    assert_eq!(said("from 14 pt"), Some(kerned(28)));
    assert_eq!(said("never"), Some(kerned(0)));
    let dots = "<w:em w:val=\"dot\"/>".to_string();
    assert_eq!(said("dots"), Some((None, dots)));
    let (from, mut both) = kerned(2);
    both.push_str("<w:em w:val=\"underDot\"/>");
    assert_eq!(said("below"), Some((from, both)));
    for bare in ["out of range", "no such mark", "plain"] {
        assert!(said(bare).is_none_or(|(k, bag)| k.is_none() && bag.is_empty()));
    }
    let style = &d.styles[p.style_id.as_deref().expect("a heading")].run;
    assert_eq!(style.typography.kern_from_half_pt, Some(32));
    /* A file that says nothing of it kerns nothing. */
    assert!(!d.style_run_defaults.typography.kerns(36.0));
}
