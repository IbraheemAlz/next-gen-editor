//! Issue #806 — [`engine::rtf_pictures`] for the worker, which hands the RTF
//! over in pieces (`ts/src/engine/rtf-pictures.ts`).

use crate::picture_commands::to_bridge_framing;
use crate::picture_insert::{MAX_DOCUMENT_PICTURES, MAX_PICTURE};
use engine::rtf_pictures::RtfPictures;
use wasm_bindgen::prelude::*;

/// Reads the pictures of a text copied in Word out of its RTF.
#[wasm_bindgen]
pub struct RtfPictureReader(RtfPictures);

impl Default for RtfPictureReader {
    fn default() -> Self {
        RtfPictureReader(RtfPictures::new(
            MAX_PICTURE,
            MAX_DOCUMENT_PICTURES as usize,
        ))
    }
}

#[wasm_bindgen]
impl RtfPictureReader {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    /// The next piece of the RTF.
    pub fn feed(&mut self, piece: &[u8]) {
        self.0.feed(piece);
    }

    /// The pictures of the files `html` names, as `PastedPicture[]` for
    /// `Command::PasteHtml`. The reader is used up.
    pub fn pictures(self, html: &str) -> Result<JsValue, JsValue> {
        serde_wasm_bindgen::to_value(&brought(self.0, html))
            .map_err(|e| JsValue::from_str(&format!("encode pictures: {e}")))
    }
}

/// As the wire has them.
pub(crate) fn brought(read: RtfPictures, html: &str) -> Vec<bridge::PastedPicture> {
    let picture = |p: engine::html::BroughtPicture| bridge::PastedPicture {
        name: p.name,
        fingerprint: None,
        framing: p.framing.as_ref().map(to_bridge_framing),
        bytes: p.blob.data.to_vec(),
    };
    read.for_html(html).into_iter().map(picture).collect()
}
