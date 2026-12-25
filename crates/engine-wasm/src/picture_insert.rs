//! Pictures put into the text (`Command::InsertImage`): Insert > Pictures, a
//! pasted screenshot, files dropped on the page (issue #897).
//!
//! It is typing with other means: in whatever story is being edited, in place
//! of a selection, recorded in review mode, one step of the history.

use crate::{
    BridgeImageBlob, BridgeLogicalPos, CaretAffinity, Engine, EngineBlockPath, EnginePos,
    SelectionKind, SelectionState, bridge_to_engine_path, engine_to_bridge_path, full_page_rect,
    hidden_view::{OBJECT_LEN, shown_insertion},
    ordered,
    picture_commands::to_engine_framing,
    put_in_place::OBJECT,
    to_bridge_pos, to_engine_pos, write_story,
};
use bridge::{AnnouncementPriority, ErrorKind, Event, ImageFit};
use engine::DocumentTree;
use format_docx::PackageLimits;

/// How many pictures one command puts in: a folder dropped by mistake must not
/// become a document of a thousand pages.
pub(crate) const MAX_PICTURES: usize = 200;

/// What the pictures of a document may weigh together: the largest package
/// this editor opens again, less a share for the text beside them.
pub(crate) const MAX_DOCUMENT_PICTURES: u64 = PackageLimits::DEFAULT.max_total_bytes / 8 * 7;

/// And one of them.
pub(crate) const MAX_PICTURE: usize = PackageLimits::DEFAULT.max_part_bytes as usize;

const NAME: &str = "InsertImage";

impl Engine {
    pub(crate) fn do_insert_images(
        &mut self,
        at: BridgeLogicalPos,
        images: Vec<BridgeImageBlob>,
        fit: ImageFit,
    ) -> Event {
        /* Issue #613 - an insert at the caret replaces a selection and takes
        the caret along; at any other place both stay where they are. */
        let ((start, end), at_caret) = self.replaced_at(at);
        /* A story's tree on its page: a picture is made to fit there. */
        let doc = self.with_selection_page(DocumentTree::clone);
        if let Some(refused) = refused(NAME, self.undo.current(), &images) {
            return refused;
        }
        let mut place = match self.cleared_place(NAME, &doc, (&start, end), OBJECT) {
            Ok(place) => place,
            Err(e) => return *e,
        };
        let pos = landing_place(&mut place.base, place.at);
        place.at = to_bridge_pos(pos.clone());
        let EnginePos { path, offset: from } = pos;
        let count = images.len();
        let (tree, behind) = self.with_pictures(place.base.clone(), &path, from, images, fit);
        let armed = self.pending_format.clone().filter(|_| at_caret);
        let tree = self.settled_in_place(tree, &doc, place, count * OBJECT_LEN, armed);

        let edited = match self.active_story.part() {
            Some(part) => write_story(self.undo.current(), &part, &tree),
            None => tree,
        };
        /* Issue #862 - as after typing in a content control. */
        let (edited, _) = self.settle_live_story(edited, &behind);
        self.push_edit(edited);
        self.caret_affinity = CaretAffinity::default();
        if at_caret {
            self.selection = Some(SelectionState {
                anchor: behind.clone(),
                caret: behind.clone(),
                ideal_x: None,
                kind: SelectionKind::Linear,
            });
        } else if let Some(sel) = self.selection.as_mut() {
            for p in [&mut sel.anchor, &mut sel.caret] {
                if p.path == behind.path && p.offset >= from {
                    p.offset += behind.offset - from;
                }
            }
        }
        self.reclamp_selection();
        self.select_inserted_object(&behind);
        self.announce(
            AnnouncementPriority::Polite,
            match count {
                1 => "Picture inserted".to_owned(),
                n => format!("{n} pictures inserted"),
            },
        );
        self.dirty.invalidate(full_page_rect(self.scale()));
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        self.selection_changed()
    }

    /// `tree` with `images` in the paragraph at `path`, one behind the other
    /// from the byte `from`, and the place behind the last one.
    ///
    /// A picture has the size [`natural_frame`] gives it and paints once the
    /// browser has decoded it (`page_pictures`).
    fn with_pictures(
        &self,
        mut tree: DocumentTree,
        path: &EngineBlockPath,
        from: u32,
        images: Vec<BridgeImageBlob>,
        fit: ImageFit,
    ) -> (DocumentTree, BridgeLogicalPos) {
        let room = tree.text_area_at(path);
        let date = self.tracking_changes.then(|| self.current_review_date());
        let mut next = BridgeLogicalPos {
            path: engine_to_bridge_path(path.clone()),
            offset: from,
        };
        for image in images {
            let (w, h) = natural_frame(&image.bytes, (image.width, image.height), &room, fit);
            let blob = engine::ImageBlob {
                content_type: image.mime,
                data: image.bytes.into(),
            };
            let pos = to_engine_pos(next.clone());
            tree = match &date {
                /* Issue #804 - a tracked insertion, like typed text. */
                Some(date) => {
                    let author = &self.review_author;
                    tree.tracked_insert_inline_image_at(pos, blob, w, h, author, date)
                }
                None => tree.insert_inline_image_at(pos, blob, w, h),
            };
            tree = shown_insertion(tree, &next, OBJECT_LEN);
            next.offset += OBJECT_LEN as u32;
        }
        (tree, next)
    }
}

/// Issues #117 / #115 - where an object put in at `at` really lands: in a
/// paragraph of `tree`, a new one where it has none.
pub(crate) fn landing_place(tree: &mut DocumentTree, at: BridgeLogicalPos) -> EnginePos {
    if tree.path_to_first_paragraph_deep().is_none() {
        let minted = tree.new_paragraph();
        tree.blocks.push_back(engine::Block::Paragraph(minted));
    }
    let path = Some(bridge_to_engine_path(at.path))
        .filter(|p| tree.paragraph_at_path(p).is_some())
        .or_else(|| tree.path_to_last_top_paragraph())
        .or_else(|| tree.path_to_first_paragraph_deep())
        .unwrap_or(EngineBlockPath::top(0));
    let paragraph = tree.paragraph_at_path(&path);
    let from = paragraph.map_or(0, |p| p.snap_offset(at.offset));
    EnginePos::new(path, from)
}

/// The frame, in EMU, of the picture `bytes` of `pixels` put in where there is
/// `room`.
///
/// Issue #720 - a picture has its natural size
/// ([`engine::natural_extent_emu`]) and is only ever scaled DOWN, in its
/// proportions, to the room there is ([`DocumentTree::text_area_at`]).
/// Issue #1097 - a photo that is turned to stand upright takes the room it is
/// SEEN to take, and its pixels are counted as they are stored: the browser,
/// which counted `pixels`, turned it.
pub(crate) fn natural_frame(
    bytes: &[u8],
    pixels: (u32, u32),
    room: &engine::TextArea,
    fit: ImageFit,
) -> (i64, i64) {
    let framing = engine::upright_framing(bytes);
    let (w, h) = framing.seen_sides(natural_size(bytes, pixels));
    let (w, h) = match fit {
        ImageFit::Original => (w, h),
        ImageFit::FitWidth => engine::shrink_to_fit(w, h, room.width_emu, None),
        ImageFit::FitPage => engine::shrink_to_fit(w, h, room.width_emu, room.page_height_emu),
    };
    /* Issue #459 - no picture the engine makes is wider or taller than the
    reader would accept; the aspect ratio stays. */
    framing.seen_sides(engine::fit_extent_within_bound(w, h))
}

/// The picture's own size in EMU, as it is stored. Its pixels are counted the
/// same way where the browser, which counted `pixels`, turned it.
pub(crate) fn natural_size(bytes: &[u8], pixels: (u32, u32)) -> (i64, i64) {
    let (w_px, h_px) = if engine::upright_framing(bytes).is_identity() {
        pixels
    } else {
        engine::pixel_size(bytes).unwrap_or(pixels)
    };
    engine::natural_extent_emu(bytes, w_px, h_px)
}

/// What may still come to the pictures of `doc`, in bytes.
pub(crate) fn room_for_pictures(doc: &DocumentTree) -> u64 {
    MAX_DOCUMENT_PICTURES.saturating_sub(format_docx::saved_media_bytes(doc))
}

/// Issue #1125 — the pictures beside the HTML of a paste.
pub(crate) fn brought(media: Vec<bridge::PastedPicture>) -> Vec<engine::html::BroughtPicture> {
    let picture = |p: bridge::PastedPicture| {
        let fingerprint = match p.fingerprint {
            Some(fp) => Some(u64::from_str_radix(&fp, 16).ok()?),
            None => None,
        };
        let framing = p.framing.as_ref().map(to_engine_framing);
        Some(engine::html::BroughtPicture {
            name: p.name,
            fingerprint,
            /* One that leaves nothing to see is none. */
            framing: framing.filter(|f| f.crop.window().is_some()),
            blob: engine::ImageBlob {
                content_type: String::new(),
                data: p.bytes.into(),
            },
        })
    };
    media.into_iter().filter_map(picture).collect()
}

/// Why the `images` of the command `name` cannot go into the document, if so.
pub(crate) fn refused(name: &str, doc: &DocumentTree, images: &[BridgeImageBlob]) -> Option<Event> {
    if images.len() > MAX_PICTURES {
        return Some(Event::error_kind(
            ErrorKind::OutOfRange,
            format!(
                "{name}: {} pictures at once, at most {MAX_PICTURES}",
                images.len()
            ),
        ));
    }
    let new: u64 = images.iter().map(|i| i.bytes.len() as u64).sum();
    let largest = images.iter().map(|i| i.bytes.len()).max();
    let fits = largest.unwrap_or(0) <= MAX_PICTURE && new <= room_for_pictures(doc);
    (!fits).then(|| {
        Event::error_kind(
            ErrorKind::PicturesTooLarge,
            format!("{name}: with these pictures the document could not be opened again"),
        )
    })
}
