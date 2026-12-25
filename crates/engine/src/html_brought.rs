//! Issue #1125 — the pictures that come beside the HTML of a paste: too large to
//! be a `data:` address in it (a copy of ours names them, `data-nge-media`), or
//! never in it (Word's HTML names files, issue #806).

use std::collections::HashMap;

use crate::html::{PictureSkip, extract_attr};
use crate::media::{media_fingerprint, sniff_image_type};
use crate::{ImageBlob, ImageFraming};

/// More pictures than this come with no paste; the rest is not looked at.
const MAX_BROUGHT: usize = 1000;

/// One of them.
#[derive(Clone, Debug)]
pub struct BroughtPicture {
    /// How the HTML names it: the key it had where it was copied
    /// (`data-media-key`, else `data-rel-id`), or the `src` of its `<img>`.
    pub name: String,
    /// Of a key: the [`media_fingerprint`] the HTML has beside it, for every
    /// document has the same keys.
    pub fingerprint: Option<u64>,
    /// How it sits in its frame, where the HTML does not say.
    pub framing: Option<ImageFraming>,
    /// Its bytes; what they are is asked of them.
    pub blob: ImageBlob,
}

/// All of them, and the room there is.
#[derive(Clone, Copy, Default)]
pub(crate) struct Brought<'a> {
    pictures: &'a [BroughtPicture],
    /// Bytes of one.
    most: usize,
    /// Bytes of all the document takes, `None` for any.
    room: Option<u64>,
}

impl<'a> Brought<'a> {
    pub(crate) fn new(pictures: &'a [BroughtPicture], most: usize, room: u64) -> Self {
        Brought {
            pictures: &pictures[..pictures.len().min(MAX_BROUGHT)],
            most,
            room: Some(room),
        }
    }

    /// The picture the `<img>` body `body` shows.
    pub(crate) fn named_in(&self, body: &str) -> Option<&'a BroughtPicture> {
        if self.pictures.is_empty() {
            return None;
        }
        let says = |name: &str| extract_attr(body, name);
        let print = says("data-nge-media-fp");
        let print = print.and_then(|fp| u64::from_str_radix(fp.trim(), 16).ok());
        let name = match print {
            Some(_) => says("data-media-key").or_else(|| says("data-rel-id")),
            None => says("src"),
        }?;
        let mut all = self.pictures.iter();
        all.find(|p| p.fingerprint == print && p.name == name)
    }

    /// The file of `picture`, of the kind its bytes are.
    pub(crate) fn fitting(&self, picture: &BroughtPicture) -> Result<ImageBlob, PictureSkip> {
        let blob = &picture.blob;
        if blob.data.len() > self.most {
            return Err(PictureSkip::TooLarge);
        }
        let fingerprint = picture.fingerprint;
        if fingerprint.is_some_and(|fp| media_fingerprint(&blob.data) != fp) {
            return Err(PictureSkip::NoData);
        }
        let kind = sniff_image_type(&blob.data).ok_or(PictureSkip::UnsupportedFormat)?;
        Ok(ImageBlob {
            content_type: kind.to_owned(),
            data: blob.data.clone(),
        })
    }

    /// Take `bytes` of the room.
    pub(crate) fn make_room(&mut self, bytes: usize) -> Result<(), PictureSkip> {
        if let Some(room) = &mut self.room {
            *room = room.checked_sub(bytes as u64).ok_or(PictureSkip::NoRoom)?;
        }
        Ok(())
    }
}

/// The key of the very picture `blob` in `media`.
pub(crate) fn same_picture(media: &HashMap<String, ImageBlob>, blob: &ImageBlob) -> Option<String> {
    let same = media.iter().filter(|(_, here)| here.data == blob.data);
    /* One of several, but always the same one. */
    same.map(|(key, _)| key).min().cloned()
}
