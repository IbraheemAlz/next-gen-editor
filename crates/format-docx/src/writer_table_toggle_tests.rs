//! Issues #735 / #736 — the table property writers.
//!
//! #735: `<w:cantSplit>` / `<w:tblHeader>` are `CT_OnOff` — `w:val="0"` /
//! `"false"` / `"off"` is OFF. The reader used to take any element as ON,
//! so a source row the document marks "does not repeat" laid out as a
//! repeating header, and a regenerated `<w:trPr>` then wrote the flag ON.
//! A regenerated `<w:trPr>` now writes an explicit OFF only when the model
//! says off AND the source spelled one (an override of a table style's
//! value) — never to a row that never said anything.
//!
//! #736: a regenerated table property attribute holding document text (the
//! `<w:tblStyle>` id, an artwork border name) goes through
//! `push_escaped_attr`, so an id with `&` / `"` / `<` saves well-formed.

use super::tests::document_xml_of;
use super::*;
use crate::opc::archive::read_docx;
use crate::test_fixtures::docx_with_body;
use engine::{Alignment, BlockPath, RowHeight};

fn table(tr_pr: &str, extra_row: bool) -> String {
    let second = if extra_row {
        "<w:tr><w:tc><w:p><w:r><w:t>second</w:t></w:r></w:p></w:tc></w:tr>"
    } else {
        ""
    };
    format!(
        "<w:tbl><w:tblGrid><w:gridCol w:w=\"2400\"/></w:tblGrid>\
         <w:tr>{tr_pr}<w:tc><w:p><w:r><w:t>first</w:t></w:r></w:p></w:tc></w:tr>{second}</w:tbl><w:p/>"
    )
}

fn open(body: &str) -> DocxArchive {
    read_docx(&docx_with_body(body)).expect("read fixture")
}

fn row_flags(doc: &engine::DocumentTree, row: usize) -> (bool, bool) {
    let p = &doc.table_at_path(&BlockPath::top(0)).expect("table").rows[row].props;
    (p.cant_split, p.header)
}

/// The `<w:trPr>` of the first row of a saved document.
fn first_tr_pr(xml: &str) -> &str {
    let start = xml.find("<w:trPr>").expect("a <w:trPr>");
    let end = xml[start..].find("</w:trPr>").expect("its end") + "</w:trPr>".len();
    &xml[start..start + end]
}

fn edit_row(archive: &DocxArchive, edit: impl FnOnce(&mut engine::RowProperties)) -> Vec<u8> {
    let mut doc = archive.document.clone();
    let t = doc.blocks[0].as_table_mut().expect("table");
    edit(&mut t.rows[0].props);
    t.dirty = true;
    write_docx(archive, &doc).expect("write")
}

fn edit_table(archive: &DocxArchive, edit: impl FnOnce(&mut engine::TableProperties)) -> Vec<u8> {
    let mut doc = archive.document.clone();
    let t = doc.blocks[0].as_table_mut().expect("table");
    edit(&mut t.props);
    t.dirty = true;
    write_docx(archive, &doc).expect("write")
}

// ---------------------------------------------------------------- #735 ----

/// Every `ST_OnOff` spelling, read through the ONE toggle parser the run
/// properties use: `true` / `1` / `on` / a bare element are ON,
/// `false` / `0` / `off` (any case) OFF.
#[test]
fn cant_split_and_tbl_header_read_every_st_onoff_spelling() {
    let spellings: [(&str, bool); 9] = [
        ("", true),
        (" w:val=\"true\"", true),
        (" w:val=\"1\"", true),
        (" w:val=\"on\"", true),
        (" w:val=\"false\"", false),
        (" w:val=\"0\"", false),
        (" w:val=\"off\"", false),
        (" w:val=\"False\"", false),
        (" w:val=\"OFF\"", false),
    ];
    for (attr, on) in spellings {
        let tr_pr = format!("<w:trPr><w:cantSplit{attr}/><w:tblHeader{attr}/></w:trPr>");
        let archive = open(&table(&tr_pr, false));
        assert_eq!(
            row_flags(&archive.document, 0),
            (on, on),
            "spelling `{attr}` reads as {on}"
        );
    }
    /* No element at all is off, and the two flags are independent. */
    let archive = open(&table(
        "<w:trPr><w:cantSplit/><w:tblHeader w:val=\"0\"/></w:trPr>",
        false,
    ));
    assert_eq!(row_flags(&archive.document, 0), (true, false));
    let archive = open(&table("", false));
    assert_eq!(row_flags(&archive.document, 0), (false, false));
}

/// The verified passthrough keeps an untouched `<w:trPr>` byte for byte
/// (the model it recorded is the model it still reads).
#[test]
fn an_untouched_explicit_off_trpr_is_replayed_verbatim() {
    let tr_pr = "<w:trPr><w:cantSplit w:val=\"0\"/><w:tblHeader w:val=\"false\"/></w:trPr>";
    let archive = open(&table(tr_pr, false));
    let xml = document_xml_of(&write_docx(&archive, &archive.document).expect("write"));
    assert!(xml.contains(tr_pr), "{xml}");
}

/// A regenerated `<w:trPr>` (here: the row's height was edited) keeps the
/// source's explicit OFF spelling for a flag the model says is off, in
/// schema order, and never turns it ON.
#[test]
fn a_regenerated_trpr_keeps_an_explicit_off_off() {
    let tr_pr = "<w:trPr><w:cantSplit w:val=\"0\"/><w:trHeight w:val=\"400\"/>\
                 <w:tblHeader w:val=\"false\"/></w:trPr>";
    let archive = open(&table(tr_pr, false));
    let bytes = edit_row(&archive, |p| {
        p.height = Some(RowHeight::AtLeast { twips: 600 });
    });
    let xml = document_xml_of(&bytes);
    let out = first_tr_pr(&xml);
    assert!(out.contains("<w:trHeight w:val=\"600\""), "{out}");
    assert!(out.contains("<w:cantSplit w:val=\"0\"/>"), "{out}");
    assert!(out.contains("<w:tblHeader w:val=\"false\"/>"), "{out}");
    assert!(!out.contains("<w:cantSplit/>") && !out.contains("<w:tblHeader/>"));
    let (c, h) = (
        out.find("<w:cantSplit").unwrap(),
        out.find("<w:tblHeader").unwrap(),
    );
    assert!(c < out.find("<w:trHeight").unwrap() && out.find("<w:trHeight").unwrap() < h);
    /* The save re-reads to the same model, and a second regeneration of
    the saved bytes is stable. */
    let reread = read_docx(&bytes).expect("reread");
    assert_eq!(row_flags(&reread.document, 0), (false, false));
    let again = document_xml_of(&write_docx(&reread, &reread.document).expect("write"));
    assert_eq!(first_tr_pr(&again), out);
}

/// Only the flag the model says is off, and the source spelled off, is
/// written off: turning one ON writes it bare, the other keeps its OFF.
#[test]
fn turning_a_flag_on_writes_it_on_and_leaves_the_other_off() {
    let tr_pr = "<w:trPr><w:cantSplit w:val=\"0\"/><w:tblHeader w:val=\"0\"/></w:trPr>";
    let archive = open(&table(tr_pr, false));
    let xml = document_xml_of(&edit_row(&archive, |p| p.header = true));
    let out = first_tr_pr(&xml);
    assert!(out.contains("<w:tblHeader/>"), "{out}");
    assert!(out.contains("<w:cantSplit w:val=\"0\"/>"), "{out}");
    assert!(!out.contains("w:tblHeader w:val"), "{out}");
}

/// A row that never spelled the flags gets no explicit OFF; a source ON
/// stays ON, in its own spelling (issue #441).
#[test]
fn no_explicit_off_without_a_source_one() {
    let archive = open(&table(
        "<w:trPr><w:trHeight w:val=\"400\"/></w:trPr>",
        false,
    ));
    let xml = document_xml_of(&edit_row(&archive, |p| {
        p.height = Some(RowHeight::AtLeast { twips: 700 });
    }));
    let out = first_tr_pr(&xml);
    assert!(
        !out.contains("cantSplit") && !out.contains("tblHeader"),
        "{out}"
    );

    let archive = open(&table(
        "<w:trPr><w:cantSplit w:val=\"1\"/><w:tblHeader/></w:trPr>",
        false,
    ));
    let xml = document_xml_of(&edit_row(&archive, |p| {
        p.height = Some(RowHeight::AtLeast { twips: 700 });
    }));
    let out = first_tr_pr(&xml);
    assert!(
        out.contains("<w:cantSplit w:val=\"1\"/>") && out.contains("<w:tblHeader/>"),
        "{out}"
    );
}

/// A `<w:trPr>` whose only surviving content is an explicit OFF is still
/// written (the override of the table style is the document's statement).
#[test]
fn an_explicit_off_alone_keeps_the_trpr() {
    let tr_pr = "<w:trPr><w:trHeight w:val=\"400\"/><w:tblHeader w:val=\"0\"/></w:trPr>";
    let archive = open(&table(tr_pr, false));
    let xml = document_xml_of(&edit_row(&archive, |p| p.height = None));
    assert!(
        xml.contains("<w:trPr><w:tblHeader w:val=\"0\"/></w:trPr>"),
        "{xml}"
    );
}

/// The row after a repeating-header-OFF row is untouched, and a layout
/// consumer sees OFF (no repeat) — the model is what layout reads.
#[test]
fn the_model_layout_reads_is_off() {
    let tr_pr = "<w:trPr><w:cantSplit w:val=\"0\"/><w:tblHeader w:val=\"0\"/></w:trPr>";
    let archive = open(&table(tr_pr, true));
    assert_eq!(row_flags(&archive.document, 0), (false, false));
    assert_eq!(row_flags(&archive.document, 1), (false, false));
}

// ---------------------------------------------------------------- #441 ----

/// `<w:trHeight w:val="N"/>` means "at least": a regenerated `<w:trPr>` (here
/// a tracked row deletion adds its `<w:del>`) keeps the source element, never
/// `w:hRule="atLeast"` for it. A height the user set is written in full.
#[test]
fn a_bare_row_height_is_not_respelled_by_another_edit() {
    for height in [
        "<w:trHeight w:val=\"400\"/>",
        "<w:trHeight w:hRule=\"atLeast\" w:val=\"400\"/>",
        "<w:trHeight w:val=\"400.0\"/>",
        "<w:trHeight w:val=\"400\" w:hRule=\"exact\"/>",
    ] {
        let source = table(&format!("<w:trPr>{height}</w:trPr>"), true);
        let archive = open(&source);
        let deleted = archive.document.tracked_delete_row(
            BlockPath::top(0),
            0,
            "Reviewer",
            "2026-12-24T00:00:00Z",
        );
        for bytes in [
            write_docx(&archive, &deleted).expect("write"),
            save_docx(&deleted).expect("save"),
        ] {
            let xml = document_xml_of(&bytes);
            let out = first_tr_pr(&xml);
            assert!(
                out.starts_with(&format!("<w:trPr>{height}<w:del ")),
                "{height}: {out}"
            );
        }
        let xml = document_xml_of(&edit_row(&archive, |p| {
            p.height = Some(RowHeight::AtLeast { twips: 600 });
        }));
        assert!(
            first_tr_pr(&xml).contains("<w:trHeight w:val=\"600\" w:hRule=\"atLeast\"/>"),
            "{xml}"
        );
    }
}

/// The same rule for the other table property elements: an edit of one child
/// leaves the spelling of the others alone, what the model does not hold of
/// them (a shading pattern) included.
#[test]
fn an_unchanged_table_property_keeps_its_source_spelling() {
    let kept = "<w:shd w:val=\"pct25\" w:color=\"0000FF\" w:fill=\"FFFF00\"/>";
    let body = format!(
        "<w:tbl><w:tblPr><w:tblW w:type=\"pct\" w:w=\"50%\"/></w:tblPr>\
         <w:tblGrid><w:gridCol w:w=\"2400\"/></w:tblGrid><w:tr><w:tc>\
         <w:tcPr><w:tcW w:w=\"2400\"/>{kept}</w:tcPr><w:p/></w:tc></w:tr></w:tbl><w:p/>"
    );
    let archive = open(&body);
    let mut doc = archive.document.clone();
    let t = doc.blocks[0].as_table_mut().expect("table");
    t.props.alignment = Some(Alignment::Center);
    t.rows[0].cells[0].props.v_align = engine::VerticalAlign::Center;
    t.dirty = true;
    let xml = document_xml_of(&write_docx(&archive, &doc).expect("write"));
    for want in [
        "<w:tblPr><w:tblW w:type=\"pct\" w:w=\"50%\"/><w:jc w:val=\"center\"/></w:tblPr>"
            .to_string(),
        format!("<w:tcPr><w:tcW w:w=\"2400\"/>{kept}<w:vAlign w:val=\"center\"/></w:tcPr>"),
    ] {
        assert!(xml.contains(&want), "{want}\n{xml}");
    }
}

// ---------------------------------------------------------------- #786 ----

fn bidi_table(tbl_pr: &str) -> String {
    format!(
        "<w:tbl><w:tblPr>{tbl_pr}</w:tblPr><w:tblGrid><w:gridCol w:w=\"2400\"/></w:tblGrid>\
         <w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p/>"
    )
}

/// The `<w:tblPr>` of a saved document.
fn tbl_pr(xml: &str) -> &str {
    let start = xml.find("<w:tblPr>").expect("a <w:tblPr>");
    let end = xml[start..].find("</w:tblPr>").expect("its end") + "</w:tblPr>".len();
    &xml[start..start + end]
}

/// An explicit `<w:bidiVisual w:val="0"/>` is the table's override of its
/// style's ON: a regenerated `<w:tblPr>` keeps it, in the source's spelling,
/// even when it is all the element holds; a table that never spoke of the
/// flag gets nothing, and ON is written bare.
#[test]
fn a_regenerated_tblpr_keeps_an_explicit_bidi_visual_off() {
    for off in ["0", "false", "off"] {
        let spelled = format!("<w:bidiVisual w:val=\"{off}\"/>");
        let archive = open(&bidi_table(&format!(
            "{spelled}<w:tblW w:w=\"0\" w:type=\"auto\"/>"
        )));
        let xml = document_xml_of(&edit_table(&archive, |p| p.width = None));
        assert_eq!(tbl_pr(&xml), format!("<w:tblPr>{spelled}</w:tblPr>"));
        let on = archive
            .document
            .set_table_bidi_visual(BlockPath::top(0), true);
        let xml = document_xml_of(&write_docx(&archive, &on).expect("write"));
        assert!(tbl_pr(&xml).contains("<w:bidiVisual/>"), "{xml}");
        assert!(!tbl_pr(&xml).contains("bidiVisual w:val"), "{xml}");
    }
    let archive = open(&bidi_table("<w:tblW w:w=\"0\" w:type=\"auto\"/>"));
    let xml = document_xml_of(&edit_table(&archive, |p| {
        p.alignment = Some(Alignment::Center);
    }));
    assert!(!tbl_pr(&xml).contains("bidiVisual"), "{xml}");
}

/// A table style that turns the flag on is read, a table's own OFF wins over
/// it, and turning the flag off in the editor on a table that only inherits
/// it writes that OFF — it survives the reopen.
#[test]
fn a_table_styles_bidi_visual_is_inherited_unless_overridden() {
    let styles = "<w:style w:type=\"table\" w:styleId=\"Base\"><w:name w:val=\"Base\"/>\
         <w:tblPr><w:bidiVisual/></w:tblPr></w:style>\
         <w:style w:type=\"table\" w:styleId=\"Rtl\"><w:name w:val=\"Rtl\"/><w:basedOn w:val=\"Base\"/></w:style>\
         <w:style w:type=\"table\" w:styleId=\"Ltr\"><w:name w:val=\"Ltr\"/><w:basedOn w:val=\"Base\"/>\
         <w:tblPr><w:bidiVisual w:val=\"0\"/></w:tblPr></w:style>";
    let open_styled = |tbl_pr: &str| {
        read_docx(&crate::test_fixtures::package_with_styles(
            &bidi_table(tbl_pr),
            "",
            styles,
        ))
        .expect("read")
    };
    let rtl = |doc: &DocumentTree| doc.table_is_bidi_visual(doc.blocks[0].as_table().unwrap());
    let style = |id: &str| format!("<w:tblStyle w:val=\"{id}\"/>");
    for (tbl_pr, want) in [
        (style("Rtl"), true),
        (style("Ltr"), false),
        (
            format!("{}<w:bidiVisual w:val=\"0\"/>", style("Rtl")),
            false,
        ),
        (format!("{}<w:bidiVisual/>", style("Ltr")), true),
    ] {
        assert_eq!(rtl(&open_styled(&tbl_pr).document), want, "{tbl_pr}");
    }

    let archive = open_styled(&style("Rtl"));
    let off = archive
        .document
        .set_table_bidi_visual(BlockPath::top(0), false);
    assert!(!rtl(&off));
    let bytes = write_docx(&archive, &off).expect("write");
    assert_eq!(
        tbl_pr(&document_xml_of(&bytes)),
        format!(
            "<w:tblPr>{}<w:bidiVisual w:val=\"0\"/></w:tblPr>",
            style("Rtl")
        )
    );
    let reread = read_docx(&bytes).expect("reread");
    assert!(!rtl(&reread.document));
    /* Back on: the inherited value already says so, but the table keeps its
    own statement like every direct edit. */
    let on = reread
        .document
        .set_table_bidi_visual(BlockPath::top(0), true);
    assert!(rtl(&on));
}

// ---------------------------------------------------------------- #736 ----

fn style_table(tbl_style: &str) -> String {
    format!(
        "<w:tbl><w:tblPr><w:tblStyle w:val=\"{tbl_style}\"/></w:tblPr>\
         <w:tblGrid><w:gridCol w:w=\"2400\"/></w:tblGrid>\
         <w:tr><w:tc><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"
    )
}

/// A style id holding `&`, `"`, `<` (any spelling the source used for
/// them) saves well-formed once the `<w:tblPr>` regenerates, and re-reads
/// to the same id.
#[test]
fn a_table_style_id_with_markup_characters_saves_well_formed() {
    for (source, id) in [
        ("A&amp;B", "A&B"),
        ("A&quot;B&lt;C&gt;D", "A\"B<C>D"),
        ("A&#38;B", "A&B"),
        ("Tab&amp;le&quot;Grid", "Tab&le\"Grid"),
    ] {
        let archive = open(&style_table(source));
        let t = archive.document.table_at_path(&BlockPath::top(0)).unwrap();
        assert_eq!(t.props.table_style_id.as_deref(), Some(id), "{source}");
        let bytes = edit_table(&archive, |p| p.alignment = Some(Alignment::Center));
        crate::check_document_xml_well_formed(&bytes)
            .unwrap_or_else(|e| panic!("`{source}`: {e:?}"));
        let xml = document_xml_of(&bytes);
        assert!(xml.contains("<w:jc w:val=\"center\"/>"), "{xml}");
        let reread = read_docx(&bytes).expect("reread");
        let t = reread.document.table_at_path(&BlockPath::top(0)).unwrap();
        assert_eq!(t.props.table_style_id.as_deref(), Some(id), "{source}");
    }
}

/// The engine-authored save (`save_docx`, no source) escapes it too.
#[test]
fn an_engine_authored_table_style_id_is_escaped() {
    let mut doc = open(&style_table("Plain")).document;
    let t = doc.blocks[0].as_table_mut().unwrap();
    t.props.table_style_id = Some("A&B\"C".into());
    t.dirty = true;
    let bytes = save_docx(&doc).expect("save");
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    assert!(
        document_xml_of(&bytes).contains("<w:tblStyle w:val=\"A&amp;B&quot;C\"/>"),
        "{}",
        document_xml_of(&bytes)
    );
}

/// An artwork border name (`w:val` that is no line style) reaches the
/// writer verbatim — table, cell and paragraph borders all go through the
/// one `emit_border_edge`, which escapes it.
#[test]
fn an_artwork_border_name_with_markup_characters_saves_well_formed() {
    let body = "<w:tbl><w:tblPr>\
         <w:tblBorders><w:top w:val=\"Art&amp;&quot;1\" w:sz=\"4\"/></w:tblBorders>\
         </w:tblPr><w:tblGrid><w:gridCol w:w=\"2400\"/></w:tblGrid>\
         <w:tr><w:tc><w:tcPr><w:tcBorders><w:left w:val=\"A&lt;rt\" w:sz=\"4\"/></w:tcBorders></w:tcPr>\
         <w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>";
    let archive = open(body);
    let mut doc = archive.document.clone();
    let t = doc.blocks[0].as_table_mut().unwrap();
    t.props.alignment = Some(Alignment::Center);
    t.rows[0].cells[0].props.v_align = engine::VerticalAlign::Center;
    t.dirty = true;
    let bytes = write_docx(&archive, &doc).expect("write");
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    let xml = document_xml_of(&bytes);
    assert!(xml.contains("<w:top w:val=\"Art&amp;&quot;1\""), "{xml}");
    assert!(xml.contains("<w:left w:val=\"A&lt;rt\""), "{xml}");
    let reread = read_docx(&bytes).expect("reread");
    let t = reread.document.table_at_path(&BlockPath::top(0)).unwrap();
    let top = t.props.borders.as_ref().unwrap().top.as_ref().unwrap();
    assert_eq!(top.style.token(), "Art&\"1");
}
