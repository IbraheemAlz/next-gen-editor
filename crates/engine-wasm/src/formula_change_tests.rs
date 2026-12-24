//! Issue #899 — a formula Word recorded as put in or deleted, on the page and
//! in the review commands; and one that is too wide for its column.

use super::formula_tests::open;
use super::story_tab_tests::apply;
use super::*;
use format_docx::test_fixtures::formulas as omml;
use render::scene::{DisplayCmd, build_document_scene};

/// "a ", a formula with a fraction in it, " b"; every part of the formula in
/// a `tag` when there is one.
fn page(tag: Option<&str>, content: impl Fn(&str) -> String) -> Engine {
    let run = |t: &str| match tag {
        Some(tag) => format!(
            "<{tag} w:id=\"7\" w:author=\"Mona\" w:date=\"2026-05-04T10:00:00Z\">{}</{tag}>",
            omml::run(t)
        ),
        None => omml::run(t),
    };
    let parts = run("x=") + &omml::fraction("bar", &run("a+b"), &run("c"));
    let text = |t: &str| format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>");
    let body = [text("a "), content(&parts), text(" b")].concat();
    open(&format!("<w:p>{body}</w:p>"))
}

/// The formula of the page, with the left edge and the baseline of its run.
fn set(pages: &[PageBox]) -> (Arc<layout::math::MathBox>, f32, f32) {
    let [LayoutBlock::Paragraph(p), ..] = pages[0].blocks.as_slice() else {
        panic!("a paragraph");
    };
    for line in &p.lines {
        let mut x = pages[0].margins.left + p.origin.x + line.origin.x;
        for run in &line.runs {
            if let Some(math) = &run.math {
                let y = pages[0].margins.top + p.origin.y + line.origin.y + line.baseline;
                return (math.clone(), x, y);
            }
            x += run.glyphs.iter().map(|g| g.x_advance).sum::<f32>();
        }
    }
    panic!("a formula");
}

/// The filled rectangles of the page in `rgba`: left, top, right, bottom.
fn fills(pages: &[PageBox], rgba: [u8; 4]) -> Vec<[f32; 4]> {
    let scene = build_document_scene(pages, 0.0);
    let rect = |c: &DisplayCmd| match c {
        DisplayCmd::FillRect { rect, paint } if paint.solid_rgba8() == Some(rgba) => {
            Some([rect.x0, rect.y0, rect.x1, rect.y1].map(|v| v as f32))
        }
        _ => None,
    };
    scene.cmds.iter().filter_map(rect).collect()
}

fn pages(e: &Engine) -> Vec<PageBox> {
    e.build_pages(1.0, false, None).expect("lays out").0
}

#[test]
fn a_tracked_formula_is_marked_as_a_tracked_text_is() {
    for (tag, color, strokes) in [
        ("w:ins", REVISION_INSERT_COLOR, 1),
        /* The line, what stands over the bar and what stands under it. */
        ("w:del", REVISION_DELETE_COLOR, 3),
    ] {
        for wrap in [omml::inline, |c: &str| omml::display("", c)] {
            let e = page(Some(tag), wrap);
            let pages = pages(&e);
            let (math, x, baseline) = set(&pages);
            assert!(math.runs.iter().all(|r| r.color == color), "{math:?}");
            /* The bar of the fraction, and the strokes. */
            let fills = fills(&pages, color);
            assert_eq!(fills.len(), 1 + strokes, "{tag}: {fills:?}");
            let ink = math.width - math.slack;
            for [left, top, right, bottom] in fills {
                assert!(left >= x - 1.0 && right - left <= ink + 2.0, "{tag}");
                assert!(top > baseline - math.ascent && bottom < baseline + math.descent + 4.0);
            }
        }
    }
    let plain = pages(&page(None, omml::inline));
    assert!(set(&plain).0.runs.iter().all(|r| r.color == [0, 0, 0, 255]));
}

/// The commands of the review pane see one change, and one step decides it.
#[test]
fn a_tracked_formula_is_accepted_or_rejected_whole() {
    let says = |e: &Engine| {
        e.undo
            .current()
            .nth_paragraph(0)
            .expect("a line")
            .text
            .clone()
    };
    for (tag, accept, stays) in [
        ("w:ins", true, true),
        ("w:ins", false, false),
        ("w:del", true, false),
        ("w:del", false, true),
    ] {
        let mut e = page(Some(tag), omml::inline);
        let whole = says(&e);
        let steps = e.undo.depth();
        let evt = apply(
            &mut e,
            match accept {
                true => Command::AcceptAllRevisions,
                false => Command::RejectAllRevisions,
            },
        );
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
        assert_eq!(e.undo.depth(), steps + 1);
        let p = e.undo.current().nth_paragraph(0).expect("a line").clone();
        assert!(p.revisions.is_empty());
        assert_eq!(p.text, if stays { "a \u{FFFC} b" } else { "a  b" });
        if stays {
            let engine::InlineKind::Math { formula } = &p.inline_objects[0].kind else {
                panic!("a formula");
            };
            assert_eq!(formula.linear_text(), "x=(a+b)/c");
        }
        apply(&mut e, Command::Undo);
        assert_eq!(says(&e), whole);
    }
}

/// Every line of the text column takes what goes into it, the next one the
/// rest; the caret goes from one to the other and out of the last.
#[test]
fn a_formula_too_wide_for_the_column_goes_over_lines() {
    let sum = format!("y={}", vec!["abc"; 60].join("+"));
    let below = "<w:p><w:r><w:t>below</w:t></w:r></w:p>";
    for wrap in [omml::inline, |c: &str| omml::display("", c)] {
        let mut e = open(&format!("<w:p>{}</w:p>{below}", wrap(&omml::run(&sum))));
        let laid = pages(&e);
        let (math, ..) = set(&laid);
        let column = laid[0].size.width - laid[0].margins.left - laid[0].margins.right;
        assert!(math.width <= column + 0.01, "{} in {column}", math.width);
        let lines = {
            let mut ys: Vec<f32> = math
                .runs
                .iter()
                .flat_map(|r| &r.glyphs)
                .map(|g| g.y)
                .collect();
            ys.sort_by(f32::total_cmp);
            ys.dedup();
            ys.len()
        };
        assert!((3..8).contains(&lines), "{lines}");

        let caret = |e: &mut Engine| match e.selection_changed() {
            Event::SelectionChanged { caret, .. } => caret,
            other => panic!("{other:?}"),
        };
        let press = |e: &mut Engine, direction: MoveDirection| {
            let extend = false;
            apply(e, Command::MoveCaret { direction, extend });
        };
        let at = bpos_top(0, 0);
        let range = BridgeLogicalRange {
            start: at.clone(),
            end: at.clone(),
        };
        apply(&mut e, Command::SetSelection { range, caret: at });
        press(&mut e, MoveDirection::Right);
        assert!(e.in_equation());
        let mut y = caret(&mut e).y;
        for _ in 1..lines {
            press(&mut e, MoveDirection::Down);
            assert!(e.in_equation() && caret(&mut e).y > y, "one line down");
            y = caret(&mut e).y;
        }
        press(&mut e, MoveDirection::Down);
        assert!(!e.in_equation(), "out of the last line");
        press(&mut e, MoveDirection::Up);
        assert!(
            e.in_equation() && caret(&mut e).y == y,
            "into the last line"
        );
        press(&mut e, MoveDirection::Up);
        assert!(e.in_equation() && caret(&mut e).y < y);
    }
}

/// Local probe (a look at the page): wide and tracked formulas into
/// `$FORMULA_PDF_OUT/changes.pdf`.
#[test]
#[ignore]
fn write_a_page_of_wide_and_tracked_formulas() {
    let Ok(out) = std::env::var("FORMULA_PDF_OUT") else {
        eprintln!("FORMULA_PDF_OUT unset — nothing written");
        return;
    };
    let text = |t: &str| format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>");
    let run = |tag: Option<&str>, t: &str| match tag {
        Some(tag) => format!(
            "<{tag} w:id=\"7\" w:author=\"Mona\" w:date=\"2026-05-04T10:00:00Z\">{}</{tag}>",
            omml::run(t)
        ),
        None => omml::run(t),
    };
    let quadratic = |tag: Option<&str>| {
        let under = run(tag, "b") + &omml::sup(&run(tag, "c"), &run(tag, "2")) + &run(tag, "-4ac");
        let over = run(tag, "-b±") + &omml::root("", &under);
        run(tag, "x=") + &omml::fraction("bar", &over, &run(tag, "2a"))
    };
    let long = |n: usize| {
        let term = |i: usize| omml::fraction("bar", &omml::run(&format!("a+{i}")), &omml::run("b"));
        let terms: Vec<String> = (0..n).map(term).collect();
        omml::run("y=") + &terms.join(&omml::run("+")) + &omml::run("=0")
    };
    let mut body = Vec::new();
    for tag in [None, Some("w:ins"), Some("w:del")] {
        let formula = quadratic(tag);
        body.push(text("in the text ") + &omml::inline(&formula) + &text(" and on."));
        body.push(omml::display("", &formula));
    }
    let underlined = "<w:r><w:rPr><w:u w:val=\"single\"/></w:rPr><w:t>under all of it </w:t></w:r>";
    body.push(underlined.to_owned() + &omml::inline(&quadratic(None)));
    body.push(text("wide ") + &omml::inline(&long(24)) + &text(" goes on"));
    body.push(omml::display("", &long(24)));
    body.push(omml::display("right", &long(24)));
    let rtl = "<w:pPr><w:bidi/></w:pPr>".to_owned();
    body.push(rtl + &text("نص ") + &omml::inline(&long(24)));
    let body: String = body.iter().map(|p| format!("<w:p>{p}</w:p>")).collect();
    let mut e = open(&body);
    let at = bpos_top(6, 0);
    let end = bpos_top(6, 19);
    let range = BridgeLogicalRange {
        start: at,
        end: end.clone(),
    };
    apply(&mut e, Command::SetSelection { range, caret: end });
    let underline = Some(bridge::UnderlineStyle::Single);
    let attrs = TextAttrsPatch {
        underline,
        ..Default::default()
    };
    apply(&mut e, Command::ApplyFormatting { range: None, attrs });
    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::Plain) else {
        panic!("exported");
    };
    let path = std::path::Path::new(&out).join("changes.pdf");
    std::fs::write(path, &bytes).expect("written");
}
