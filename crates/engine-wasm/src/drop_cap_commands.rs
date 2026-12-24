//! Issue #865 — `Command::SetDropCap`: the drop cap of the caret's paragraph,
//! made, changed and taken away, and its read-back for the menu. What a drop
//! cap is made of is the model's business (`engine::drop_cap`); here it gets
//! the size only the fonts can tell, and the selection follows its text.
//!
//! The letter's size reads the loaded faces, which a crash recovery's replay
//! does not have: the event log records the command with the size it came to
//! ([`Engine::measured_drop_cap`]).

use crate::{
    AnnouncementPriority, Engine, EngineFontFamily, SpanStyle, StoryTarget, StyleContext,
    bridge_path_to_engine, full_page_rect, layout_paragraph_wrapped_uncached, to_bridge_pos,
    to_engine_pos,
};
use bridge::{
    BlockPath, BridgeDropCap, Command, DropCapKind, DropCapMeasure, ErrorKind, Event, LogicalPos,
};
use engine::{DropCapSettings, DropCapSite, DropCapSize, Paragraph};
use layout::LineBox;
use std::ops::Range;
use text_pipeline::FontStack;

/// Word's "Lines to drop" of a new drop cap.
const DEFAULT_LINES: u32 = 3;

/// The largest exact line Word takes (1584 pt), twips.
const MAX_LINE_TWIPS: i32 = 31_680;

/// The furthest `w:position` moves a letter (1584 pt), half-points.
const MAX_LOWERED: i32 = 3_168;

fn settings_to_bridge(e: &Engine, s: Option<&DropCapSettings>) -> BridgeDropCap {
    let Some(DropCapSettings { cap, font }) = s else {
        return BridgeDropCap {
            lines: DEFAULT_LINES,
            ..Default::default()
        };
    };
    let family = font.font_family.as_ref().or(font.font_family_cs.as_ref());
    BridgeDropCap {
        kind: match cap.kind {
            engine::DropCapKind::Drop => DropCapKind::Dropped,
            engine::DropCapKind::Margin => DropCapKind::InMargin,
        },
        lines: u32::from(cap.lines),
        distance_pt: cap.h_space_pt,
        font_family: family.map(|f| e.shell_font_id(f).to_owned()),
    }
}

/// What `want` asks for, its font being `family`, at a paragraph that has
/// `has` now.
fn settings_to_engine(
    e: &Engine,
    want: &BridgeDropCap,
    family: Option<EngineFontFamily>,
    has: &DropCapSite,
) -> Option<DropCapSettings> {
    let kind = match want.kind {
        DropCapKind::None => return None,
        DropCapKind::Dropped => engine::DropCapKind::Drop,
        DropCapKind::InMargin => engine::DropCapKind::Margin,
    };
    /* The font it has already stays as the file spells it. */
    let kept = has.current.as_ref().filter(|s| {
        family.is_some() && settings_to_bridge(e, Some(s)).font_family == want.font_family
    });
    let font = match kept {
        Some(s) => s.font.clone(),
        None => SpanStyle {
            font_family: family,
            ..Default::default()
        }
        .with_cs_twins(),
    };
    Some(DropCapSettings {
        cap: engine::DropCap {
            kind,
            lines: want.lines.clamp(1, 10) as u8,
            h_space_pt: want.distance_pt,
        },
        font,
    })
}

/// How tall a capital of `line`'s first run is, and that run's size.
pub(crate) fn capital(fonts: &FontStack, line: &LineBox) -> Option<(f32, f32)> {
    let run = line.runs.iter().find(|r| !r.glyphs.is_empty())?;
    let size = run.attrs.px_size;
    let capital = fonts.face(&run.font)?.metrics(size).cap_height;
    /* A face that does not say. */
    Some((if capital > 0.0 { capital } else { 0.7 * size }, size))
}

/// The lines a drop cap stands beside, in points.
struct Lines {
    /// All of them.
    height: f32,
    /// From the top of the first down to the baseline of the last.
    baseline: f32,
    /// ... and from the top of the first one's capitals.
    letter: f32,
}

impl Lines {
    /// 12 pt Times, for text no loaded face draws.
    fn nominal(n: u8) -> Lines {
        let above = f32::from(n - 1) * 13.8;
        Lines {
            height: above + 13.8,
            baseline: above + 11.2,
            letter: above + 7.9,
        }
    }
}

impl Engine {
    /// The lines of `p` in a column `width` points wide, and the faces they
    /// are set in. The paragraph's mark, which can make the line it ends
    /// taller (in a right-to-left paragraph it is in the Arabic face), gets a
    /// line of its own and is left out.
    fn lines_of(&self, p: &Paragraph, width: f32) -> Option<(Vec<LineBox>, FontStack)> {
        let cfg = self.layout_cfg.as_ref()?;
        let fonts = self.font_stack(&cfg.font_id);
        let sctx = StyleContext::of(self.undo.current());
        let mut p = p.clone();
        p.text.push('\u{2028}');
        let mut boxed = layout_paragraph_wrapped_uncached(&p, &fonts, cfg, 1.0, width, sctx, &[]);
        boxed.lines.pop();
        Some((boxed.lines, fonts))
    }

    /// The first `n` lines of `text`; a shorter one goes on in lines like its
    /// last.
    fn first_lines(&self, text: &Paragraph, n: u8, width: f32) -> Option<Lines> {
        let (lines, fonts) = self.lines_of(text, width)?;
        let first = lines.first()?;
        let last = lines.get(usize::from(n) - 1).or(lines.last())?;
        let missing = usize::from(n).saturating_sub(lines.len()) as f32 * last.height;
        let top = last.origin.y - first.origin.y + missing;
        let baseline = top + last.baseline;
        Some(Lines {
            height: top + last.height,
            baseline,
            letter: baseline - first.baseline + capital(&fonts, first)?.0,
        })
    }

    /// The letter that stands `n` lines tall in front of `text`: from the top
    /// of the first line's capitals down to the last line's baseline, in a
    /// line of exactly that many lines. Word puts the text of an exact line at
    /// four fifths of it, so the letter is lowered by the rest.
    fn drop_cap_size(
        &self,
        text: &Paragraph,
        letter: &Paragraph,
        n: u8,
        width: f32,
    ) -> DropCapSize {
        let lines = self
            .first_lines(text, n, width)
            .unwrap_or_else(|| Lines::nominal(n));
        let (capital, size) = self
            .lines_of(letter, width)
            .and_then(|(l, fonts)| capital(&fonts, l.first()?))
            .unwrap_or((7.9, 12.0));
        DropCapSize {
            height_twips: (lines.height * 20.0).round() as i32,
            half_points: (lines.letter * size / capital * 2.0).round() as u32,
            lowered: ((lines.baseline - 0.8 * lines.height) * 2.0).round() as i32,
        }
    }

    /// What the selection holds of the paragraph at `path`, `None` when it
    /// reaches out of it.
    fn selected_of(&self, path: &BlockPath) -> Option<Range<u32>> {
        let sel = self.selection.as_ref()?;
        let (a, b) = (&sel.anchor, &sel.caret);
        let inside = a.path == *path && b.path == *path && a != b;
        inside.then(|| a.offset.min(b.offset)..a.offset.max(b.offset))
    }

    /// `Command::SetDropCap`; `live`: at the selection, whose letters a new
    /// one takes (issue #1268).
    pub(crate) fn do_set_drop_cap(
        &mut self,
        at: LogicalPos,
        live: bool,
        want: BridgeDropCap,
        measured: Option<DropCapMeasure>,
    ) -> Event {
        let doc = self.undo.current().clone();
        let selected = self.selected_of(&at.path).filter(|_| live);
        let site = doc.drop_cap_site_of(&bridge_path_to_engine(&at.path), selected.clone());
        let has = settings_to_bridge(self, site.as_ref().and_then(|s| s.current.as_ref()));
        let (family, _) = self.picked_font(want.font_family.as_deref(), None);
        let want = BridgeDropCap {
            /* `w:hSpace` is whole twips. */
            distance_pt: (want.distance_pt * 20.0).round() / 20.0,
            font_family: family.as_ref().map(|f| self.shell_font_id(f).to_owned()),
            ..want
        };
        if want == has || want.kind == DropCapKind::None && has.kind == DropCapKind::None {
            return self.selection_changed();
        }
        let Some(site) = site else {
            return Event::error_kind(
                ErrorKind::InvalidArgument,
                "SetDropCap: a drop cap needs a paragraph that begins with a letter and goes on, \
                 outside lists, tables and frames",
            );
        };
        if let Some(refused) = self.refuse_untracked("SetDropCap: a drop cap") {
            return refused;
        }
        let wanted = settings_to_engine(self, &want, family, &site);
        let width = doc.section_for_block(site.block).column_width_pt();
        let changed = doc.try_set_drop_cap(&site, wanted.as_ref(), |text, letter| {
            let s = measured.map_or_else(
                || {
                    let lines = wanted.as_ref().map_or(1, |w| w.cap.lines);
                    self.drop_cap_size(text, letter, lines, width)
                },
                |m| DropCapSize {
                    height_twips: m.height_twips,
                    half_points: m.half_points,
                    lowered: m.lowered,
                },
            );
            DropCapSize {
                height_twips: s.height_twips.clamp(1, MAX_LINE_TWIPS),
                half_points: s.half_points.clamp(2, 2 * engine::MAX_FONT_SIZE_PT as u32),
                lowered: s.lowered.clamp(-MAX_LOWERED, MAX_LOWERED),
            }
        });
        if !self.push_edit_if_changed(changed) {
            return self.selection_changed();
        }
        if let Some(sel) = self.selection.take() {
            let moved = |p| to_bridge_pos(site.moved(&to_engine_pos(p), wanted.is_some()));
            let (mut anchor, mut caret) = (moved(sel.anchor), moved(sel.caret));
            /* The space behind the dropped word does not stay selected alone. */
            let rest = anchor.offset.min(caret.offset)..anchor.offset.max(caret.offset);
            let text = self.undo.current();
            let text = text.paragraph_at_path(&bridge_path_to_engine(&caret.path));
            let blank = text.is_some_and(|p| {
                let rest = p.text.get(rest.start as usize..rest.end as usize);
                rest.is_some_and(|rest| rest.trim().is_empty())
            });
            if blank && selected.is_some_and(|was| was.start < site.letter) {
                (anchor.offset, caret.offset) = (rest.start, rest.start);
            }
            self.store_selection(anchor, caret, None);
        }
        match (&wanted, &site.current) {
            (None, _) => self.announce(AnnouncementPriority::Polite, "Drop cap removed"),
            (Some(_), None) => self.announce(AnnouncementPriority::Polite, "Drop cap added"),
            _ => {}
        }
        self.dirty.invalidate(full_page_rect(self.scale()));
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        self.selection_changed()
    }

    /// The journal form of the `SetDropCap` just applied: with the size the
    /// letter came to and its font by name.
    pub(crate) fn measured_drop_cap(&self, cmd: &Command) -> Option<Command> {
        let Command::SetDropCap { at, drop_cap, .. } = cmd else {
            return None;
        };
        let doc = self.undo.current();
        let size = at
            .clone()
            .or_else(|| self.shown_paragraph_start())
            .and_then(|at| doc.drop_cap_site(&bridge_path_to_engine(&at.path)))
            .and_then(|site| doc.drop_cap_size(&site));
        Some(self.with_named_font(Command::SetDropCap {
            at: at.clone(),
            drop_cap: drop_cap.clone(),
            measured: size.map(|s| DropCapMeasure {
                height_twips: s.height_twips,
                half_points: s.half_points,
                lowered: s.lowered,
            }),
        }))
    }

    /// `SelectionChanged.drop_cap`.
    pub(crate) fn drop_cap_at(&self, path: &BlockPath) -> Option<BridgeDropCap> {
        if !matches!(self.active_story, StoryTarget::Body) {
            return None;
        }
        let doc = self.undo.current();
        let site = doc.drop_cap_site(&bridge_path_to_engine(path))?;
        Some(settings_to_bridge(self, site.current.as_ref()))
    }
}
