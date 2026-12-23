//! Issue #623 — `<w:spacing w:before / w:after>` through the style
//! cascade: each gap comes from the last level that names it (ECMA-376
//! §17.3.1.33: an omitted attribute keeps what the level below set), and
//! an explicit ZERO names it. The model held a flat `0` for both "zero"
//! and "not said" and replaced the pair whole, so Word's "Table Grid"
//! (after = 0) or "No Spacing" kept the template's 8 pt — harmless in a
//! table while cells ignored spacing altogether.

use crate::{
    AutoSpacing, LineHeight, ParaProperties, Paragraph, ParagraphStyle, Spacing, SpacingZero,
};

fn level(before: Option<i32>, after: Option<i32>) -> ParaProperties {
    let mut p = ParaProperties::default();
    if let Some(v) = before {
        p.set_space_before(v);
    }
    if let Some(v) = after {
        p.set_space_after(v);
    }
    p
}

fn gaps(p: &ParaProperties) -> (i32, i32) {
    (p.spacing.before_twips, p.spacing.after_twips)
}

#[test]
fn each_gap_comes_from_the_last_level_that_names_it() {
    let defaults = level(None, Some(160));
    for (style, direct, want) in [
        (level(None, None), level(None, None), (0, 160)),
        /* "Table Grid", "No Spacing": after = 0 on purpose. */
        (level(None, Some(0)), level(None, None), (0, 0)),
        /* A heading naming its space-before only keeps the after. */
        (level(Some(240), None), level(None, None), (240, 160)),
        (level(Some(240), Some(0)), level(None, None), (240, 0)),
        /* Direct formatting on top, gap by gap. */
        (level(Some(240), Some(80)), level(Some(0), None), (0, 80)),
        (level(Some(240), Some(0)), level(None, Some(40)), (240, 40)),
        (level(None, Some(0)), level(None, Some(0)), (0, 0)),
    ] {
        let out = ParaProperties::cascade([&defaults, &style, &direct]);
        assert_eq!(gaps(&out), want, "{style:?} under {direct:?}");
    }
}

/// The resolved view of a paragraph and a value set over an explicit zero:
/// the flag only ever speaks for a 0.
#[test]
fn a_value_beats_a_stale_zero_flag() {
    let mut p = level(Some(0), Some(0));
    assert_eq!(
        p.spacing_zero,
        SpacingZero {
            before: true,
            after: true
        }
    );
    p.set_space_after(100);
    assert!(!p.spacing_zero.after);
    /* Set behind the setter's back: the value still wins. */
    p.spacing.before_twips = 60;
    let out = level(Some(20), Some(20)).merged_with(p);
    assert_eq!(gaps(&out), (60, 100));
}

/// Through a document's style table (what the reader, `ModifyStyle` and
/// the table-style layer all recompute with).
#[test]
fn recompute_applies_an_explicit_zero_of_a_style() {
    let mut styles = std::collections::HashMap::new();
    let mut no_spacing = level(None, Some(0));
    no_spacing.line_height = Some(LineHeight::Auto { twips: 240 });
    styles.insert(
        "NoSpacing".to_string(),
        ParagraphStyle {
            id: "NoSpacing".into(),
            name: "No Spacing".into(),
            para: no_spacing,
            ..Default::default()
        },
    );
    let mut p = Paragraph {
        text: "x".into(),
        style_id: Some("NoSpacing".into()),
        ..Default::default()
    };
    crate::recompute_paragraph_props(&mut p, &styles, &level(None, Some(160)));
    assert_eq!(p.props.spacing, Spacing::default());
    p.style_id = None;
    crate::recompute_paragraph_props(&mut p, &styles, &level(None, Some(160)));
    assert_eq!(gaps(&p.props), (0, 160));
}

/// The flag is additive on the snapshot wire: not written when default, so
/// a document without explicit zeros encodes as before, and a snapshot
/// that lacks it reads back as "not said".
#[test]
fn the_flag_is_additive_on_the_wire() {
    let encode = |p: &ParaProperties| rmp_serde::to_vec_named(p).expect("encodes");
    let holds_key = |bytes: &[u8]| bytes.windows(12).any(|w| w == b"spacing_zero");
    let plain = encode(&level(None, Some(160)));
    assert!(!holds_key(&plain));
    let old: ParaProperties = rmp_serde::from_slice(&plain).expect("reads back");
    assert_eq!(old.spacing_zero, SpacingZero::default());
    let zero = level(None, Some(0));
    let bytes = encode(&zero);
    assert!(holds_key(&bytes));
    let back: ParaProperties = rmp_serde::from_slice(&bytes).expect("reads back");
    assert_eq!(back, zero);
}

/// Issue #818 — the automatic gaps cascade on their own, `"0"` switches an
/// inherited one off, and while one is on the plain value beside it is
/// ignored (14 pt) - unless the compatibility setting ignores the switch.
#[test]
fn automatic_gaps_cascade_and_replace_the_plain_value() {
    let auto = |before, after| ParaProperties {
        auto_spacing: AutoSpacing { before, after },
        ..level(Some(40), Some(60))
    };
    let twips = |s: Spacing| (s.before_twips, s.after_twips);
    let web = auto(Some(true), Some(true));
    assert_eq!(twips(web.gaps_twips(false)), (280, 280));
    assert_eq!(twips(web.gaps_twips(true)), (40, 60));
    let out = ParaProperties::cascade([&web, &auto(None, Some(false))]);
    assert_eq!(twips(out.gaps_twips(false)), (280, 60));
    /* A level that names only the plain value leaves the switch on (Word
    writes the `"0"` beside it when the user types a number). */
    let out = ParaProperties::cascade([&web, &level(Some(500), None)]);
    assert_eq!(twips(out.gaps_twips(false)), (280, 280));
}

/// Issue #818 — `<w:contextualSpacing>` is tri-state: `w:val="0"` switches
/// an inherited one off, a silent level keeps it.
#[test]
fn contextual_spacing_cascades_tri_state() {
    let ctx = |v| ParaProperties {
        contextual_spacing: v,
        ..Default::default()
    };
    for (style, direct, want) in [
        (Some(true), None, Some(true)),
        (Some(true), Some(false), Some(false)),
        (None, Some(true), Some(true)),
        (None, None, None),
    ] {
        let out = ParaProperties::cascade([&ctx(style), &ctx(direct)]);
        assert_eq!(out.contextual_spacing, want);
    }
    /* Neither field is in an older snapshot, nor written while default. */
    let bytes = rmp_serde::to_vec_named(&ParaProperties::default()).expect("encode");
    for key in ["auto_spacing", "contextual_spacing"] {
        assert!(!bytes.windows(key.len()).any(|w| w == key.as_bytes()));
    }
}
