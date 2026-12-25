//! Issues #1427 / #1428 — where a session stood in its history while the
//! replay of its journal has no document for it.
//!
//! A recovery snapshot holds a part of the history: as many steps behind the
//! current document and in front of it as a document of that length can afford.
//! A run of Ctrl+Z behind such a base leaves it. The replay had nothing to take
//! back then, so what somebody had just got back was gone again.
//!
//! The steps out there are counted, not applied. When the session came back by
//! itself (Ctrl+Y as often), the replay stands where it stood and nothing is
//! lost. When something was written out there, or the journal ends there, the
//! replay has another document: the recovery says so, and an older base is
//! preferred (`ts/src/engine/recovery-plan.ts`), whose longer tail makes the
//! steps again.
//!
//! The journal names a step only where one was taken
//! (`bridge::JournalForm::Step`), else the count would be wrong.

use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StepsOutside {
    /// The session had steps behind what the base holds, and in front of it.
    behind: bool,
    ahead: bool,
    /// Where it stands: so many steps behind the replay's oldest document
    /// (below 0) or beyond its newest one. 0: where the replay does.
    at: i64,
    /// The steps since it left.
    open: u32,
    /// Those that led out and all the way back, and those that did not.
    returned: u32,
    lost: u32,
}

/// What a command of the tail is to the history the replay has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// No step, or one the replay can take too.
    Inside,
    /// The Undo that leaves the oldest document of the replay.
    Out,
    /// The Redo that leads back to it.
    Back,
    /// Any other one out there.
    Outside,
}

impl StepsOutside {
    pub(crate) fn new(behind: bool, ahead: bool) -> Self {
        Self {
            behind,
            ahead,
            ..Self::default()
        }
    }

    /// Before `cmd` is replayed on a history that can take a step back
    /// (`undoes`) and forward (`redoes`).
    pub(crate) fn step(&mut self, cmd: &Command, undoes: bool, redoes: bool) -> Step {
        let (by, here, there) = match cmd {
            Command::Undo => (-1, undoes, self.behind),
            Command::Redo => (1, redoes, self.ahead),
            _ => return Step::Inside,
        };
        let from = self.at;
        if from == 0 && (here || !there) {
            return Step::Inside;
        }
        self.at += by;
        self.open += 1;
        if self.at == 0 {
            /* The right document again. With steps in front that the base does
            not hold only they may know the caret. */
            let steps = std::mem::take(&mut self.open);
            let count = match self.ahead {
                true => &mut self.lost,
                false => &mut self.returned,
            };
            *count += steps;
        }
        match (from, self.at) {
            (0, -1) => Step::Out,
            (-1, 0) => Step::Back,
            _ => Step::Outside,
        }
    }

    /// The replay made a step of its own: there is no way forward any more. Out
    /// there it was made in another document, and there is no way back.
    pub(crate) fn wrote(&mut self) {
        self.ahead = false;
        self.lost += std::mem::take(&mut self.open);
        self.at = 0;
    }

    /// Another document took the place of this one: nothing of it is missing.
    pub(crate) fn begin_anew(&mut self) {
        *self = Self {
            returned: self.returned + self.lost + self.open,
            ..Self::default()
        };
    }

    /// How many steps went out and came back, and how many did not.
    pub(crate) fn end(self) -> (u32, u32) {
        (self.returned, self.lost + self.open)
    }
}

impl Engine {
    /// [`Step::Out`]: where the live Undo of `left` led (issue #1354), of which
    /// the replay may have nothing to take back.
    pub(crate) fn went_out_of(&mut self, left: Option<u64>) {
        if self.undo.current_step() == left {
            self.go_to_place_of(left, false);
        }
    }

    /// [`Step::Back`]: what the live Redo did when it came to `left`, the step
    /// that [`Step::Out`] had left.
    pub(crate) fn come_back_to(&mut self, left: Option<u64>) {
        /* That Undo took back what the replay has of a longer step. */
        if self.undo.current_step() != left {
            self.undo.redo();
        }
        self.go_to_place_of(left, true);
    }

    fn go_to_place_of(&mut self, step: Option<u64>, redo: bool) {
        self.restore_undo_caret(step, redo);
        self.story_validity_guard(None);
        self.reclamp_selection();
    }
}

#[cfg(test)]
mod tests {
    use super::Step::{Back, Inside, Out, Outside};
    use super::*;

    /// A history of the replay: `cursor` of `len` documents.
    struct Window {
        len: u32,
        cursor: u32,
        out: StepsOutside,
    }

    impl Window {
        fn cut(len: u32, cursor: u32, behind: bool, ahead: bool) -> Self {
            let out = StepsOutside::new(behind, ahead);
            Self { len, cursor, out }
        }

        fn press(&mut self, cmd: &Command, times: usize) -> Vec<Step> {
            let press = |_| {
                let (back, on) = (self.cursor > 0, self.cursor + 1 < self.len);
                let step = self.out.step(cmd, back, on);
                match cmd {
                    Command::Undo if step == Inside && back => self.cursor -= 1,
                    Command::Redo if step == Inside && on => self.cursor += 1,
                    _ => {}
                }
                step
            };
            (0..times).map(press).collect()
        }

        fn write(&mut self) {
            self.cursor += 1;
            self.len = self.cursor + 1;
            self.out.wrote();
        }
    }

    #[test]
    fn as_many_steps_back_as_out_lose_nothing() {
        let mut w = Window::cut(3, 2, true, false);
        let out = w.press(&Command::Undo, 5);
        assert_eq!(out, [Inside, Inside, Out, Outside, Outside]);
        assert_eq!(w.out.end(), (0, 3), "the journal may end here");
        let back = w.press(&Command::Redo, 5);
        assert_eq!(back, [Outside, Outside, Back, Inside, Inside]);
        assert_eq!((w.cursor, w.out.end()), (2, (6, 0)));
    }

    #[test]
    fn what_is_written_out_there_is_written_into_another_document() {
        let mut w = Window::cut(1, 0, true, false);
        w.press(&Command::Undo, 3);
        w.write();
        assert_eq!(w.out.end(), (0, 3));
        /* Its own Undo is one the replay takes. Behind that stand the steps
        that were left. */
        assert_eq!(w.press(&Command::Undo, 3), [Inside, Out, Outside]);
        assert_eq!(w.press(&Command::Redo, 3), [Outside, Back, Inside]);
        assert_eq!(w.out.end(), (4, 3));
    }

    #[test]
    fn what_the_steps_in_front_know_is_not_known() {
        let mut w = Window::cut(2, 0, true, true);
        assert_eq!(w.press(&Command::Redo, 3), [Inside, Outside, Outside]);
        assert_eq!(w.press(&Command::Undo, 3), [Outside, Outside, Inside]);
        assert_eq!((w.cursor, w.out.end()), (0, (0, 4)));
        assert_eq!(w.press(&Command::Undo, 1), [Out]);
        assert_eq!(w.press(&Command::Redo, 1), [Back]);
        assert_eq!(w.out.end(), (0, 6));
        /* Once something is written there are none. */
        w.write();
        w.press(&Command::Undo, 2);
        w.press(&Command::Redo, 2);
        assert_eq!((w.cursor, w.out.end()), (1, (2, 6)));
    }

    #[test]
    fn a_base_that_holds_the_whole_history_has_no_outside() {
        let mut whole = StepsOutside::new(false, false);
        for cmd in [Command::Undo, Command::Redo] {
            assert_eq!(whole.step(&cmd, false, false), Inside);
        }
        assert_eq!(whole.end(), (0, 0));
        /* Nor has another document that came in its place. */
        let mut w = Window::cut(1, 0, true, false);
        w.press(&Command::Undo, 2);
        w.out.begin_anew();
        assert_eq!(w.out.end(), (2, 0), "that document is gone as a whole");
        assert_eq!(w.press(&Command::Undo, 1), [Inside]);
    }
}
