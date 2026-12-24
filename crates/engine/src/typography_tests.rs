//! Issue #912: what a run says about the letters of its font.

use super::*;

#[test]
fn pairs_are_kerned_from_the_named_size_up() {
    let from = |half_pt| Typography {
        kern_from_half_pt: half_pt,
        ..Default::default()
    };
    assert!(from(None).kerns(8.0) && from(None).joins());
    assert!(!Typography::OF_SILENCE.kerns(36.0) && !Typography::OF_SILENCE.joins());
    assert!(from(Some(2)).kerns(11.0));
    assert!(!from(Some(28)).kerns(13.5));
    assert!(from(Some(28)).kerns(14.0));
    let over = from(Some(28)).merged_with(from(None));
    assert_eq!(over.kern_from_half_pt, Some(28));
    assert_eq!(over.merged_with(from(Some(0))).kern_from_half_pt, Some(0));
}

/// Every set of kinds has a name of its own, and the name says the kinds.
#[test]
fn a_kind_of_ligature_is_named_by_its_value() {
    for (value, joins) in [
        ("standard", true),
        ("standardContextual", true),
        ("all", true),
        ("none", false),
        ("contextual", false),
        ("historicalDiscretional", false),
        ("standardContextualHistorical", true),
        ("contextualHistoricalDiscretional", false),
    ] {
        let kinds = Ligatures::from_token(value);
        assert_eq!(kinds.token(), value);
        let look = Typography {
            ligatures: Some(kinds),
            ..Default::default()
        };
        assert_eq!(look.joins(), joins, "{value}");
    }
    let mut names: Vec<String> = (0..16).map(|k| Ligatures(k).token()).collect();
    for (k, name) in names.iter().enumerate() {
        assert_eq!(Ligatures::from_token(name), Ligatures(k as u8), "{name}");
    }
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), 16);
    assert_eq!(Ligatures::from_token("nobody knows"), Ligatures::NONE);
}

/// A snapshot written before the kinds says yes or no.
#[test]
fn an_older_snapshot_is_read() {
    #[derive(Serialize)]
    struct Before {
        kern_from_half_pt: Option<u16>,
        ligatures: Option<bool>,
    }
    for (joined, kinds) in [(true, Ligatures::USUAL), (false, Ligatures::NONE)] {
        let old = rmp_serde::to_vec_named(&Before {
            kern_from_half_pt: Some(28),
            ligatures: Some(joined),
        })
        .expect("encodes");
        let read: Typography = rmp_serde::from_slice(&old).expect("reads");
        let want = Typography {
            kern_from_half_pt: Some(28),
            ligatures: Some(kinds),
            ..Default::default()
        };
        assert_eq!(read, want);
        let again = rmp_serde::to_vec_named(&want).expect("encodes");
        let read: Typography = rmp_serde::from_slice(&again).expect("reads");
        assert_eq!(read, want);
    }
}

/// What reaches the shaper, and nothing for text that asks for nothing.
#[test]
fn a_font_is_asked_for_what_the_run_says() {
    let of = |t: Typography, apart| -> Vec<String> {
        let one = |(tag, on): ([u8; 4], bool)| {
            format!(
                "{}{}",
                if on { "+" } else { "-" },
                String::from_utf8_lossy(&tag)
            )
        };
        t.features(apart).map(one).collect()
    };
    let none: [&str; 0] = [];
    assert_eq!(of(Typography::default(), false), none);
    let kinds = |ligatures| Typography {
        ligatures: Some(ligatures),
        ..Default::default()
    };
    assert_eq!(of(kinds(Ligatures::USUAL), false), none);
    assert_eq!(of(kinds(Ligatures::STANDARD), false), ["-clig"]);
    assert_eq!(of(kinds(Ligatures::ALL), false), ["+hlig", "+dlig"]);
    assert_eq!(of(kinds(Ligatures::ALL), true), none);
    let digits = Typography {
        lining_digits: Some(false),
        tabular_digits: Some(true),
        contextual_shapes: Some(false),
        stylistic_sets: Some(Typography::sets_of(
            [1, 12, 20, 0, 21, 4_000_000].into_iter(),
        )),
        ..Default::default()
    };
    let asked = ["+onum", "+tnum", "-calt", "+ss01", "+ss12", "+ss20"];
    assert_eq!(of(digits, false), asked);
}
