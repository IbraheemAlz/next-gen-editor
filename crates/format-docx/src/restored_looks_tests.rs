use super::*;
use crate::reader::read_docx;
use crate::restored_settings::complete_restored_settings;
use crate::test_fixtures::{RICH_NUMBERING_XML, docx_with_styles, list_document};
use crate::writer::save_docx;
use engine::{BlockPath, LogicalPos};

const STYLES: &str = r#"<w:docDefaults><w:rPrDefault><w:rPr><w:kern w:val="2"/><w:sz w:val="22"/><w14:ligatures w14:val="standard"/></w:rPr></w:rPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>
<w:style w:type="paragraph" w:customStyle="1" w:styleId="Fancy"><w:name w:val="Fancy"/><w:pPr><w:jc w:val="distribute"/></w:pPr><w:rPr><w:b/><w:dstrike/><w:outline/><w:u w:val="dashLong" w:color="FF0000"/><w:bdr w:val="single" w:sz="8" w:space="0" w:color="00AA00"/><w:em w:val="dot"/><w14:numForm w14:val="oldStyle"/></w:rPr></w:style>
<w:style w:type="paragraph" w:customStyle="1" w:styleId="Drawn"><w:name w:val="Drawn"/><w:basedOn w:val="Fancy"/><w:pPr><w:jc w:val="lowKashida"/></w:pPr></w:style>
<w:style w:type="paragraph" w:customStyle="1" w:styleId="Thai"><w:name w:val="Thai"/><w:pPr><w:jc w:val="thaiDistribute"/></w:pPr></w:style>
<w:style w:type="character" w:customStyle="1" w:styleId="Boxed"><w:name w:val="Boxed"/><w:rPr><w:u w:val="thick" w:color="0000FF"/><w:bdr w:val="double" w:sz="4" w:space="0" w:color="auto"/></w:rPr></w:style>
<w:style w:type="paragraph" w:customStyle="1" w:styleId="Other"><w:name w:val="Other"/></w:style>"#;

const BODY: &str = r#"<w:p><w:pPr><w:rPr><w:u w:val="double" w:color="00FF00"/></w:rPr></w:pPr><w:r><w:rPr><w:u w:val="single" w:color="FF0000"/></w:rPr><w:t>Red </w:t></w:r><w:r><w:rPr><w:u w:val="words" w:color="0000FF"/></w:rPr><w:t>and blue</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:u w:val="dashLong" w:color="FF0000" w:themeColor="accent2"/></w:rPr><w:t>dashes</w:t></w:r><w:r><w:rPr><w:kern w:val="28"/><w14:ligatures w14:val="all"/></w:rPr><w:t>office</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Fancy"/></w:pPr><w:r><w:t>In a style</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Drawn"/></w:pPr><w:r><w:t>In another</w:t></w:r></w:p>"#;

/// `doc` as a build before version 11 read it.
fn older(doc: &DocumentTree) -> DocumentTree {
    let less = |look: &mut SpanStyle| {
        look.underline = look.underline.map(older_line);
        look.letters.line_color = None;
        look.letters.line_color_theme = None;
        let kinds = &mut look.typography.ligatures;
        *kinds = kinds.map(older_ligatures);
    };
    let style = |look: &mut SpanStyle| {
        less(look);
        look.letters = LetterLook::default();
        look.typography.lining_digits = None;
    };
    let mut doc = doc.map_paragraphs(&|p| {
        let mut p = p.clone();
        p.mark_style.as_deref_mut().into_iter().for_each(less);
        for run in p.source_markup.iter_mut().flat_map(|m| &mut m.runs) {
            less(&mut run.style);
        }
        let mut spans: Vec<StyleRun> = Vec::new();
        for mut span in std::mem::take(&mut p.spans) {
            less(&mut span.style);
            match spans.last_mut() {
                Some(last) if last.end == span.start && last.style == span.style => {
                    last.end = span.end;
                }
                _ => spans.push(span),
            }
        }
        p.spans = spans;
        p
    });
    style(&mut doc.style_run_defaults);
    for s in doc.styles.values_mut() {
        style(&mut s.run);
    }
    for s in doc.char_styles.values_mut() {
        style(&mut s.run);
    }
    doc.complete_style_alignments(|id, own| match id {
        "Fancy" | "Drawn" => Some(Alignment::Justify),
        _ => own,
    });
    let bare = |id: &str| matches!(id, "Drawn" | "Thai");
    for (_, s) in doc.styles.iter_mut().filter(|(id, _)| bare(id)) {
        s.para.alignment = None;
    }
    doc
}

fn restored(doc: &DocumentTree, format: u8) -> DocumentTree {
    let mut history = [doc.clone(), doc.clone()];
    complete_restored_settings(&mut history, format);
    let [first, second] = history;
    assert_eq!(first.styles, second.styles, "every undo step");
    second
}

fn opened() -> (Vec<u8>, DocumentTree) {
    let docx = docx_with_styles(BODY, STYLES);
    let doc = read_docx(&docx).expect("read").document;
    (docx, doc)
}

fn part(docx: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("zip");
    let mut out = String::new();
    std::io::Read::read_to_string(&mut zip.by_name(name).expect("part"), &mut out).expect("text");
    out
}

fn restyled(doc: &DocumentTree, block: u32, range: (u32, u32), patch: SpanStyle) -> DocumentTree {
    let at = |offset| LogicalPos::new(BlockPath::top(block), offset);
    doc.apply_style(at(range.0), at(range.1), patch)
}

fn italic() -> SpanStyle {
    SpanStyle {
        italic: Some(true),
        ..SpanStyle::default()
    }
}

#[test]
fn an_older_sessions_text_looks_as_the_file_says() {
    let (_, doc) = opened();
    let old = older(&doc);
    assert_eq!(old.nth_paragraph(0).expect("text").spans.len(), 1);
    let back = restored(&old, 10);
    for i in 0..4 {
        let [was, is] = [&doc, &back].map(|d| d.nth_paragraph(i).expect("text"));
        assert_eq!(is.spans, was.spans, "paragraph {i}");
        assert_eq!(is.mark_style, was.mark_style, "paragraph {i}");
        assert_eq!(is.source_markup, was.source_markup, "paragraph {i}");
        assert_eq!(is.props, was.props, "paragraph {i}");
        assert!(!is.dirty);
    }
    /* Issue #1208 — one more change of such a run took them out of the file. */
    let change = |d: &DocumentTree| {
        let next = restyled(&restyled(d, 0, (2, 8), italic()), 1, (3, 9), italic());
        part(&save_docx(&next).expect("save"), "word/document.xml")
    };
    let saved = change(&back);
    assert_eq!(saved, change(&doc));
    assert_eq!(
        saved.matches("w:val=\"words\" w:color=\"0000FF\"").count(),
        2
    );
    assert_eq!(saved.matches("w:val=\"dashLong\"").count(), 2);
}

#[test]
fn an_older_sessions_styles_look_as_the_file_says() {
    let (docx, doc) = opened();
    let old = older(&doc);
    assert_ne!(old.styles, doc.styles);
    let back = restored(&old, 10);
    assert_eq!(back.styles, doc.styles);
    assert_eq!(back.char_styles, doc.char_styles);
    assert_eq!(back.style_run_defaults, doc.style_run_defaults);
    /* A change of one style writes only that one. */
    let changed = |d: &DocumentTree| {
        let next = d.modify_style("Other", None, Some(italic()), None, None);
        part(&save_docx(&next).expect("save"), "word/styles.xml")
    };
    let saved = changed(&back);
    assert_eq!(saved, changed(&doc));
    let was = part(&docx, "word/styles.xml");
    let others = was.lines().skip(1).filter(|line| !line.contains("Other"));
    for line in others {
        assert!(saved.contains(line), "{line}");
    }
}

/// The next change of a list writes every level that is not the file's.
#[test]
fn an_older_sessions_numbers_look_as_the_file_says() {
    let look =
        "<w:sz w:val=\"28\"/><w:u w:val=\"dashLong\" w:color=\"FF0000\"/><w:em w:val=\"dot\"/>";
    let numbering = RICH_NUMBERING_XML.replace("<w:sz w:val=\"28\"/>", look);
    let item = |num: u32| {
        format!(
            "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"{num}\"/></w:numPr></w:pPr><w:r><w:t>Item</w:t></w:r></w:p>"
        )
    };
    let docx = list_document(&(item(1) + &item(2) + &item(3)), &numbering);
    let doc = read_docx(&docx).expect("read").document;
    let mut old = doc.clone();
    for level in old.numbering_mut().levels_mut() {
        if let Some(style) = level.marker_style.as_deref_mut() {
            style.underline = style.underline.map(older_line);
            style.letters = LetterLook::default();
        }
    }
    assert_ne!(old.numbering, doc.numbering);
    let back = restored(&old, 10);
    assert_eq!(back.numbering, doc.numbering);
    let changed = |d: &DocumentTree| {
        let next = d.shift_list_indent_at(&BlockPath::top(1), 1);
        let saved = save_docx(&next.expect("a list")).expect("save");
        part(&saved, "word/numbering.xml")
    };
    let saved = changed(&back);
    assert_eq!(saved, changed(&doc));
    assert!(saved.contains(look), "{saved}");

    /* Another look given to them since is theirs. */
    for level in old.numbering_mut().levels_mut() {
        if let Some(style) = level.marker_style.as_deref_mut() {
            style.italic = Some(true);
        }
    }
    assert_eq!(restored(&old, 10).numbering, old.numbering);
}

/// What the older session changed itself is not the file's any more.
#[test]
fn what_an_older_session_changed_stays_changed() {
    let (_, doc) = opened();
    let line = |line| SpanStyle {
        underline: Some(line),
        ..SpanStyle::default()
    };
    let old = older(&doc);
    let old = restyled(&old, 0, (0, 4), line(UnderlineStyle::Double));
    let old = restyled(&old, 1, (0, 6), line(UnderlineStyle::None));
    let mut old = old;
    let fancy = old.styles.get_mut("Fancy").expect("the style");
    fancy.para.alignment = Some(Alignment::Center);
    fancy.run.underline = Some(UnderlineStyle::Wavy);
    let back = restored(&old, 9);
    let look = |block: u32, at: u32| {
        let p = back.nth_paragraph(block).expect("text");
        let look = p.style_at(at);
        (look.underline, look.letters.line_color)
    };
    let red = Some([0xFF, 0, 0, 0xFF]);
    /* Its colour went on under the other line. */
    assert_eq!(look(0, 1), (Some(UnderlineStyle::Double), red));
    assert_eq!(look(0, 5).0, Some(UnderlineStyle::Words));
    let (gone, color) = look(1, 1);
    assert!(gone.is_none_or(|line| !line.is_visible()) && color.is_none());
    let fancy = &back.styles["Fancy"];
    assert_eq!(fancy.para.alignment, Some(Alignment::Center));
    assert_eq!(fancy.run.underline, Some(UnderlineStyle::Wavy));
    assert_eq!(fancy.run.letters.line_color, red);
    assert_eq!(fancy.run.letters.double_strike, Some(true));

    /* In a snapshot of this build it is an answer that there is none. */
    let now = restored(&old, engine::snapshot::FORMAT_VERSION);
    assert_eq!(now.styles, old.styles);
    assert_eq!(now.nth_paragraph(0), old.nth_paragraph(0));
}

/// The runs a snapshot names come from outside.
#[test]
fn pieces_never_overlap() {
    let said = SpanStyle {
        underline: Some(UnderlineStyle::Thick),
        ..SpanStyle::default()
    };
    let span = StyleRun {
        start: 4,
        end: 10,
        style: SpanStyle {
            underline: Some(UnderlineStyle::Single),
            ..SpanStyle::default()
        },
    };
    for runs in [
        vec![(0, 6), (5, 8), (3, 9)],
        vec![(9, 2), (4, 4), (0, 90)],
        vec![(8, 9), (0, 5), (6, 7)],
    ] {
        let runs: Vec<_> = runs.iter().map(|r| (r.0, r.1, said.clone())).collect();
        let pieces = cut(span.clone(), &runs);
        assert_eq!((pieces[0].start, pieces[pieces.len() - 1].end), (4, 10));
        assert!(pieces.windows(2).all(|w| w[0].end == w[1].start));
        assert!(pieces.iter().all(|p| p.start < p.end));
    }
}
