//! Page setup on the model: uneven columns set by a command and kept in
//! step with the text area (issue #705), the binding gutter and mirrored
//! margins (issue #610), the "nothing changed" answers (issue #812) and one
//! visit to Page Setup as one change (issue #874).

use crate::*;

fn letter_doc() -> DocumentTree {
    let mut doc = DocumentTree::from_text("hello world");
    doc.body_section.geometry = PageGeometry::letter();
    doc
}

fn at(block: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), 0)
}

fn col(width_pt: f32, space_pt: f32) -> ColumnDef {
    ColumnDef { width_pt, space_pt }
}

/// Word's "Left" preset on a Letter page with 1-inch margins:
/// 1.83" + 0.5" + 4.17" (2640 + 720 + 6000 twips).
fn left_preset() -> Vec<ColumnDef> {
    vec![col(132.0, 36.0), col(300.0, 0.0)]
}

fn sum(cols: &[ColumnDef]) -> f32 {
    cols.iter().map(|c| c.width_pt + c.space_pt).sum()
}

// ---- ColumnSpec ------------------------------------------------------------

#[test]
fn an_uneven_list_is_two_or_more_columns_and_its_last_space_means_nothing() {
    let spec = ColumnSpec::uneven(vec![col(132.0, 36.0), col(300.0, 99.0)], 36.0);
    assert!(spec.has_explicit_widths());
    assert_eq!((spec.count, spec.column_count()), (2, 2));
    assert_eq!(spec.cols[1].space_pt, 0.0);
    for short in [vec![], vec![col(468.0, 0.0)]] {
        let one = ColumnSpec::uneven(short, 36.0);
        assert!(!one.has_explicit_widths() && !one.is_multi(), "{one:?}");
    }
    let long = ColumnSpec::uneven(vec![col(10.0, 0.0); 60], 0.0);
    assert_eq!(long.column_count(), MAX_COLUMNS);
}

/// Issue #729 — every constructor and THE resolution hold Word's limit.
#[test]
fn the_column_count_is_one_to_forty_five_everywhere() {
    for (count, want) in [(0u8, 1usize), (1, 1), (45, 45), (46, 45), (255, 45)] {
        assert_eq!(
            ColumnSpec::equal(count, 0.0).column_count(),
            want,
            "{count}"
        );
        assert_eq!(ColumnSpec::from_twips(count, 0).column_count(), want);
        assert_eq!(ColumnLayout::equal(count, 0.0, 468.0, false).count(), want);
        let hostile = ColumnSpec {
            count,
            gutter_pt: 0.0,
            ..ColumnSpec::single()
        };
        let laid_out = ColumnLayout::resolve(&hostile, 468.0, 1.0, false);
        assert_eq!(laid_out.count(), want);
        assert!(laid_out.column(0).width > 0.0, "no zero-width columns");
    }
    assert_eq!(clamp_column_count(u64::MAX), 45);
    assert!(column_count_in_bound(45) && !column_count_in_bound(46) && !column_count_in_bound(0));
}

/// A section without a `<w:cols>` has Word's half inch for the columns it
/// may get (issue #705); any other space, a line or a second column is
/// something to write.
#[test]
fn a_section_that_says_nothing_has_one_column_and_the_default_space() {
    let plain = ColumnSpec::single();
    assert_eq!(plain, ColumnSpec::from_twips(1, 720));
    assert!(plain.is_implicit());
    let mut line = plain.clone();
    line.separator = true;
    for said in [
        ColumnSpec::from_twips(1, 708),
        ColumnSpec::from_twips(2, 720),
        line,
    ] {
        assert!(!said.is_implicit(), "{said:?}");
    }
}

/// Widths that already fill the text area only snap to whole twips; the
/// last column takes the rounding, so the saved list adds up exactly.
#[test]
fn a_list_that_fills_the_text_area_only_snaps_to_twips() {
    let mut letter = ColumnSpec::uneven(left_preset(), 36.0);
    letter.fit_to(468.0);
    assert_eq!(letter.cols, left_preset(), "Word's own numbers are kept");

    /* A4 (451.3 pt = 9026 twips): a third of a twip does not exist. */
    let third = (451.3_f32 - 72.0) / 3.0;
    let mut a4 = ColumnSpec::uneven(vec![col(third, 36.0), col(451.3 - 36.0 - third, 0.0)], 36.0);
    a4.fit_to(451.3);
    let twips: Vec<f32> = a4.cols.iter().map(|c| c.width_pt * 20.0).collect();
    assert_eq!(twips, vec![2529.0, 5777.0]);
    assert_eq!((sum(&a4.cols) * 20.0).round(), 9026.0);
    let once = a4.clone();
    a4.fit_to(451.3);
    assert_eq!(a4, once, "idempotent, bit for bit");
}

#[test]
fn a_list_of_another_total_is_rescaled_in_proportion() {
    let mut spec = ColumnSpec::uneven(left_preset(), 36.0);
    spec.separator = true;
    /* 1-inch margins become half-inch ones: 468 -> 540 pt. */
    spec.fit_to(540.0);
    assert_eq!((sum(&spec.cols) * 20.0).round(), 10_800.0);
    let k = 540.0 / 468.0;
    for (now, was) in spec.cols.iter().zip(left_preset()) {
        assert!((now.width_pt - was.width_pt * k).abs() <= 0.05, "{now:?}");
        assert!((now.space_pt - was.space_pt * k).abs() <= 0.05, "{now:?}");
    }
    assert!(spec.separator && !spec.equal_width);
    /* Nothing usable, or nothing explicit, is left alone. */
    let mut zero = ColumnSpec::uneven(vec![col(0.0, 0.0), col(0.0, 0.0)], 36.0);
    let before = zero.clone();
    zero.fit_to(468.0);
    assert_eq!(zero, before);
    let mut equal = ColumnSpec::equal(3, 36.0);
    equal.fit_to(100.0);
    assert_eq!(equal, ColumnSpec::equal(3, 36.0));
}

/// The widths and spaces the dialog lists, in reading order, whatever the
/// section's direction.
#[test]
fn a_resolved_layout_lists_its_widths_and_spaces_in_reading_order() {
    let spec = ColumnSpec::uneven(
        vec![col(100.0, 20.0), col(200.0, 30.0), col(118.0, 0.0)],
        36.0,
    );
    for rtl in [false, true] {
        let defs = ColumnLayout::resolve(&spec, 468.0, 1.0, rtl).defs();
        for (d, c) in defs.iter().zip(&spec.cols) {
            assert!((d.width_pt - c.width_pt).abs() < 1e-3, "{rtl}: {defs:?}");
            assert!((d.space_pt - c.space_pt).abs() < 1e-3, "{rtl}: {defs:?}");
        }
    }
    let one = ColumnLayout::resolve(&ColumnSpec::single(), 468.0, 1.0, false).defs();
    assert_eq!(one, vec![col(468.0, 0.0)]);
}

#[test]
fn columns_that_lay_out_alike_are_the_same_columns() {
    let left = ColumnSpec::uneven(left_preset(), 36.0);
    let near = ColumnSpec::uneven(vec![col(132.01, 36.0), col(299.99, 0.0)], 36.0);
    assert!(left.lays_out_like(&near, 468.0), "under half a twip");
    /* The same proportions of another total lay out alike too (what a
    dialog reads back from a file whose widths do not add up). */
    let half = ColumnSpec::uneven(vec![col(66.0, 18.0), col(150.0, 0.0)], 36.0);
    assert!(left.lays_out_like(&half, 468.0));
    let moved = ColumnSpec::uneven(vec![col(133.0, 36.0), col(299.0, 0.0)], 36.0);
    assert!(!left.lays_out_like(&moved, 468.0));
    let mut line = left.clone();
    line.separator = true;
    assert!(!left.lays_out_like(&line, 468.0), "the line between counts");
    /* Equal widths kept as a list are not "Equal column width". */
    let equal = ColumnSpec::equal(2, 36.0);
    let listed = ColumnSpec::uneven(vec![col(216.0, 36.0), col(216.0, 0.0)], 36.0);
    assert!(!equal.lays_out_like(&listed, 468.0));
    /* One column is one column: its gutter and line mean nothing. */
    let mut one = ColumnSpec::equal(1, 36.0);
    one.separator = true;
    assert!(one.lays_out_like(&ColumnSpec::single(), 468.0));
}

// ---- section commands --------------------------------------------------------

#[test]
fn uneven_columns_are_stored_filling_the_text_area() {
    let doc = letter_doc();
    let set = |cols: Vec<ColumnDef>, sep| {
        doc.try_set_section_columns_at(at(0), ColumnSpec::uneven(cols, 36.0), sep)
    };
    let left = set(left_preset(), Some(true)).expect("an edit");
    let c = &left.body_section.columns;
    assert_eq!(c.cols, left_preset());
    assert!(c.separator && !c.equal_width && c.count == 2);
    /* Half the measures: stored rescaled to the 468 pt text area. */
    let half = set(vec![col(66.0, 18.0), col(150.0, 0.0)], None).expect("an edit");
    assert_eq!(half.body_section.columns.cols, left_preset());
    /* The line between stays unless the command names it. */
    let again = left
        .try_set_section_columns_at(at(0), ColumnSpec::equal(3, 36.0), None)
        .expect("an edit");
    assert!(again.body_section.columns.separator);
    let off = again
        .try_set_section_columns_at(at(0), ColumnSpec::equal(3, 36.0), Some(false))
        .expect("an edit");
    assert!(!off.body_section.columns.separator);
}

/// Issue #812 — a page-setup mutation that leaves the section as it is
/// answers `None`, for the trailing section and for one a paragraph closes
/// (which stays clean).
#[test]
fn a_section_mutation_that_changes_nothing_answers_none() {
    let mut inner = letter_doc();
    let mut props = SectionProps {
        geometry: PageGeometry::letter(),
        title_pg: true,
        bidi: true,
        ..SectionProps::default()
    };
    props.columns = ColumnSpec::uneven(left_preset(), 36.0);
    inner.blocks[0].as_paragraph_mut().expect("p").section_end = Some(Box::new(props));
    inner.blocks.push_back(Block::Paragraph(Paragraph {
        text: "after".into(),
        ..Paragraph::default()
    }));

    let g = PageGeometry::letter();
    let same = |d: &DocumentTree, block: u32, title: bool, rtl: bool, cols: ColumnSpec| {
        let p = || at(block);
        [
            d.try_set_section_margins_at(p(), 72.0, 72.0, 72.0, 72.0),
            d.try_set_section_orientation_at(p(), g.width > g.height),
            d.try_set_section_title_pg_at(p(), title),
            d.try_set_section_direction_at(p(), rtl),
            d.try_set_section_columns_at(p(), cols, None),
            d.try_set_section_hf_ref_at(p(), true, HeaderFooterRole::Default, None),
        ]
        .iter()
        .all(Option::is_none)
    };
    assert!(same(
        &inner,
        0,
        true,
        true,
        ColumnSpec::uneven(left_preset(), 36.0)
    ));
    assert!(same(&inner, 1, false, false, ColumnSpec::equal(1, 36.0)));
    assert!(inner.try_with_even_odd_headers(false).is_none());

    /* And a real change lands in the section's own home only. */
    let rtl = inner
        .try_set_section_direction_at(at(1), true)
        .expect("edit");
    assert!(rtl.body_section.bidi);
    assert!(!rtl.blocks[0].as_paragraph().expect("p").dirty);
    let ltr = inner
        .try_set_section_direction_at(at(0), false)
        .expect("edit");
    let marker = ltr.blocks[0].as_paragraph().expect("p");
    assert!(marker.dirty && !marker.section_end.as_ref().expect("section").bidi);
    assert!(!ltr.body_section.bidi);
}

/// Issue #705 — the explicit widths follow the text area: proportions kept,
/// the stored list adds up to it again.
#[test]
fn margins_and_orientation_keep_the_columns_proportions() {
    let doc = letter_doc()
        .try_set_section_columns_at(at(0), ColumnSpec::uneven(left_preset(), 36.0), None)
        .expect("an edit");
    let narrow = doc.set_section_margins_at(at(0), 36.0, 36.0, 36.0, 36.0);
    let c = &narrow.body_section.columns.cols;
    assert_eq!((sum(c) * 20.0).round(), 10_800.0, "{c:?}");
    assert!((c[0].width_pt - 152.3).abs() < 0.06, "{c:?}");
    /* The layout is the one the unscaled list would have had. */
    let stale = ColumnLayout::resolve(&doc.body_section.columns, 540.0, 1.0, false);
    let now = narrow.effective_sections()[0].column_layout_pt();
    for (a, b) in stale.bands().iter().zip(now.bands()) {
        assert!((a.x - b.x).abs() < 0.06 && (a.width - b.width).abs() < 0.06);
    }
    let wide = doc.set_section_orientation_at(at(0), true);
    assert_eq!(
        (sum(&wide.body_section.columns.cols) * 20.0).round(),
        12_960.0
    );
    /* Top and bottom margins do not move the text width: not a digit moves. */
    let tall = doc.set_section_margins_at(at(0), 20.0, 72.0, 20.0, 72.0);
    assert_eq!(tall.body_section.columns, doc.body_section.columns);
}

// ---- the binding gutter --------------------------------------------------------

fn with_gutter(gutter: f32, rtl_gutter: bool) -> DocumentTree {
    let mut doc = letter_doc();
    doc.body_section.geometry.gutter = gutter;
    doc.body_section.geometry.rtl_gutter = rtl_gutter;
    doc
}

#[test]
fn the_gutter_widens_the_margin_on_the_binding_side() {
    let margins = |d: &DocumentTree| {
        let g = d.effective_sections()[0].page_geometry();
        assert_eq!(g.gutter, 0.0, "spent");
        (g.margin_top, g.margin_right, g.margin_bottom, g.margin_left)
    };
    assert_eq!(
        margins(&with_gutter(36.0, false)),
        (72.0, 72.0, 72.0, 108.0)
    );
    assert_eq!(margins(&with_gutter(36.0, true)), (72.0, 108.0, 72.0, 72.0));
    let mut top = with_gutter(36.0, true);
    top.settings.gutter_at_top = true;
    assert_eq!(margins(&top), (108.0, 72.0, 72.0, 72.0));
    /* A mirrored document is bound on its inside edge: `gutterAtTop` says
    nothing (`Margins::for_page` turns the even pages around). */
    top.settings.mirror_margins = true;
    assert_eq!(margins(&top), (72.0, 108.0, 72.0, 72.0));
    /* No gutter: the geometry comes back bit for bit. */
    let plain = letter_doc();
    assert_eq!(
        plain.effective_sections()[0].page_geometry(),
        plain.body_section.geometry
    );
}

/// Every consumer of "the text width" of a section sees the gutter: the
/// columns, a picture fitted to the column, the TOC's right tab.
#[test]
fn a_gutter_narrows_the_text_area_of_its_section() {
    let doc = with_gutter(36.0, false);
    assert_eq!(doc.effective_sections()[0].column_width_pt(), 432.0);
    assert_eq!(doc.section_for_block(0).column_width_pt(), 432.0);
    assert_eq!(doc.text_width_of(doc.body_section.geometry), 432.0);
    let area = doc.text_area_at(&BlockPath::top(0));
    assert_eq!(area.width_emu, Some(432 * 12_700));
    assert_eq!(area.page_height_emu, Some(648 * 12_700));
    let mut top = with_gutter(36.0, false);
    top.settings.gutter_at_top = true;
    let area = top.text_area_at(&BlockPath::top(0));
    assert_eq!(area.width_emu, Some(468 * 12_700));
    assert_eq!(area.page_height_emu, Some(612 * 12_700));
    /* Columns set on a section with a gutter fill what is left. */
    let cols = doc
        .try_set_section_columns_at(at(0), ColumnSpec::uneven(left_preset(), 36.0), None)
        .expect("an edit");
    assert_eq!(
        (sum(&cols.body_section.columns.cols) * 20.0).round(),
        8640.0
    );
}

/// A gutter never swallows the page: it takes what leaves 0.1 in of text.
#[test]
fn a_gutter_leaves_a_text_area() {
    for (rtl, top) in [(false, false), (true, false), (false, true)] {
        let mut doc = with_gutter(1584.0, rtl);
        doc.settings.gutter_at_top = top;
        let g = doc.effective_sections()[0].page_geometry();
        assert!(g.content_width() >= MIN_TEXT_AREA_PT - 1e-3, "{g:?}");
        assert!(g.content_height() >= MIN_TEXT_AREA_PT - 1e-3, "{g:?}");
    }
    /* A NaN (a hostile snapshot before its repair) is no gutter. */
    let g = with_gutter(f32::NAN, false).effective_sections()[0].page_geometry();
    assert_eq!(g.content_width(), 468.0);
}

/// The derived flag never reaches storage, and an unset gutter never
/// reaches a snapshot's bytes.
#[test]
fn a_gutter_is_the_sections_own_and_absent_when_unset() {
    let mut doc = with_gutter(36.0, true);
    doc.settings.gutter_at_top = true;
    let section = doc.section_for_block(0);
    assert!(section.gutter_at_top);
    assert_eq!(SectionProps::from(&section), doc.body_section);
    let names =
        |bytes: Vec<u8>, name: &str| bytes.windows(name.len()).any(|w| w == name.as_bytes());
    let section = |d: &DocumentTree| rmp_serde::to_vec_named(&d.body_section).expect("encode");
    let settings = |d: &DocumentTree| rmp_serde::to_vec_named(&d.settings).expect("encode");
    let plain = letter_doc();
    assert!(!names(section(&plain), "rtl_gutter"));
    assert!(!names(settings(&plain), "gutter_at_top"));
    assert!(names(section(&doc), "rtl_gutter") && names(settings(&doc), "gutter_at_top"));
}

// ---- one visit, one change (issue #874), mirrored margins (issue #610) ---------

const MARGINS: PageMargins = PageMargins::all(36.0, 54.0, 36.0, 90.0);

/// Every part at once is the document the single setters make one by one,
/// except that the explicit columns are fitted to the outcome once.
#[test]
fn a_page_setup_makes_every_part_it_names() {
    let doc = letter_doc()
        .try_set_section_columns_at(at(0), ColumnSpec::uneven(left_preset(), 36.0), None)
        .expect("an edit");
    let next = doc
        .try_set_page_setup_at(
            at(0),
            &PageSetupChange {
                landscape: Some(true),
                rtl: Some(true),
                margins: MARGINS,
                mirror_margins: Some(true),
                paper: None,
                v_align: None,
            },
        )
        .expect("it fits")
        .expect("a change");
    let section = &next.body_section;
    let g = section.geometry;
    assert_eq!((g.width, g.height), (792.0, 612.0));
    assert_eq!(
        (g.margin_top, g.margin_right, g.margin_bottom, g.margin_left),
        (36.0, 54.0, 36.0, 90.0)
    );
    assert!(section.bidi && next.settings.mirror_margins && next.settings_dirty);
    /* 792 - 90 - 54 = 648 pt: the list fills it, its proportions kept. */
    let cols = &section.columns.cols;
    assert_eq!((sum(cols) * 20.0).round(), 12_960.0, "{cols:?}");
    assert!((cols[0].width_pt - 132.0 * 648.0 / 468.0).abs() <= 0.05);
    /* Nothing else moved. */
    let mut undone = next.clone();
    undone.body_section = doc.body_section.clone();
    undone.settings = doc.settings.clone();
    undone.settings_dirty = doc.settings_dirty;
    assert_eq!(
        crate::snapshot::encode(&undone).expect("encode"),
        crate::snapshot::encode(&doc).expect("encode")
    );
}

/// A part that is left out, or says what is there, changes nothing; all of
/// them together are no change at all.
#[test]
fn a_page_setup_of_what_is_there_is_no_change() {
    let doc = letter_doc();
    let same = PageSetupChange {
        landscape: Some(false),
        rtl: Some(false),
        margins: PageMargins::all(72.0, 72.0, 72.0, 72.0),
        mirror_margins: Some(false),
        paper: Some(PaperSize {
            width: 792.0,
            height: 612.0,
        }),
        v_align: None,
    };
    for change in [PageSetupChange::default(), same] {
        assert_eq!(
            doc.try_set_page_setup_at(at(0), &change)
                .map(|d| d.is_none()),
            Ok(true)
        );
    }
    /* One part of four: the others stay clean. */
    let mirrored = doc
        .try_set_page_setup_at(
            at(0),
            &PageSetupChange {
                mirror_margins: Some(true),
                ..same
            },
        )
        .expect("it fits")
        .expect("a change");
    assert_eq!(mirrored.body_section, doc.body_section);
    assert!(mirrored.settings.mirror_margins && mirrored.settings_dirty);
    assert!(mirrored.try_with_mirror_margins(true).is_none());
    let turned = doc
        .try_set_page_setup_at(
            at(0),
            &PageSetupChange {
                landscape: Some(true),
                ..same
            },
        )
        .expect("it fits")
        .expect("a change");
    assert_eq!(turned.settings, doc.settings);
    assert!(!turned.settings_dirty);
}

/// The section is the caret's; the mirror setting is the document's.
#[test]
fn a_page_setup_is_of_one_section_and_its_mirror_of_the_document() {
    let mut doc = letter_doc();
    doc.blocks[0].as_paragraph_mut().expect("p").section_end = Some(Box::new(SectionProps {
        geometry: PageGeometry::letter(),
        ..SectionProps::default()
    }));
    doc.blocks.push_back(Block::Paragraph(Paragraph {
        text: "after".into(),
        ..Paragraph::default()
    }));
    let change = PageSetupChange {
        margins: MARGINS,
        mirror_margins: Some(true),
        ..PageSetupChange::default()
    };
    let inner = |d: &DocumentTree| {
        let marker = d.blocks[0].as_paragraph().expect("p");
        marker.section_end.as_deref().expect("section").clone()
    };
    let first = doc
        .try_set_page_setup_at(at(0), &change)
        .expect("it fits")
        .expect("a change");
    assert_eq!(inner(&first).geometry.margin_left, 90.0);
    assert_eq!(first.body_section, doc.body_section);
    let second = first
        .try_set_page_setup_at(at(1), &change)
        .expect("it fits")
        .expect("a change");
    assert_eq!(second.body_section.geometry.margin_left, 90.0);
    assert_eq!(inner(&second), inner(&first));
}

/// Refused as a whole when no text is left on the page AS IT WILL LIE; the
/// same margins pass on the page they are for.
#[test]
fn a_page_setup_is_measured_on_the_page_it_makes() {
    let wide = PageMargins::all(72.0, 303.0, 72.0, 303.0);
    let change = |landscape: Option<bool>, mirror: Option<bool>| PageSetupChange {
        landscape,
        margins: wide,
        mirror_margins: mirror,
        ..PageSetupChange::default()
    };
    let doc = letter_doc();
    let refused = doc
        .try_set_page_setup_at(at(0), &change(None, Some(true)))
        .expect_err("6 pt of text on a portrait page");
    assert_eq!(refused.axis, TextAreaAxis::Horizontal);
    assert_eq!(
        refused.to_string(),
        "left_pt + right_pt swallows the page - the margins must leave at least 7.2 pt (0.1 in) \
         of text area on a 612 x 792 pt page"
    );
    let landscape = doc
        .try_set_page_setup_at(at(0), &change(Some(true), None))
        .expect("it fits")
        .expect("a change");
    /* Turned back, its margins turn with it (#974): the text keeps its room.
    On smaller paper they do not fit, and the page stays. */
    let back = PageSetupChange {
        landscape: Some(false),
        ..PageSetupChange::default()
    };
    assert!(landscape.try_set_page_setup_at(at(0), &back).is_ok());
    let small = PageSetupChange {
        paper: Some(PaperSize {
            width: 419.55,
            height: 595.3,
        }),
        ..PageSetupChange::default()
    };
    let refused = landscape
        .try_set_page_setup_at(at(0), &small)
        .expect_err("606 pt of margins on a 595.3 pt side");
    assert_eq!(
        (refused.page.width, refused.page.height),
        (595.3, 419.55),
        "the page lies as it lay"
    );

    /* A top gutter goes to the side with mirrored margins, and there it
    leaves too little: 612 - 288 - 288 - 36 = 0. */
    let mut bound = with_gutter(36.0, false);
    bound.settings.gutter_at_top = true;
    let tight = |mirror| PageSetupChange {
        margins: PageMargins::all(36.0, 288.0, 36.0, 288.0),
        mirror_margins: mirror,
        ..PageSetupChange::default()
    };
    assert!(bound.try_set_page_setup_at(at(0), &tight(None)).is_ok());
    let refused = bound
        .try_set_page_setup_at(at(0), &tight(Some(true)))
        .expect_err("no room beside the gutter");
    assert!(refused.to_string().ends_with("with a 36 pt gutter"));
}

/// `<w:gutterAtTop/>` says nothing in a mirrored document, so the switch
/// moves the gutter to the side and the text of EVERY section gets narrower
/// by it: the explicit columns follow, and come back with it.
#[test]
fn a_mirrored_top_gutter_refits_the_columns_of_every_section() {
    let mut doc = with_gutter(36.0, false);
    doc.settings.gutter_at_top = true;
    doc.body_section.columns = ColumnSpec::uneven(left_preset(), 36.0);
    doc.blocks[0].as_paragraph_mut().expect("p").section_end =
        Some(Box::new(doc.body_section.clone()));
    doc.blocks.push_back(Block::Paragraph(Paragraph {
        text: "after".into(),
        ..Paragraph::default()
    }));
    let twips = |d: &DocumentTree| {
        let inner = d.blocks[0].as_paragraph().expect("p");
        let inner = inner.section_end.as_deref().expect("section");
        [&inner.columns, &d.body_section.columns].map(|c| (sum(&c.cols) * 20.0).round())
    };
    assert_eq!(twips(&doc), [9360.0, 9360.0]);
    let on = doc.try_with_mirror_margins(true).expect("a change");
    assert_eq!(twips(&on), [8640.0, 8640.0]);
    assert!(on.blocks[0].as_paragraph().expect("p").dirty);
    let off = on.try_with_mirror_margins(false).expect("a change");
    assert_eq!(twips(&off), [9360.0, 9360.0]);
    /* A gutter that stays where it is moves no column and no paragraph. */
    doc.settings.gutter_at_top = false;
    doc.blocks[0].as_paragraph_mut().expect("p").dirty = false;
    let on = doc.try_with_mirror_margins(true).expect("a change");
    assert_eq!(on.body_section, doc.body_section);
    assert!(!on.blocks[0].as_paragraph().expect("p").dirty);
}

// ---- pictures and styles (issue #812) -----------------------------------------

#[test]
fn a_style_patched_with_what_it_says_is_no_change() {
    let mut doc = letter_doc();
    doc.styles.insert(
        "Quote".into(),
        ParagraphStyle {
            id: "Quote".into(),
            name: "Quote".into(),
            para: ParaProperties {
                alignment: Some(Alignment::Center),
                ..Default::default()
            },
            run: SpanStyle {
                italic: Some(true),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let patch = |align, italic| {
        doc.try_modify_style(
            "Quote",
            Some(ParaProperties {
                alignment: Some(align),
                ..Default::default()
            }),
            Some(SpanStyle {
                italic: Some(italic),
                ..Default::default()
            }),
            Some(None),
            Some("Quote".into()),
        )
    };
    assert!(patch(Alignment::Center, true).is_none());
    let changed = patch(Alignment::Center, false).expect("italic off is a change");
    assert!(changed.styles_dirty && changed.styles["Quote"].run.italic == Some(false));
    assert!(
        doc.try_modify_style("Nobody", None, None, None, None)
            .is_none()
    );
}

// ---- a turned page (issue #974), the paper --------------------------------------

fn margins_of(doc: &DocumentTree) -> (f32, f32, f32, f32) {
    let g = doc.body_section.geometry;
    (g.margin_top, g.margin_right, g.margin_bottom, g.margin_left)
}

/// Issue #974, measured in Word for the web: the margins turn with the page,
/// and back. The header, the footer and the gutter stay.
#[test]
fn the_margins_turn_with_the_page() {
    for (portrait, landscape) in [
        /* The issue's numbers, then the measured file's (twips / 20). */
        ((72.0, 90.0, 72.0, 90.0), (90.0, 72.0, 90.0, 72.0)),
        ((10.0, 20.0, 30.0, 40.0), (40.0, 10.0, 20.0, 30.0)),
        ((50.0, 55.0, 60.0, 65.0), (65.0, 50.0, 55.0, 60.0)),
    ] {
        let (top, right, bottom, left) = portrait;
        let mut doc = letter_doc().set_section_margins_at(at(0), top, right, bottom, left);
        let g = &mut doc.body_section.geometry;
        (g.header_offset, g.footer_offset, g.gutter) = (30.0, 25.0, 18.0);
        let turned = doc
            .try_set_section_orientation_at(at(0), true)
            .expect("a turn");
        assert_eq!(margins_of(&turned), landscape);
        let g = turned.body_section.geometry;
        assert_eq!((g.width, g.height), (792.0, 612.0));
        assert_eq!(
            (g.header_offset, g.footer_offset, g.gutter),
            (30.0, 25.0, 18.0)
        );
        assert!(turned.try_set_section_orientation_at(at(0), true).is_none());
        let back = turned.try_set_section_orientation_at(at(0), false);
        assert_eq!(
            back.expect("a turn").body_section.geometry,
            doc.body_section.geometry,
            "the way back is the exact inverse"
        );
    }
}

/// The margins a visit types are the ones of the page as it lies in the end;
/// a side it leaves alone turns.
#[test]
fn a_margin_typed_with_the_turn_wins() {
    let doc = letter_doc().set_section_margins_at(at(0), 10.0, 20.0, 30.0, 40.0);
    let turned = doc
        .try_set_page_setup_at(
            at(0),
            &PageSetupChange {
                landscape: Some(true),
                margins: PageMargins {
                    left: Some(99.0),
                    ..PageMargins::default()
                },
                ..PageSetupChange::default()
            },
        )
        .expect("it fits")
        .expect("a change");
    assert_eq!(margins_of(&turned), (40.0, 10.0, 20.0, 99.0));
}

/// Issue #872 — "Exactly" is about the header and the footer, so it stays
/// with the top and the bottom edge while the distances turn. Nothing is
/// below nothing: a margin of 0 is an ordinary one.
#[test]
fn an_exact_margin_stays_at_its_edge_when_the_page_turns() {
    let mut doc = letter_doc().set_section_margins_at(at(0), 0.0, 54.0, 36.0, 90.0);
    doc.body_section.geometry.margin_top = -72.0;
    let turned = doc.set_section_orientation_at(at(0), true);
    assert_eq!(margins_of(&turned), (-90.0, 72.0, 54.0, 36.0));
    assert_eq!(
        turned.set_section_orientation_at(at(0), false).body_section,
        doc.body_section
    );
    doc.body_section.geometry.margin_left = 0.0;
    let top = doc
        .set_section_orientation_at(at(0), true)
        .body_section
        .geometry
        .margin_top;
    assert_eq!(top.to_bits(), 0.0_f32.to_bits(), "no -0");
}

/// Explicit columns still add up to the text width of the turned page.
#[test]
fn a_turned_page_refits_its_columns() {
    let doc = letter_doc()
        .set_section_margins_at(at(0), 36.0, 72.0, 36.0, 72.0)
        .try_set_section_columns_at(at(0), ColumnSpec::uneven(left_preset(), 36.0), None)
        .expect("an edit");
    let turned = doc.set_section_orientation_at(at(0), true);
    /* 792 - 36 - 36 = 720 pt of text. */
    assert_eq!(
        (sum(&turned.body_section.columns.cols) * 20.0).round(),
        14_400.0
    );
}

/// New paper: the page keeps the way it lies and its margins; the size it
/// has already is no change, to the last bit; a square sheet lies neither
/// way, so there is nothing to turn.
#[test]
fn new_paper_keeps_the_way_the_page_lies() {
    let paper = |width, height| PageSetupChange {
        paper: Some(PaperSize { width, height }),
        ..PageSetupChange::default()
    };
    let set = |doc: &DocumentTree, change: &PageSetupChange| {
        doc.try_set_page_setup_at(at(0), change).expect("it fits")
    };
    let size = |doc: &DocumentTree| {
        (
            doc.body_section.geometry.width,
            doc.body_section.geometry.height,
        )
    };
    let doc = letter_doc().set_section_margins_at(at(0), 10.0, 20.0, 30.0, 40.0);
    let a4 = set(&doc, &paper(841.9, 595.3)).expect("A4");
    assert_eq!(
        (size(&a4), margins_of(&a4)),
        ((595.3, 841.9), margins_of(&doc))
    );
    let landscape = doc.set_section_orientation_at(at(0), true);
    let a4 = set(&landscape, &paper(595.3, 841.9)).expect("A4");
    assert_eq!(
        (size(&a4), margins_of(&a4)),
        ((841.9, 595.3), margins_of(&landscape))
    );
    assert!(set(&a4, &paper(595.32, 841.88)).is_none(), "the same paper");

    /* Paper and orientation together: the margins turn once. */
    let both = set(
        &doc,
        &PageSetupChange {
            landscape: Some(true),
            ..paper(595.3, 841.9)
        },
    )
    .expect("a change");
    assert_eq!(size(&both), (841.9, 595.3));
    assert_eq!(margins_of(&both), (40.0, 10.0, 20.0, 30.0));

    let square = set(&doc, &paper(500.0, 500.0)).expect("a square page");
    assert_eq!(size(&square), (500.0, 500.0));
    for landscape in [true, false] {
        assert!(
            square
                .try_set_section_orientation_at(at(0), landscape)
                .is_none()
        );
    }
}
