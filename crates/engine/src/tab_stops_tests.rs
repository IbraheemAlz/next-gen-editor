use super::*;
use crate::TabLeader;

fn stop(position_pt: f32, kind: TabKind) -> TabStop {
    TabStop {
        position_pt,
        kind,
        leader: TabLeader::None,
    }
}

fn left(position_pt: f32) -> TabStop {
    stop(position_pt, TabKind::Left)
}

fn clear(position_pt: f32) -> TabStop {
    stop(position_pt, TabKind::Clear)
}

#[test]
fn a_level_adds_replaces_and_clears() {
    let under = vec![left(36.0), left(72.0), left(108.0)];
    let patch = vec![stop(72.0, TabKind::Right), clear(108.0), left(144.0)];
    assert_eq!(
        over(under.clone(), patch.clone()),
        [
            left(36.0),
            stop(72.0, TabKind::Right),
            clear(108.0),
            left(144.0)
        ]
    );
    assert_eq!(over(under.clone(), Vec::new()), under);
    assert_eq!(over(Vec::new(), patch.clone()), patch);
}

#[test]
fn the_fold_keeps_words_bound() {
    let many = |from: f32| -> Vec<TabStop> {
        (0..MAX_TAB_STOPS)
            .map(|i| left(from + i as f32 * 2.0))
            .collect()
    };
    let out = over(many(1.0), many(2.0));
    assert_eq!(out, many(2.0), "the level on top wins the room there is");
}

/// What a paragraph says and what its style gives show the wanted stops, and
/// it says no stop the style gives.
#[test]
fn a_paragraph_says_what_its_style_does_not() {
    let style = [stop(144.0, TabKind::Center), stop(288.0, TabKind::Right)];
    let cases: [(&[TabStop], &[TabStop], &[TabStop]); 6] = [
        /* (said, shown, own) */
        (&[], &style, &[]),
        (&[], &[style[0], left(200.0), style[1]], &[left(200.0)]),
        (&[], &[], &[clear(144.0), clear(288.0)]),
        (&[], &[style[0]], &[clear(288.0)]),
        (&[], &[left(144.0), style[1]], &[left(144.0)]),
        /* Moved: the style's place is cleared, the new one is its own. */
        (
            &[],
            &[stop(150.0, TabKind::Center), style[1]],
            &[clear(144.0), stop(150.0, TabKind::Center)],
        ),
    ];
    for (said, shown, own) in cases {
        let got = own_tab_stops(&style, said, shown);
        assert_eq!(got, own, "said {said:?} shown {shown:?}");
        let resolved: Vec<TabStop> = over(style.to_vec(), got)
            .into_iter()
            .filter(is_set)
            .collect();
        assert_eq!(resolved, shown);
    }
}

#[test]
fn what_was_said_stays_said() {
    let style = [left(36.0), left(72.0)];
    /* A stop that repeats the style's was said, so it stays. */
    let said = [left(36.0), left(50.0)];
    let shown = [left(36.0), left(50.0), left(72.0)];
    assert_eq!(own_tab_stops(&style, &said, &shown), said);
    /* With one more it is still said. */
    let more = [left(36.0), left(50.0), left(60.0), left(72.0)];
    assert_eq!(
        own_tab_stops(&style, &said, &more),
        [left(36.0), left(50.0), left(60.0)]
    );
    /* A place cleared before stays cleared, also where nothing gives one. */
    assert_eq!(
        own_tab_stops(&style, &[clear(90.0)], &[left(36.0)]),
        [clear(72.0), clear(90.0)]
    );
}

#[test]
fn a_new_entry_keeps_the_leader_of_its_place() {
    let dots = |position_pt| TabStop {
        leader: TabLeader::Dot,
        ..left(position_pt)
    };
    let entry = |position_pt| TabStopPatch {
        position_pt,
        kind: TabKind::Left,
        leader: None,
    };
    let now = [left(36.0), dots(72.0)];
    /* One more stop in front of the dotted one. */
    let wanted = [entry(20.0), entry(36.0), entry(72.0)];
    let made: Vec<TabStop> = wanted
        .iter()
        .enumerate()
        .map(|(i, e)| e.over(&now, i, wanted.len()))
        .collect();
    assert_eq!(made, [left(20.0), left(36.0), dots(72.0)]);
    /* The dotted one moved. */
    assert_eq!(entry(80.0).over(&now, 1, 2), dots(80.0));
}
