//! Issue #506 - which of the document's media blobs still need a decoded
//! bitmap.
//!
//! The shell decodes each `word/media/*` blob into an `ImageBitmap` (the
//! browser's own pipeline) and installs it with `Engine::register_image`;
//! the Canvas2D backend looks pictures up there and paints a grey
//! placeholder on a miss. The decode used to run only after an open and a
//! recovery, so a picture the engine itself minted (`InsertImage`) painted
//! as the placeholder for the rest of the session. The worker now asks the
//! engine after every command that can change the document which blobs are
//! *pending* ([`pending_keys`]) and decodes just those.
//!
//! A key being present in the cache is not enough to call it registered:
//! the engine mints `nge_img_<n>` from the CURRENT media map, so an undone
//! insert frees its key and the next insert (a different picture) re-mints
//! the same one while the cache still holds the old bitmap. Every
//! registration therefore records a [`fingerprint`] of the bytes it was
//! decoded from, and a blob whose current fingerprint differs is pending
//! again.

use std::collections::HashMap;

use engine::ImageBlob;

/// The content fingerprint a registration records - issue #579 moved it
/// into the engine (`engine::media::media_fingerprint`, also stamped on a
/// picture the clipboard copies by key only); the ONE definition.
pub(crate) use engine::media::media_fingerprint as fingerprint;

/// The names with no up-to-date bitmap (`foreign_pictures::bitmaps`), sorted
/// (a deterministic decode order). `registered(name)` answers the fingerprint
/// of the file its cached bitmap was decoded from, `None` when nothing is
/// cached for it.
pub(crate) fn pending_keys(
    media: &HashMap<String, ImageBlob>,
    registered: impl Fn(&str) -> Option<u64>,
) -> Vec<String> {
    let mut out: Vec<String> = media
        .iter()
        .flat_map(|(key, blob)| {
            let now = Some(fingerprint(&blob.data));
            let names = crate::foreign_pictures::bitmaps(key, blob);
            let registered = &registered;
            names
                .into_iter()
                .filter(move |name| registered(name) != now)
        })
        .collect();
    engine::sort::natural(&mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob(bytes: &[u8]) -> ImageBlob {
        ImageBlob {
            content_type: "image/png".to_string(),
            data: bytes.to_vec().into(),
        }
    }

    /// A PNG-shaped blob: the shared signature, `body`, the shared `IEND`.
    fn png_like(body: &[u8]) -> Vec<u8> {
        let mut v = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        v.extend_from_slice(body);
        v.extend_from_slice(&[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82]);
        v
    }

    #[test]
    fn a_blob_with_no_cached_bitmap_is_pending() {
        let mut media = HashMap::new();
        media.insert("nge_img_1".to_string(), blob(b"abc"));
        assert_eq!(pending_keys(&media, |_| None), vec!["nge_img_1"]);
    }

    /// Issue #1242 — `image1.tmp` is a picture all the same; the parts of a
    /// pasted chart (#968) are none.
    #[test]
    fn an_unusual_file_ending_does_not_hide_a_picture() {
        let mut media = HashMap::new();
        let of = |content_type: &str| ImageBlob {
            content_type: content_type.to_string(),
            ..blob(&png_like(b"pixels"))
        };
        media.insert("a".to_string(), of("application/octet-stream"));
        media.insert(
            "b".to_string(),
            of("application/vnd.openxmlformats-officedocument.drawingml.chart+xml"),
        );
        assert_eq!(pending_keys(&media, |_| None), vec!["a"]);
    }

    #[test]
    fn a_blob_whose_bitmap_matches_its_bytes_is_not_pending() {
        let mut media = HashMap::new();
        media.insert("nge_img_1".to_string(), blob(b"abc"));
        let fp = fingerprint(b"abc");
        assert!(pending_keys(&media, |_| Some(fp)).is_empty());
    }

    #[test]
    fn a_reminted_key_holding_different_bytes_is_pending_again() {
        /* Insert A (nge_img_1), undo, insert B: the engine mints nge_img_1
        again while the cache still holds A's bitmap. */
        let a = png_like(&[1; 4000]);
        let mut b = png_like(&[1; 4000]);
        /* 256 bytes are sampled, spread evenly over the blob. */
        let step = a.len() / 256;
        b[step * 100] = 9; /* equal length, equal head and tail, one sampled byte apart */
        let mut media = HashMap::new();
        media.insert("nge_img_1".to_string(), blob(&b));
        let cached_for_a = fingerprint(&a);
        assert_eq!(
            pending_keys(&media, |_| Some(cached_for_a)),
            vec!["nge_img_1"],
            "a different picture under a reused key must be decoded again"
        );
    }

    #[test]
    fn equal_length_pngs_with_different_pixels_fingerprint_differently() {
        let a = png_like(&(0..2000u32).map(|i| (i % 251) as u8).collect::<Vec<_>>());
        let b = png_like(&(0..2000u32).map(|i| (i % 241) as u8).collect::<Vec<_>>());
        assert_eq!(a.len(), b.len());
        assert_ne!(fingerprint(&a), fingerprint(&b));
    }

    #[test]
    fn pending_keys_come_back_sorted_and_only_the_stale_ones() {
        let mut media = HashMap::new();
        for (k, bytes) in [("z", b"zz" as &[u8]), ("a", b"aa"), ("m", b"mm")] {
            media.insert(k.to_string(), blob(bytes));
        }
        let fp_m = fingerprint(b"mm");
        let pending = pending_keys(&media, |k| (k == "m").then_some(fp_m));
        assert_eq!(pending, vec!["a", "z"]);
    }

    #[test]
    fn an_empty_blob_has_a_stable_fingerprint() {
        assert_eq!(fingerprint(&[]), fingerprint(&[]));
        assert_ne!(fingerprint(&[]), fingerprint(&[0]));
    }
}
