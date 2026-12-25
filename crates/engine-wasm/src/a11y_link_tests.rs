//! Issue #892 — links in the screen-reader mirror. The browser's half:
//! `ts/e2e/a11y-links.spec.ts`.

use super::*;
use crate::a11y_delta::diff_a11y;
use bridge::A11yLink;

fn link(start: u32, end: u32, target: &str) -> engine::Hyperlink {
    engine::Hyperlink {
        start,
        end,
        target: target.into(),
        ..Default::default()
    }
}

fn paragraph() -> engine::Paragraph {
    engine::Paragraph {
        text: "Read the manual or page 3, never this".into(),
        hyperlinks: vec![
            link(5, 15, "https://example.com/m"),
            link(19, 25, "#Budget"),
            link(33, 37, "javascript:alert(1)"),
        ],
        ..Default::default()
    }
}

fn runs(p: &engine::Paragraph) -> Vec<(String, bool, Option<A11yLink>)> {
    let runs = a11y_runs(p, &[], None, &[]).into_iter();
    runs.map(|r| (r.text, r.bold, r.link)).collect()
}

#[test]
fn the_runs_of_a_link_say_where_it_leads() {
    let url = Some(A11yLink::Url {
        url: "https://example.com/m".into(),
        tip: None,
    });
    let place = Some(A11yLink::Place {
        name: "Budget".into(),
        tip: None,
    });
    let blocked = Some(A11yLink::Blocked {
        address: "javascript:alert(1)".into(),
        tip: None,
    });
    let run = |text: &str, link: &Option<A11yLink>| (text.to_owned(), false, link.clone());
    let p = paragraph();
    let want = [
        run("Read ", &None),
        run("the manual", &url),
        run(" or ", &None),
        run("page 3", &place),
        run(", never ", &None),
        run("this", &blocked),
    ];
    assert_eq!(runs(&p), want);

    /* Two styles in one link are two runs of it. */
    let bold = engine::SpanStyle {
        bold: Some(true),
        ..Default::default()
    };
    let got = runs(&p.set_style(9, 17, bold));
    let texts: Vec<_> = got
        .iter()
        .take(5)
        .map(|(t, b, l)| (t.as_str(), *b, l.is_some()))
        .collect();
    let want = [
        ("Read ", false, false),
        ("the ", false, true),
        ("manual", true, true),
        (" o", true, false),
        ("r ", false, false),
    ];
    assert_eq!(texts, want);
}

/// A key beside a link sends that paragraph alone.
#[test]
fn typing_beside_a_link_is_one_update() {
    let node = |p: &engine::Paragraph| {
        A11yNode::Paragraph(A11yParagraph {
            direction: Direction::Ltr,
            resolved_direction: Direction::Ltr,
            heading: None,
            list: None,
            runs: a11y_runs(p, &[], None, &[]),
        })
    };
    let plain = node(&engine::Paragraph::default());
    let p = paragraph();
    let mut linked_elsewhere = p.clone();
    linked_elsewhere.hyperlinks[0].target = "https://example.com/n".into();
    let was = [plain.clone(), node(&p), plain.clone()];
    let now = [plain.clone(), node(&linked_elsewhere), plain];
    assert_eq!(diff_a11y(&was, &was), []);
    let patches = diff_a11y(&was, &now);
    assert!(matches!(patches[..], [A11yPatch::Update { index: 1, .. }]));
}

/// Issue #1092 — no pointer brings up the tip of a link any more, so the
/// mirror says it: of every kind of link, trimmed, and no endless one.
#[test]
fn a_link_says_the_tip_the_document_has_for_it() {
    let mut p = paragraph();
    let long = "t".repeat(5000);
    for (link, tip) in p.hyperlinks.iter_mut().zip([" The manual ", "  ", &long]) {
        link.attrs.push(engine::SourceAttr {
            name: "w:tooltip".into(),
            value: tip.into(),
            ..Default::default()
        });
    }
    let links: Vec<_> = runs(&p).into_iter().filter_map(|(_, _, l)| l).collect();
    let want = [
        A11yLink::Url {
            url: "https://example.com/m".into(),
            tip: Some("The manual".into()),
        },
        A11yLink::Place {
            name: "Budget".into(),
            tip: None,
        },
        A11yLink::Blocked {
            address: "javascript:alert(1)".into(),
            tip: Some("t".repeat(255)),
        },
    ];
    assert_eq!(links, want);
}
