//! The fields of a form (issue #1083): the bytes of one, and its characters in
//! the text.

use super::{Run, run, sprm};

fn xstz(text: &str) -> Vec<u8> {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let mut out = (units.len() as u16 - 1).to_le_bytes().to_vec();
    out.extend(units.iter().flat_map(|u| u.to_le_bytes()));
    out
}

/// A place to type in with its first text, or a box or a list with its first
/// state.
pub enum First {
    Text(&'static str),
    State(u16),
}

/// The data of a form field: its bits, the longest text and the size of the
/// box, its name, how it is at first, and format, help and status line.
pub fn data(
    bits: u16,
    [longest, size]: [u16; 2],
    name: &str,
    first: First,
    texts: [&str; 3],
    entries: &[&str],
) -> Vec<u8> {
    let mut b = vec![0u8; 0x44];
    b[4] = 0x44;
    b.extend([0xFF; 4]);
    for word in [bits, longest, size] {
        b.extend(word.to_le_bytes());
    }
    b.extend(xstz(name));
    match first {
        First::Text(text) => b.extend(xstz(text)),
        First::State(state) => b.extend(state.to_le_bytes()),
    }
    for text in texts.into_iter().chain(["", ""]) {
        b.extend(xstz(text));
    }
    if bits & 3 == 2 {
        b.extend([0xFF, 0xFF]);
        b.extend((entries.len() as u16).to_le_bytes());
        b.extend([0, 0]);
        for entry in entries {
            let entry = xstz(entry);
            b.extend(&entry[..entry.len() - 2]);
        }
    }
    let length = b.len() as u32;
    b[..4].copy_from_slice(&length.to_le_bytes());
    b
}

pub fn special(c: &str) -> Run {
    run(c, sprm::special(true))
}

pub fn plain(text: &str) -> Run {
    run(text, Vec::new())
}

/// The field `code` whose data stands at `at`, with its result.
pub fn field(code: &str, at: usize, result: &str) -> Vec<Run> {
    let mut runs = vec![
        special("\u{13}"),
        plain(&format!(" {code} ")),
        run("\u{1}", sprm::field_data(at as u32)),
        special("\u{14}"),
    ];
    runs.extend((!result.is_empty()).then(|| plain(result)));
    runs.push(special("\u{15}"));
    runs
}
