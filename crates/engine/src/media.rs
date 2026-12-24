//! Issue #579 - the document's picture blobs across the clipboard boundary.
//!
//! A picture is an `InlineKind::Image` naming a key of
//! [`crate::DocumentTree::media`]. A key only means something inside the
//! document that minted it (every editor document starts its own count at
//! `nge_img_1`), so the clipboard carries the BYTES (an `<img src="data:…">`
//! in its HTML flavour) and the paste registers them under a key of the
//! target document. This module holds the rules both sides share: the ONE
//! key-minting rule ([`mint_media_key`], also `insert_inline_image_at`'s),
//! the size bound ([`MAX_CLIPBOARD_MEDIA_BYTES`]), the content fingerprint
//! ([`media_fingerprint`], also the shell's bitmap registry's), and the
//! untrusted-input gate for a `data:` URI ([`decode_image_data_uri`]).

use std::sync::Arc;

use crate::ImageBlob;

/// The bytes of a picture's file, never changed once they are here. Issue
/// #1059 - every undo step and every story's tree is a [`crate::DocumentTree`]
/// of its own that names the same pictures, so they share ONE buffer: a copy
/// of a document costs nothing per picture.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct SharedBytes(Arc<Vec<u8>>);

impl SharedBytes {
    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }

    /// Where the bytes are: two that share them say the same.
    pub fn address(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }
}

impl std::ops::Deref for SharedBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl From<Vec<u8>> for SharedBytes {
    fn from(bytes: Vec<u8>) -> Self {
        Self(Arc::new(bytes))
    }
}

impl std::fmt::Debug for SharedBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl<T: AsRef<[u8]> + ?Sized> PartialEq<T> for SharedBytes {
    fn eq(&self, other: &T) -> bool {
        self[..] == *other.as_ref()
    }
}

/// In a snapshot they are plain bytes.
impl serde::Serialize for SharedBytes {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(self)
    }
}

impl<'de> serde::Deserialize<'de> for SharedBytes {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        serde_bytes::ByteBuf::deserialize(deserializer).map(|b| b.into_vec().into())
    }
}

/// The raw picture bytes ONE clipboard payload embeds, summed over every
/// `<img>` it writes a `data:` URI for (16 MiB; ~21 MiB of base64). A
/// picture that no longer fits is copied by its media key only, marked
/// `data-nge-media="too-large"` - it still pastes into the document it
/// came from, never into another one. The paste side refuses a single
/// `data:` picture above the same bound.
pub const MAX_CLIPBOARD_MEDIA_BYTES: usize = 16 * 1024 * 1024;

/// The picture formats a pasted / opened `data:` URI may carry: what the
/// Insert Picture dialog accepts and every browser decodes
/// (`createImageBitmap`).
pub const EMBEDDABLE_IMAGE_TYPES: [&str; 4] =
    ["image/png", "image/jpeg", "image/gif", "image/webp"];

/// What every key of [`mint_media_key`] begins with.
const MINTED: &str = "nge_img_";

/// Whether `key` names a picture that was put in here, not one that came with
/// an opened file.
pub fn is_minted_key(key: &str) -> bool {
    key.starts_with(MINTED)
}

/// A fresh engine-owned media key: `nge_img_<n>`, counting up from
/// `len + 1` past every key `taken` names, so removal-then-insert cycles
/// never collide. The ONE minting rule (insert, paste, open).
pub fn mint_media_key(len: usize, taken: impl Fn(&str) -> bool) -> String {
    let mut counter = (len as u64).saturating_add(1);
    loop {
        let candidate = format!("{MINTED}{counter}");
        if !taken(&candidate) {
            return candidate;
        }
        counter = counter.saturating_add(1);
    }
}

/// Bytes sampled by [`media_fingerprint`] (spread evenly over the blob).
const FINGERPRINT_SAMPLES: usize = 256;

/// A cheap content fingerprint of a blob: its length plus FNV-1a over up
/// to 256 bytes spread evenly across it. O(1) in the blob size on purpose:
/// the shell's bitmap registry asks after every mutating command, and the
/// clipboard stamps it on every picture it copies by key only. Sampling the
/// MIDDLE matters: every PNG starts with the same 8 signature bytes and
/// ends with the same `IEND` chunk, so a head / tail hash would call any
/// two equally long PNGs the same.
pub fn media_fingerprint(data: &[u8]) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut h = FNV_OFFSET ^ (data.len() as u64);
    h = h.wrapping_mul(FNV_PRIME);
    let Some(&last) = data.last() else {
        return h;
    };
    let step = (data.len() / FINGERPRINT_SAMPLES).max(1);
    for &b in data.iter().step_by(step).take(FINGERPRINT_SAMPLES) {
        h ^= u64::from(b);
        h = h.wrapping_mul(FNV_PRIME);
    }
    /* The last byte always counts, whatever the stride landed on. */
    h ^= u64::from(last);
    h.wrapping_mul(FNV_PRIME)
}

/// The canonical [`EMBEDDABLE_IMAGE_TYPES`] entry `content_type` names
/// (any case; `image/jpg` / `image/pjpeg` read as `image/jpeg`), or `None`
/// for every other type. Both clipboard sides go through it: the writer
/// embeds only these, the paste accepts only these.
pub fn embeddable_image_type(content_type: &str) -> Option<&'static str> {
    let lower = content_type.trim().to_ascii_lowercase();
    let canonical = match lower.as_str() {
        "image/jpg" | "image/pjpeg" => "image/jpeg",
        other => other,
    };
    EMBEDDABLE_IMAGE_TYPES
        .iter()
        .copied()
        .find(|&t| t == canonical)
}

/// The picture format whose file signature `data` starts with: the ones a
/// `.docx` may hold, more than a page may embed ([`EMBEDDABLE_IMAGE_TYPES`]).
pub fn sniff_image_type(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if data.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if data.len() >= 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" {
        Some("image/webp")
    } else if data.starts_with(b"BM") && data.len() >= 26 {
        Some("image/bmp")
    } else if data.starts_with(b"II*\0") || data.starts_with(b"MM\0*") {
        Some("image/tiff")
    } else if data.starts_with(&[1, 0, 0, 0]) && data.get(40..44) == Some(b" EMF") {
        Some("image/x-emf")
    } else if data.starts_with(&[0xd7, 0xcd, 0xc6, 0x9a])
        /* Without the placeable header: a file in memory or on disk, a
        header of 9 words, version 1 or 3 ([MS-WMF] 2.3.2.2). */
        || matches!(data, [1 | 2, 0, 9, 0, 0, 1 | 3, ..])
    {
        Some("image/x-wmf")
    } else {
        None
    }
}

/// What a picture's file is: its bytes say it, else the type it came with
/// (SVG is text, a WMF needs no mark), spelled one way.
pub fn image_type(data: &[u8], declared: &str) -> Option<&'static str> {
    sniff_image_type(data).or_else(|| {
        let declared = declared.trim().to_ascii_lowercase();
        Some(match declared.as_str() {
            "image/x-emf" | "image/emf" => "image/x-emf",
            "image/x-wmf" | "image/wmf" => "image/x-wmf",
            "image/x-pict" | "image/pict" => "image/x-pict",
            "image/svg+xml" => "image/svg+xml",
            "image/bmp" | "image/x-bmp" | "image/x-ms-bmp" => "image/bmp",
            "image/tiff" | "image/tiff-fx" => "image/tiff",
            other => return embeddable_image_type(other),
        })
    })
}

/// What a person calls the format [`image_type`] found.
pub fn format_name(image_type: Option<&str>) -> &'static str {
    match image_type {
        Some("image/png") => "PNG",
        Some("image/jpeg") => "JPEG",
        Some("image/gif") => "GIF",
        Some("image/webp") => "WebP",
        Some("image/bmp") => "BMP",
        Some("image/tiff") => "TIFF",
        Some("image/x-emf") => "EMF",
        Some("image/x-wmf") => "WMF",
        Some("image/x-pict") => "PICT",
        Some("image/svg+xml") => "SVG",
        _ => "unknown",
    }
}

/// Issue #616 - why [`check_image_data_uri`] did not decode an `<img src>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataUriRefusal {
    /// Not a `data:` URI at all (a URL, a path, nothing).
    NotDataUri,
    /// A `data:` URI the paste does not take: a type outside
    /// [`EMBEDDABLE_IMAGE_TYPES`], not base64, bytes that do not carry the
    /// declared format's signature, or a payload that does not decode.
    Unsupported,
    /// A `data:` picture over [`MAX_CLIPBOARD_MEDIA_BYTES`].
    TooLarge,
}

/// Decode a pasted / opened `<img src>` that is a base64 `data:` URI into a
/// blob, through the untrusted-input rules (pasted markup is as untrusted
/// as a command, #467): the declared type must be one of
/// [`EMBEDDABLE_IMAGE_TYPES`] (`image/jpg` read as `image/jpeg`), the bytes
/// must carry that format's signature, and the picture must be at most
/// [`MAX_CLIPBOARD_MEDIA_BYTES`] - checked on the encoded length BEFORE
/// anything is decoded. `None` for anything else (a URL, a percent-encoded
/// URI, an SVG, a truncated or oversize payload).
pub fn decode_image_data_uri(src: &str) -> Option<ImageBlob> {
    check_image_data_uri(src).ok()
}

/// [`decode_image_data_uri`], saying why a `src` was refused (issue #616:
/// a paste that leaves a picture behind tells the user why).
pub fn check_image_data_uri(src: &str) -> Result<ImageBlob, DataUriRefusal> {
    let src = src.trim();
    let head = src.get(..5).ok_or(DataUriRefusal::NotDataUri)?;
    if !head.eq_ignore_ascii_case("data:") {
        return Err(DataUriRefusal::NotDataUri);
    }
    let (meta, payload) = src[5..]
        .split_once(',')
        .ok_or(DataUriRefusal::Unsupported)?;
    let mut params = meta.split(';').map(str::trim);
    let declared = params
        .next()
        .and_then(embeddable_image_type)
        .ok_or(DataUriRefusal::Unsupported)?;
    if !params.any(|p| p.eq_ignore_ascii_case("base64")) {
        return Err(DataUriRefusal::Unsupported);
    }
    /* Bound the work before allocating: 4 base64 characters per 3 bytes,
    with room for line breaks a pretty-printer may have inserted. */
    if payload.len() > MAX_CLIPBOARD_MEDIA_BYTES.div_ceil(3) * 4 * 2 {
        return Err(DataUriRefusal::TooLarge);
    }
    let data = crate::base64::decode(payload).ok_or(DataUriRefusal::Unsupported)?;
    if data.len() > MAX_CLIPBOARD_MEDIA_BYTES {
        return Err(DataUriRefusal::TooLarge);
    }
    if data.is_empty() || sniff_image_type(&data) != Some(declared) {
        return Err(DataUriRefusal::Unsupported);
    }
    Ok(ImageBlob {
        content_type: declared.to_string(),
        data: data.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

    fn uri(mime: &str, data: &[u8]) -> String {
        format!("data:{mime};base64,{}", crate::base64::encode(data))
    }

    #[test]
    fn a_png_data_uri_decodes_to_its_bytes() {
        let blob = decode_image_data_uri(&uri("image/png", PNG)).expect("decodes");
        assert_eq!(blob.content_type, "image/png");
        assert_eq!(blob.data, PNG);
        /* Case, spacing and extra parameters are syntax. */
        let loose = format!(
            "  DATA:Image/PNG; name=x.png ;Base64,{}",
            crate::base64::encode(PNG)
        );
        assert_eq!(decode_image_data_uri(&loose).unwrap().data, PNG);
        let jpeg = [0xff, 0xd8, 0xff, 0xe0, 0, 16];
        assert_eq!(
            decode_image_data_uri(&uri("image/jpg", &jpeg))
                .unwrap()
                .content_type,
            "image/jpeg"
        );
    }

    #[test]
    fn anything_but_an_allowed_signed_base64_picture_is_refused() {
        for src in [
            String::new(),
            "https://example.com/a.png".to_string(),
            "cid:rId7".to_string(),
            format!("data:image/png,{}", crate::base64::encode(PNG)),
            uri("image/svg+xml", b"<svg/>"),
            uri("text/html", b"<p>"),
            uri("image/png", b""),
            /* The bytes are not what the type says. */
            uri("image/png", &[0xff, 0xd8, 0xff, 0xe0]),
            uri("image/gif", PNG),
            "data:image/png;base64,iVBOR*w0KGgo=".to_string(),
        ] {
            assert!(decode_image_data_uri(&src).is_none(), "{src:?}");
        }
    }

    #[test]
    fn an_oversize_payload_is_refused_before_it_is_decoded() {
        let mut big = PNG.to_vec();
        big.resize(MAX_CLIPBOARD_MEDIA_BYTES + 1, 0);
        assert!(decode_image_data_uri(&uri("image/png", &big)).is_none());
        big.truncate(MAX_CLIPBOARD_MEDIA_BYTES);
        assert!(decode_image_data_uri(&uri("image/png", &big)).is_some());
        /* Garbage far past the bound is refused on its length alone. */
        let huge = format!(
            "data:image/png;base64,{}",
            "A".repeat(MAX_CLIPBOARD_MEDIA_BYTES * 3)
        );
        assert!(decode_image_data_uri(&huge).is_none());
    }

    /// Issue #616 - a refused `data:` picture says why: too large, or a
    /// format / payload the paste does not take; anything else is not a
    /// `data:` URI at all.
    #[test]
    fn a_refused_data_uri_says_why() {
        let why = |src: &str| check_image_data_uri(src).err();
        assert_eq!(why(&uri("image/png", PNG)), None);
        for src in [
            "",
            "https://example.com/a.png",
            "cid:rId7",
            "file:///C:/a.png",
        ] {
            assert_eq!(why(src), Some(DataUriRefusal::NotDataUri), "{src:?}");
        }
        for src in [
            uri("image/svg+xml", b"<svg/>"),
            uri("image/x-emf", b"\x01\0\0\0"),
            format!("data:image/png,{}", crate::base64::encode(PNG)),
            uri("image/png", b""),
            uri("image/gif", PNG),
            "data:image/png;base64,iVBOR*w0KGgo=".to_string(),
        ] {
            assert_eq!(why(&src), Some(DataUriRefusal::Unsupported), "{src:?}");
        }
        let mut big = PNG.to_vec();
        big.resize(MAX_CLIPBOARD_MEDIA_BYTES + 1, 0);
        assert_eq!(why(&uri("image/png", &big)), Some(DataUriRefusal::TooLarge));
        let huge = format!(
            "data:image/png;base64,{}",
            "A".repeat(MAX_CLIPBOARD_MEDIA_BYTES * 3)
        );
        assert_eq!(why(&huge), Some(DataUriRefusal::TooLarge));
    }

    /// Issue #613 - the shell refuses a clipboard picture over the same
    /// budget before sending it (`@nge/core` `pasteNotes.ts`): the two
    /// numbers are one.
    #[test]
    fn clipboard_budget_matches_the_shell() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../packages/core/src/pasteNotes.ts"
        );
        let ts = std::fs::read_to_string(path).expect("pasteNotes.ts");
        let line = ts
            .lines()
            .find(|l| l.contains("export const MAX_CLIPBOARD_MEDIA_BYTES ="))
            .expect("the shell's constant");
        let expr = line
            .split('=')
            .nth(1)
            .expect("a value")
            .trim()
            .trim_end_matches(';');
        let value: usize = expr
            .split('*')
            .map(|n| n.trim().parse::<usize>().expect("a number"))
            .product();
        assert_eq!(value, MAX_CLIPBOARD_MEDIA_BYTES, "{line}");
    }

    #[test]
    fn minting_skips_taken_keys() {
        assert_eq!(mint_media_key(0, |_| false), "nge_img_1");
        assert_eq!(
            mint_media_key(1, |k| k == "nge_img_2" || k == "nge_img_3"),
            "nge_img_4"
        );
    }

    #[test]
    fn embeddable_types_are_canonicalised() {
        assert_eq!(embeddable_image_type("image/png"), Some("image/png"));
        assert_eq!(embeddable_image_type(" Image/JPG "), Some("image/jpeg"));
        assert_eq!(embeddable_image_type("image/webp"), Some("image/webp"));
        for other in [
            "",
            "image/x-emf",
            "image/svg+xml",
            "image/bmp",
            "image/png;q=1",
        ] {
            assert_eq!(embeddable_image_type(other), None, "{other:?}");
        }
    }

    #[test]
    fn fingerprint_sees_the_middle_and_the_length() {
        let a = vec![7u8; 4096];
        let mut b = a.clone();
        b[2048] = 8;
        assert_ne!(media_fingerprint(&a), media_fingerprint(&b));
        assert_ne!(media_fingerprint(&a), media_fingerprint(&a[..4095]));
        assert_eq!(media_fingerprint(&a), media_fingerprint(&a.clone()));
    }
}
