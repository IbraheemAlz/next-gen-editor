//! Issue #1337 — a letter in a header or footer.
//!
//! The part stands on every page that shows it. It changes nothing else there
//! as long as the text of the page keeps its room and the part's objects stay
//! where they are: then the pages of the last layout get the new part, each
//! with its own number in it, and so does every point from which the flow goes
//! on. Where the text has to give way, nothing is reused.
//!
//! A number is another text on every page, which costs a line to shape. So a
//! page gets the part with what to do about its fields, and that is done when
//! somebody reads it ([`layout::BandBlocks`], issue #1379): of a hundred pages
//! the ones on the screen.

use super::*;
use crate::live_fields::LiveDoc;
use layout::{BandBlocks, BandPlace, HeaderBands, HeaderFooterBox, LayoutBlock, band_frame_page};
use std::sync::{Mutex, PoisonError};

/// What a part is laid out with on a page, for as long as one may be read.
struct OnPages {
    doc: DocumentTree,
    live: LiveDoc,
    markers: HashMap<engine::NoteAnchor, String>,
    fonts: FontStack,
    cfg: RenderConfig,
    scale: f32,
    /// What a field can ask, without the page.
    env: engine::FieldEnv,
    /// What of them is the same on every page.
    cache: Mutex<LayoutCache>,
}

impl OnPages {
    fn of(engine: &Engine, inputs: &Inputs) -> Self {
        Self {
            doc: inputs.doc.clone(),
            live: inputs.live.clone(),
            markers: inputs.markers.clone(),
            fonts: engine.font_stack(&inputs.cfg.font_id),
            cfg: inputs.cfg.clone(),
            scale: f32::from_bits(inputs.scale),
            env: engine.field_env(),
            cache: Mutex::new(LayoutCache::new()),
        }
    }

    /// The blocks of `band` at `place`, on the page `env` speaks of.
    fn lay_out(
        &self,
        band: &HeaderFooterBox,
        place: &BandPlace,
        env: &engine::FieldEnv,
    ) -> Vec<LayoutBlock> {
        #[cfg(test)]
        Tally::count(|t| t.shaped_bands += 1);
        let mut band = band.clone();
        band.evaluate_fields(env);
        let sctx = StyleContext::of(&self.doc).with_note_markers(&self.markers);
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        let mut relay = field_layout::Relay {
            fonts: &self.fonts,
            cfg: &self.cfg,
            scale: self.scale,
            cache: &mut cache,
            live: &self.live,
            note: None,
            wanted: Vec::new(),
        };
        without_layout_notes(|| {
            let mut shown = band_with_values(&band, place, sctx, &mut relay).unwrap_or(band);
            let shapes = shape_layout::ShapeContext {
                fonts: &self.fonts,
                cfg: &self.cfg,
                scale: self.scale,
                sctx,
                fields: Some(env),
            };
            shape_layout::show_values_in_band(&mut shown, &shapes);
            shown.blocks.into_vec()
        })
    }
}

/// The parts whose text changed, each laid out once for the pages of a
/// geometry.
struct NewBands<'a> {
    engine: &'a Engine,
    inputs: &'a Inputs,
    /// What the last layout was made of.
    was: DocumentTree,
    /// The headers (`true`) and footers, by relationship id.
    parts: Vec<(bool, String)>,
    on_pages: Arc<OnPages>,
    made: Vec<(
        PaginatorGeometry,
        bool,
        String,
        Option<Arc<HeaderFooterBox>>,
    )>,
}

/// The geometry `page` was laid out with: an even page has its margins the
/// other way round (issue #354).
fn geometry_of(page: &PageBox, mirrored: bool) -> PaginatorGeometry {
    PaginatorGeometry {
        width: page.size.width,
        height: page.size.height,
        margins: page.margins.for_page(page.page_number, mirrored),
        header_offset: page.header_offset,
        footer_offset: page.footer_offset,
        exact: page.decor.exact_margins,
    }
}

impl NewBands<'_> {
    fn scale(&self) -> f32 {
        self.on_pages.scale
    }

    fn mirrored(&self) -> bool {
        self.inputs.doc.settings.mirror_margins
    }

    /// Whether `band` shows one of the parts, and which.
    fn part_of(&self, header: bool, band: &Option<HeaderFooterBox>) -> Option<String> {
        let rid = band.as_ref()?.source_rid.as_deref()?;
        self.changed(header, rid).then(|| rid.to_string())
    }

    fn changed(&self, header: bool, rid: &str) -> bool {
        self.parts.iter().any(|(h, r)| *h == header && r == rid)
    }

    /// The part as it stands on the pages of `on` from now on. `None` when
    /// their text has to give way.
    fn on(
        &mut self,
        on: &PaginatorGeometry,
        header: bool,
        rid: &str,
    ) -> Option<Option<Arc<HeaderFooterBox>>> {
        let known = |(g, h, r, _): &(_, bool, String, _)| g == on && *h == header && r == rid;
        let at = match self.made.iter().position(known) {
            Some(at) => at,
            None => {
                let doc = &self.inputs.doc;
                let sctx = StyleContext::of(doc).with_note_markers(&self.inputs.markers);
                let edited = self.engine.edited_part() == Some((header, rid));
                let cache = &mut self.engine.layout_cache.borrow_mut();
                let mut lay = |doc: &DocumentTree| {
                    band_of(
                        doc,
                        (header, rid),
                        on,
                        edited,
                        &self.on_pages.fonts,
                        &self.inputs.cfg,
                        self.scale(),
                        sctx,
                        cache,
                    )
                };
                let (was, now) = (lay(&self.was), lay(doc));
                if !self.leaves_the_text(on, header, &was, &now) {
                    return None;
                }
                self.made
                    .push((*on, header, rid.to_string(), now.map(Arc::new)));
                self.made.len() - 1
            }
        };
        Some(self.made[at].3.clone())
    }

    /// Whether the text has as much room with `now` as with `was`, and the
    /// objects of both stand at the same places. Which pages would show a part
    /// that had nothing to show is not known.
    fn leaves_the_text(
        &self,
        on: &PaginatorGeometry,
        header: bool,
        was: &Option<HeaderFooterBox>,
        now: &Option<HeaderFooterBox>,
    ) -> bool {
        let room = |band: &Option<HeaderFooterBox>| on.intrusion(band.as_ref(), header);
        let height = |band: &Option<HeaderFooterBox>| {
            band.as_ref().map_or(0.0, HeaderFooterBox::content_height)
        };
        let objects = |band: &Option<HeaderFooterBox>, page_number: u32| {
            let place = BandPlace {
                page_number,
                margins: on.margins.for_page(page_number, self.mirrored()),
                ..band_place(on, header, self.scale())
            };
            let blocks = band.as_ref().map(|b| b.blocks.to_vec());
            band_frame_page(blocks.unwrap_or_default(), &place).floats
        };
        let stay = |page_number| {
            let (then, here) = (objects(was, page_number), objects(now, page_number));
            /* A footer stands on its bottom edge: a higher one takes its
            objects up. */
            then == here && (then.is_empty() || header || height(was) == height(now))
        };
        (was.is_some() || now.is_none())
            && room(was).to_bits() == room(now).to_bits()
            && [1, 2].into_iter().all(stay)
    }

    /// Every part on the pages of every section that shows it.
    fn make(&mut self) -> Option<()> {
        let inputs = self.inputs;
        for (section, (headers, footers)) in inputs.sections.iter().zip(&inputs.bands) {
            let on = scaled_paginator_geometry(section, self.scale());
            for (header, refs) in [(true, headers), (false, footers)] {
                let slots = [&refs.default, &refs.first, &refs.even];
                for rid in slots.into_iter().flatten() {
                    if self.changed(header, rid) {
                        self.on(&on, header, rid)?;
                    }
                }
            }
        }
        Some(())
    }

    /// Put them on the pages of a pass and into its points.
    fn put(&mut self, pass: &mut Pass) -> Option<()> {
        for (i, page) in pass.pages.iter_mut().enumerate() {
            let mut shows_one = false;
            for header in [true, false] {
                let band = if header { &page.header } else { &page.footer };
                if let Some(rid) = self.part_of(header, band) {
                    let on = geometry_of(page, self.mirrored());
                    let band = self.on(&on, header, &rid)?;
                    let band = band.map(|band| self.shown(page, header, band, pass.total));
                    match header {
                        true => page.header = band,
                        false => page.footer = band,
                    }
                    shows_one = true;
                }
            }
            if !shows_one {
                continue;
            }
            page.decor.change_bars = Default::default();
            if let Some(facts) = pass.facts.get_mut(i) {
                facts.rename();
            }
            /* It may be the old part it is about. */
            if pass.page_notes.iter().any(|(page, _)| *page == i) {
                return None;
            }
        }
        /* As the last layout did it (`build_pages_with`). */
        if pass.framed {
            self.engine
                .mark_changed_lines(&mut pass.pages, &pass.paths, &self.was);
        }
        let mut known: Vec<(Arc<HeaderBands>, Arc<HeaderBands>)> = Vec::new();
        for point in &mut pass.points {
            for (on, header, bands) in point.flow.bands_mut() {
                let at = known.iter().position(|(was, _)| Arc::ptr_eq(was, bands));
                if at.is_none() {
                    known.push((Arc::clone(bands), self.bands_on(&on, header, bands)?));
                }
                *bands = Arc::clone(&known[at.unwrap_or(known.len() - 1)].1);
            }
        }
        Some(())
    }

    /// `band` on `page`, of `total`, with the values of its fields there. What
    /// it asks of the pages around for the first time is said behind the flow
    /// ([`Reuse::retitle`]).
    fn shown(
        &self,
        page: &PageBox,
        header: bool,
        band: Arc<HeaderFooterBox>,
        total: usize,
    ) -> HeaderFooterBox {
        let place = BandPlace::on(page, header);
        let number = page.decor.number.clone().map(|s| (page.page_number, s));
        let texts = page.decor.texts.clone();
        let on_pages = Arc::clone(&self.on_pages);
        HeaderFooterBox {
            source_rid: band.source_rid.clone(),
            blocks: BandBlocks::later(move || {
                let env = on_pages.env.with_page(number.clone(), Some(total as u32));
                on_pages.lay_out(&band, &place, &env.with_texts(texts.clone()))
            }),
        }
    }

    /// The bands of a section with the parts that changed.
    fn bands_on(
        &mut self,
        on: &PaginatorGeometry,
        header: bool,
        bands: &Arc<HeaderBands>,
    ) -> Option<Arc<HeaderBands>> {
        let mut now = (**bands).clone();
        for band in [&mut now.default, &mut now.first, &mut now.even] {
            if let Some(rid) = self.part_of(header, band) {
                *band = self.on(on, header, &rid)?.map(Arc::unwrap_or_clone);
            }
        }
        Some(Arc::new(now))
    }
}

impl Engine {
    /// The layout of `inputs`, made from the last one: the headers and footers
    /// whose text changed are put on its pages.
    pub(super) fn reuse(&self, inputs: Inputs, last: Option<LayoutMemory>) -> Reuse {
        let mut reuse = Reuse::new(inputs, last);
        self.renew_bands(&mut reuse);
        reuse
    }

    fn renew_bands(&self, reuse: &mut Reuse) {
        let parts = std::mem::take(&mut reuse.stale_parts);
        let was = reuse.was.take();
        let Some(was) = was.filter(|_| !parts.is_empty()) else {
            return;
        };
        let mut bands = NewBands {
            engine: self,
            inputs: &reuse.inputs,
            was,
            parts,
            on_pages: Arc::new(OnPages::of(self, &reuse.inputs)),
            made: Vec::new(),
        };
        let _ = drain_layout_notes();
        let mut passes = reuse.old.iter_mut().flatten();
        let put = bands
            .make()
            .and_then(|()| passes.try_for_each(|pass| bands.put(pass)));
        /* What a layout has to say about a header is kept with its flow. */
        if put.is_some() && drain_layout_notes().is_empty() {
            #[cfg(test)]
            Tally::count(|t| t.bands += 1);
        } else {
            reuse.change = None;
            reuse.old.clear();
        }
    }
}
