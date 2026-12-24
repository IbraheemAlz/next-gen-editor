//! The snapshot codec against `rmp-serde`, whose bytes it promises.

use super::*;
use crate::snapshot::validate_payload;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::collections::BTreeMap;

fn named<T: Serialize + ?Sized>(value: &T) -> Vec<u8> {
    let mut out = Vec::new();
    encode_named(value, &mut out).expect("encodes");
    assert_eq!(encoded_len(value).expect("counts"), out.len());
    out
}

fn read<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, Error> {
    T::deserialize(&mut Decoder::new(bytes, 64))
}

/// Both spellings are `rmp-serde`'s, and the named one reads back as what it
/// was, by either reader.
fn same<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(value: T) {
    let bytes = named(&value);
    assert_eq!(bytes, rmp_serde::to_vec_named(&value).unwrap(), "{value:?}");
    assert_eq!(
        positional(&value).unwrap(),
        rmp_serde::to_vec(&value).unwrap(),
        "{value:?}"
    );
    assert_eq!(read::<T>(&bytes).unwrap(), value);
    assert_eq!(rmp_serde::from_slice::<T>(&bytes).unwrap(), value);
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone, Default)]
#[serde(default)]
struct Inner {
    x: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    y: Option<String>,
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone, Default)]
struct Nothing;

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone, Default)]
struct Pair(u8, String);

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone, Default)]
struct Wrapped(f32);

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone, Default)]
enum Shape {
    #[default]
    Unit,
    One(Inner),
    Two(u16, Option<bool>),
    Named {
        a: Vec<Shape>,
        b: char,
    },
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone, Default)]
#[serde(default)]
struct Flat {
    plain: bool,
    #[serde(flatten)]
    rest: Inner,
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone, Default)]
#[serde(default)]
struct Everything {
    shapes: Vec<Shape>,
    flat: Flat,
    nothing: Nothing,
    pair: Pair,
    wrapped: Wrapped,
    #[serde(with = "serde_bytes")]
    bytes: Vec<u8>,
    small: Vec<u8>,
    by_name: BTreeMap<String, Inner>,
    by_place: BTreeMap<(u32, u32), i64>,
    nested: Option<Option<u32>>,
    wide: f64,
    unit: (),
    #[serde(deserialize_with = "crate::snapshot::de_bounded_vector")]
    list: crate::Vector<u16>,
}

fn everything() -> Everything {
    let inner = Inner {
        x: -7,
        y: Some("سلام".into()),
    };
    Everything {
        shapes: vec![
            Shape::Unit,
            Shape::One(inner.clone()),
            Shape::Two(300, Some(false)),
            Shape::Two(0, None),
            Shape::Named {
                a: vec![Shape::Unit, Shape::One(Inner::default())],
                b: 'é',
            },
        ],
        flat: Flat {
            plain: true,
            rest: inner.clone(),
        },
        nothing: Nothing,
        pair: Pair(200, "x".into()),
        wrapped: Wrapped(1.5),
        bytes: (0..=255).collect(),
        small: vec![0, 127, 128, 255],
        by_name: [("a".to_string(), inner), ("b".into(), Inner::default())].into(),
        by_place: [((1, 70_000), -1), ((2, 0), i64::MIN)].into(),
        nested: Some(Some(9)),
        wide: std::f64::consts::PI,
        unit: (),
        list: (0..40u16).collect(),
    }
}

#[test]
fn every_kind_of_value_is_written_as_rmp_serde_writes_it() {
    same(everything());
    same(Everything::default());
    for shape in everything().shapes {
        same(shape);
    }
}

#[test]
fn every_width_of_a_number_and_of_a_length() {
    for bit in 0..64 {
        for n in [1u64 << bit, (1u64 << bit) - 1, (1u64 << bit) + 1] {
            same(n);
            same(n as i64);
            same((n as i64).wrapping_neg());
        }
    }
    same((u8::MAX, i8::MIN, u16::MAX, i16::MIN, u32::MAX, i32::MIN));
    same((u64::MAX, i64::MIN, i64::MAX, f32::MIN_POSITIVE, f64::MAX));
    same((f32::INFINITY, -0.0f64, true, false, 'ش', None::<u8>));
    for len in [0, 1, 15, 16, 31, 32, 255, 256, 65_535, 65_536] {
        same("a".repeat(len));
        same(serde_bytes::ByteBuf::from(vec![7u8; len]));
        same(vec![1u8; len]);
        same((0..len as u32).map(|n| (n, n)).collect::<BTreeMap<_, _>>());
    }
}

#[test]
fn a_float_field_reads_any_number() {
    assert_eq!(read::<f32>(&named(&7u8)).unwrap(), 7.0);
    assert_eq!(read::<f32>(&named(&-7i8)).unwrap(), -7.0);
    assert_eq!(read::<f32>(&named(&0.5f64)).unwrap(), 0.5);
    assert_eq!(read::<f64>(&named(&0.5f32)).unwrap(), 0.5);
    assert!(read::<u32>(&named(&0.5f32)).is_err());
    assert!(read::<u8>(&named(&256u32)).is_err());
    assert!(read::<u32>(&named(&-1i32)).is_err());
}

#[test]
fn an_unknown_field_is_passed_over_whatever_it_holds() {
    #[derive(Serialize)]
    struct Newer {
        added: Everything,
        x: i32,
        later: Vec<Everything>,
    }
    let bytes = named(&Newer {
        added: everything(),
        x: 5,
        later: vec![everything(); 2],
    });
    assert_eq!(read::<Inner>(&bytes).unwrap(), Inner { x: 5, y: None });
    /* Extension values too: this codec writes none, a payload may hold one. */
    for ext in [
        &[0xd4, 1, 9][..],
        &[
            0xd8, 1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
        ],
        &[0xc7, 2, 1, 8, 9],
        &[0xc8, 0, 1, 1, 8],
        &[0xc9, 0, 0, 0, 0, 1],
    ] {
        let bytes = [&[0x82, 0xa1, b'q'][..], ext, &[0xa1, b'x', 3]].concat();
        assert_eq!(validate_payload(&bytes).unwrap(), bytes.len());
        assert_eq!(read::<Inner>(&bytes).unwrap(), Inner { x: 3, y: None });
    }
}

#[test]
fn a_value_of_another_shape_is_an_error() {
    assert!(read::<Inner>(&named(&(1, 2))).is_err());
    assert!(read::<Vec<u8>>(&named(&Inner::default())).is_err());
    assert!(read::<Shape>(&named(&3u8)).is_err());
    assert!(read::<Shape>(&named("Nowhere")).is_err());
    assert!(read::<Shape>(&named("One")).is_err());
    assert!(read::<bool>(&named(&1u8)).is_err());
    assert!(read::<String>(&[0xa1, 0xff]).is_err());
    assert!(read::<Inner>(&[0xc1]).is_err());
    assert!(read::<Pair>(&named(&(1u8, "a", 3u8))).is_err());
    let e = read::<Inner>(&named(&(1, 2))).unwrap_err().to_string();
    assert!(e.starts_with("expected a map at byte"), "{e}");
}

#[test]
fn containers_open_only_as_deep_as_allowed() {
    let nest = |n: usize| {
        let mut bytes = vec![0x91; n];
        bytes.push(0x90);
        bytes
    };
    #[derive(Deserialize)]
    struct Nest(#[allow(dead_code)] Vec<Nest>);
    let read = |bytes: &[u8], depth| Nest::deserialize(&mut Decoder::new(bytes, depth)).is_ok();
    assert!(read(&nest(9), 10));
    assert!(!read(&nest(10), 10));
}

/// Damaged payloads: no panic, no endless loop, and never an answer
/// `rmp-serde` would not have given.
#[test]
fn a_damaged_payload_reads_as_rmp_serde_reads_it_or_not_at_all() {
    let good = named(&everything());
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let mut read_both = 0;
    for _ in 0..40_000 {
        let mut bytes = good.clone();
        for _ in 0..=next(3) {
            let at = next(bytes.len());
            match next(3) {
                0 => bytes[at] = next(256) as u8,
                1 => bytes.truncate(at.max(1)),
                _ => bytes.insert(at, next(256) as u8),
            }
        }
        if validate_payload(&bytes).is_err() {
            continue;
        }
        let theirs = rmp_serde::from_slice::<Everything>(&bytes).ok();
        if let Ok(ours) = read::<Everything>(&bytes) {
            let theirs = theirs.expect("rmp-serde reads what this codec reads");
            /* By their bytes: a damaged float may be a NaN. */
            assert_eq!(named(&ours), named(&theirs));
            read_both += 1;
        }
    }
    assert!(read_both > 1_000, "{read_both}");
}
