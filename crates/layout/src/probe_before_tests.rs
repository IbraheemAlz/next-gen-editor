//! How a line read its text before issue #1293, kept word for word: the
//! yardstick for [`Probe::opening`] and
//! [`crate::paragraph::char_break_fit_width`].

use super::*;

thread_local! {
    /// Lines are filled the way they were before the issue.
    pub(crate) static AS_BEFORE: Cell<bool> = const { Cell::new(false) };
}

impl Probe<'_, '_> {
    pub(crate) fn overflows_before(&self, line: usize, from: usize, to: usize, room: f32) -> bool {
        if to - from <= LONG_PIECE {
            return false;
        }
        let ink = self.ink_end(from, to);
        ink - from > LONG_PIECE && self.opening_before(line, from..ink, room).overflows(room)
    }

    pub(crate) fn opening_before(
        &self,
        line: usize,
        piece: Range<usize>,
        room: f32,
    ) -> Rc<Opening> {
        if let Some((of, last)) = &*self.opening.borrow()
            && (*of, last.range.start) == (line, piece.start)
            && last.range.end <= piece.end
            && last.overflows(room)
        {
            return Rc::clone(last);
        }
        let text = self.cfg.text;
        let mut len = self.pace_before.get().max(LONG_PIECE / 8);
        let opening = loop {
            let end = piece.start.saturating_add(len).min(piece.end);
            let end = (end..piece.end)
                .find(|&at| text.is_char_boundary(at))
                .unwrap_or(piece.end);
            let opening = self.measured_before(line, piece.start..end);
            if end == piece.end || opening.overflows(room) {
                break Rc::new(opening);
            }
            len = len.saturating_mul(2);
        };
        if let Some(stop) = opening.stops.get(opening.within(room) + UNSETTLED) {
            let took = stop.at - piece.start;
            self.pace_before.set(took + took / 8);
        }
        *self.opening.borrow_mut() = Some((line, Rc::clone(&opening)));
        opening
    }

    fn measured_before(&self, line: usize, piece: Range<usize>) -> Opening {
        let cfg = self.cfg;
        let mut clusters = Vec::new();
        for (part, direction, lead) in self.parts(line, piece.clone()) {
            measure_clusters(cfg, part, direction, lead, &mut clusters);
        }
        let mut clusters = clusters.into_iter().peekable();
        let mut width = 0.0;
        let stops = grapheme_boundaries(&cfg.text[piece.clone()])
            .skip(1)
            .map(|at| piece.start + at)
            .take_while(|&at| at < piece.end)
            .map(|at| {
                while let Some(glyph) = clusters.next_if(|g| g.at < at) {
                    width += glyph.advance;
                }
                Stop {
                    at,
                    width,
                    cut: false,
                    ends_clean: false,
                    begins_clean: false,
                }
            })
            .collect();
        Opening {
            range: piece,
            stops,
        }
    }
}
