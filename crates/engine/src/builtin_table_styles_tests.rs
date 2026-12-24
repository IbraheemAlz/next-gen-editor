//! Issue #864 — Word's built-in table styles.

use super::builtin_table_styles::*;
use super::*;

fn doc_with_table() -> (DocumentTree, BlockPath) {
    let doc = DocumentTree::from_text("x");
    let path = BlockPath::top(0);
    (doc.insert_table(path.clone(), 3, 3), path)
}

fn hex(c: Option<[u8; 4]>) -> String {
    c.map(|[r, g, b, _]| format!("{r:02X}{g:02X}{b:02X}"))
        .unwrap_or_default()
}

/// The palette of accent 1 and of the neutral styles is what Word saved.
#[test]
fn the_palette_is_words() {
    let accent = builtin_table_style("GridTable4-Accent1", None).unwrap();
    let first = &accent.parts[&TableRegion::FirstRow];
    assert_eq!(hex(first.shading), "156082");
    assert_eq!(hex(first.run.color), "FFFFFF");
    let borders = accent.table_borders.unwrap();
    assert_eq!(hex(borders.top.unwrap().color), "45B0E1");
    assert_eq!(hex(accent.parts[&TableRegion::Band1Horz].shading), "C1E4F5");
    let dark = builtin_table_style("GridTable5Dark-Accent1", None).unwrap();
    assert_eq!(hex(dark.parts[&TableRegion::Band1Horz].shading), "83CAEB");
    let colorful = builtin_table_style("GridTable6Colorful-Accent1", None).unwrap();
    assert_eq!(
        hex(colorful.parts[&TableRegion::WholeTable].run.color),
        "0F4761"
    );
    let neutral = builtin_table_style("GridTable4", None).unwrap();
    assert_eq!(hex(neutral.parts[&TableRegion::FirstRow].shading), "000000");
    assert_eq!(
        hex(neutral.parts[&TableRegion::Band1Horz].shading),
        "CCCCCC"
    );
    let borders = neutral.table_borders.unwrap();
    assert_eq!(hex(borders.top.unwrap().color), "666666");
    let light = builtin_table_style("TableGridLight", None).unwrap();
    assert_eq!(
        hex(light.table_borders.unwrap().top.unwrap().color),
        "BFBFBF"
    );
    let plain = builtin_table_style("PlainTable2", None).unwrap();
    assert_eq!(
        hex(plain.table_borders.unwrap().top.unwrap().color),
        "7F7F7F"
    );
    let plain = builtin_table_style("PlainTable1", None).unwrap();
    assert_eq!(hex(plain.parts[&TableRegion::Band1Horz].shading), "F2F2F2");
}

/// Word's ids and names, and every id of the gallery has a definition.
#[test]
fn the_gallery_lists_words_names() {
    let neutral = builtin_table_gallery(0);
    let named = |id: &str| {
        neutral
            .iter()
            .find(|(i, ..)| i == id)
            .map(|(_, n, _)| n.as_str())
    };
    assert_eq!(neutral.len(), 21);
    assert_eq!(named("TableGrid"), Some("Table Grid"));
    assert_eq!(named("TableGridLight"), Some("Grid Table Light"));
    assert_eq!(named("PlainTable3"), Some("Plain Table 3"));
    assert_eq!(named("GridTable1Light"), Some("Grid Table 1 Light"));
    assert_eq!(named("GridTable5Dark"), Some("Grid Table 5 Dark"));
    assert_eq!(named("ListTable7Colorful"), Some("List Table 7 Colorful"));
    let accent = builtin_table_gallery(2);
    assert!(
        accent
            .iter()
            .any(|(id, name, _)| id == "ListTable3-Accent2" && name == "List Table 3 Accent 2")
    );
    for accent in 0..=6 {
        for (id, name, _) in builtin_table_gallery(accent) {
            let style = builtin_table_style(&id, None).unwrap_or_else(|| panic!("{id}"));
            assert_eq!(style.name, name, "{id}");
            assert!(builtin_table_style_xml(&id, None).is_some(), "{id}");
        }
    }
    assert!(builtin_table_style("PlainTable1-Accent1", None).is_none());
    assert!(builtin_table_style("GridTable4-Accent7", None).is_none());
    assert_eq!(
        builtin_table_in_accent("GridTable4-Accent1", 5).as_deref(),
        Some("GridTable4-Accent5")
    );
    assert_eq!(
        builtin_table_in_accent("GridTable4-Accent1", 0).as_deref(),
        Some("GridTable4")
    );
    assert_eq!(builtin_table_in_accent("TableGrid", 2), None);
}

/// Applying a style defines it in the document, is one change, and leaves
/// what the cells set themselves and the style options alone.
#[test]
fn applying_a_style_keeps_direct_formatting_and_options() {
    let (doc, path) = doc_with_table();
    let doc = doc
        .try_set_cell_shading(path.clone(), 1, 1, Some([1, 2, 3, 255]))
        .unwrap();
    let was = doc.table_at_path(&path).unwrap().props.look;
    let styled = doc
        .try_apply_table_style(&path, Some("GridTable4-Accent1"))
        .unwrap();
    let t = styled.table_at_path(&path).unwrap();
    assert_eq!(
        t.props.table_style_id.as_deref(),
        Some("GridTable4-Accent1")
    );
    assert_eq!(t.props.look, was);
    assert!(styled.styles_dirty);
    assert!(styled.table_styles.contains_key("GridTable4-Accent1"));
    assert!(styled.table_styles[TABLE_NORMAL].is_default);
    let format = styled.table_format(t);
    assert_eq!(hex(format.cell(0, 0).unwrap().shading), "156082");
    assert_eq!(hex(format.cell(1, 1).unwrap().shading), "010203");
    assert_eq!(hex(format.cell(1, 2).unwrap().shading), "C1E4F5", "band");
    /* Again: nothing to do. */
    assert!(
        styled
            .try_apply_table_style(&path, Some("GridTable4-Accent1"))
            .is_none()
    );
    /* An id nobody defines is refused. */
    assert!(styled.try_apply_table_style(&path, Some("Nope")).is_none());
    let cleared = styled.try_apply_table_style(&path, None).unwrap();
    assert_eq!(
        cleared.table_at_path(&path).unwrap().props.table_style_id,
        None
    );
}

/// The style options are one `<w:tblLook>`, in both of its records.
#[test]
fn style_options_write_one_look_element() {
    let (doc, path) = doc_with_table();
    let doc = doc
        .try_apply_table_style(&path, Some("GridTable4-Accent1"))
        .unwrap();
    let look = TableLook {
        last_row: true,
        first_row: false,
        ..TableLook::INSERTED
    };
    let edit = TablePropsEdit {
        look: Some(look),
        ..TablePropsEdit::default()
    };
    let doc = doc.try_edit_table_props(&path, &edit).unwrap();
    let t = doc.table_at_path(&path).unwrap();
    assert_eq!(t.props.look, Some(look));
    let bag = GrabBag::fragments_of(&t.props.grab_bag);
    let looks: Vec<_> = bag
        .iter()
        .filter(|f| f.starts_with(b"<w:tblLook"))
        .collect();
    assert_eq!(looks, [&look.to_ooxml()]);
    let format = doc.table_format(t);
    assert_ne!(hex(format.cell(0, 0).unwrap().shading), "156082");
    assert!(doc.try_edit_table_props(&path, &edit).is_none());
}

/// A document of an Arabic Word has Word's styles under ids of its own: they
/// are used, not doubled.
#[test]
fn a_localized_document_uses_its_own_styles() {
    let mut doc = DocumentTree::from_text("x");
    for (id, name) in [("a1", "Normal Table"), ("a3", "Table Grid")] {
        let style = TableStyle {
            id: id.to_owned(),
            name: name.to_owned(),
            is_default: id == "a1",
            ..TableStyle::default()
        };
        doc.table_styles.insert(id.to_owned(), style);
    }
    let path = BlockPath::top(0);
    let doc = doc.insert_table(path.clone(), 2, 2);
    let style = |d: &DocumentTree| {
        let t = d.table_at_path(&path).unwrap();
        t.props.table_style_id.clone().unwrap()
    };
    assert_eq!(style(&doc), "a3");
    assert_eq!(doc.table_styles.len(), 2);
    assert_eq!(
        doc.builtin_table_style_of("a3").as_deref(),
        Some(TABLE_GRID)
    );
    assert!(
        doc.try_apply_table_style(&path, Some(TABLE_GRID)).is_none(),
        "it has it"
    );
    /* A style the document lacks stands on its own Normal Table. */
    let id = "GridTable4-Accent1";
    let styled = doc.try_apply_table_style(&path, Some(id)).unwrap();
    assert_eq!(style(&styled), id);
    assert_eq!(styled.table_styles.len(), 3);
    assert_eq!(styled.table_styles[id].based_on.as_deref(), Some("a1"));
    let back = styled.try_apply_table_style(&path, Some(TABLE_GRID));
    assert_eq!(style(&back.unwrap()), "a3");
}

/// A table may name a built-in its file never defined: choosing that style
/// defines it, once.
#[test]
fn choosing_an_undefined_style_the_table_names_defines_it() {
    let (mut doc, path) = doc_with_table();
    doc.table_styles.clear();
    let styled = doc.try_apply_table_style(&path, Some(TABLE_GRID)).unwrap();
    let named = &styled.table_at_path(&path).unwrap().props.table_style_id;
    assert_eq!(styled.table_style_for(TABLE_GRID), named.as_deref());
    assert!(
        styled
            .table_format(styled.table_at_path(&path).unwrap())
            .cell(0, 0)
            .unwrap()
            .borders
            .top
            .is_some()
    );
    let again = styled.try_apply_table_style(&path, Some(TABLE_GRID));
    assert!(again.is_none());
}
