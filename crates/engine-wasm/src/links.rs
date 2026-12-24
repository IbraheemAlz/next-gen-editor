//! Links, and the places inside the document they point to (issues #846 /
//! #149 / #850).

use super::find_replace::{can_enter, story_area};
use super::*;
use engine::StoryRef;

/// The link and the note whose reference are at a point.
type Under = (
    Option<bridge::LinkInfo>,
    Option<(engine::NoteAnchor, Option<BridgeRect>)>,
);

impl Engine {
    /// `Command::GetDocumentOutline` — the body's headings and the bookmarks
    /// of every story, in document order. Asks the model, not the layout: the
    /// answer is complete whatever part of the document is laid out.
    pub(crate) fn do_get_document_outline(&self) -> Event {
        let doc = self.undo.current();
        Event::DocumentOutline {
            headings: doc
                .headings()
                .into_iter()
                .map(|h| bridge::OutlineHeading {
                    path: engine_to_bridge_path(h.path),
                    level: h.level,
                    text: h.text,
                    number: h.number,
                })
                .collect(),
            bookmarks: doc
                .all_bookmarks()
                .into_iter()
                .map(|(story, b)| bridge::OutlineBookmark {
                    hidden: engine::is_hidden_bookmark(&b.name),
                    area: story_area(&story),
                    name: b.name,
                    at: self.stored_place(&story, &to_bridge_pos(b.start), engine::Reach::Start),
                })
                .collect(),
        }
    }
}

/// The page-local vertical extent a link is hit in is its line's box: the
/// space between two lines is no link.
fn on_line(line: &LineGeom, y: f32) -> bool {
    line.y_top <= y && y < line.y_top + line.height
}

/// The part of `[start, end)` of its paragraph on `line`, as one rectangle.
fn rect_on_line(line: &LineGeom, (start, end): (u32, u32)) -> Option<BridgeRect> {
    let pos = |offset| BridgeLogicalPos {
        path: line.path.clone(),
        offset,
    };
    selection_rects_geom(core::slice::from_ref(line), &pos(start), &pos(end))
        .into_iter()
        .reduce(|a, b| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            BridgeRect {
                x,
                y,
                w: (a.x + a.w).max(b.x + b.w) - x,
                h: (a.y + a.h).max(b.y + b.h) - y,
            }
        })
}

/// Issue #894 — the box around the frame of `im`, turned as it is.
fn picture_box(im: &bridge::ImageRect) -> BridgeRect {
    let (sin, cos) = im.rotation_deg.to_radians().sin_cos();
    let (sin, cos) = (sin.abs(), cos.abs());
    let w = im.rect.w * cos + im.rect.h * sin;
    let h = im.rect.w * sin + im.rect.h * cos;
    BridgeRect {
        x: im.rect.x + (im.rect.w - w) / 2.0,
        y: im.rect.y + (im.rect.h - h) / 2.0,
        w,
        h,
    }
}

/// Whether the point is on the turned picture itself: where a press takes it
/// (`onFrame` in the shell).
fn on_picture(im: &bridge::ImageRect, x: f32, y: f32) -> bool {
    let (sin, cos) = im.rotation_deg.to_radians().sin_cos();
    let dx = x - (im.rect.x + im.rect.w / 2.0);
    let dy = y - (im.rect.y + im.rect.h / 2.0);
    (dx * cos + dy * sin).abs() <= im.rect.w / 2.0 && (dy * cos - dx * sin).abs() <= im.rect.h / 2.0
}

/* ---- making, changing and removing (issue #846) ---------------------- */

impl Engine {
    /// What a link command acts on in `doc`, the tree the selection
    /// addresses. A selection with no text to link counts as its start.
    pub(crate) fn link_scope(&self, doc: &DocumentTree) -> Option<engine::LinkScope> {
        let sel = self.selection.as_ref()?;
        let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
        let caret = to_engine_pos(start.clone());
        let selected = (start != end)
            .then(|| doc.link_scope(None, &self.format_targets_in(doc, &start, &end)))
            .flatten();
        selected.or_else(|| doc.link_scope(Some(&caret), &[]))
    }

    /// `Command::GetLinkContext`.
    pub(crate) fn do_get_link_context(&self) -> Event {
        self.with_selection_doc(|doc| {
            let scope = self.link_scope(doc);
            let link = match &scope {
                Some(engine::LinkScope::Link { path, link }) => {
                    Some(self.link_info(path, link, None))
                }
                _ => None,
            };
            let reference = match &link {
                None => self.selected_reference(doc),
                Some(_) => None,
            };
            /* Issue #862 — a link takes the place of a selected prompt, as
            typed text does: the prompt is not what it shows. */
            let text = match self.selected_placeholder(doc) {
                Some(_) => Some(String::new()),
                None => scope.and_then(|s| doc.link_text(&s)),
            };
            Event::LinkContext {
                link,
                text,
                reference,
            }
        })
    }

    /// Issue #1035 — the cross-reference of `doc` the caret touches or the
    /// selection lies in.
    fn selected_reference(&self, doc: &DocumentTree) -> Option<bridge::LinkInfo> {
        let sel = self.selection.as_ref()?;
        let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
        let path = bridge_to_engine_path(start.path.clone());
        let link = doc
            .paragraph_at_path(&path)?
            .followed_touching(start.offset)?;
        let inside = start == end || (start.path == end.path && end.offset <= link.end);
        (inside && link.is_reference()).then(|| self.link_info(&path, &link, None))
    }

    /// `Command::SetLink`.
    pub(crate) fn do_set_link(
        &mut self,
        target: Option<bridge::LinkAddress>,
        text: Option<String>,
    ) -> Event {
        if self.selection.is_none() {
            return Event::error_kind(bridge::ErrorKind::NoSelection, "SetLink: no caret");
        }
        let doc = self.undo.current().clone();
        let (base, address, title) = match target {
            None => (doc, None, None),
            Some(bridge::LinkAddress::Url { url }) => {
                let Some(url) = engine::openable_url(&url) else {
                    return Event::error_kind(
                        bridge::ErrorKind::InvalidArgument,
                        "SetLink: only http, https, mailto, ftp and tel addresses can be linked",
                    );
                };
                (doc, Some(url.to_owned()), None)
            }
            Some(bridge::LinkAddress::Place { place }) => match link_place(doc, place) {
                Some((doc, name, title)) => (doc, Some(format!("#{name}")), Some(title)),
                None => return no_such_place("SetLink"),
            },
        };
        /* The bookmark a heading needs is minted in the body; the story being
        edited is read from the tree that has it. */
        let story = self.active_story.part();
        let tree = match &story {
            None => base.clone(),
            Some(part) => match base.story_tree(part) {
                Some(tree) => tree,
                None => return self.story_vanished(),
            },
        };
        /* Issue #862 — over a selected prompt the link goes into the emptied
        control, in the look of the control's text. */
        let prompt = address
            .as_ref()
            .and_then(|_| self.selected_placeholder(&tree))
            .and_then(|(start, end)| {
                let look = content_controls::placeholder_replacement_style(&tree, &start, &end);
                let (tree, at) = content_controls::clear_placeholder(&tree, &start, &end)?;
                Some((tree, to_engine_pos(at), look))
            });
        let (tree, scope, look) = match prompt {
            Some((tree, at, look)) => {
                let scope = tree.link_scope(Some(&at), &[]);
                (tree, scope, look)
            }
            None => {
                let scope = self.link_scope(&tree);
                (tree, scope, None)
            }
        };
        let Some(scope) = scope else {
            return Event::error_kind(
                bridge::ErrorKind::NotInParagraph,
                "SetLink: the caret is in no paragraph",
            );
        };
        let at_caret = match &scope {
            engine::LinkScope::Text { path, lo, hi } if lo == hi => Some(BridgeLogicalPos {
                path: engine_to_bridge_path(path.clone()),
                offset: *lo,
            }),
            _ => None,
        };
        if address.is_none() && !matches!(scope, engine::LinkScope::Link { .. }) {
            return Event::error_kind(
                bridge::ErrorKind::InvalidArgument,
                "SetLink: a new link needs an address",
            );
        }
        let text = text
            .filter(|t| !t.is_empty())
            .or_else(|| at_caret.as_ref().and(title));
        /* A link typed into an empty paragraph does what text typed there
        does: it decides the direction (issue #731) and the mark's formatting
        (issue #293). */
        let shown = text.as_deref().or(address.as_deref()).unwrap_or_default();
        let typed = at_caret
            .as_ref()
            .and_then(|at| typed_direction_at(&tree, &at.path, shown));
        let was_empty = at_caret
            .as_ref()
            .is_some_and(|at| paragraph_is_empty(&tree, at));
        let date = self.tracking_changes.then(|| self.current_review_date());
        let review = self.review_stamp(date.as_deref());
        let look = look.map(engine::TypingFormat::from);
        let edit = engine::LinkEdit {
            address: address.as_deref(),
            text: text.as_deref(),
            typing: self.pending_format.as_ref().or(look.as_ref()),
        };
        let Some((mut edited, caret)) = tree.try_set_link(&scope, edit, review) else {
            return self.selection_changed();
        };
        if let Some(at) = &at_caret {
            edited = with_typed_direction(edited, &at.path, &at.path, typed, review);
            if was_empty {
                let path = bridge_to_engine_path(at.path.clone());
                edited = edited.mark_follows_text(&path, review);
            }
        }
        /* Issue #903 — a picture stays selected. No text moved, in review
        mode neither: a link over an object is changed in place. */
        let kept = text.is_none() && self.object_is_selected();
        self.commit_link_edit(&base, edited, (!kept).then_some(caret))
    }

    /// `Command::RemoveLink`.
    pub(crate) fn do_remove_link(&mut self) -> Event {
        let base = self.undo.current().clone();
        let tree = self.selection_doc();
        let date = self.tracking_changes.then(|| self.current_review_date());
        let removed = self
            .link_scope(&tree)
            .and_then(|scope| tree.try_remove_links(&scope, self.review_stamp(date.as_deref())));
        let kept = self.object_is_selected();
        match removed {
            Some((edited, caret)) => self.commit_link_edit(&base, edited, caret.filter(|_| !kept)),
            None => self.selection_changed(),
        }
    }

    /// Commit `edited`, a changed copy of the tree the selection addresses, as
    /// one undo step; in a story it goes back into its part of `base`
    /// ([`write_story`]). `caret` collapses the selection there; `None` keeps
    /// it (no text moved).
    pub(crate) fn commit_link_edit(
        &mut self,
        base: &DocumentTree,
        edited: DocumentTree,
        caret: Option<EnginePos>,
    ) -> Event {
        let doc = match self.active_story.part() {
            None => edited,
            Some(part) => write_story(base, &part, &edited),
        };
        /* Issue #862 — text put into a control by hand. */
        let doc = match &caret {
            Some(at) => self.settle_live_story(doc, &to_bridge_pos(at.clone())).0,
            None => doc,
        };
        self.push_edit(doc);
        if let Some(at) = caret {
            let at = self.with_selection_doc(|d| clamp_pos(d, to_bridge_pos(at)));
            self.caret_affinity = CaretAffinity::default();
            self.selection = Some(SelectionState {
                anchor: at.clone(),
                caret: at,
                ideal_x: None,
                kind: SelectionKind::Linear,
            });
        }
        self.dirty.invalidate(full_page_rect(self.scale()));
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        self.selection_changed()
    }
}

/// The document with a bookmark at `place`, the bookmark's name and the text a
/// link to it shows; `None` when the document has no such place.
fn link_place(
    doc: DocumentTree,
    place: bridge::DocumentPlace,
) -> Option<(DocumentTree, String, String)> {
    match place {
        bridge::DocumentPlace::Bookmark { name } => {
            /* The link says the name as the bookmark does: found here in any
            case, it must be found by every other reader of the file too. */
            let (_, mark) = doc.anchor_place(&name)?;
            Some((doc, mark.name.clone(), mark.name))
        }
        bridge::DocumentPlace::Heading { path } => {
            let path = bridge_to_engine_path(path);
            let (doc, name) = doc.with_place_bookmark(&path)?;
            let title = doc.place_title(&StoryRef::body(), &EnginePos { path, offset: 0 });
            let title = title.unwrap_or_else(|| name.clone());
            Some((doc, name, title))
        }
        bridge::DocumentPlace::Comment { .. } => None,
    }
}

fn no_such_place(command: &str) -> Event {
    Event::error_kind(
        bridge::ErrorKind::NoSuchTarget,
        format!("{command}: the document has no such place"),
    )
}

/* ---- finding and following (issue #149) ------------------------------ */

impl Engine {
    /// `link` of the paragraph at `path` as the shell shows it.
    fn link_info(
        &self,
        path: &EngineBlockPath,
        link: &engine::ParagraphLink,
        rect: Option<BridgeRect>,
    ) -> bridge::LinkInfo {
        use bridge::LinkDestination as To;
        let doc = self.undo.current();
        let destination = match link.address.strip_prefix('#') {
            Some(name) => match doc.anchor_place(name) {
                Some((story, place)) => To::Place {
                    name: name.to_owned(),
                    title: doc.place_title(&story, &place.start),
                },
                None => To::Missing,
            },
            None => match engine::openable_url(&link.address) {
                Some(url) => To::Url {
                    url: url.to_owned(),
                },
                None => To::Blocked,
            },
        };
        bridge::LinkInfo {
            path: engine_to_bridge_path(path.clone()),
            start: link.start,
            end: link.end,
            address: link.address.clone(),
            destination,
            tooltip: link.tooltip.clone(),
            rect,
            reference: link.is_reference(),
        }
    }

    /// `SelectionChanged.link_at_caret`: the link or cross-reference a
    /// collapsed caret touches, or the selected picture is in or has itself
    /// (issue #894).
    pub(crate) fn link_at_caret(
        &self,
        geom: &[LineGeom],
        sel: &SelectionState,
    ) -> Option<bridge::LinkInfo> {
        if matches!(sel.kind, SelectionKind::Object { .. }) {
            let (at, _) = ordered(sel.anchor.clone(), sel.caret.clone());
            let path = bridge_to_engine_path(at.path.clone());
            let link = self.link_over(&path, at.offset)?;
            let rect = self.picture_at(&at).map(|im| picture_box(&im));
            return Some(self.link_info(&path, &link, rect));
        }
        if sel.anchor != sel.caret {
            return None;
        }
        let path = bridge_to_engine_path(sel.caret.path.clone());
        let link = self.with_selection_doc(|d| {
            let p = d.paragraph_at_path(&path)?;
            p.followed_touching(sel.caret.offset)
        })?;
        let rect = caret_line(geom, &sel.caret, self.caret_line_hint)
            .and_then(|line| rect_on_line(line, (link.start, link.end)));
        Some(self.link_info(&path, &link, rect))
    }

    /// `Command::ResolveLinkAtPoint`.
    pub(crate) fn do_resolve_link_at_point(&mut self, page: u32, at: BridgePoint) -> Event {
        let _display = self.display_scope();
        let target_y = Some(self.lazy_layout.min_target_y * self.scale());
        if let Err(e) = self.ensure_layout_snapshot(self.scale(), false, target_y) {
            return *e;
        }
        /* Read the story under the point through the geometry every other
        lookup uses; nothing is entered. */
        let under = self.story_under(page, at);
        let story = under.part().unwrap_or_default();
        let active = std::mem::replace(&mut self.active_story, under);
        let under = self.link_under(page, at);
        self.active_story = active;
        match under {
            Ok(None) => Event::LinkTarget {
                link: None,
                note: None,
            },
            Ok(Some((mut link, note))) => {
                if let Some(link) = &mut link {
                    self.link_out(&story, link);
                }
                let note = note.map(|(anchor, rect)| bridge::NoteTip {
                    text: self.note_tip(anchor),
                    endnote: anchor.kind == engine::NoteKind::Endnote,
                    rect,
                });
                Event::LinkTarget { link, note }
            }
            Err(e) => *e,
        }
    }

    /// The story a click at `at` of `page` would reach
    /// ([`Self::do_place_caret_at_point`]).
    fn story_under(&self, page: u32, at: BridgePoint) -> StoryTarget {
        if let Some(addr) = self.text_box_at_point(page, at) {
            return self.box_story(addr, page);
        }
        if let Some(band) = self.active_story.band() {
            return band.story();
        }
        match self.note_entry_at(page, at) {
            Some(anchor) => StoryTarget::Note {
                kind: anchor.kind,
                id: anchor.id as i32,
                page,
                section_block: self.note_reference_block(anchor),
            },
            None => StoryTarget::Body,
        }
    }

    /// The link or cross-reference over byte `at` of the paragraph at `path`
    /// of the active story.
    fn link_over(&self, path: &EngineBlockPath, at: u32) -> Option<engine::ParagraphLink> {
        self.with_selection_doc(|d| {
            let links = d.paragraph_at_path(path)?.followed_links();
            links.into_iter().find(|l| l.start <= at && at < l.end)
        })
    }

    /// Whether the picture `im` is one of the active story.
    fn in_live_story(&self, im: &bridge::ImageRect) -> bool {
        let live = self.bridge_story_ref().map(|s| (s.area, s.rid));
        live == im.story_area.map(|area| (area, im.story_rid.clone()))
    }

    /// The laid-out picture at `at` of the active story.
    fn picture_at(&self, at: &BridgeLogicalPos) -> Option<bridge::ImageRect> {
        let pages = match self.bridge_story_ref() {
            Some(story) => Some(story.page as usize..story.page as usize + 1),
            None => self.layout_snapshot.borrow().as_ref()?.pages_at(&at.path),
        };
        let is_it = |im: &bridge::ImageRect| {
            im.at == at.offset && im.path == at.path && self.in_live_story(im)
        };
        let find = |pages| self.image_geometry_on(pages).ok()?.into_iter().find(is_it);
        (pages.and_then(|pages| find(Some(pages)))).or_else(|| find(None))
    }

    /// Issue #894 — the link of the floating picture of the active story that a
    /// press at `(x, y)` of `page` takes, and whether the picture lies behind
    /// the text. One in the line of text is found with its line.
    fn link_of_float_under(
        &self,
        page: usize,
        (x, y): (f32, f32),
    ) -> Result<Option<(bridge::LinkInfo, bool)>, Box<Event>> {
        let pictures = self.image_geometry_on(Some(page..page + 1))?;
        let hit = (pictures.into_iter()).rfind(|im| on_picture(im, x, y) && self.in_live_story(im));
        Ok(hit.filter(|im| im.floating).and_then(|im| {
            let path = bridge_to_engine_path(im.path.clone());
            let link = self.link_over(&path, im.at)?;
            let behind = im.wrap == Some(bridge::ImageWrapMode::BehindText);
            Some((self.link_info(&path, &link, Some(picture_box(&im))), behind))
        }))
    }

    /// What of the active story is at `at` of `page`: the link of a picture over
    /// the text in front of the link, cross-reference or note's reference in the
    /// text there, that of a picture behind the text after them.
    fn link_under(&self, page: u32, at: BridgePoint) -> Result<Option<Under>, Box<Event>> {
        let page_top = {
            let snap = self.layout_snapshot.borrow();
            let pages = snap.as_ref().map_or(&[][..], |s| &s.pages);
            if page as usize >= pages.len() {
                return Ok(None);
            }
            let gap = render::scene::PAGE_GAP_PT * self.scale();
            let above = pages.iter().take(page as usize);
            above.map(|p| p.size.height + gap).sum::<f32>()
        };
        let (x, y) = (at.x, at.y + page_top);
        let picture = match self.link_of_float_under(page as usize, (x, y))? {
            Some((link, false)) => return Ok(Some((Some(link), None))),
            behind => behind.map(|(link, _)| link),
        };
        let (link, note) = self.text_under((x, y))?;
        Ok(Some((link.or(picture), note)))
    }

    /// The link or cross-reference of the active story over the character or
    /// the in-line picture at `(x, y)`, and the note whose reference that is.
    fn text_under(&self, (x, y): (f32, f32)) -> Result<Under, Box<Event>> {
        let geom = self.geometry_at_point(BridgePoint { x, y })?;
        let Some(line) = nearest_line(&geom, x, y) else {
            return Ok((None, None));
        };
        let (x, y) = line.local(x, y);
        let Some(byte) = char_start_under_x(line, x).filter(|_| on_line(line, y)) else {
            return Ok((None, None));
        };
        let path = bridge_to_engine_path(line.path.clone());
        let rect = |start, end| rect_on_line(line, (start, end));
        let link = self.link_over(&path, byte);
        let link = link.map(|l| self.link_info(&path, &l, rect(l.start, l.end)));
        let note = self
            .with_selection_doc(|d| note_nav::reference_at(d.paragraph_at_path(&path)?, byte))
            .map(|anchor| (anchor, rect(byte, byte + note_nav::MARK)));
        Ok((link, note))
    }

    /// The story `place` is in, and what it covers.
    fn place_range(
        &self,
        place: &bridge::DocumentPlace,
    ) -> Option<(StoryRef, EnginePos, EnginePos)> {
        let doc = self.undo.current();
        match place {
            bridge::DocumentPlace::Bookmark { name } => {
                let (story, mark) = doc.anchor_place(name)?;
                Some((story, mark.start, mark.end))
            }
            bridge::DocumentPlace::Heading { path } => {
                let path = bridge_to_engine_path(path.clone());
                doc.paragraph_at_path(&path)?;
                let at = EnginePos { path, offset: 0 };
                Some((StoryRef::body(), at.clone(), at))
            }
            bridge::DocumentPlace::Comment { id } => doc.comment_place(*id),
        }
    }

    /// `Command::GoToPlace`. When there is no way to the place, nothing has
    /// moved.
    pub(crate) fn do_go_to_place(&mut self, place: bridge::DocumentPlace, select: bool) -> Event {
        let laid_out = self.lazy_layout.min_target_y;
        let mut flushed = false;
        let (start, end, entry) = loop {
            let Some((story, start, end)) = self.place_range(&place) else {
                return no_such_place("GoToPlace");
            };
            if self.live_story() == story {
                break (start, end, None);
            }
            let entry = if can_enter(&story) {
                self.story_entry(&story)
            } else {
                Ok(None)
            };
            match entry {
                Err(e) => return *e,
                Ok(None) => {
                    return Event::error_kind(
                        bridge::ErrorKind::UnsupportedHere,
                        "GoToPlace: no page shows the place, or the caret cannot be put there yet",
                    );
                }
                /* Issue #728 — the composition commits in the story it is
                in; the text it adds can move the place. */
                Ok(Some(_)) if self.composition.is_some() && !flushed => {
                    self.flush_composition_for_story_switch();
                    flushed = true;
                }
                Ok(Some(entry)) => break (start, end, Some(entry)),
            }
        };
        let switched = entry.is_some();
        if let Some(entry) = entry {
            self.enter_story(entry);
        }
        /* The caret is the end that is revealed: where the place begins. */
        let start = to_bridge_pos(start);
        let range = BridgeLogicalRange {
            end: if select {
                to_bridge_pos(end)
            } else {
                start.clone()
            },
            start: start.clone(),
        };
        let reply = self.do_set_selection(range, start.clone());
        /* Another story is on screen: painted anew. */
        let laid_out = if switched { f32::NAN } else { laid_out };
        self.arrived(&start, laid_out, reply)
    }

    /// The caret has jumped to `at` (`reply`). The rest of the way as an arrow
    /// key goes it ([`Self::do_move_caret_reaching`]): the place may be on a
    /// page that was not laid out (`laid_out`: how far the layout reached before
    /// the jump). A hidden paragraph is on none (issue #857): the caret rests in
    /// the next one that shows.
    pub(crate) fn arrived(&mut self, at: &BridgeLogicalPos, laid_out: f32, reply: Event) -> Event {
        let reached = self.lazy_nav_reach_pos(&self.settled_pos(at));
        self.arrived_there(reached, laid_out, reply)
    }

    /// [`Self::arrived`] where the caret is now. An edit leaves it in the stored
    /// document, and the page may show another one (`review_view.rs`).
    pub(crate) fn caret_arrived(&mut self, laid_out: f32, reply: Event) -> Event {
        let reached = self.in_view(|e| match e.selection.as_ref().map(|s| s.caret.clone()) {
            Some(caret) => e.lazy_nav_reach_pos(&e.settled_pos(&caret)),
            None => Ok(false),
        });
        self.arrived_there(reached, laid_out, reply)
    }

    fn arrived_there(
        &mut self,
        reached: Result<bool, Box<Event>>,
        laid_out: f32,
        reply: Event,
    ) -> Event {
        match reached {
            Ok(false) if self.lazy_layout.min_target_y == laid_out => reply,
            Ok(_) => match self.maybe_repaint_result() {
                Ok(_) => self.selection_changed(),
                Err(e) => *e,
            },
            Err(e) => *e,
        }
    }
}
