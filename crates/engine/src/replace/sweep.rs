//! Issue #1036 — Replace All with Track Changes on goes through a paragraph
//! once, however many matches it has.
//!
//! What replacing ONE match records is defined by
//! [`Paragraph::tracked_replace`], and it depends on little: the match, the
//! character in front of it and the ranges that touch the two. So the sweep
//! hands it a WINDOW, a paragraph of just that. A range that goes on past
//! the window ends in its margin, where one character stands for one offset
//! of the real paragraph: what was equal stays equal, what was in front
//! stays in front. The sweep runs back to front, as the matches are replaced
//! one at a time; a range is taken up where it ends and put down where it
//! begins.

use super::{Paragraph, ReviewStamp, STALE_TEXT_LEN, tracked};
use crate::text_remap::{RangeOverlay, TextEdit};
use crate::{
    Field, Hyperlink, InlineObject, MarkerRole, Revision, SourceMarker, SourceMarkup, SourceRun,
    SpanStyle, StyleRun,
};

/// An offset from here on is counted from the END of the text: behind the
/// sweep that is what no longer changes. In front of it nothing has changed
/// yet, there an offset is itself.
const FROM_END: u32 = 1 << 31;

/// Offset `at` of a text of `len` bytes, counted from its end.
fn from_end(at: u32, len: u32) -> u32 {
    u32::MAX - (len - at)
}

/// Where the kept offset `at` is in the text, now `len` bytes long.
fn now(at: u32, len: u32) -> u32 {
    if at < FROM_END {
        at
    } else {
        len - (u32::MAX - at)
    }
}

macro_rules! ranges {
    ($($kind:ty: $start:ident, $end:ident;)*) => {$(
        impl RangeOverlay for $kind {
            fn range(&self) -> (u32, u32) {
                (self.$start, self.$end)
            }
            fn set_range(&mut self, start: u32, end: u32) {
                (self.$start, self.$end) = (start, end);
            }
        }
    )*};
}

ranges! {
    StyleRun: start, end;
    SourceRun: start, end;
    Field: start, end;
    InlineObject: at, at;
    SourceMarker: at, at;
}

/// The ranges of one kind, while the sweep is on.
struct Lane<T> {
    /// In front of the sweep, by where they end.
    ahead: Vec<T>,
    /// At the match in hand, in the same order.
    near: Vec<T>,
    /// Behind it, the last one first.
    done: Vec<T>,
}

impl<T: RangeOverlay> Lane<T> {
    fn new(mut ahead: Vec<T>) -> Self {
        crate::sort::by_key(&mut ahead, |r| r.range().1);
        Self {
            ahead,
            near: Vec::new(),
            done: Vec::new(),
        }
    }

    /// The sweep goes on to `[from, to]` of a text now `len` bytes long.
    fn reach(&mut self, from: u32, to: u32, len: u32) {
        let first = self.ahead.partition_point(|r| r.range().1 < from);
        let mut near = self.ahead.split_off(first);
        near.append(&mut self.near);
        let keep = |at: u32| match now(at, len) {
            at if at > to => from_end(at, len),
            at => at,
        };
        let mut passed = Vec::new();
        for mut r in near {
            let (start, end) = r.range();
            r.set_range(keep(start), keep(end));
            if keep(start) < FROM_END {
                self.near.push(r);
            } else {
                passed.push(r);
            }
        }
        self.done.extend(passed.into_iter().rev());
    }

    /// The offsets the ranges at hand start and end at.
    fn offsets(&self) -> impl Iterator<Item = u32> + '_ {
        self.near.iter().flat_map(|r| {
            let (start, end) = r.range();
            [start, end]
        })
    }

    /// The ranges at hand, as they lie in `window`.
    fn enter(&mut self, window: &Window) -> Vec<T> {
        let mut near = std::mem::take(&mut self.near);
        for r in &mut near {
            let (start, end) = r.range();
            r.set_range(window.inside(start), window.inside(end));
        }
        near
    }

    /// `near` comes back from `window`, whose text is `len` bytes long now.
    fn leave(&mut self, window: &Window, len: u32, mut near: Vec<T>) {
        for r in &mut near {
            let (start, end) = r.range();
            r.set_range(window.outside(start, len), window.outside(end, len));
        }
        self.near = near;
    }

    /// All of them, in a text of `len` bytes, by where they start.
    fn finish(self, len: u32) -> Vec<T> {
        let mut all = self.ahead;
        all.extend(self.near);
        all.extend(self.done.into_iter().rev());
        for r in &mut all {
            let (start, end) = r.range();
            r.set_range(now(start, len), now(end, len));
        }
        crate::sort::by_key(&mut all, |r| r.range().0);
        all
    }
}

/// Offsets `[from, to]` of the paragraph, and what the margins stand for.
struct Window {
    left: Vec<u32>,
    from: u32,
    to: u32,
    right: Vec<u32>,
}

impl Window {
    fn new(from: u32, to: u32, offsets: impl Iterator<Item = u32>) -> Self {
        let (mut left, mut right) = (Vec::new(), Vec::new());
        for at in offsets {
            if at < from {
                left.push(at);
            } else if at > to {
                right.push(at);
            }
        }
        for margin in [&mut left, &mut right] {
            margin.sort_unstable();
            margin.dedup();
        }
        Self {
            left,
            from,
            to,
            right,
        }
    }

    fn inside(&self, at: u32) -> u32 {
        let index = |margin: &[u32]| margin.partition_point(|o| *o < at) as u32;
        let left = self.left.len() as u32;
        if at < self.from {
            index(&self.left)
        } else if at <= self.to {
            left + (at - self.from)
        } else {
            left + (self.to - self.from) + 1 + index(&self.right)
        }
    }

    /// Back again, from a window whose text is `len` bytes long now.
    fn outside(&self, at: u32, len: u32) -> u32 {
        let (left, right) = (self.left.len() as u32, self.right.len() as u32);
        let end = len - right;
        if at < left {
            self.left[at as usize]
        } else if at <= end {
            self.from + (at - left)
        } else {
            self.right[(at - end - 1) as usize]
        }
    }

    /// `text` between the margins.
    fn text(&self, text: &str) -> String {
        let mut out = String::with_capacity(self.left.len() + text.len() + self.right.len());
        out.extend(std::iter::repeat_n('x', self.left.len()));
        out.push_str(text);
        out.extend(std::iter::repeat_n('x', self.right.len()));
        out
    }
}

/// Every range of the paragraph.
struct Lanes {
    spans: Lane<StyleRun>,
    links: Lane<Hyperlink>,
    revisions: Lane<Revision>,
    fields: Lane<Field>,
    objects: Lane<InlineObject>,
    runs: Lane<SourceRun>,
    markers: Lane<SourceMarker>,
}

/// The same for each kind of range.
macro_rules! each {
    ($lanes:expr, $lane:ident => $what:expr) => {{
        let Lanes {
            spans,
            links,
            revisions,
            fields,
            objects,
            runs,
            markers,
        } = $lanes;
        {
            let $lane = spans;
            $what
        }
        {
            let $lane = links;
            $what
        }
        {
            let $lane = revisions;
            $what
        }
        {
            let $lane = fields;
            $what
        }
        {
            let $lane = objects;
            $what
        }
        {
            let $lane = runs;
            $what
        }
        {
            let $lane = markers;
            $what
        }
    }};
}

/// Whether a marker is what it is because of another one somewhere else: the
/// ends of a content control, and `_GoBack`, Word's mark of the last edit. A
/// paragraph with one of these is replaced in match by match.
fn has_a_far_half(marker: &SourceMarker) -> bool {
    matches!(
        marker.role,
        MarkerRole::Open { .. } | MarkerRole::Close { .. }
    ) || marker.xml.windows(7).any(|w| w == b"_GoBack")
}

impl Paragraph {
    /// [`Paragraph::tracked_replace`] for each of `changes` (ascending,
    /// disjoint), the last one first. The edits made, in that order.
    pub(crate) fn tracked_replace_all(
        &mut self,
        changes: &[(u32, u32, &str)],
        hidden: &[(u32, u32)],
        review: ReviewStamp<'_>,
    ) -> Vec<TextEdit> {
        let far = (self.source_markup.iter()).any(|m| m.markers.iter().any(has_a_far_half));
        if changes.len() < 2 || far || self.text.len() >= FROM_END as usize {
            return (changes.iter().rev())
                .flat_map(|c| self.tracked_replace(*c, hidden, review))
                .collect();
        }
        let old = std::mem::take(&mut self.text);
        let mut len = old.len() as u32;
        /* Source markup out of step with its text stays out of it. */
        let mut markup = self.source_markup.take();
        let in_step = markup.as_ref().is_some_and(|m| m.text_len == len);
        let (runs, markers) = match markup.as_deref_mut().filter(|_| in_step) {
            Some(m) => (std::mem::take(&mut m.runs), std::mem::take(&mut m.markers)),
            None => (Vec::new(), Vec::new()),
        };
        let mut lanes = Lanes {
            spans: Lane::new(std::mem::take(&mut self.spans)),
            links: Lane::new(std::mem::take(&mut self.hyperlinks)),
            revisions: Lane::new(std::mem::take(&mut self.revisions)),
            fields: Lane::new(std::mem::take(&mut self.fields)),
            objects: Lane::new(std::mem::take(&mut self.inline_objects)),
            runs: Lane::new(runs),
            markers: Lane::new(markers),
        };

        /* The new text, the last piece first. */
        let mut pieces: Vec<std::borrow::Cow<'_, str>> = Vec::with_capacity(2 * changes.len() + 1);
        let mut edits = Vec::with_capacity(2 * changes.len());
        let mut rest = old.len();
        for &(start, end, text) in changes.iter().rev() {
            let before = old[..start as usize].chars().next_back();
            let from = start - before.map_or(0, |c| c.len_utf8() as u32);
            each!(&mut lanes, lane => lane.reach(from, end, len));
            let offsets = (lanes.spans.offsets())
                .chain(lanes.links.offsets())
                .chain(lanes.revisions.offsets())
                .chain(lanes.fields.offsets())
                .chain(lanes.objects.offsets())
                .chain(lanes.runs.offsets())
                .chain(lanes.markers.offsets());
            let window = Window::new(from, end, offsets);
            let first = hidden.partition_point(|h| h.1 <= start);
            let hidden: Vec<(u32, u32)> = (hidden[first..].iter())
                .take_while(|h| h.0 < end)
                .map(|h| (window.inside(h.0.max(start)), window.inside(h.1.min(end))))
                .collect();
            let shown = window.text(&old[from as usize..end as usize]);
            let mut part = Paragraph {
                source_markup: in_step.then(|| {
                    Box::new(SourceMarkup {
                        text_len: shown.len() as u32,
                        runs: lanes.runs.enter(&window),
                        markers: lanes.markers.enter(&window),
                        ..SourceMarkup::default()
                    })
                }),
                text: shown,
                spans: lanes.spans.enter(&window),
                hyperlinks: lanes.links.enter(&window),
                revisions: lanes.revisions.enter(&window),
                fields: lanes.fields.enter(&window),
                inline_objects: lanes.objects.enter(&window),
                ..Paragraph::default()
            };
            let change = (window.inside(start), window.inside(end), text);
            let made = part.tracked_replace(change, &hidden, review);
            /* An edit says where it was made, in a window as long as it was
            then: always in the text between the margins. */
            let left = window.left.len() as u32;
            edits.extend(made.into_iter().map(|e| TextEdit {
                at: from + (e.at - left),
                ..e
            }));

            let now = part.text.len() as u32;
            lanes.spans.leave(&window, now, part.spans);
            lanes.links.leave(&window, now, part.hyperlinks);
            lanes.revisions.leave(&window, now, part.revisions);
            lanes.fields.leave(&window, now, part.fields);
            lanes.objects.leave(&window, now, part.inline_objects);
            if let Some(m) = part.source_markup {
                lanes.runs.leave(&window, now, m.runs);
                lanes.markers.leave(&window, now, m.markers);
            }
            let shown = window.left.len() + (start - from) as usize;
            let new = &part.text[shown..part.text.len() - window.right.len()];
            len = len - (end - start) + new.len() as u32;
            pieces.push(old[end as usize..rest].into());
            pieces.push(new.to_owned().into());
            rest = start as usize;
        }
        pieces.push(old[..rest].into());
        pieces.reverse();
        self.text = pieces.concat();

        self.spans = lanes.spans.finish(len);
        if changes.iter().any(|(_, _, text)| !text.is_empty()) {
            join_equal(&mut self.spans);
        }
        self.hyperlinks = lanes.links.finish(len);
        self.revisions = lanes.revisions.finish(len);
        self.fields = lanes.fields.finish(len);
        self.inline_objects = lanes.objects.finish(len);
        if let Some(m) = markup.as_deref_mut() {
            m.text_len = if in_step { len } else { STALE_TEXT_LEN };
            if in_step {
                m.runs = lanes.runs.finish(len);
                m.markers = lanes.markers.finish(len);
            }
        }
        self.source_markup = markup;
        self.dirty = true;
        /* A deletion parted at one match may meet one behind the next. */
        tracked::coalesce_deletions(self, review.author, review.date);
        edits
    }
}

/// Neighbours that look the same are one span, a plain one is none: what
/// formatting text comes to anywhere ([`Paragraph::set_style`]).
fn join_equal(spans: &mut Vec<StyleRun>) {
    let mut out: Vec<StyleRun> = Vec::with_capacity(spans.len());
    for s in spans.drain(..) {
        match out.last_mut() {
            _ if s.style == SpanStyle::default() => {}
            Some(last) if last.end == s.start && last.style == s.style => last.end = s.end,
            _ => out.push(s),
        }
    }
    *spans = out;
}
