//! `Command::ReplacePicture` (issue #1237): another file in the place of a
//! picture. What stays and what goes is the model's to say
//! (`engine::NewPicture`); like the other picture tools it records nothing in
//! review mode.

use crate::{
    BridgeBlockPath, BridgeImageBlob, Engine, bridge_to_engine_path,
    picture_commands::no_picture,
    picture_insert::{natural_size, refused},
};
use bridge::{AnnouncementPriority, Event};

const NAME: &str = "ReplacePicture";

impl Engine {
    pub(crate) fn do_replace_picture(
        &mut self,
        path: BridgeBlockPath,
        at: u32,
        image: BridgeImageBlob,
        story: &[bridge::TextBoxHop],
    ) -> Event {
        let path = bridge_to_engine_path(path);
        let (hops, io) = match self.resolve_story_image(NAME, story, &path, at) {
            Ok((hops, Some(io))) => (hops, io),
            Ok(_) => return no_picture(NAME, "no picture at that address"),
            Err(e) => return *e,
        };
        if !io.can_change_picture() {
            return no_picture(NAME, "what stands there shows no file of its own");
        }
        if let Some(refused) = refused(NAME, self.undo.current(), std::slice::from_ref(&image)) {
            return refused;
        }
        let natural_emu = natural_size(&image.bytes, (image.width, image.height));
        let blob = engine::ImageBlob {
            content_type: image.mime,
            data: image.bytes.into(),
        };
        let evt = self.commit_image_edit(&hops, |d| {
            let new = engine::NewPicture {
                blob,
                natural_emu,
                page_height_emu: d.text_area_at(&path).page_height_emu,
            };
            d.try_replace_picture_at(&path, at, new)
        });
        if !matches!(evt, Event::Error { .. }) {
            self.announce(AnnouncementPriority::Polite, "Picture changed".to_owned());
        }
        evt
    }
}
