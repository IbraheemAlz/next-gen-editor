//! Issues #1143 / #1146 / #1199 — what is set by hand over a style.

use crate::{ParaProperties, msgpack};
use serde::{Deserialize, Serialize};

fn read(bytes: &[u8]) -> ParaProperties {
    ParaProperties::deserialize(&mut msgpack::Decoder::new(bytes, 64)).expect("reads")
}

fn written<T: Serialize>(value: &T) -> Vec<u8> {
    let mut out = Vec::new();
    msgpack::encode_named(value, &mut out).expect("encodes");
    out
}

/// Every paragraph of a snapshot from before issue #1143 holds `false` where
/// nothing was said of a page break. "Off" is a value of its own since.
#[test]
fn a_snapshot_tells_off_from_not_said() {
    #[derive(Serialize)]
    struct Before {
        page_break_before: bool,
    }
    for (was, is) in [(false, None), (true, Some(true))] {
        let old = written(&Before {
            page_break_before: was,
        });
        assert_eq!(read(&old).page_break_before, is);
    }
    for page_break_before in [None, Some(true), Some(false)] {
        let props = ParaProperties {
            page_break_before,
            ..ParaProperties::default()
        };
        assert_eq!(read(&written(&props)), props);
    }
}
