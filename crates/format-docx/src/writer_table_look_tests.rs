//! What a `.docx` says about how a table looks survives a save: byte for
//! byte while nobody touches it, and beside an edit of the same properties
//! (`.claude/rules/tables.md`).

use super::tests::document_xml_of;
use super::*;
use crate::opc::archive::read_docx;
use crate::test_fixtures::*;
use engine::{
    Alignment, BlockPath, CellBorders, CellMargins, CellWidth, DocumentTree, RowHeight,
    StyledRowProps, StyledTableProps, Table, TableLayout, TableRegion, VerticalAlign,
};

/// `body` read, and its `document.xml`.
fn open(body: &str) -> (String, DocxArchive) {
    open_styled(body, "")
}

fn open_styled(body: &str, styles: &str) -> (String, DocxArchive) {
    let bytes = table_look_docx(body, styles, 15);
    (document_xml_of(&bytes), read_docx(&bytes).expect("reads"))
}

fn untouched(source: &str, archive: &DocxArchive) {
    let again = write_docx(archive, &archive.document).expect("saves");
    assert_eq!(document_xml_of(&again), source);
}

fn table(doc: &DocumentTree) -> &Table {
    doc.table_at_path(&BlockPath::top(0)).expect("a table")
}

/// `edit` made to the first table of `archive`, saved.
fn saved(archive: &DocxArchive, edit: impl FnOnce(&mut Table)) -> String {
    let mut doc = archive.document.clone();
    let Some(engine::Block::Table(t)) = doc.blocks.get_mut(0) else {
        panic!("a table");
    };
    edit(t);
    t.dirty = true;
    document_xml_of(&write_docx(archive, &doc).expect("saves"))
}

#[test]
fn skipped_columns_are_read_and_an_untouched_table_saves_byte_for_byte() {
    let (source, archive) = open(&skipped_columns_body(""));
    let t = table(&archive.document);
    let gaps = |r: usize| {
        let p = &t.rows[r].props;
        (
            (p.grid_before, p.width_before),
            (p.grid_after, p.width_after),
        )
    };
    let none = (0, None);
    assert_eq!(gaps(0), (none, none));
    assert_eq!(gaps(1), ((1, Some(CellWidth::Dxa(2000))), none));
    assert_eq!(gaps(2), (none, (1, Some(CellWidth::Dxa(4000)))));
    untouched(&source, &archive);
}

#[test]
fn a_row_edit_keeps_the_skipped_columns_as_they_were_written() {
    let (source, archive) = open(&skipped_columns_body(""));
    /* Only the new property is written into the row's `<w:trPr>`. */
    let xml = saved(&archive, |t| t.rows[1].props.header = true);
    let before = "<w:gridBefore w:val=\"1\"/><w:wBefore w:w=\"2000\" w:type=\"dxa\"/>";
    assert_eq!(
        xml,
        source.replacen(before, &format!("{before}<w:tblHeader/>"), 1)
    );
    /* New widths are written where the old ones stood. */
    let xml = saved(&archive, |t| {
        t.rows[1].props.width_before = Some(CellWidth::Dxa(1500));
        t.rows[2].props.grid_after = 0;
        t.rows[2].props.width_after = None;
    });
    let want = source
        .replacen("<w:wBefore w:w=\"2000\"", "<w:wBefore w:w=\"1500\"", 1)
        .replacen(
            "<w:gridAfter w:val=\"1\"/><w:wAfter w:w=\"4000\" w:type=\"dxa\"/>",
            "",
            1,
        );
    assert_eq!(xml, want);
}

/// ECMA-376 §17.4.14 / §17.4.15 — a count the grid has no room for is
/// ignored; the file keeps what it says until the row is edited.
#[test]
fn skipped_columns_the_grid_has_no_room_for_are_ignored() {
    let rows = [
        look_row(
            "<w:gridBefore w:val=\"2\"/><w:wBefore w:w=\"500\" w:type=\"dxa\"/>",
            &[look_cell("", "a"), look_cell("", "b")],
        ),
        look_row(
            "<w:gridAfter w:val=\"300\"/>",
            &[look_cell("", "c"), look_cell("", "d")],
        ),
        look_row("<w:gridBefore w:val=\"-1\"/>", &[look_cell("", "e")]),
    ];
    let (source, archive) = open(&look_table("", &[1000, 1000], &rows));
    let t = table(&archive.document);
    for row in &t.rows {
        assert_eq!((row.props.grid_before, row.props.grid_after), (0, 0));
        assert_eq!(row.props.width_before, None);
    }
    untouched(&source, &archive);
}

/// Issue #877 — `<w:tblCellSpacing>` of a table and of a row.
#[test]
fn cell_spacing_is_read_kept_and_written_where_it_changes() {
    let row = "<w:trPr><w:cantSplit/><w:tblCellSpacing w:w=\"60\" w:type=\"dxa\"/></w:trPr>";
    let body = spaced_cells_body("", 2).replacen("<w:tr>", &format!("<w:tr>{row}"), 1);
    let (source, archive) = open(&body);
    let t = table(&archive.document);
    assert_eq!(t.props.cell_spacing, Some(CellWidth::Dxa(40)));
    assert_eq!(t.rows[0].props.cell_spacing, Some(CellWidth::Dxa(60)));
    assert_eq!(t.rows[1].props.cell_spacing, None);
    untouched(&source, &archive);

    /* Another property of the table and of the row. */
    let xml = saved(&archive, |t| {
        t.props.indent_twips = 300;
        t.rows[0].props.header = true;
    });
    let spacing = "<w:tblCellSpacing w:w=\"40\" w:type=\"dxa\"/>";
    let in_row = "<w:tblCellSpacing w:w=\"60\" w:type=\"dxa\"/>";
    let want = source
        .replacen(
            spacing,
            &format!("{spacing}<w:tblInd w:w=\"300\" w:type=\"dxa\"/>"),
            1,
        )
        .replacen(in_row, &format!("<w:tblHeader/>{in_row}"), 1);
    assert_eq!(xml, want);

    /* The spacing itself. */
    let xml = saved(&archive, |t| {
        t.props.cell_spacing = None;
        t.rows[0].props.cell_spacing = Some(CellWidth::Dxa(80));
    });
    let want = source
        .replacen(spacing, "", 1)
        .replacen("w:w=\"60\"", "w:w=\"80\"", 1);
    assert_eq!(xml, want);
}

/// Issue #726 — what a table style says besides text, fills and lines.
#[test]
fn a_table_style_is_read_with_its_table_row_and_cell_properties() {
    let styles = format!("{LOOK_NORMAL_TABLE}{LOOK_STYLE}");
    let (source, archive) = open_styled(&styled_look_body("", "", "", 2), &styles);
    let doc = &archive.document;
    let sides = |top: Option<i32>, left: i32, right: Option<i32>| CellMargins {
        top_twips: top,
        left_twips: Some(left),
        bottom_twips: top,
        right_twips: right,
    };
    let look = &doc.table_styles["Look"];
    assert_eq!(
        look.props,
        StyledTableProps {
            alignment: Some(Alignment::Center),
            indent_twips: Some(0),
            cell_margins: sides(None, 400, Some(200)),
            ..Default::default()
        }
    );
    let height = Some(RowHeight::AtLeast { twips: 720 });
    let whole = &look.parts[&TableRegion::WholeTable];
    assert_eq!(whole.v_align, Some(VerticalAlign::Bottom));
    assert_eq!(
        (whole.row.cant_split, whole.row.header, whole.row.height),
        (Some(true), None, height)
    );
    let first = &look.parts[&TableRegion::FirstRow];
    assert_eq!(first.v_align, Some(VerticalAlign::Center));
    assert_eq!(first.cell_margins, Some(sides(None, 100, None)));
    assert_eq!(first.row.header, Some(true));
    let normal = doc.table_styles["TableNormal"].props;
    assert_eq!(normal.cell_margins, sides(Some(0), 108, Some(108)));

    /* The model of the table itself says none of it. */
    let t = table(doc);
    assert_eq!((t.props.alignment, t.props.indent_twips), (None, 0));
    assert_eq!(t.rows[0].props, engine::RowProperties::default());
    let shown = engine::resolve_table_format(t, &doc.table_styles);
    assert_eq!(shown.props.alignment, Some(Alignment::Center));
    assert_eq!(shown.header_rows(), 1);
    untouched(&source, &archive);
    /* Another property written beside them says nothing for the style. */
    let xml = saved(&archive, |t| {
        t.props.cell_spacing = Some(CellWidth::Dxa(20))
    });
    let id = "<w:tblStyle w:val=\"Look\"/>";
    let spacing = "<w:tblCellSpacing w:w=\"20\" w:type=\"dxa\"/>";
    assert_eq!(xml, source.replacen(id, &format!("{id}{spacing}"), 1));
}

/// A value that says "not what my style says" although it is the default:
/// read, kept in its spelling beside an edit, and written by an edit.
#[test]
fn a_default_said_over_a_style_is_kept() {
    let tbl_pr = "<w:tblInd w:w=\"0\" w:type=\"dxa\"/><w:tblLayout w:type=\"autofit\"/>";
    let tr_pr = "<w:cantSplit w:val=\"false\"/><w:trHeight w:val=\"0\" w:hRule=\"auto\"/>\
         <w:tblHeader w:val=\"off\"/>";
    let v_align = "<w:vAlign w:val=\"top\"/>";
    let (source, archive) = open(&styled_look_body(tbl_pr, tr_pr, v_align, 1));
    let t = table(&archive.document);
    let (own, row) = (t.props.own_styled(), t.rows[0].props.own_styled());
    assert_eq!(
        (own.indent_twips, own.layout),
        (Some(0), Some(TableLayout::Autofit))
    );
    assert_eq!(
        (row.cant_split, row.height, row.header),
        (Some(false), Some(RowHeight::Auto), Some(false))
    );
    let cell = &t.rows[0].cells[0].props;
    assert_eq!(cell.own_v_align(), Some(VerticalAlign::Top));
    untouched(&source, &archive);

    let xml = saved(&archive, |t| {
        t.props.cell_spacing = Some(CellWidth::Dxa(20));
        t.rows[0].props.cell_spacing = Some(CellWidth::Dxa(20));
        t.rows[0].cells[0].props.shading = Some([1, 2, 3, 255]);
    });
    for (what, times) in [(tbl_pr, 1), ("<w:cantSplit w:val=\"false\"/>", 1)] {
        assert_eq!(xml.matches(what).count(), times, "{what}: {xml}");
    }
    for what in [
        "<w:trHeight w:val=\"0\" w:hRule=\"auto\"/>",
        "<w:tblHeader w:val=\"off\"/>",
    ] {
        assert!(xml.contains(what), "{what}: {xml}");
    }
    assert_eq!(xml.matches(v_align).count(), 2, "{xml}");

    /* Said by an edit, over nothing in the file. */
    let (_, plain) = open(&styled_look_body("", "", "", 1));
    let xml = saved(&plain, |t| {
        t.props.state(StyledTableProps {
            indent_twips: Some(0),
            layout: Some(TableLayout::Autofit),
            ..t.props.own_styled()
        });
        t.rows[0].props.state(StyledRowProps {
            header: Some(false),
            cant_split: Some(false),
            height: Some(RowHeight::Auto),
        });
        t.rows[0].cells[0].props.v_align_top = true;
    });
    let back = read_docx(&table_docx_with(&plain, &xml)).expect("reads");
    let t = table(&back.document);
    assert_eq!(t.props.own_styled().indent_twips, Some(0));
    assert_eq!(t.props.own_styled().layout, Some(TableLayout::Autofit));
    let row = t.rows[0].props.own_styled();
    assert_eq!((row.header, row.cant_split), (Some(false), Some(false)));
    assert_eq!(row.height, Some(RowHeight::Auto));
    let cells = &t.rows[0].cells;
    assert_eq!(cells[0].props.own_v_align(), Some(VerticalAlign::Top));
    assert_eq!(cells[1].props.own_v_align(), None);
}

/// `archive` with `xml` for its `document.xml`.
fn table_docx_with(archive: &DocxArchive, xml: &str) -> Vec<u8> {
    let bytes = write_docx(archive, &archive.document).expect("saves");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).expect("zip");
    let mut parts = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).expect("entry");
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut data).expect("read");
        parts.push((entry.name().to_string(), data));
    }
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in parts {
        let options: zip::write::SimpleFileOptions = Default::default();
        out.start_file(&name, options).expect("start");
        let data = if name == "word/document.xml" {
            xml.as_bytes()
        } else {
            &data
        };
        std::io::Write::write_all(&mut out, data).expect("write");
    }
    out.finish().expect("finish").into_inner()
}

/// Issues #182 / #183 — `left` and `right` are the start and the end of the
/// table's direction and keep their spelling beside an edit; an indent in per
/// cent or `auto` is not one (ECMA-376 §17.4.50) and stays in the file until
/// the table is given another.
#[test]
fn where_a_table_stands_keeps_its_spelling() {
    let place = "<w:jc w:val=\"left\"/><w:tblInd w:w=\"50%\" w:type=\"pct\"/>";
    let body = look_table(
        &format!("<w:bidiVisual/>{place}"),
        &[2000],
        &[look_row("", &[look_cell("", "a")])],
    );
    let (source, archive) = open(&body);
    let t = table(&archive.document);
    assert_eq!(t.props.alignment, Some(Alignment::Start));
    assert_eq!((t.props.indent_twips, t.props.own_indent()), (0, None));
    untouched(&source, &archive);
    let xml = saved(&archive, |t| {
        t.props.cell_spacing = Some(CellWidth::Dxa(20))
    });
    for kept in [
        "<w:jc w:val=\"left\"/>",
        "<w:tblInd w:w=\"50%\" w:type=\"pct\"/>",
    ] {
        assert!(xml.contains(kept), "{kept}: {xml}");
    }
    let xml = saved(&archive, |t| t.props.indent_twips = 300);
    assert_eq!(xml.matches("<w:tblInd ").count(), 1, "{xml}");
    assert!(
        xml.contains("<w:tblInd w:w=\"300\" w:type=\"dxa\"/>"),
        "{xml}"
    );
    let xml = saved(&archive, |t| t.props.alignment = Some(Alignment::End));
    assert!(xml.contains("<w:jc w:val=\"right\"/>"), "{xml}");
}

/// Issue #988 — the lines across a cell are read, stay in the file and stay
/// beside an edit of the cell; a border keeps the theme colour it names
/// until its colour changes.
#[test]
fn lines_across_a_cell_stay_beside_an_edit_of_it() {
    let (source, archive) = open(&crossed_cells_body(""));
    let b = |r: usize| {
        table(&archive.document).rows[r].cells[0]
            .props
            .borders
            .clone()
    };
    let line = |b: Option<CellBorders>| b.and_then(|b| b.tl2br).expect("a line");
    assert_eq!(line(b(0)).size_eighth_pt, 8);
    assert_eq!(line(b(0)).color, Some([0xFF, 0, 0, 0xFF]));
    let merged = b(1).expect("borders");
    assert_eq!(merged.tl2br, None);
    assert_eq!(merged.tr2bl.unwrap().style, engine::BorderStyle::Double);
    untouched(&source, &archive);

    /* A fill: nothing else in the cell's properties moves. */
    let shade = |t: &mut Table| t.rows[0].cells[0].props.shading = Some([1, 2, 3, 255]);
    let after = "w:color=\"0000FF\"/></w:tcBorders>";
    let shd = "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"010203\"/>";
    assert_eq!(
        saved(&archive, shade),
        source.replacen(after, &format!("{after}{shd}"), 1)
    );

    /* Another border of the cell. */
    let edges = |t: &mut Table, edit: &dyn Fn(&mut CellBorders)| {
        edit(t.rows[0].cells[0].props.borders.as_mut().unwrap());
    };
    let xml = saved(&archive, |t| {
        edges(t, &|b| {
            b.top = Some(engine::BorderStroke {
                size_eighth_pt: 12,
                ..Default::default()
            })
        })
    });
    let top = "<w:tcBorders><w:top w:val=\"single\" w:sz=\"12\"/>";
    assert_eq!(xml, source.replacen("<w:tcBorders>", top, 1));

    /* The line itself: thicker in the same colour, then in another one. */
    let xml = saved(&archive, |t| {
        edges(t, &|b| b.tl2br.as_mut().unwrap().size_eighth_pt = 16)
    });
    assert_eq!(
        xml,
        source.replacen(
            "<w:tl2br w:val=\"single\" w:sz=\"8\"",
            "<w:tl2br w:val=\"single\" w:sz=\"16\"",
            1
        )
    );
    let xml = saved(&archive, |t| {
        edges(t, &|b| {
            let line = b.tl2br.as_mut().unwrap();
            (line.color, line.color_theme) = (Some([0, 0, 0, 255]), None);
        })
    });
    let theme = " w:color=\"FF0000\" w:themeColor=\"accent2\" w:themeTint=\"99\"";
    assert_eq!(xml, source.replacen(theme, " w:color=\"000000\"", 1));
}

/// The margins of a cell are a set of the same kind: the sides an edit left
/// alone keep their spelling.
#[test]
fn a_changed_margin_leaves_the_others_as_they_were_written() {
    let start = "<w:start w:w=\"4mm\" w:type=\"dxa\"/>";
    let margins = format!(
        "<w:tcMar><w:top w:w=\"60\" w:type=\"dxa\"/>{start}\
         <w:end w:w=\"80\" w:type=\"dxa\"/></w:tcMar>"
    );
    let rows = [look_row("", &[look_cell(&margins, "a")])];
    let (source, archive) = open(&look_table("", &[3000], &rows));
    let own = |t: &mut Table| t.rows[0].cells[0].props.cell_margins.unwrap();
    let xml = saved(&archive, |t| {
        t.rows[0].cells[0].props.cell_margins = Some(CellMargins {
            top_twips: Some(120),
            ..own(t)
        });
    });
    assert_eq!(xml, source.replacen("w:w=\"60\"", "w:w=\"120\"", 1));
}

/// A table style can draw them in the cells of a region.
#[test]
fn a_table_style_draws_lines_across_the_cells_of_a_region() {
    let style = "<w:style w:type=\"table\" w:styleId=\"X\"><w:name w:val=\"X\"/>\
         <w:tblStylePr w:type=\"nwCell\"><w:tcPr><w:tcBorders>\
         <w:tl2br w:val=\"dashed\" w:sz=\"6\" w:space=\"0\" w:color=\"00FF00\"/>\
         </w:tcBorders></w:tcPr></w:tblStylePr></w:style>";
    let row = || look_row("", &[look_cell("", "a"), look_cell("", "b")]);
    let tbl_pr = "<w:tblStyle w:val=\"X\"/><w:tblLook w:firstRow=\"1\" w:firstColumn=\"1\"/>";
    let body = look_table(tbl_pr, &[1500, 1500], &[row(), row()]);
    let (_, archive) = open_styled(&body, style);
    let doc = &archive.document;
    let format = engine::resolve_table_format(table(doc), &doc.table_styles);
    let drawn = |r, c| format.cell(r, c).unwrap().borders.tl2br.clone();
    assert_eq!(drawn(0, 0).unwrap().style, engine::BorderStyle::Dashed);
    assert_eq!((drawn(0, 1), drawn(1, 0)), (None, None));
}
