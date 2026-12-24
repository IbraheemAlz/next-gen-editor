//! Issue #1337 — a letter in a header or footer.
//!
//! The part stands on every page that shows it. It changes nothing else there
//! as long as the text of the page keeps its room and the part's objects stay
//! where they are: then the pages of the last layout get the new part, each
//! with its own number in it, and so does every point from which the flow goes
//! on. Where the text has to give way, nothing is reused.

use super::*;
use layout::{BandPlace, HeaderBands, HeaderFooterBox, band_frame_page};

/// The parts whose text changed, each laid out once for the pages of a
/// geometry.
struct NewBands<'a> {
    engine: &'a Engine,
    inputs: &'a Inputs,
    /// What the last layout was made of.
    was: DocumentTree,
    /// The headers (`true`) and footers, by relationship id.
    parts: Vec<(bool, String)>,
    fonts: FontStack,
    made: Vec<(PaginatorGeometry, bool, String, Option<HeaderFooterBox>)>,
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
        f32::from_bits(self.inputs.scale)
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
    ) -> Option<&Option<HeaderFooterBox>> {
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
                        &self.fonts,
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
                self.made.push((*on, header, rid.to_string(), now));
                self.made.len() - 1
            }
        };
        Some(&self.made[at].3)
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
            let blocks = band.as_ref().map(|b| b.blocks.clone());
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
                    let band = self.on(&on, header, &rid)?.clone();
                    self.show(page, header, band, pass.total);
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
    fn show(
        &self,
        page: &mut PageBox,
        header: bool,
        mut band: Option<HeaderFooterBox>,
        total: usize,
    ) {
        let number = page.decor.number.clone().map(|s| (page.page_number, s));
        let env = self.engine.field_env();
        let env = env.with_page(number, Some(total as u32));
        if let Some(band) = &mut band {
            band.evaluate_fields(&env.with_texts(page.decor.texts.clone()));
        }
        match header {
            true => page.header = band,
            false => page.footer = band,
        }
        let sctx = StyleContext::of(&self.inputs.doc).with_note_markers(&self.inputs.markers);
        let mut cache = self.engine.layout_cache.borrow_mut();
        let mut relay = field_layout::Relay {
            fonts: &self.fonts,
            cfg: &self.inputs.cfg,
            scale: self.scale(),
            cache: &mut cache,
            live: &self.inputs.live,
            note: None,
            wanted: Vec::new(),
        };
        reshape_band(page, header, sctx, &mut relay);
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
                *band = self.on(on, header, &rid)?.clone();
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
            fonts: self.font_stack(&reuse.inputs.cfg.font_id),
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
