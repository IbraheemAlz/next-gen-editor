//! THE greedy line filler: how much of a paragraph one line takes.
//!
//! Both composers of [`crate::paragraph`] fill their lines here — the plain
//! one, line after line in the paragraph's column, and the float-wrap one
//! (issue #82), segment after segment of a band — so a line breaks by the
//! same rules beside a picture and away from it. The rules:
//!
//! * a line ends at a UAX #14 opportunity, and a segment (the text between
//!   two of them) fits when its INK does: the white space it ends with
//!   hangs past the margin (#702, [`segment_fits`]);
//! * a U+00AD is a line end only when the hyphen it then draws fits too
//!   (#335), and an overflowing word may hyphenate (#326);
//! * a justified line squeezes its spaces to take one more word (#1241,
//!   [`takes_by_squeezing`]), the paragraph's last line too: it ends where the
//!   word does, at the column's edge;
//! * a word longer than a whole line is cut inside, on a cluster boundary
//!   (#703, [`char_break_fit_width`]);
//! * a tab takes its REAL advance while the line is filled (#808), from the
//!   one tab rule ([`crate::tabs`]): a line breaks in front of a tab whose
//!   stop is out of reach, and never between a tab and the word behind it
//!   (#884): the two move on together, or the word is cut there;
//! * a line of a column of numbers leads in with a tab of its own (#882), the
//!   first line of a list item with the item's number (#885);
//! * a display formula (#858) has a line to itself and is as wide as that
//!   line, whatever a float or an indent leaves of it.
//!
//! Cost: every segment is measured once and its width added to the line's,
//! so a paragraph costs O(breaks) measurements, not the O(breaks²) of
//! measuring every growing prefix. The widths add up because an opportunity
//! falls on a space, where no ligature or cursive join crosses it; a pair a
//! face kerns there is reckoned with (`Probe::joint`, #912).
//! Of a segment longer than a line only the line's share is shaped (#1160,
//! [`crate::probe::Probe::opening`]): whatever a line asks of the text is
//! bounded by what it holds, never by what is left.
//!
//! Termination: every line takes at least one byte. It ends behind text it
//! holds, behind a tab it holds, in front of a tab that is not its first
//! byte, or inside a word past its first cluster. The one line that takes
//! none is a paragraph's first, when it only has room for the item's number.

use crate::boxes::{LineBox, LineHyphen};
use crate::break_rules::{NoteMark, line_opportunities, takes_by_squeezing};
use crate::hyphen::{
    append_break_hyphen, auto_hyphen_point, break_hyphen_advance, ends_at_soft_hyphen,
};
use crate::marker::MarkerLead;
use crate::paragraph::{
    InlineObjectInfo, InlineObjectInfoKind, ParagraphConfig, build_line, char_break_fit_width,
    ink_end, segment_fits,
};
#[cfg(test)]
use crate::probe::before;
use crate::probe::{LONG_PIECE, Probe};
use crate::tabs::{
    LineFrame, PlacedTab, Reach, TabAt, TabRules, apply_placed_tabs, pen_at, tabs_of,
};
use std::ops::Range;
use std::sync::Arc;

/// One composed line before it is positioned: the shaped box, and how it
/// was filled — what justification and alignment go by.
#[derive(Debug, Clone)]
pub(crate) struct ComposedLine {
    pub line: LineBox,
    /// The line WRAPPED: more text of its hard segment follows. Not the last
    /// line of the text or one a soft break ends. Only such a line is
    /// justified, and only its trailing white space hangs whole (#702).
    pub broke: bool,
    /// The width it was filled to, from its own leading edge.
    pub width: f32,
    /// Issue #808 — `width` reaches the trailing MARGIN: the line holds a
    /// custom tab stop past the trailing indent.
    pub to_margin: bool,
    /// The last tab on the line: justification only stretches the text
    /// behind it.
    pub last_tab: Option<PlacedTab>,
    /// The text is wider than the line: justification squeezes its spaces.
    pub squeezed: bool,
    /// Issue #882 — the room the line leaves in front of its text, along the
    /// reading direction: the tab of its own it leads in with, and the number
    /// in front of that.
    pub lead: f32,
    /// [`LineFit::needs`].
    pub needs: Option<f32>,
}

/// What [`LineFiller::fill`] settled on for one line.
#[derive(Debug, Clone)]
pub(crate) struct LineFit {
    /// The line's end (a paragraph byte).
    pub end: usize,
    hyphen: LineHyphen,
    tabs: Vec<PlacedTab>,
    width: f32,
    to_margin: bool,
    squeezed: bool,
    /// Issue #1071 — the line takes all the text up to `hi`, none of it a
    /// tab, and does so in every line at least this wide: each test it passed
    /// asked whether a part of this advance fits.
    needs: Option<f32>,
}

impl LineFit {
    /// Everything up to `hi` on one line, whatever its width: what a caller
    /// that must place the text falls back to. A line with its band to
    /// itself always takes text, so nothing reaches it.
    pub(crate) fn rest(hi: usize, frame: LineFrame) -> Self {
        LineFit {
            end: hi,
            hyphen: LineHyphen::None,
            tabs: Vec::new(),
            width: frame.width,
            to_margin: false,
            squeezed: false,
            needs: None,
        }
    }
}

/// The line being filled.
struct Filling {
    start: usize,
    /// Everything in front of this byte is on the line …
    placed: usize,
    /// … and this wide, the number it opens with included. The aligned tab
    /// the line ends with so far counts nothing: it gives way to its text.
    advance: f32,
    /// The last byte the line may end at.
    last_fit: usize,
    tabs: Vec<PlacedTab>,
    frame: LineFrame,
}

impl Filling {
    /// The line's width: a tab stop past the trailing indent takes the line
    /// to the trailing margin.
    fn width(&self) -> f32 {
        self.tabs
            .iter()
            .fold(self.frame.width, |w, tab| w.max(tab.limit))
    }

    /// Where the text starts: behind the tab the line leads in with.
    fn text_from(&self) -> f32 {
        lead_of(&self.tabs)
    }

    /// The line holds the item's number alone: `tab`, which leads in with it,
    /// has no room for the text.
    fn number_alone(mut self, tab: PlacedTab) -> LineFit {
        self.tabs = vec![tab.nothing()];
        LineFit {
            end: self.start,
            hyphen: LineHyphen::None,
            width: self.frame.width,
            to_margin: false,
            tabs: self.tabs,
            squeezed: false,
            needs: None,
        }
    }

    fn end(self, end: usize, hyphen: LineHyphen) -> LineFit {
        debug_assert!(end > self.start, "a line takes at least one byte");
        let width = self.width();
        LineFit {
            end,
            hyphen,
            width,
            to_margin: width > self.frame.width,
            tabs: self.tabs,
            squeezed: false,
            needs: None,
        }
    }
}

/// Where the text of a line starts that holds `tabs`: behind the one it leads
/// in with, if it does.
fn lead_of(tabs: &[PlacedTab]) -> f32 {
    tabs.first()
        .filter(|tab| tab.is_leading())
        .map_or(0.0, PlacedTab::text_from)
}

/// The filler of one paragraph: what every line of it is filled from,
/// resolved once per composition.
pub(crate) struct LineFiller<'c, 'a> {
    pub cfg: &'c ParagraphConfig<'a>,
    /// The paragraph's order (#706) and the widths of its text.
    pub probe: Probe<'c, 'a>,
    /// Where a line may end, over the whole text, ascending
    /// ([`line_opportunities`]).
    breaks: Vec<usize>,
    /// Every tab of the text, ascending, and the stops they choose from.
    tabs: Vec<TabAt>,
    rules: TabRules<'a>,
    /// The display formulas, ascending, each with the spaces behind it.
    displays: Vec<Range<usize>>,
}

impl<'c, 'a> LineFiller<'c, 'a> {
    /// `number` is the one that stands on the paragraph's first line.
    pub(crate) fn new(cfg: &'c ParagraphConfig<'a>, number: Option<MarkerLead>) -> Self {
        let notes = cfg.inline_objects.iter().filter_map(note_mark);
        let mut breaks = line_opportunities(cfg.text, notes);
        if !cfg.breaks.guides.is_empty() {
            breaks.retain(|&at| !cfg.breaks.inside_a_guided_word(at));
        }
        LineFiller {
            cfg,
            probe: Probe::new(cfg),
            breaks,
            tabs: tabs_of(cfg.text, cfg.inline_objects),
            rules: TabRules::of(cfg, number),
            displays: displays_of(cfg),
        }
    }

    /// Whether the text at `at` is a display formula: its line holds nothing
    /// else.
    pub(crate) fn stands_alone(&self, at: usize) -> bool {
        self.displays.binary_search_by_key(&at, |d| d.start).is_ok()
    }

    /// Where a line from `start` ends at the latest: in front of the next
    /// display formula, or behind the one it starts with.
    fn last_end(&self, start: usize, hi: usize) -> usize {
        let next = self.displays.partition_point(|d| d.end <= start);
        self.displays.get(next).map_or(hi, |d| {
            hi.min(if d.start > start { d.start } else { d.end })
        })
    }

    /// Fill ONE line from `start`, never past `hi` (the end of the hard
    /// segment). `whole` says the line has its band to itself: text that
    /// fits nowhere is then cut to fit. `None` — only for a line cut short
    /// by a float (`!whole`) — when not even its first word fits: the caller
    /// tries the next segment or band. `previous` are the lines above when
    /// the paragraph hyphenates automatically (the plain composer). A fit
    /// that ends at `start` is a list item's number without its text, which
    /// goes on below.
    pub(crate) fn fill(
        &self,
        start: usize,
        hi: usize,
        frame: LineFrame,
        whole: bool,
        previous: Option<&[ComposedLine]>,
    ) -> Option<LineFit> {
        let hi = self.last_end(start, hi);
        let mut f = Filling {
            start,
            placed: start,
            advance: 0.0,
            last_fit: start,
            tabs: Vec::new(),
            frame,
        };
        match self.rules.leading(start, frame) {
            Some(Reach::Stop(lead)) => {
                f.advance = lead.text_from();
                f.tabs.push(lead);
            }
            Some(Reach::Beyond { alone }) if whole => return Some(f.number_alone(alone)),
            Some(Reach::Beyond { .. }) => return None,
            None => {}
        }
        let mut width = f.width();
        let mut tabs = self.tabs[self.tabs.partition_point(|t| t.at < start)..]
            .iter()
            .copied()
            .peekable();
        /* The opportunities inside this line's text; its end is the last
        one — a range cut by a soft break has no UAX #14 opportunity there
        (the break comes after the separator), and its last word must wrap
        at its space too. */
        let first = self.breaks.partition_point(|&b| b <= start);
        let segments = self.breaks[first..]
            .iter()
            .copied()
            .take_while(|&b| b < hi)
            .chain(std::iter::once(hi));
        for b in segments {
            while f.placed < b {
                /* Issue #808 — a tab cuts its segment: the line may end on
                either side of it, whatever UAX #14 says. */
                let tab = tabs.next_if(|t| t.at < b);
                let to = tab.map_or(b, |t| t.at);
                if f.placed < to {
                    let room = self.room(&f, width);
                    if self.overflows(start, f.placed, to, room - f.advance) {
                        return self.wrap(f, to, room, whole, previous);
                    }
                    let advance = self.probe.advance(start, f.placed..to);
                    let fits = |f: &Filling| {
                        segment_fits(&self.probe, start, room, f.advance, f.placed, to, advance)
                    };
                    let mut taken = fits(&f);
                    if !taken && self.probe.kerns_spaces() {
                        f.advance = self.reach(&f, to) - advance;
                        taken = fits(&f);
                    }
                    if !taken {
                        if tab.is_none() && self.squeezes(&f, to, room) {
                            let mut fit = f.end(to, LineHyphen::None);
                            fit.squeezed = true;
                            return Some(fit);
                        }
                        return self.wrap(f, to, room, whole, previous);
                    }
                    f.advance += advance;
                    f.placed = to;
                    /* Issue #335 — a line may END right after a U+00AD only
                    when the hyphen it then draws fits too; the text still
                    continues past it at its natural (invisible) width. */
                    if tab.is_some()
                        || !ends_at_soft_hyphen(self.cfg.text, to)
                        || f.advance + break_hyphen_advance(self.cfg, start, to) <= room
                    {
                        f.last_fit = to;
                    }
                }
                let Some(tab) = tab else { continue };
                let pen = self.pen(&f, tab);
                let placed = match self.rules.reach(tab, pen, frame, width) {
                    Reach::Stop(placed) => placed,
                    /* No stop of this line is in reach: the tab starts the
                    next one. */
                    Reach::Beyond { .. } if tab.at > start => {
                        return Some(f.end(tab.at, LineHyphen::None));
                    }
                    Reach::Beyond { alone } if whole => alone,
                    Reach::Beyond { .. } => return None,
                };
                width = width.max(placed.limit);
                f.advance = placed.text_from();
                f.placed = tab.end;
                f.last_fit = tab.end;
                f.tabs.push(placed);
            }
        }
        let needs = f.advance / self.cfg.alignment.fill();
        let needs = f.tabs.is_empty().then_some(needs);
        Some(LineFit {
            needs,
            ..f.end(hi, LineHyphen::None)
        })
    }

    /// Issue #1271 — how far the text of the line `f`, which is `width` wide,
    /// may go. A line that keeps some of its width for the strokes of Arabic
    /// letters ([`text_pipeline::Alignment::fill`]) does so once a word is on
    /// it: the first one takes what it needs. Behind a tab the text has the
    /// rest of the line.
    fn room(&self, f: &Filling, width: f32) -> f32 {
        let fill = self.cfg.alignment.fill();
        let (at, from) = match f.tabs.last() {
            Some(tab) => (tab.end, tab.text_from()),
            None => (f.start, 0.0),
        };
        if fill == 1.0 || f.placed <= at {
            return width;
        }
        from + (width - from) * fill
    }

    /// Issue #1241 — the text `[f.placed..to)` overflows `f`: does the line
    /// squeeze its spaces and take it? Only those behind its last tab, which
    /// justification moves; text a center, right or decimal tab placed stays.
    fn squeezes(&self, f: &Filling, to: usize, width: f32) -> bool {
        let text = self.cfg.text;
        let tab = f.tabs.last();
        if !self.cfg.alignment.squeezes()
            || !self.cfg.breaks.squeeze_spaces
            || tab.is_some_and(|tab| tab.is_aligned())
            || ends_at_soft_hyphen(text, to)
        {
            return false;
        }
        let from = tab.map_or(f.start, |tab| tab.end);
        let ink = ink_end(text, f.placed, to);
        let over = f.advance + self.probe.advance(f.start, f.placed..ink) - width;
        let with = self.probe.spaces(f.start, from..ink);
        let ended = ink_end(text, from, f.placed);
        let without = self.probe.spaces(f.start, from..ended);
        /* The spaces the line ends with without the word hang. */
        let short = width - (f.advance - self.probe.spaces(f.start, ended..f.placed));
        takes_by_squeezing(over, with, short, without)
    }

    /// Issue #108 — how far the line reaches with the text up to `to`: what
    /// stands behind its last tab measured as one, with what the face moves
    /// across a space.
    fn reach(&self, f: &Filling, to: usize) -> f32 {
        let (from, behind) = match f.tabs.last() {
            Some(tab) => (tab.end.max(f.start), tab.text_from()),
            None => (f.start, 0.0),
        };
        behind + self.probe.alone(f.start, from..to)
    }

    /// Issue #1160 — whether the ink of the text `[from..to)` is wider than
    /// `room` without a doubt, asked of a long text only: a word of 100,000
    /// letters goes over a thousand lines, and none of them has to shape all
    /// that is left of it to learn that it does not fit. `false`: measure it.
    fn overflows(&self, line: usize, from: usize, to: usize, room: f32) -> bool {
        #[cfg(test)]
        if before::AS_BEFORE.get() {
            return self.probe.overflows_before(line, from, to, room);
        }
        /* Where spaces may give way (#1241), those in front of a word or in
        it, a shorter one is measured whole. */
        let long = |to: usize| {
            to - from > LONG_PIECE || line == from && self.probe.is_long(from, to - from, room)
        };
        if !long(to) {
            return false;
        }
        let ink = self.probe.ink_end(from, to);
        let longer = ink - from > LONG_PIECE;
        if !long(ink) || !longer && self.cfg.text[from..ink].contains(' ') {
            return false;
        }
        let opening = self.probe.opening(line, from..ink, room);
        opening.overflows(room) && (longer || self.probe.is_settled(&opening, ink))
    }

    /// `f` is full: the text `[f.placed..to)` overflows it. Where does the
    /// line end?
    fn wrap(
        &self,
        f: Filling,
        to: usize,
        width: f32,
        whole: bool,
        previous: Option<&[ComposedLine]>,
    ) -> Option<LineFit> {
        let cfg = self.cfg;
        /* Issue #326 — the overflowing word may hyphenate: the line ends
        inside it with a drawn hyphen and the rest of the word opens the
        next line. */
        if let Some(previous) = previous
            && let Some(hy) = cfg.hyphenation
            && let Some(at) = auto_hyphen_point(
                &self.probe,
                hy,
                previous,
                f.start,
                f.placed..to,
                f.advance,
                width,
            )
            && at > f.start
            && !cfg.breaks.inside_a_guided_word(at)
        {
            return Some(f.end(at, LineHyphen::Auto));
        }
        if let Some(tab) = f.tabs.last().copied()
            && f.last_fit == tab.end
            && !tab.is_leading()
        {
            return self.wrap_behind_tab(f, tab, to, width, whole);
        }
        if f.last_fit > f.start {
            /* Commit whatever fit so far. */
            let end = f.last_fit;
            let hyphen = if ends_at_soft_hyphen(cfg.text, end) {
                LineHyphen::Soft
            } else {
                LineHyphen::None
            };
            return Some(f.end(end, hyphen));
        }
        if !whole {
            return None;
        }
        /* Not even the first piece fits on a fresh line. Force a break
        inside it so the word wraps instead of overflowing the page (CSS
        `overflow-wrap: anywhere`). */
        let room = width - f.text_from();
        let end = self.cut_to_fit(f.start, f.start, to, room);
        /* Issue #885 — behind a list item's number: a word that does not fit
        is cut there like one behind a tab (rule 4 of [`crate::tabs`]), and
        a number that leaves no room for one letter has the line to itself
        where the lines below give the text more. */
        if self.rules.number_on(f.frame).is_some()
            && let Some(&lead) = f.tabs.first()
            && room < self.rules.text_width()
            && self.probe.advance(f.start, f.start..end) > room
        {
            return Some(f.number_alone(lead));
        }
        Some(f.end(end, LineHyphen::None))
    }

    /// Where the text `[from..to)`, too long for `room` on the line that starts
    /// at `line`, is cut ([`char_break_fit_width`]). Issue #1189 — in front of a
    /// word with a small text over it, unless that is the first of it: one that
    /// fits without the room its small text asks for stays whole, and only a
    /// word longer than the line is cut itself.
    fn cut_to_fit(&self, line: usize, from: usize, to: usize, room: f32) -> usize {
        let cut = char_break_fit_width(&self.probe, line, from, to, room);
        let Some(word) = self.cfg.breaks.guided_word_around(cut) else {
            return cut;
        };
        if word.start > from {
            return word.start;
        }
        let at = self.cfg.spans.partition_point(|s| s.end as usize <= from);
        let asked = self.cfg.spans.get(at).and_then(|s| s.fx.guide);
        let letters = self.probe.letters(word.clone());
        let asked = asked.map_or(0.0, |r| {
            r.left + r.right + r.gap * letters.len().saturating_sub(1) as f32
        });
        let wide: f32 = letters.iter().map(|(_, width)| width).sum();
        match word.end <= to && wide - asked <= room {
            true => word.end,
            false => cut,
        }
    }

    /// Issues #808 / #884 — the first word behind `tab`, which ends at `to`,
    /// does not fit. Rule 4 of [`crate::tabs`]: the two stay together.
    fn wrap_behind_tab(
        &self,
        mut f: Filling,
        tab: PlacedTab,
        to: usize,
        width: f32,
        whole: bool,
    ) -> Option<LineFit> {
        if tab.at > f.start {
            f.tabs.pop();
            return Some(f.end(tab.at, LineHyphen::None));
        }
        if !whole {
            return None;
        }
        /* The tab opens its line, so the next one would not hold the word
        any better: cut it where this one ends. Without room for a single
        cluster the tab has the line to itself. */
        let room = width - tab.text_from();
        let cut = self.cut_to_fit(f.start, tab.end, to, room);
        let end = if self.probe.advance(f.start, tab.end..cut) <= room {
            cut
        } else {
            tab.end
        };
        Some(f.end(end, LineHyphen::None))
    }

    /// Where the tab `tab` starts on the line `f`, everything in front of it
    /// being placed.
    fn pen(&self, f: &Filling, tab: TabAt) -> f32 {
        let last = f.tabs.last();
        if last.map_or(f.start, |t| t.end) == tab.at && last.is_none_or(|t| !t.is_aligned()) {
            /* Nothing in between. */
            return f.advance;
        }
        let from = last.map_or(f.start, |t| t.at);
        let piece = build_line(self.cfg, &self.probe.bidi, from, tab.end);
        pen_at(&piece, last, tab.at, self.cfg.text, self.cfg.base_direction)
    }

    /// Shape the line `[start..fit.end)` the filler settled on: its hyphen
    /// drawn, its tabs at their stops. `wrapped`: [`ComposedLine::broke`],
    /// which the composer knows — a fragment (#460) may end where a line of
    /// the whole paragraph wrapped.
    pub(crate) fn line(&self, start: usize, fit: LineFit, wrapped: bool) -> ComposedLine {
        let mut line = build_line(self.cfg, &self.probe.bidi, start, fit.end);
        if self.stands_alone(start) {
            fill_with_formula(&mut line, fit.width - lead_of(&fit.tabs));
        }
        if !fit.hyphen.is_none() {
            append_break_hyphen(&mut line, self.cfg.fonts, fit.end, fit.hyphen);
        }
        let mut lead = apply_placed_tabs(
            &mut line,
            self.cfg.text,
            &fit.tabs,
            wrapped,
            self.cfg.base_direction,
            self.cfg.fonts,
        );
        let last_tab = fit.tabs.last().copied();
        /* Issue #882 — like every aligned tab in front of text that wrapped
        and is justified, the lead gives its room to the text's spaces. */
        if wrapped
            && self.cfg.alignment.is_justified()
            && let Some(tab) = last_tab.filter(|tab| tab.is_leading() && tab.is_aligned())
            && self.cfg.text[start..ink_end(self.cfg.text, start, fit.end)]
                .contains(char::is_whitespace)
        {
            lead = tab.pen;
        }
        ComposedLine {
            line,
            broke: wrapped,
            width: fit.width,
            to_margin: fit.to_margin,
            last_tab,
            squeezed: fit.squeezed,
            lead,
            needs: fit.needs,
        }
    }

    /// The zero-width line of an empty hard segment (doubled separators, a
    /// soft break at the very start / end) at byte `at`: the caret rests on
    /// it.
    pub(crate) fn blank_line(&self, at: usize, frame: LineFrame) -> ComposedLine {
        ComposedLine {
            line: build_line(self.cfg, &self.probe.bidi, at, at),
            broke: false,
            width: frame.width,
            to_margin: false,
            last_tab: None,
            squeezed: false,
            lead: blank_lead(&self.rules, frame),
            needs: None,
        }
    }
}

/// How far a line without text leads in: the caret stands where the text will
/// (issue #882: where the number of a column will).
pub(crate) fn blank_lead(rules: &TabRules<'_>, frame: LineFrame) -> f32 {
    match rules.leading(0, frame) {
        Some(Reach::Stop(tab) | Reach::Beyond { alone: tab }) => tab.alone().min(frame.width),
        None => 0.0,
    }
}

/// The number of a note, as far as line breaking goes.
fn note_mark(o: &InlineObjectInfo) -> Option<NoteMark> {
    match &o.kind {
        InlineObjectInfoKind::NoteMarker { text, anchor } => Some(NoteMark {
            at: o.at as usize,
            own_mark_follows: text.is_empty() && anchor.is_some(),
        }),
        _ => None,
    }
}

fn displays_of(cfg: &ParagraphConfig<'_>) -> Vec<Range<usize>> {
    let display = |kind: &InlineObjectInfoKind| match kind {
        InlineObjectInfoKind::Math(formula) => formula.lead.is_some(),
        _ => false,
    };
    cfg.inline_objects
        .iter()
        .filter(|o| display(&o.kind))
        .filter_map(|o| {
            let at = o.at as usize;
            let behind = cfg.text.get(at + '\u{FFFC}'.len_utf8()..)?;
            Some(at..cfg.text.len() - behind.trim_start_matches(' ').len())
        })
        .collect()
}

/// Make the display formula on `line`, which has `width` of room, as wide as
/// the line.
fn fill_with_formula(line: &mut LineBox, width: f32) {
    for run in &mut line.runs {
        let Some(formula) = &mut run.math else {
            continue;
        };
        let set = formula.in_line(width);
        for glyph in &mut run.glyphs {
            glyph.x_advance += set.width - formula.width;
        }
        line.width += set.width - formula.width;
        *formula = Arc::new(set);
    }
}
