//! Issues #275 / #448 — the form fields of Word before content controls:
//! drawn on the page and in a PDF, one object for the caret, and in a
//! protected form ticked, chosen, typed into and walked through with Tab.

use super::*;
use format_docx::test_fixtures::{FORM_FIELD_TEXTS, form_fields_docx};

const AGREE: usize = 1;
const BIG: usize = 2;
const REGION: usize = 3;
const CITY: usize = 4;
const OFF: usize = 5;

/// Behind "Agree: " / "Region: ".
const BOX_AT: usize = 7;
const LIST_AT: usize = 8;

fn step(e: &mut Engine, direction: MoveDirection) -> Event {
    apply(
        e,
        Command::MoveCaret {
            direction,
            extend: false,
        },
    )
}

/// The runs of the paragraph `i` as the page has them.
fn runs(e: &Engine, i: usize) -> Vec<layout::VisualRun> {
    let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
    let para = pages
        .iter()
        .flat_map(|p| &p.blocks)
        .filter_map(|b| b.as_paragraph())
        .nth(i)
        .expect("a paragraph");
    para.lines
        .iter()
        .flat_map(|l| l.runs.iter().cloned())
        .collect()
}

#[test]
fn an_old_form_field_is_drawn_and_is_one_object() {
    let mut e = open_docx(form_fields_docx(""));
    for (i, want) in FORM_FIELD_TEXTS.iter().enumerate() {
        assert_eq!(text(&e, i), *want, "{i}");
    }
    /* A thin square of 0.8 of the text's size, or of the field's own. */
    let drawn = |e: &Engine, i: usize| {
        runs(e, i)
            .iter()
            .find_map(|r| r.check_box_at(0.0, 0.0))
            .expect("a box")
    };
    let agree = drawn(&e, AGREE);
    assert_eq!(agree.mark, layout::CheckMark::Empty);
    assert!((agree.side - 0.8 * 12.0).abs() < 0.01, "{agree:?}");
    let big = drawn(&e, BIG);
    assert_eq!(big.mark, layout::CheckMark::Cross);
    assert!((big.side - 0.8 * 20.0).abs() < 0.01, "{big:?}");
    /* A list shows its entry. */
    assert_eq!(
        runs(&e, REGION)
            .iter()
            .filter(|r| r.source_range == (LIST_AT as u32..LIST_AT as u32 + 3))
            .map(|r| r.glyphs.len())
            .sum::<usize>(),
        "North".len()
    );

    /* The caret steps over it and it carries no value here (Word fills the
    old fields in a protected form only). */
    assert!(outside(&place(&mut e, AGREE, BOX_AT)));
    assert!(outside(&step(&mut e, MoveDirection::Right)));
    assert_eq!(selected(&e), (BOX_AT as u32 + 3, BOX_AT as u32 + 3));
    assert_eq!(
        refusal(&set(
            &mut e,
            AGREE,
            BOX_AT,
            ControlValue::Check { checked: None }
        )),
        Some(ErrorKind::NoSuchTarget)
    );
    /* Backspace takes it whole, Undo brings it back as it was. */
    let before = saved(&mut e);
    delete(&mut e, false);
    assert_eq!(text(&e, AGREE), "Agree:  yes");
    apply(&mut e, Command::Undo);
    assert_eq!(text(&e, AGREE), FORM_FIELD_TEXTS[AGREE]);
    assert_eq!(saved(&mut e), before);
}

#[test]
fn an_old_form_field_is_in_the_pdf() {
    let e = open_docx(form_fields_docx(""));
    for profile in [format_pdf::PdfProfile::Plain, format_pdf::PdfProfile::Ua1] {
        let Event::PdfExported { bytes, .. } = e.do_export_pdf(profile) else {
            panic!("the export");
        };
        let text = format_pdf::test_support::extracted_text(&bytes).concat();
        assert!(text.contains("Region: North side"), "{profile:?}: {text:?}");
        /* The boxes are lines: four each, two more for the cross of the
        ticked one, in the colour of the text. */
        let lines = format_pdf::test_support::content_streams(&bytes)
            .iter()
            .map(|c| {
                c.split(|b| *b == b'\n')
                    .filter(|l| l.ends_with(b" l"))
                    .count()
            })
            .sum::<usize>();
        assert_eq!(lines, 3 * 4 + 2, "{profile:?}");
    }
}

#[test]
fn a_protected_form_ticks_and_chooses() {
    let mut e = open_docx(form_fields_docx(FORMS));
    let source = saved(&mut e);
    /* The arrow stops on the box; Space ticks it. */
    place(&mut e, AGREE, BOX_AT);
    let c = control(&step(&mut e, MoveDirection::Right));
    assert_eq!(c.kind, Kind::CheckBox { checked: false });
    assert_eq!(
        (c.title.as_str(), c.appearance),
        ("Agree", ControlAppearance::Hidden)
    );
    assert_eq!(
        control(&type_text(&mut e, " ")).kind,
        Kind::CheckBox { checked: true }
    );
    let ticked = source.replacen(
        "<w:default w:val=\"0\"/>",
        "<w:default w:val=\"0\"/><w:checked/>",
        1,
    );
    assert_eq!(saved(&mut e), ticked);
    /* The same again changes nothing; clearing says so. */
    let steps = e.undo.depth();
    set(
        &mut e,
        AGREE,
        BOX_AT,
        ControlValue::Check {
            checked: Some(true),
        },
    );
    assert_eq!(e.undo.depth(), steps);
    apply(&mut e, Command::Undo);
    assert_eq!(saved(&mut e), source);

    /* The list. */
    let chosen = set(&mut e, REGION, LIST_AT, ControlValue::Item { index: 2 });
    let Kind::DropDownList { items, selected } = control(&chosen).kind else {
        panic!("{chosen:?}");
    };
    assert_eq!((items.len(), selected), (3, Some(2)));
    assert!(saved(&mut e).contains("<w:ddList><w:result w:val=\"2\"/>"));
    assert_eq!(
        refusal(&set(
            &mut e,
            REGION,
            LIST_AT,
            ControlValue::Item { index: 3 }
        )),
        Some(ErrorKind::InvalidArgument)
    );

    /* Typing over a field, or deleting one, is no filling in. */
    for i in [AGREE, REGION] {
        let at = [0, BOX_AT, 0, LIST_AT][i];
        select(&mut e, i, at, at + 3);
        assert_eq!(refusal(&type_text(&mut e, "x")), Some(ErrorKind::Protected));
        assert_eq!(refusal(&delete(&mut e, true)), Some(ErrorKind::Protected));
    }
    /* A field that takes no value says so. */
    assert_eq!(
        refusal(&set(
            &mut e,
            OFF,
            "Off: ".len(),
            ControlValue::Check { checked: None }
        )),
        Some(ErrorKind::ControlContentLocked)
    );
}

#[test]
fn tab_walks_the_fields_of_a_protected_form() {
    let mut e = open_docx(form_fields_docx(FORMS));
    let city = "City: ".len() as u32;
    let stops = [
        (AGREE, BOX_AT as u32, BOX_AT as u32 + 3),
        (BIG, 5, 8),
        (REGION, LIST_AT as u32, LIST_AT as u32 + 3),
        (CITY, city, city + 15),
    ];
    place(&mut e, 0, 3);
    let here = |e: &Engine| {
        let (s, t) = selected(e);
        let top = match e.selection.as_ref().unwrap().caret.path.steps[0] {
            BridgePathStep::Block { idx } => idx as usize,
            BridgePathStep::Cell { .. } => unreachable!(),
        };
        (top, s, t)
    };
    for want in stops.iter().chain([&stops[0]]) {
        apply(&mut e, Command::TabKey { shift: false });
        assert_eq!(here(&e), *want);
    }
    for want in [&stops[3], &stops[2]] {
        apply(&mut e, Command::TabKey { shift: true });
        assert_eq!(here(&e), *want);
    }

    /* Typing over the selected result fills the text field, up to its
    `<w:maxLength>`. */
    apply(&mut e, Command::TabKey { shift: false });
    for c in "Dammam".chars() {
        type_text(&mut e, &c.to_string());
    }
    assert_eq!(text(&e, CITY), "City: Dammam end");
    assert_eq!(
        refusal(&type_text(&mut e, " City")),
        Some(ErrorKind::FormFieldFull)
    );
    assert_eq!(text(&e, CITY), "City: Dammam end");
    /* Outside a protected form Tab is a tab. */
    let mut e = open_docx(form_fields_docx(""));
    place(&mut e, 0, 3);
    apply(&mut e, Command::TabKey { shift: false });
    assert_eq!(text(&e, 0), "Old\t form fields.");
}
