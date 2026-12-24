//! Issue #419 — a regenerated `<w:pPr>` changes only the children whose
//! meaning changed: leader tabs, border `w:space` / `w:shadow`, a `pct25`
//! shading, autospacing and the source spelling of every other child
//! survive an indent change; a changed child keeps its unowned
//! attributes; nothing the cascade supplies is baked in.

use super::tests::document_xml_of;
use super::*;
use crate::opc::archive::read_docx;
use crate::test_fixtures::{PPR_PLAIN_PARAGRAPH, ppr_attributes_docx};
use engine::{BlockPath, LogicalPos, TabKind, TabLeader, TabStopPatch};

fn open() -> (String, DocxArchive) {
    let docx = ppr_attributes_docx();
    let archive = read_docx(&docx).expect("read fixture");
    (document_xml_of(&docx), archive)
}

fn save(archive: &DocxArchive, doc: &engine::DocumentTree) -> String {
    let bytes = write_docx(archive, doc).expect("write");
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    document_xml_of(&bytes)
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

/// The reader models the pattern and the border extras.
#[test]
fn pattern_shading_and_border_extras_are_modeled() {
    let (xml, archive) = open();
    assert_eq!(save(&archive, &archive.document), xml, "zero-edit identity");
    let p = archive.document.nth_paragraph(0).unwrap();
    let pattern = p.props.shading_pattern.as_ref().expect("pattern");
    assert_eq!(pattern.val, "pct25");
    assert_eq!(pattern.color, Some([0xFF, 0, 0, 0xFF]));
    assert_eq!(p.props.shading, Some([0, 0xFF, 0, 0xFF]));
    let b = p.props.borders.as_ref().expect("borders");
    let top = b.top.as_ref().unwrap();
    assert_eq!(
        (top.space_pt, top.shadow, top.frame),
        (Some(1), true, false)
    );
    assert_eq!(b.left.as_ref().unwrap().space_pt, Some(4));
    assert_eq!(p.props.tab_stops[1].leader, TabLeader::Dot);
}

/// Changing the indent rewrites exactly the `<w:ind>` element (in the
/// source's `w:left` spelling); every other child — tabs with leaders,
/// border edges with space / shadow / theme colour, the pattern shading,
/// autospacing, `jc="right"` — stays byte-identical.
#[test]
fn an_indent_change_rewrites_only_the_ind_child() {
    let (xml, archive) = open();
    let doc = archive
        .document
        .set_paragraph_indent(at(0, 0), at(0, 0), 72.0, 0.0, 18.0);
    let out = save(&archive, &doc);
    let expected = xml.replacen(
        r#"<w:ind w:left="720" w:firstLine="360"/>"#,
        r#"<w:ind w:left="1440" w:firstLine="360"/>"#,
        1,
    );
    assert_ne!(expected, xml);
    assert_eq!(out, expected);
}

/// An explicit zero holds an inherited indent off: it stays while another
/// side of the indent changes. The same zero given a value is that value.
#[test]
fn an_explicit_zero_indent_survives_a_change_beside_it() {
    let body = r#"<w:p><w:pPr><w:ind w:left="0" w:right="283" w:firstLine="0"/></w:pPr><w:r><w:t>a</w:t></w:r></w:p>"#;
    let archive = read_docx(&crate::test_fixtures::docx_with_body(body)).expect("read");
    let indented = |left: f32, right: f32, first: f32| {
        let doc = archive
            .document
            .set_paragraph_indent(at(0, 0), at(0, 0), left, right, first);
        let out = save(&archive, &doc);
        let (_, rest) = out.split_once("<w:ind ").expect("an indent");
        rest.split_once("/>").expect("its end").0.to_owned()
    };
    assert_eq!(
        indented(0.0, 36.0, 0.0),
        r#"w:left="0" w:right="720" w:firstLine="0""#
    );
    assert_eq!(
        indented(36.0, 0.0, 18.0),
        r#"w:left="720" w:firstLine="360""#
    );
}

/// A picked fill takes the place of the pattern (issue #1060, as Word's
/// shading button does it); a changed edge keeps its `w:space` and drops the
/// stale theme colour; the other edges stay.
#[test]
fn a_changed_child_keeps_what_the_model_does_not_change() {
    let (xml, archive) = open();
    let doc = archive
        .document
        .set_paragraph_shading(at(0, 0), at(0, 0), Some([0, 0, 0xFF, 0xFF]));
    let out = save(&archive, &doc);
    assert_eq!(
        out,
        xml.replacen(
            r#"<w:shd w:val="pct25" w:color="FF0000" w:fill="00FF00"/>"#,
            r#"<w:shd w:val="clear" w:color="auto" w:fill="0000FF"/>"#,
            1
        )
    );

    let mut borders = archive
        .document
        .nth_paragraph(0)
        .unwrap()
        .props
        .borders
        .clone()
        .unwrap();
    let left = borders.left.as_mut().unwrap();
    (left.color, left.color_theme) = (Some([0, 0, 0xFF, 0xFF]), None);
    let doc = archive
        .document
        .set_paragraph_borders(at(0, 0), at(0, 0), Some(borders));
    let out = save(&archive, &doc);
    assert_eq!(
        out,
        xml.replacen(
            r#"<w:left w:val="double" w:sz="6" w:space="4" w:color="FF0000" w:themeColor="accent2"/>"#,
            r#"<w:left w:val="double" w:sz="6" w:space="4" w:color="0000FF"/>"#,
            1
        )
    );
}

/// A new tab stop is inserted at its position; the existing stops keep
/// their source bytes (leaders included).
#[test]
fn a_new_tab_stop_keeps_the_others() {
    let (xml, archive) = open();
    let stop = |pt: f32, kind, leader| TabStopPatch {
        position_pt: pt,
        kind,
        leader,
    };
    let doc = archive.document.set_tab_stops(
        at(0, 0),
        at(0, 0),
        vec![
            stop(144.0, TabKind::Left, None),
            stop(288.0, TabKind::Center, Some(TabLeader::None)),
            /* `TabStopPatch` inherits a leader by index (#145): name it. */
            stop(467.5, TabKind::Right, Some(TabLeader::Dot)),
        ],
    );
    let out = save(&archive, &doc);
    assert_eq!(
        out,
        xml.replacen(
            r#"<w:tab w:val="right" w:leader="dot" w:pos="9350"/>"#,
            r#"<w:tab w:val="center" w:pos="5760"/><w:tab w:val="right" w:leader="dot" w:pos="9350"/>"#,
            1
        )
    );
}

/// Nothing the cascade supplies is baked in: typing into the section-mark
/// paragraph is a pure insertion (its pPr was regenerated with the
/// docDefaults spacing before), and aligning the pPr-less paragraph writes
/// `<w:jc>` alone.
#[test]
fn cascade_values_are_never_baked_in() {
    let (xml, archive) = open();
    let doc = archive.document.insert_text(at(1, 3), "X");
    let out = save(&archive, &doc);
    assert_eq!(out, xml.replacen("End of", "EndX of", 1));

    let doc = archive
        .document
        .set_alignment(at(2, 0), at(2, 0), engine::Alignment::Center);
    let out = save(&archive, &doc);
    let plain =
        PPR_PLAIN_PARAGRAPH.replacen("<w:r>", r#"<w:pPr><w:jc w:val="center"/></w:pPr><w:r>"#, 1);
    assert_eq!(out, xml.replacen(PPR_PLAIN_PARAGRAPH, &plain, 1));
}

/// Issues #294 / #431 — a value the paragraph no longer says itself takes its
/// child out of the source `<w:pPr>`; the style's own value is not written
/// there instead, neither for a cleared paragraph nor for one in a new style.
#[test]
fn a_value_that_is_taken_back_leaves_nothing_of_the_style() {
    let of = |inner: &str| {
        let ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
        let head = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
        format!("{head}<w:{inner} xmlns:w=\"{ns}\">")
    };
    let border =
        r#"<w:pBdr><w:bottom w:val="single" w:sz="4" w:space="1" w:color="auto"/></w:pBdr>"#;
    let styles = format!(
        "{}<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
         <w:name w:val=\"Normal\"/><w:pPr><w:keepLines/>{border}<w:spacing w:before=\"40\" \
         w:after=\"160\" w:line=\"259\" w:lineRule=\"auto\"/><w:ind w:left=\"100\"/>\
         <w:jc w:val=\"both\"/></w:pPr></w:style></w:styles>",
        of("styles")
    );
    let own = r#"<w:pBdr><w:bottom w:val="double" w:sz="8" w:space="1" w:color="C00000"/></w:pBdr><w:shd w:val="clear" w:color="auto" w:fill="FFE699"/><w:spacing w:before="360" w:after="120" w:line="480" w:lineRule="auto"/><w:ind w:left="720"/><w:jc w:val="center"/>"#;
    let body = |ppr: &str| {
        let ppr = match ppr {
            "" => String::new(),
            ppr => format!("<w:pPr>{ppr}</w:pPr>"),
        };
        format!(
            "{}<w:body><w:p>{ppr}<w:r><w:t>a</w:t></w:r></w:p><w:sectPr/></w:body></w:document>",
            of("document")
        )
    };
    let docx = super::tests::build_docx_with_styles(&styles, &body(own));
    let archive = read_docx(&docx).expect("read");
    let targets = archive.document.range_targets(&at(0, 0), &at(0, 1));
    let cleared = archive
        .document
        .try_clear_formatting(&targets, engine::ClearScope::Paragraph, None)
        .expect("something to clear");
    assert_eq!(save(&archive, &cleared), body(""));

    let gaps = |before, after| {
        let (start, end) = (at(0, 0), at(0, 0));
        let spaced = cleared.try_set_paragraph_spacing(start, end, before, after);
        save(&archive, &spaced.expect("a change"))
    };
    let spacing = |attrs: &str| body(&format!("<w:spacing {attrs}/>"));
    assert_eq!(gaps(Some(10.0), None), spacing("w:before=\"200\""));
    assert_eq!(gaps(None, Some(0.0)), spacing("w:after=\"0\""));
}

/// A split of the section-mark paragraph writes its `<w:sectPr>` once, on
/// the right half (the mark's); the left half drops the recorded one.
#[test]
fn a_split_section_paragraph_keeps_one_section_marker() {
    let (_, archive) = open();
    let doc = archive.document.split_paragraph(at(1, 3));
    let out = save(&archive, &doc);
    assert_eq!(out.matches("<w:sectPr").count(), 2, "{out}");
    let left = out.find("<w:t>End</w:t>").expect("left half");
    let marker = out.find(r#"<w:sectPr w:rsidR="00B2">"#).expect("marker");
    let right = out.find(" of section one").expect("right half");
    assert!(left < marker && marker < right, "{out}");
    let back = read_docx(&write_docx(&archive, &doc).unwrap()).unwrap();
    assert!(
        back.document
            .nth_paragraph(1)
            .unwrap()
            .section_end
            .is_none()
    );
    assert!(
        back.document
            .nth_paragraph(2)
            .unwrap()
            .section_end
            .is_some()
    );
}

/* ---- Issue #668 — adoption outside the splice never restores a cleared value ---- */

const ADOPT_STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;

/// Four paragraphs with the same direct spacing and indent; `lead` goes
/// first inside each `<w:pPr>` (a comment keeps the #419 splice from
/// splitting the element).
fn spacing_and_indent_body(lead: &str) -> String {
    let p = format!(
        r#"<w:p><w:pPr>{lead}<w:spacing w:before="240" w:after="120" w:line="360" w:lineRule="auto"/><w:ind w:start="720" w:end="360" w:hanging="360"/></w:pPr><w:r><w:t>a</w:t></w:r></w:p>"#
    );
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{p}{p}{p}{p}<w:sectPr/></w:body></w:document>"#
    )
}

/// `doc` with paragraph `block`'s direct properties changed by `f`.
fn edit_props(
    doc: &engine::DocumentTree,
    block: usize,
    f: impl Fn(&mut engine::ParaProperties),
) -> engine::DocumentTree {
    let mut out = doc.clone();
    let mut blocks = out.blocks.clone();
    let Some(engine::Block::Paragraph(p)) = blocks.get_mut(block) else {
        panic!("paragraph {block}");
    };
    f(&mut p.props);
    f(&mut p.direct_overrides);
    p.dirty = true;
    out.blocks = blocks;
    out
}

/// Clear space before (0), the line spacing (1), space after (2), and the
/// end + hanging indents (3).
fn clear_owned_values(doc: &engine::DocumentTree) -> engine::DocumentTree {
    let doc = edit_props(doc, 0, |p| p.spacing.before_twips = 0);
    let doc = edit_props(&doc, 1, |p| p.line_height = None);
    let doc = edit_props(&doc, 2, |p| p.spacing.after_twips = 0);
    edit_props(&doc, 3, |p| {
        p.indent.end_twips = 0;
        p.indent.hanging_twips = 0;
    })
}

fn assert_cleared(saved: &[u8]) {
    crate::check_document_xml_well_formed(saved).expect("well-formed");
    let back = read_docx(saved).expect("re-read");
    let props = |i: u32| back.document.nth_paragraph(i).unwrap().props.clone();
    let spacing = |i: u32| {
        let p = props(i);
        (p.spacing.before_twips, p.spacing.after_twips, p.line_height)
    };
    let auto360 = Some(engine::LineHeight::Auto { twips: 360 });
    let ind = props(3).indent;
    let got = (
        spacing(0),
        spacing(1),
        spacing(2),
        (
            ind.start_twips,
            ind.end_twips,
            ind.first_line_twips,
            ind.hanging_twips,
        ),
    );
    let want = (
        /* Space before cleared. */
        (0, 120, auto360),
        /* Line spacing cleared. */
        (240, 120, None),
        /* Space after cleared. */
        (240, 0, auto360),
        /* End + hanging indent cleared. */
        (720, 0, 0, 0),
    );
    assert_eq!(got, want, "{}", document_xml_of(saved));
}

/// Issue #668 — a comment inside `<w:pPr>` makes the #419 splice refuse
/// the element, so the regenerated pPr adopts source twins
/// (`adopt_source_children`): a twin whose extra attribute is the value
/// the user cleared must not be adopted.
#[test]
fn a_cleared_value_stays_cleared_when_the_splice_refuses_the_ppr() {
    let docx = super::tests::build_docx_with_styles(
        ADOPT_STYLES_XML,
        &spacing_and_indent_body("<!-- x -->"),
    );
    let archive = read_docx(&docx).expect("read");
    let edited = clear_owned_values(&archive.document);
    assert_cleared(&write_docx(&archive, &edited).expect("write"));
}

/// Issue #668 — `build_minimal_docx` (the package-lost fallback, the
/// clipboard fragment) never trusts recorded source bytes, so every
/// recorded pPr regenerates through the same adoption.
#[test]
fn a_cleared_value_stays_cleared_in_a_minimal_package() {
    let docx = super::tests::build_docx_with_styles(ADOPT_STYLES_XML, &spacing_and_indent_body(""));
    let archive = read_docx(&docx).expect("read");
    let edited = clear_owned_values(&archive.document);
    assert_cleared(&build_minimal_docx(&edited).expect("minimal write"));
}

/// Adoption still keeps what reads the same: an explicit `w:after="0"`
/// (the model's default, which the regenerated child leaves out) and an
/// unread `w:afterLines` keep their source spelling when only the indent
/// changed.
#[test]
fn a_twin_that_reads_the_same_is_still_adopted() {
    let spacing = r#"<w:spacing w:after="0" w:afterLines="10" w:line="240" w:lineRule="auto"/>"#;
    let body = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><!-- x -->{spacing}<w:ind w:start="720"/></w:pPr><w:r><w:t>a</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#
    );
    let docx = super::tests::build_docx_with_styles(ADOPT_STYLES_XML, &body);
    let archive = read_docx(&docx).expect("read");
    let edited = archive
        .document
        .set_paragraph_indent(at(0, 0), at(0, 0), 72.0, 0.0, 0.0);
    let out = save(&archive, &edited);
    assert!(out.contains(spacing), "{out}");
    assert!(out.contains(r#"<w:ind w:left="1440"/>"#), "{out}");
}

/// Issue #1214 — a value the paragraph gives back to its style leaves the
/// source element with it, an explicit zero too; what was not touched keeps
/// its bytes. Written as the style's, it would hold off the style's next
/// change.
#[test]
fn a_value_given_back_to_the_style_leaves_the_source() {
    use engine::Ask::Beneath;
    let styles = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:styleId="Loud"><w:name w:val="Loud"/><w:pPr><w:keepNext/><w:pageBreakBefore/><w:bidi/><w:spacing w:before="240" w:after="120" w:line="400" w:lineRule="exact"/><w:ind w:left="720" w:hanging="360"/><w:jc w:val="center"/></w:pPr></w:style></w:styles>"#;
    let paragraph = |ppr: &str| {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:pStyle w:val="Loud"/>{ppr}</w:pPr><w:r><w:t>a</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#
        )
    };
    let own = concat!(
        r#"<w:keepNext w:val="0"/><w:keepLines/><w:pageBreakBefore w:val="0"/><w:bidi/>"#,
        r#"<w:spacing w:before="0" w:beforeLines="0" w:after="60" w:line="240"/>"#,
        r#"<w:ind w:left="0" w:right="283" w:firstLine="0"/><w:jc w:val="right"/>"#,
    );
    let xml = paragraph(own);
    let archive = read_docx(&super::tests::build_docx_with_styles(styles, &xml)).expect("read");
    let given_back = |patch: engine::ParagraphPatch| {
        let doc = archive
            .document
            .try_set_paragraph_settings(at(0, 0), at(0, 0), &patch)
            .expect("a change");
        save(&archive, &doc)
    };
    let patch = engine::ParagraphPatch {
        align: Beneath,
        direction: Beneath,
        start: Beneath,
        first_line: Beneath,
        before: Beneath,
        line: Beneath,
        keep_next: Beneath,
        page_break_before: Beneath,
        ..Default::default()
    };
    assert_eq!(
        given_back(patch),
        paragraph(r#"<w:keepLines/><w:spacing w:after="60"/><w:ind w:right="283"/>"#)
    );
    let patch = engine::ParagraphPatch {
        keep_next: Beneath,
        ..Default::default()
    };
    assert_eq!(
        given_back(patch),
        paragraph(&own.replace(r#"<w:keepNext w:val="0"/>"#, ""))
    );
    /* The style says the same: nothing to see, and gone all the same. */
    let patch = engine::ParagraphPatch {
        direction: Beneath,
        ..Default::default()
    };
    assert_eq!(given_back(patch), paragraph(&own.replace("<w:bidi/>", "")));
}

/// Issue #1203 — Word for the web reads `w:left` / `w:right` and `left` /
/// `right` only: what we write is spelled that way, and a changed `<w:ind>`
/// names a side once, whatever the source called it. Beside the Strict
/// spelling Word's own one counts. An untouched paragraph keeps its bytes.
#[test]
fn a_changed_indent_and_alignment_are_spelled_as_word_reads_them() {
    let p = |ppr: &str| format!("<w:p><w:pPr>{ppr}</w:pPr><w:r><w:t>a</w:t></w:r></w:p>");
    let sources = [
        r#"<w:ind w:start="720" w:startChars="300" w:end="360" w:hanging="360"/><w:jc w:val="end"/>"#,
        r#"<w:ind w:left="720" w:end="0"/>"#,
        r#"<w:ind w:start="0"/>"#,
        r#"<w:ind w:start="1440" w:left="720"/>"#,
    ];
    for strict in [false, true] {
        let ns = match strict {
            true => crate::schema::NS_W_STRICT,
            false => crate::schema::NS_W,
        };
        let paragraphs: String = sources.iter().map(|s| p(s)).collect();
        let body = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="{ns}"><w:body>{paragraphs}<w:sectPr/></w:body></w:document>"#
        );
        let docx = super::tests::build_docx_with_styles(ADOPT_STYLES_XML, &body);
        let archive = read_docx(&docx).expect("read");
        assert_eq!(
            save(&archive, &archive.document),
            body,
            "no edit, no change"
        );
        let start = |b: usize| {
            archive.document.blocks[b]
                .as_paragraph()
                .unwrap()
                .props
                .indent
        };
        assert_eq!(start(3).start_twips, 720, "`w:left` counts");

        let doc = edit_props(&archive.document, 0, |p| p.indent.end_twips = 180);
        let doc = edit_props(&doc, 1, |p| p.indent.start_twips = 1080);
        let doc = edit_props(&doc, 2, |p| p.alignment = Some(engine::Alignment::End));
        let doc = edit_props(&doc, 3, |p| p.indent.start_twips = 1080);
        let out = save(&archive, &doc);
        let (left, right, end) = match strict {
            false => ("w:left", "w:right", "right"),
            true => ("w:start", "w:end", "end"),
        };
        for want in [
            format!(
                r#"<w:ind {left}="720" {right}="180" w:hanging="360" w:startChars="300"/><w:jc w:val="end"/>"#
            ),
            format!(r#"<w:ind {left}="1080" {right}="0"/>"#),
            format!(r#"<w:ind w:start="0"/><w:jc w:val="{end}"/>"#),
            format!(r#"<w:ind {left}="1080"/>"#),
        ] {
            assert!(out.contains(&p(&want)), "{want}\n{out}");
        }
    }
}
