//! Issue #735 — `<w:tblHeader w:val="0"/>` / `<w:cantSplit w:val="false"/>`
//! are OFF. A `.docx` row the source marks "do not repeat" must lay out as
//! an ordinary row: the paginator repeats only the rows whose model says
//! header, and the saved bytes keep the source's spelling.

use super::*;

fn engine_over(docx: &[u8]) -> Engine {
    let mut e = assemble_engine(None, None);
    let latin = LoadedFont::parse(
        "test-latin".to_string(),
        include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec(),
    )
    .expect("parse LiberationSans");
    e.fonts.insert("test-latin".to_string(), Arc::new(latin));
    e.layout_cfg = Some(RenderConfig {
        font_id: "test-latin".to_string(),
        base_direction: ShapingDirection::Ltr,
        px_size: 16.0,
        line_height: 26.0,
        alignment: Alignment::Start,
        scale: 1.0,
        base_scale: 1.0,
        zoom: 1.0,
    });
    let evt = e.load_docx_bytes(docx, "LoadDocx", None);
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    e
}

/// A 120-row table (several pages) whose first row carries `tr_pr`.
fn long_table(tr_pr: &str) -> Vec<u8> {
    let mut body = format!(
        "<w:tbl><w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid>\
         <w:tr>{tr_pr}<w:tc><w:p><w:r><w:t>head</w:t></w:r></w:p></w:tc></w:tr>"
    );
    for i in 1..=120 {
        body.push_str(&format!(
            "<w:tr><w:tc><w:p><w:r><w:t>row {i}</w:t></w:r></w:p></w:tc></w:tr>"
        ));
    }
    body.push_str("</w:tbl><w:p/>");
    format_docx::test_fixtures::docx_with_body(&body)
}

/// Per page, the table fragment's rows as `(header flag, cant_split flag)`.
fn fragments(engine: &Engine) -> Vec<Vec<(bool, bool)>> {
    let (pages, _, _, info) = engine.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
        .iter()
        .flat_map(|p| &p.blocks)
        .filter_map(|b| match b {
            LayoutBlock::Table(t) => {
                Some(t.rows.iter().map(|r| (r.header, r.cant_split)).collect())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_header_row_off_is_not_repeated_on_later_pages() {
    for off in [" w:val=\"0\"", " w:val=\"false\"", " w:val=\"off\""] {
        let e = engine_over(&long_table(&format!(
            "<w:trPr><w:tblHeader{off}/></w:trPr>"
        )));
        let frags = fragments(&e);
        assert!(frags.len() >= 3, "120 rows span several pages");
        assert!(
            frags.iter().flatten().all(|&(header, _)| !header),
            "no row is a header (`{off}`): {frags:?}"
        );
        let heads: usize = frags.iter().map(Vec::len).sum();
        assert_eq!(heads, 121, "each row appears once, none cloned (`{off}`)");
    }
}

#[test]
fn a_header_row_on_still_repeats_on_every_page() {
    for on in ["", " w:val=\"1\"", " w:val=\"true\"", " w:val=\"on\""] {
        let e = engine_over(&long_table(&format!("<w:trPr><w:tblHeader{on}/></w:trPr>")));
        let frags = fragments(&e);
        assert!(frags.len() >= 3);
        assert!(
            frags.iter().all(|f| f[0].0),
            "every fragment opens with the header clone (`{on}`)"
        );
    }
}

#[test]
fn cant_split_off_is_a_splittable_row() {
    let off = engine_over(&long_table("<w:trPr><w:cantSplit w:val=\"0\"/></w:trPr>"));
    assert!(fragments(&off).iter().flatten().all(|&(_, c)| !c));
    let on = engine_over(&long_table("<w:trPr><w:cantSplit/></w:trPr>"));
    assert!(fragments(&on).iter().flatten().any(|&(_, c)| c));
}
