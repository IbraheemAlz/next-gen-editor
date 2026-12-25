//! Issue #376 — a parsed face and the bytes it reads, owned together.
//!
//! Parsing a font indexes every table of the file, so it is done once and the
//! result borrows the file. The bytes used to be leaked for that: each font a
//! session loaded stayed for ever, the font of a document closed long ago too
//! (issue #1306). Here the two live and die together.

use rustybuzz::Variation;
use std::sync::Arc;

pub(crate) struct OwnedFace {
    /// Reads `bytes`. Never handed out as `'static`: see [`Self::face`].
    face: rustybuzz::Face<'static>,
    /// Declared after `face`, so freed after it.
    bytes: Arc<Vec<u8>>,
}

impl OwnedFace {
    /// `None` when `bytes` are no font; they are dropped then.
    pub(crate) fn parse(bytes: Vec<u8>) -> Option<Self> {
        let bytes = Arc::new(bytes);
        /* SAFETY: `all` is the heap buffer of a `Vec` nobody can write to or
        free while `face` lives: the only `Arc` to it that exists before the
        first call of `Self::bytes` is kept in this very struct and dropped
        after `face`, moving the struct moves the pointer and not the buffer,
        and an `Arc` that is shared gives out no `&mut`. The made-up `'static`
        does not leave this type: `Self::face` shortens it to that of `&self`. */
        let all: &'static [u8] = unsafe { std::slice::from_raw_parts(bytes.as_ptr(), bytes.len()) };
        let face = rustybuzz::Face::from_slice(all, 0)?;
        Some(Self { face, bytes })
    }

    /// The same file, read at another place on the axes of its font (issue
    /// #1329). The copy of the face reads the buffer the copied `Arc` keeps.
    pub(crate) fn at(&self, place: &[Variation]) -> Self {
        let mut face = self.face.clone();
        face.set_variations(place);
        let bytes = self.bytes.clone();
        Self { face, bytes }
    }

    /// The face, for as long as it is borrowed from here.
    pub(crate) fn face(&self) -> &rustybuzz::Face<'_> {
        &self.face
    }

    /// The whole font file.
    pub(crate) fn bytes(&self) -> &Arc<Vec<u8>> {
        &self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_font_that_goes_gives_its_bytes_back() {
        let file = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
        let owned = OwnedFace::parse(file).expect("a font");
        let watch = Arc::downgrade(owned.bytes());
        /* Moved, it still reads the same bytes. */
        let moved = Box::new(owned);
        assert!(moved.face().number_of_glyphs() > 100);
        drop(moved);
        assert!(watch.upgrade().is_none());
        assert!(OwnedFace::parse(b"no font".to_vec()).is_none());
    }
}
