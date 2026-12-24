//! Issues #1427 / #1428 — where a session stood in its history while the
//! replay of its journal has no document for it.
//!
//! A snapshot holds a window of the history: as many steps behind the current
//! document and in front of it as a document of that length can afford. A run
//! of Ctrl+Z behind such a base goes out of the window. The replay had nothing
//! to take back then, so what somebody had just got back was gone again, and
//! nobody was told.
//!
//! The steps out there are counted, not applied. When the session came back by
//! itself (Ctrl+Y as often), the replay stands where it stood and nothing is
//! lost. When something was written out there, or the journal ends there, the
//! replay has another document: the recovery says so, and an older base is
//! preferred (`ts/src/engine/recovery-plan.ts`), whose longer tail makes the
//! steps again.

use bridge::Command;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StepsOutside {
    /// The steps the session has behind the oldest document of the replay, and
    /// in front of its newest one.
    behind: u32,
    ahead: u32,
    /// Where the session stands: so many steps behind the replay's oldest
    /// document (below 0) or beyond its newest one. 0: where the replay does.
    at: i64,
    /// The commands since it left.
    open: u32,
    /// Those that led out and all the way back, and those that did not.
    returned: u32,
    lost: u32,
}

/// What a command of the tail is to the history the replay has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// No step, or one the replay can take too: it is applied.
    Inside,
    /// A step out there: there is nothing to apply.
    Outside,
    /// The Redo that leads back to the oldest document of the replay.
    Back,
}

impl StepsOutside {
    /// `behind` / `ahead`: the steps the base says it does not hold.
    pub(crate) fn new((behind, ahead): (u32, u32)) -> Self {
        Self {
            behind,
            ahead,
            ..Self::default()
        }
    }

    /// Before a command is replayed on a history that can go back (`can_undo`)
    /// and forward (`can_redo`).
    pub(crate) fn step(&mut self, cmd: &Command, can_undo: bool, can_redo: bool) -> Step {
        let (by, inside, room) = match cmd {
            Command::Undo => (-1, can_undo, self.behind),
            Command::Redo => (1, can_redo, self.ahead),
            _ => return Step::Inside,
        };
        if self.at == 0 && (inside || room == 0) {
            return Step::Inside;
        }
        let from = self.at;
        /* At either end of the whole history a step did nothing, live too. */
        self.at = (from + by).clamp(-i64::from(self.behind), i64::from(self.ahead));
        self.open += 1;
        if self.at != 0 {
            return Step::Outside;
        }
        let open = std::mem::take(&mut self.open);
        if from < 0 {
            self.returned += open;
            return Step::Back;
        }
        /* The right document again, but which caret the Undo of the step beyond
        it put back, only that step knows. */
        self.lost += open;
        Step::Outside
    }

    /// Behind any other command that was replayed. `wrote`: it made a step of
    /// its own. The replay's history has `depth` documents now and may have
    /// `cap`.
    pub(crate) fn replayed(&mut self, wrote: bool, depth: u32, cap: u32) {
        if wrote {
            /* Out there the replay wrote into another document. */
            self.lost += std::mem::take(&mut self.open);
            let further = u32::try_from(self.at.min(0).unsigned_abs()).unwrap_or(u32::MAX);
            self.behind = self.behind.saturating_sub(further);
            self.at = 0;
            /* What could be redone goes with every new step, */
            self.ahead = 0;
            /* and the history as a whole when a document gets protected. */
            if depth <= 1 {
                self.behind = 0;
            }
        }
        /* The oldest steps go at the cap, live too. */
        self.behind = self.behind.min(cap.saturating_sub(depth));
    }

    /// Another document took the place of this one: whatever became of its
    /// history, nothing of it is missing.
    pub(crate) fn begin_anew(&mut self) {
        *self = Self {
            returned: self.returned + self.lost + self.open,
            ..Self::default()
        };
    }

    /// How many commands went out and came back, and how many did not.
    pub(crate) fn end(self) -> (u32, u32) {
        (self.returned, self.lost + self.open)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAP: u32 = 100;

    /// A history of the replay: `cursor` of `len` documents.
    struct Window {
        len: u32,
        cursor: u32,
        out: StepsOutside,
    }

    impl Window {
        fn new(behind: u32, len: u32, cursor: u32, ahead: u32) -> Self {
            let out = StepsOutside::new((behind, ahead));
            Self { len, cursor, out }
        }

        fn press(&mut self, cmd: &Command, times: usize) -> Vec<Step> {
            let press = |_| {
                let (back, on) = (self.cursor > 0, self.cursor + 1 < self.len);
                let step = self.out.step(cmd, back, on);
                match cmd {
                    Command::Undo if step == Step::Inside && back => self.cursor -= 1,
                    Command::Redo if step == Step::Inside && on => self.cursor += 1,
                    _ => {}
                }
                step
            };
            (0..times).map(press).collect()
        }

        fn write(&mut self) {
            self.len = self.cursor + 2;
            self.cursor += 1;
            self.out.replayed(true, self.len, CAP);
        }
    }

    use Step::{Back, Inside, Outside};

    #[test]
    fn as_many_steps_back_as_out_lose_nothing() {
        let mut w = Window::new(10, 3, 2, 0);
        assert_eq!(
            w.press(&Command::Undo, 5),
            [Inside, Inside, Outside, Outside, Outside]
        );
        assert_eq!(w.out.end(), (0, 3), "the journal may end here");
        assert_eq!(
            w.press(&Command::Redo, 5),
            [Outside, Outside, Back, Inside, Inside]
        );
        assert_eq!((w.cursor, w.out.end()), (2, (6, 0)));
    }

    #[test]
    fn ctrl_z_held_beyond_the_first_step_is_no_step() {
        let mut w = Window::new(2, 1, 0, 0);
        w.press(&Command::Undo, 30);
        assert_eq!(
            w.press(&Command::Redo, 4),
            [Outside, Back, Inside, Inside],
            "two steps there were, so two lead back"
        );
        /* Of a window that holds the whole history no step leads out. */
        let mut whole = Window::new(0, 2, 1, 0);
        assert_eq!(whole.press(&Command::Undo, 3), [Inside; 3]);
        assert_eq!(whole.out.end(), (0, 0));
    }

    #[test]
    fn what_is_written_out_there_is_written_into_another_document() {
        let mut w = Window::new(10, 1, 0, 0);
        w.press(&Command::Undo, 3);
        w.write();
        assert_eq!(w.out.end(), (0, 3));
        /* Its own Undo is one the replay takes. Behind that stand the steps
        that were left. */
        assert_eq!(w.press(&Command::Undo, 9), {
            let mut steps = vec![Inside];
            steps.extend([Outside; 8]);
            steps
        });
        let left = w.press(&Command::Redo, 8);
        assert_eq!(left.iter().position(|s| *s == Back), Some(6));
    }

    #[test]
    fn a_way_beyond_the_newest_document_has_no_caret_to_come_back_to() {
        let mut w = Window::new(0, 2, 0, 5);
        assert_eq!(w.press(&Command::Redo, 3), [Inside, Outside, Outside]);
        assert_eq!(w.press(&Command::Undo, 3), [Outside, Outside, Inside]);
        assert_eq!((w.cursor, w.out.end()), (0, (0, 4)));
        /* A new step takes away what could be redone. */
        w.write();
        assert_eq!(w.press(&Command::Redo, 2), [Inside; 2]);
    }

    #[test]
    fn another_document_and_the_cap_end_what_was_left_behind() {
        let mut w = Window::new(3, 1, 0, 0);
        w.press(&Command::Undo, 2);
        w.out.begin_anew();
        assert_eq!(w.out.end(), (2, 0), "that document is gone as a whole");
        assert_eq!(w.press(&Command::Undo, 1), [Inside]);

        let mut w = Window::new(99, 1, 0, 0);
        for _ in 0..98 {
            w.write();
        }
        w.press(&Command::Undo, 98);
        assert_eq!(w.press(&Command::Undo, 9), [Outside; 9]);
        assert_eq!(
            w.press(&Command::Redo, 2),
            [Back, Inside],
            "one of the older steps was left"
        );

        let mut w = Window::new(5, 3, 2, 0);
        w.out.replayed(true, 1, CAP);
        (w.len, w.cursor) = (1, 0);
        assert_eq!(w.press(&Command::Undo, 2), [Inside; 2], "a history that began anew");
    }
}
