//! Tab stops between the wire and the model, both ways: what a command asks
//! for, and what the ruler and "Edit style" show.

use bridge::{BridgeTabKind, BridgeTabLeader, BridgeTabStop};
use engine::{TabKind, TabLeader, TabStop, TabStopPatch};

/// The stops a command asks for. One without a leader keeps the stop's own
/// (issue #145).
pub(crate) fn asked_for(stops: Vec<BridgeTabStop>) -> Vec<TabStopPatch> {
    let asked = |s: BridgeTabStop| TabStopPatch {
        position_pt: s.position_pt,
        kind: match s.kind {
            BridgeTabKind::Left => TabKind::Left,
            BridgeTabKind::Center => TabKind::Center,
            BridgeTabKind::Right => TabKind::Right,
            BridgeTabKind::Decimal => TabKind::Decimal,
            BridgeTabKind::Clear => TabKind::Clear,
            BridgeTabKind::Bar => TabKind::Bar,
        },
        leader: s.leader.map(|l| match l {
            BridgeTabLeader::None => TabLeader::None,
            BridgeTabLeader::Dot => TabLeader::Dot,
            BridgeTabLeader::Hyphen => TabLeader::Hyphen,
            BridgeTabLeader::Underscore => TabLeader::Underscore,
            BridgeTabLeader::Heavy => TabLeader::Heavy,
            BridgeTabLeader::MiddleDot => TabLeader::MiddleDot,
        }),
    };
    stops.into_iter().map(asked).collect()
}

/// The stops of a resolved list as they are shown. Issue #145 - each says its
/// leader: what is read back is not a patch.
pub(crate) fn shown(stops: &[TabStop]) -> Vec<BridgeTabStop> {
    let told = |s: &TabStop| BridgeTabStop {
        position_pt: s.position_pt,
        kind: match s.kind {
            TabKind::Left => BridgeTabKind::Left,
            TabKind::Center => BridgeTabKind::Center,
            TabKind::Right => BridgeTabKind::Right,
            TabKind::Decimal => BridgeTabKind::Decimal,
            TabKind::Clear => BridgeTabKind::Clear,
            TabKind::Bar => BridgeTabKind::Bar,
        },
        leader: Some(match s.leader {
            TabLeader::None => BridgeTabLeader::None,
            TabLeader::Dot => BridgeTabLeader::Dot,
            TabLeader::Hyphen => BridgeTabLeader::Hyphen,
            TabLeader::Underscore => BridgeTabLeader::Underscore,
            TabLeader::Heavy => BridgeTabLeader::Heavy,
            TabLeader::MiddleDot => BridgeTabLeader::MiddleDot,
        }),
    };
    engine::tab_stops::shown(stops).map(told).collect()
}
