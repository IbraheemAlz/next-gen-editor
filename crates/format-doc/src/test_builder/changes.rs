//! The sprms of tracked changes ([MS-DOC] 2.6), for [`super::DocSpec`]: an
//! author is an index into [`super::DocSpec::reviewers`], a time a `DTTM`
//! ([`super::stories::dttm`]).

use super::sprm::prl;

/// `sprmPWall`: what stands in front of it is how the paragraph was.
pub fn paragraph_wall(on: bool) -> Vec<u8> {
    prl(0x2664, &[u8::from(on)])
}

/// `sprmCWall`: the same of text.
pub fn text_wall(on: bool) -> Vec<u8> {
    prl(0x2A83, &[u8::from(on)])
}

/// `sprmPIstdPermute`: `styles` in the place of `first` and those after it.
pub fn permute_paragraph_styles(first: u16, styles: &[u16]) -> Vec<u8> {
    prl(0xC601, &permutation(first, styles))
}

/// `sprmCIstdPermute`.
pub fn permute_character_styles(first: u16, styles: &[u16]) -> Vec<u8> {
    prl(0xCA31, &permutation(first, styles))
}

/// An `SPPOperand` (2.9.257).
fn permutation(first: u16, styles: &[u16]) -> Vec<u8> {
    let last = first + styles.len() as u16 - 1;
    let mut v = vec![0];
    for n in [first, last].iter().chain(styles) {
        v.extend(n.to_le_bytes());
    }
    v.insert(0, v.len() as u8);
    v
}
