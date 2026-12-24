//! Issue #831 — a crash recovery records the replayed changes at the time they
//! were made. A change is named by its author, its time and its text, so a
//! decision made after it, in the same stretch of the journal, finds it.

use super::*;
use crate::story_tab_tests::apply;

/// A live engine and the journal the worker keeps of it.
struct Session {
    e: Engine,
    journal: Vec<Command>,
}

impl Session {
    /// `text` in review mode, the caret at its end.
    fn reviewing(text: &str) -> Self {
        let mut e = tests::test_engine_with_doc(DocumentTree::from_text("before"));
        /* By the clock: the engine of the tests has a date set by hand. */
        e.review_date.clear();
        let journal = Vec::new();
        let mut s = Self { e, journal };
        s.run(Command::OpenDocument {
            bytes: text.as_bytes().to_vec(),
            format: DocFormat::PlainText,
            name: Some("replay.txt".into()),
            defaults: None,
            limits: None,
            password: None,
        });
        s.run(Command::ToggleTrackChanges { enabled: true });
        let caret = bpos_top(0, text.len() as u32);
        let range = BridgeLogicalRange {
            start: caret.clone(),
            end: caret.clone(),
        };
        s.run(Command::SetSelection { range, caret });
        s
    }

    /// Like the worker: the time the command recorded at, then its entry.
    fn run(&mut self, cmd: Command) {
        let evt = apply(&mut self.e, cmd.clone());
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
        if let Some(date) = self.e.review_clock() {
            self.journal.push(Command::SetReviewIdentity {
                author: String::new(),
                date,
                next_only: true,
            });
        }
        self.journal.push(self.e.journal_entry_for(&cmd, true));
    }

    fn typed(&mut self, text: &str) {
        let text = text.into();
        self.run(Command::InsertText { at: None, text });
    }

    /// The names of what the pane lists.
    fn listed(&self) -> Vec<u32> {
        ids(&self.e)
    }
}

fn ids(e: &Engine) -> Vec<u32> {
    let doc = e.undo.stored();
    doc.revision_entries().iter().map(|r| r.id).collect()
}

/// A cold engine at a later time.
fn recovered(journal: &[Command]) -> Engine {
    let crashed_at = review_clock();
    while review_clock() == crashed_at {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let mut e = tests::test_engine_with_doc(DocumentTree::from_text("cold"));
    let evt = apply(
        &mut e,
        Command::Recover {
            snapshot: Vec::new(),
            log_tail: journal.to_vec(),
            renderer_downgrade: None,
            package: None,
        },
    );
    assert!(matches!(evt, Event::Recovered { .. }), "{evt:?}");
    e
}

fn assert_the_same(live: &Engine, back: &Engine) {
    let all = |e: &Engine| {
        let doc = engine::snapshot::encode(e.undo.stored()).expect("plain data");
        (doc, e.undo.depth(), e.review_date.clone())
    };
    assert!(
        all(live) == all(back),
        "the recovered session is the live one"
    );
}

#[test]
fn a_decision_about_a_change_of_the_same_stretch_is_replayed() {
    for accept in [true, false] {
        let mut s = Session::reviewing("Dear reader");
        s.typed("s and friends");
        let changes = Some(s.listed());
        assert_eq!(s.listed().len(), 1);
        s.run(Command::ResolveSelectedChanges { accept, changes });
        assert!(s.listed().is_empty());
        let back = recovered(&s.journal);
        assert!(ids(&back).is_empty(), "accept {accept}: decided");
        assert_the_same(&s.e, &back);

        /* The journal without the times: the decision finds nothing. */
        s.journal
            .retain(|c| !matches!(c, Command::SetReviewIdentity { .. }));
        assert_eq!(ids(&recovered(&s.journal)).len(), 1);
    }
}

/// The names, the undo steps (a stretch of typing is one) and the times of
/// what is still open are the live ones too.
#[test]
fn what_is_open_comes_back_as_it_was_made() {
    let mut s = Session::reviewing("Dear reader");
    for letter in ["s", ",", " "] {
        s.typed(letter);
    }
    s.run(Command::SplitParagraph { at: None });
    s.typed("one");
    s.run(Command::SelectAll);
    s.run(Command::InsertComment {
        range: None,
        text: "why".into(),
        author: "Ann".into(),
    });
    let back = recovered(&s.journal);
    assert_eq!(ids(&back), s.listed());
    assert_the_same(&s.e, &back);
}

/// All records of one command say one time.
#[test]
fn a_command_records_at_one_time() {
    let mut s = Session::reviewing(&"word and word\n".repeat(40));
    let query = bridge::FindQuery {
        text: "word".into(),
        ..Default::default()
    };
    let replacement = "text".into();
    s.run(Command::ReplaceAllMatches { query, replacement });
    let doc = s.e.undo.stored();
    let mut times: Vec<String> = Vec::new();
    for entry in doc.revision_entries() {
        times.push(entry.revision.date.clone());
    }
    assert!(times.len() >= 160, "{}", times.len());
    times.dedup();
    assert_eq!(times.len(), 1);
}

/// A time without its command (the journal broke off between the two) is not
/// given to the first command after the recovery, and a time that is set by
/// hand wins over the clock.
#[test]
fn a_time_belongs_to_its_command_alone() {
    let mut s = Session::reviewing("Dear reader");
    let date = "2001-01-01T00:00:00Z";
    s.journal.push(Command::SetReviewIdentity {
        author: String::new(),
        date: date.into(),
        next_only: true,
    });
    let mut e = recovered(&s.journal);
    let of = |e: &Engine| e.undo.stored().revision_entries()[0].revision.date.clone();
    let caret = bpos_top(0, 0);
    let text = String::from("x");
    let typed = Command::InsertText {
        at: Some(caret),
        text,
    };
    apply(&mut e, typed.clone());
    assert!(of(&e).starts_with("20") && of(&e) != date, "{}", of(&e));
    assert_eq!(e.review_clock(), Some(of(&e)));

    let mut e = recovered(&s.journal);
    e.review_date = date.into();
    apply(&mut e, typed);
    assert_eq!(of(&e), date);
    assert_eq!(e.review_clock(), None, "the journal has it already");
}
