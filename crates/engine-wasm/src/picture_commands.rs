//! Issue #853 - the commands of the picture tools: the crop mode, the turn
//! handle, the Size and position dialog, the Wrap Text menu (issue #137).
//!
//! Addressing is `ResizeImage`'s (`Engine::resolve_story_image`), and so is
//! the way an edit lands (`Engine::commit_image_edit`): one undo step, none
//! when the picture already is as asked.

use crate::{BridgeBlockPath, Engine, bridge_to_engine_path, picture_insert::natural_frame};
use bridge::{
    Command, Event, ImageWrapMode, PictureDetails, PictureFraming, PictureOffset, PictureSize,
    TextBoxHop,
};
use engine::{
    BlockPath as EngineBlockPath, EMU_PER_PT, FloatAnchor, FloatOffset, ImageCrop, ImageFraming,
    InlineKind, InlineObject, PictureFrameChange, PictureWrap, StoryRef, StoryRoot, WrapKind,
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

/// Whether `im` is listed for the part `root`, the one being edited: a place
/// in it may be a place of the body too.
fn stands_in(im: &bridge::ImageRect, root: &StoryRoot) -> bool {
    use bridge::HeaderFooterArea as A;
    match root {
        StoryRoot::Body => true,
        StoryRoot::Header(_) | StoryRoot::Footer(_) => im.band.is_some(),
        StoryRoot::Note(..) => matches!(im.story_area, Some(A::Footnote | A::Endnote)),
    }
}

pub(crate) fn no_picture(command: &str, why: &str) -> Event {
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
        /* What cannot be framed takes the framing it says it has: none. */
        let has = io.framing();
        let turned_only = PictureFraming {
            rotation: framing.rotation,
            flip_h: framing.flip_h,
            flip_v: framing.flip_v,
            ..PictureFraming::default()
        };
        if has.is_none() && framing != PictureFraming::default() {
            return no_picture(
                NAME,
                "a text box, a chart and a horizontal line have no crop or turn to set",
            );
        }
        if !io.is_picture() && framing != turned_only {
            return no_picture(NAME, "only a picture can be cropped");
        }
        let offset = offset.unwrap_or_default();
        if !io.is_floating() && offset != PictureOffset::default() {
            return no_picture(
                NAME,
                "a picture in the line of text has no place of its own",
            );
        }
        let change = PictureFrameChange {
            framing: has.is_some().then(|| to_engine_framing(&framing)),
            size_emu: size.map(|s| (s.width_emu, s.height_emu)),
            offset_h_emu: offset.h_emu,
            offset_v_emu: offset.v_emu,
        };
        self.commit_image_edit(&hops, |d| d.try_set_picture_frame_at(&path, at, change))
    }

    /// `Command::SetImageWrap` (issues #82 / #137 / #167) - how the text goes
    /// with a picture, a drawing or a text box. One that leaves the line of
    /// text stays where it stands: the place is measured in the page as it is
    /// now (`place`: by the engine that made this journal entry), its anchor
    /// is its place in the text.
    pub(crate) fn do_set_image_wrap(
        &mut self,
        path: BridgeBlockPath,
        at: u32,
        wrap: ImageWrapMode,
        story: Vec<TextBoxHop>,
        place: Option<PictureOffset>,
    ) -> Event {
        const NAME: &str = "SetImageWrap";
        let to = |wrap, behind_doc| PictureWrap::Floating { wrap, behind_doc };
        let to = match wrap {
            ImageWrapMode::Square => to(WrapKind::Square, false),
            ImageWrapMode::Tight => to(WrapKind::Tight, false),
            ImageWrapMode::Through => to(WrapKind::Through, false),
            ImageWrapMode::TopAndBottom => to(WrapKind::TopAndBottom, false),
            ImageWrapMode::BehindText => to(WrapKind::None, true),
            ImageWrapMode::InFrontOfText => to(WrapKind::None, false),
            ImageWrapMode::Inline => PictureWrap::InLine,
        };
        let epath = bridge_to_engine_path(path.clone());
        let (hops, io) = match self.resolve_story_image(NAME, &story, &epath, at) {
            Ok((hops, Some(io))) => (hops, io),
            Ok(_) => return no_picture(NAME, "no picture at that address"),
            Err(e) => return *e,
        };
        let here = |why: &str| {
            let message = format!("{NAME}: {why}");
            Event::error_kind(bridge::ErrorKind::UnsupportedHere, message)
        };
        if matches!(io.kind, InlineKind::HorizontalLine(_)) {
            return here("a horizontal line stays in the line of text");
        }
        let lifted = !io.is_floating() && to != PictureWrap::InLine;
        let mut stood = None;
        let place = match place.filter(|_| lifted) {
            Some(p) => (p.h_emu.unwrap_or(0), p.v_emu.unwrap_or(0)),
            None if lifted => match self.place_on_page(&path, at, &story, 0.0) {
                Ok(Some((im, _))) if !im.can_float => {
                    return here("what stands here stays in the line of text");
                }
                Ok(Some((im, _))) => {
                    stood = Some((im.rect.x, im.rect.y));
                    let from = |at: f32, frame: f32| self.emu_of(at - frame);
                    (from(im.rect.x, im.frame_x), from(im.rect.y, im.frame_y))
                }
                /* Hidden text: it stands nowhere. */
                Ok(None) => return no_picture(NAME, "no page shows that picture"),
                Err(e) => return *e,
            },
            None => (0, 0),
        };
        let evt =
            self.commit_image_edit(&hops, |d| d.try_set_picture_wrap_at(&epath, at, to, place));
        match stood.filter(|_| !matches!(evt, Event::Error { .. })) {
            Some(stood) => self
                .hold_picture_at(&path, at, &story, stood)
                .unwrap_or(evt),
            None => evt,
        }
    }

    /// Device px as EMU.
    fn emu_of(&self, px: f32) -> i64 {
        (px * EMU_PER_PT as f32 / self.scale().max(f32::MIN_POSITIVE)).round() as i64
    }

    /// The floating picture at `(path, at)` of `story`, just given its place
    /// by this command's undo step, stands at `want` on its page: where the
    /// paragraph it is measured from moved with the edit (a footer's text goes
    /// down when a picture leaves it, text gives way to it) its offsets follow,
    /// in the same step. Not when the paragraph went to another page. Three
    /// times at most: the text may give way each time. Where that takes the
    /// picture further off it goes back and stays (the text beside a picture in
    /// a footer has to go below it, and pushes it up whatever its offset is).
    fn hold_picture_at(
        &mut self,
        path: &BridgeBlockPath,
        at: u32,
        story: &[TextBoxHop],
        want: (f32, f32),
    ) -> Option<Event> {
        let epath = bridge_to_engine_path(path.clone());
        let mut last = None;
        let mut nearest: Option<(f32, (i64, i64))> = None;
        for _ in 0..3 {
            let (im, same_page) = match self.place_on_page(path, at, story, want.1) {
                Ok(im) => im?,
                Err(e) => return Some(*e),
            };
            let off = (want.0 - im.rect.x, want.1 - im.rect.y);
            let far = off.0.abs().max(off.1.abs());
            if far < 0.25 || !same_page {
                break;
            }
            let from = |x, y| (self.emu_of(x - im.frame_x), self.emu_of(y - im.frame_y));
            let back = nearest.filter(|(was, _)| far >= *was);
            let (h, v) = back.map_or_else(|| from(want.0, want.1), |(_, offsets)| offsets);
            nearest = Some((far, from(im.rect.x, im.rect.y)));
            let (hops, _) = self
                .resolve_story_image("MoveImage", story, &epath, at)
                .ok()?;
            self.undo.coalesce_next_push();
            let evt =
                self.commit_image_edit(&hops, |d| d.try_move_floating_image_at(&epath, at, h, v));
            self.undo.end_coalesce();
            last = Some(evt);
            if back.is_some() {
                break;
            }
        }
        last
    }

    /// Where the page shows the picture at `(path, at)` of `story`, and
    /// whether the depth `y` is on the same sheet; the pages are laid out as
    /// far as that takes. The page is what the user sees: text that a review
    /// view leaves out takes no room on it (issue #47).
    fn place_on_page(
        &mut self,
        path: &BridgeBlockPath,
        at: u32,
        story: &[TextBoxHop],
        y: f32,
    ) -> Result<Option<(bridge::ImageRect, bool)>, Box<Event>> {
        let body = story.first().map_or(path, |hop| &hop.path);
        let root = self.picture_root();
        let block = match body.steps.first() {
            Some(bridge::PathStep::Block { idx }) if root == StoryRoot::Body => Some(*idx),
            _ => None,
        };
        let mut same_sheet = Vec::new();
        let evt = self.in_view_event(|e| {
            if let Some(idx) = block {
                let idx = match e.way_in() {
                    Some((lens, _)) => crate::review_view::shown_block(&lens, idx),
                    None => idx,
                };
                if let Err(err) = e.lay_out_to_block(idx) {
                    return *err;
                }
            }
            match e.image_geometry() {
                Ok(images) => {
                    let sheet = e.page_index_at_y(y);
                    let on = |im: &bridge::ImageRect| e.page_index_at_y(im.rect.y) == sheet;
                    same_sheet = images.iter().map(on).collect();
                    Event::ImageRects { images }
                }
                Err(err) => *err,
            }
        });
        let Event::ImageRects { images } = evt else {
            return Err(Box::new(evt));
        };
        Ok(images.into_iter().zip(same_sheet).find(|(im, _)| {
            let there = im.at == at && im.path == *path && im.story == story;
            there && stands_in(im, &root)
        }))
    }

    /// The recovery journal's form of a `SetImageWrap` that has just been
    /// applied: with the place the picture got, for a replay has no layout to
    /// measure one in. `None` for every other command.
    pub(crate) fn wrap_journal_entry(&self, cmd: &Command) -> Option<Command> {
        let Command::SetImageWrap {
            path,
            at,
            wrap,
            story,
            ..
        } = cmd
        else {
            return None;
        };
        let epath = bridge_to_engine_path(path.clone());
        let io = self.resolve_story_image("SetImageWrap", story, &epath, *at);
        let emu = |o: FloatOffset| match o {
            FloatOffset::Emu(v) => Some(v),
            FloatOffset::Align(_) | FloatOffset::PercentMilli(_) => None,
        };
        let place = io
            .ok()
            .and_then(|(_, io)| io?.anchor)
            .map(|a| PictureOffset {
                h_emu: emu(a.position_h.offset),
                v_emu: emu(a.position_v.offset),
            });
        Some(Command::SetImageWrap {
            path: path.clone(),
            at: *at,
            wrap: *wrap,
            story: story.clone(),
            place,
        })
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
        let key = io.kind.image_media_key().filter(|_| io.is_picture());
        let blob = key.and_then(|key| media.get(key));
        let alt = io.alt_text();
        PictureDetails {
            natural_size: key.and_then(|key| self.natural_picture_size(key, path, hops)),
            natural_framing: blob
                .map(|blob| engine::upright_framing(&blob.data))
                .filter(|framing| !framing.is_identity())
                .map(|framing| to_bridge_framing(&framing)),
            data: blob.filter(|_| data).map(|blob| bridge::PictureData {
                mime: blob.content_type.clone(),
                bytes: engine::stored_pixels(&blob.data).into_owned(),
            }),
            decorative: alt.as_ref().and_then(|a| a.decorative),
            description: alt.map(|a| a.text),
        }
    }

    /// The size Insert > Picture gives the picture `key` at `path` of the
    /// story `hops` lead to. A file whose header does not say how many pixels
    /// it has is counted once the browser has decoded it.
    fn natural_picture_size(
        &self,
        key: &str,
        path: &EngineBlockPath,
        hops: Vec<(EngineBlockPath, u32)>,
    ) -> Option<PictureSize> {
        let doc = self.undo.current();
        let blob = doc.media.get(key)?;
        let pixels = engine::pixel_size(&blob.data).or_else(|| self.image_cache.whole_size(key))?;
        let part = StoryRef {
            root: self.picture_root(),
            boxes: hops,
        };
        let room = if part.is_body() {
            doc.text_area_at(path)
        } else {
            doc.story_tree_on_page(&part)?.text_area_at(path)
        };
        let (width_emu, height_emu) =
            natural_frame(&blob.data, pixels, &room, bridge::ImageFit::FitPage);
        Some(PictureSize {
            width_emu,
            height_emu,
        })
    }
}
