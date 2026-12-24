//! Issue #853 - the commands of the picture tools: the crop mode, the turn
//! handle, the Size and position dialog.
//!
//! Addressing is `ResizeImage`'s (`Engine::resolve_story_image`), and so is
//! the way an edit lands (`Engine::commit_image_edit`): one undo step, none
//! when the picture already is as asked.

use crate::{BridgeBlockPath, Engine, bridge_to_engine_path};
use bridge::{Event, PictureDetails, PictureFraming, PictureOffset, PictureSize};
use engine::{
    BlockPath as EngineBlockPath, FloatAnchor, FloatOffset, ImageCrop, ImageFraming, InlineKind,
    InlineObject, PictureFrameChange, StoryRef, StoryRoot,
};

/// The framing as the wire names it.
pub(crate) fn to_bridge_framing(f: &ImageFraming) -> PictureFraming {
    PictureFraming {
        crop_left: f.crop.left,
        crop_top: f.crop.top,
        crop_right: f.crop.right,
        crop_bottom: f.crop.bottom,
        rotation: f.rotation,
        flip_h: f.flip_h,
        flip_v: f.flip_v,
    }
}

/// The framing a command asks for, its turn within one full turn.
pub(crate) fn to_engine_framing(f: &PictureFraming) -> ImageFraming {
    ImageFraming {
        crop: ImageCrop {
            left: f.crop_left,
            top: f.crop_top,
            right: f.crop_right,
            bottom: f.crop_bottom,
        },
        rotation: ImageFraming::normalize_rotation(i64::from(f.rotation)),
        flip_h: f.flip_h,
        flip_v: f.flip_v,
        washout: false,
    }
}

/// Which axes of a floating object stand at an alignment.
pub(crate) fn aligned_axes(a: &FloatAnchor) -> (bool, bool) {
    let aligned = |o: &FloatOffset| !a.simple_pos && matches!(o, FloatOffset::Align(_));
    (aligned(&a.position_h.offset), aligned(&a.position_v.offset))
}

/// `true` for an object that shows a picture file: what can be cropped,
/// turned and mirrored here. A shape and a chart are drawn from their own
/// description, a horizontal line has no picture either.
pub(crate) fn is_picture(io: &InlineObject) -> bool {
    io.drawing.is_none()
        && matches!(&io.kind, InlineKind::Image { rel_id, .. } if !rel_id.is_empty())
}

fn no_picture(command: &str, why: &str) -> Event {
    Event::error_kind(bridge::ErrorKind::NoSuchTarget, format!("{command}: {why}"))
}

impl Engine {
    /// `Command::SetImageFraming` - crop, turn, mirror, size and place of one
    /// picture in one step.
    pub(crate) fn do_set_image_framing(
        &mut self,
        path: BridgeBlockPath,
        at: u32,
        framing: PictureFraming,
        size: Option<PictureSize>,
        offset: Option<PictureOffset>,
        story: &[bridge::TextBoxHop],
    ) -> Event {
        const NAME: &str = "SetImageFraming";
        let path = bridge_to_engine_path(path);
        let (hops, io) = match self.resolve_story_image(NAME, story, &path, at) {
            Ok((hops, Some(io))) => (hops, io),
            Ok(_) => return no_picture(NAME, "no picture at that address"),
            Err(e) => return *e,
        };
        let picture = is_picture(&io);
        if !picture && framing != PictureFraming::default() {
            return no_picture(
                NAME,
                "a shape, a chart and a line have no crop or turn to set",
            );
        }
        let offset = offset.unwrap_or_default();
        if !io.is_floating() && offset != PictureOffset::default() {
            return no_picture(
                NAME,
                "a picture in the line of text has no place of its own",
            );
        }
        let change = PictureFrameChange {
            framing: picture.then(|| to_engine_framing(&framing)),
            size_emu: size.map(|s| (s.width_emu, s.height_emu)),
            offset_h_emu: offset.h_emu,
            offset_v_emu: offset.v_emu,
        };
        self.commit_image_edit(&hops, |d| d.try_set_picture_frame_at(&path, at, change))
    }

    /// `Command::SetImageAltText` (issue #896) - what an object says to
    /// somebody who cannot see it.
    pub(crate) fn do_set_image_alt_text(
        &mut self,
        path: BridgeBlockPath,
        at: u32,
        text: &str,
        decorative: bool,
        story: &[bridge::TextBoxHop],
    ) -> Event {
        const NAME: &str = "SetImageAltText";
        let path = bridge_to_engine_path(path);
        let hops = match self.resolve_story_image(NAME, story, &path, at) {
            Ok((hops, Some(io))) if io.alt_text().is_some() => hops,
            Ok(_) => return no_picture(NAME, "nothing to describe at that address"),
            Err(e) => return *e,
        };
        self.commit_image_edit(&hops, |d| {
            d.try_set_alt_text_at(&path, at, text, decorative)
        })
    }

    /// `Command::GetPictureDetails` - what a picture tool asks before it
    /// opens. A pure read.
    pub(crate) fn do_get_picture_details(
        &self,
        path: BridgeBlockPath,
        at: u32,
        data: bool,
        story: &[bridge::TextBoxHop],
    ) -> Event {
        let path = bridge_to_engine_path(path);
        let details = match self.resolve_story_image("GetPictureDetails", story, &path, at) {
            Ok((hops, Some(io))) => Some(self.picture_details(&io, &path, hops, data)),
            /* Gone, or never there: the asker finds nothing to open. */
            _ => None,
        };
        Event::PictureDetails { details }
    }

    fn picture_details(
        &self,
        io: &InlineObject,
        path: &EngineBlockPath,
        hops: Vec<(EngineBlockPath, u32)>,
        data: bool,
    ) -> PictureDetails {
        let media = &self.undo.current().media;
        let key = io.kind.image_media_key().filter(|_| is_picture(io));
        let alt = io.alt_text();
        PictureDetails {
            natural_size: key.and_then(|key| self.natural_picture_size(key, path, hops)),
            data: key
                .filter(|_| data)
                .and_then(|key| media.get(key))
                .map(|blob| bridge::PictureData {
                    mime: blob.content_type.clone(),
                    bytes: blob.data.to_vec(),
                }),
            decorative: alt.as_ref().and_then(|a| a.decorative),
            description: alt.map(|a| a.text),
        }
    }

    /// The size Insert > Picture gives the picture `key` at `path` of the
    /// story `hops` lead to: `None` until the browser decoded it, for its
    /// size in pixels is the browser's answer there too.
    fn natural_picture_size(
        &self,
        key: &str,
        path: &EngineBlockPath,
        hops: Vec<(EngineBlockPath, u32)>,
    ) -> Option<PictureSize> {
        let bitmap = &self.image_cache.get(key)?.bitmap;
        let doc = self.undo.current();
        let blob = doc.media.get(key)?;
        let (w, h) = engine::natural_extent_emu(&blob.data, bitmap.width(), bitmap.height());
        let part = if self.editing_picture_part() {
            self.active_story.part()?
        } else {
            StoryRef {
                root: StoryRoot::Body,
                boxes: hops,
            }
        };
        let room = if part.is_body() {
            doc.text_area_at(path)
        } else {
            doc.story_tree_on_page(&part)?.text_area_at(path)
        };
        let (w, h) = engine::shrink_to_fit(w, h, room.width_emu, None);
        let (width_emu, height_emu) = engine::fit_extent_within_bound(w, h);
        Some(PictureSize {
            width_emu,
            height_emu,
        })
    }
}
