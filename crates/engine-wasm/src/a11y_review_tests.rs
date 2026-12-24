//! Issue #1323 — tracked changes and comments in the screen reader's copy. The
//! twin in the page is `ts/e2e/a11y-review.spec.ts`.

use super::a11y_semantics_tests::apply_patches;
use super::caret_reading_tests::paragraphs;
use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::{A11yChangeKind, PathStep};

/// `nodes` as lines: `[+Sara #0|text]` is text Sara put in, under comment 0.
pub(super) fn lines(nodes: &[A11yNode]) -> Vec<String> {
    let mut out = Vec::new();
    for node in nodes {
        match node {
            A11yNode::Paragraph(p) => out.push(p.runs.iter().map(run).collect()),
            A11yNode::Comment(c) => {
                let mut line = format!("{}: {}: {}", c.id, c.author, c.text);
                for r in &c.replies {
                    line.push_str(&format!(" / {}: {}", r.author, r.text));
                }
                if c.resolved {
                    line.push_str(" (resolved)");
                }
                out.push(line);
            }
            A11yNode::Table(t) => {
                let cells = t.rows.iter().flat_map(|r| &r.cells);
                out.extend(cells.flat_map(|c| lines(&c.nodes)));
            }
            A11yNode::Story(s) => out.extend(lines(&s.nodes)),
            A11yNode::TextBox(b) => out.extend(lines(&b.nodes)),
            A11yNode::Note(n) => out.extend(lines(&n.nodes)),
        }
    }
    out
}

fn run(r: &A11yRun) -> String {
    let mut facts = Vec::new();
    if let Some(c) = &r.change {
        let sign = match c.kind {
            A11yChangeKind::Inserted => '+',
            A11yChangeKind::Deleted => '-',
            A11yChangeKind::MovedHere => '>',
            A11yChangeKind::MovedAway => '<',
        };
        facts.push(format!("{sign}{}", c.author));
    }
    let number = |id: &String| id.replace("comment-", "#");
    facts.extend(r.comments.iter().map(number));
    match facts.is_empty() {
        true => r.text.clone(),
        false => format!("[{}|{}]", facts.join(" "), r.text),
    }
}

pub(super) fn ok(e: &mut Engine, cmd: Command) {
    let label = format!("{cmd:?}");
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{label}: {evt:?}");
}

fn top(idx: u32, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![PathStep::Block { idx }],
        },
        offset,
    }
}

pub(super) fn select(a: BridgeLogicalPos, b: BridgeLogicalPos) -> Command {
    Command::SetSelection {
        caret: b.clone(),
        range: BridgeLogicalRange { start: a, end: b },
    }
}

pub(super) fn typed(e: &mut Engine, text: &str) {
    let text = text.into();
    ok(e, Command::InsertText { at: None, text });
}

fn comment(e: &mut Engine, text: &str) {
    let (text, author) = (text.into(), "Sara".into());
    let range = None;
    ok(
        e,
        Command::InsertComment {
            range,
            text,
            author,
        },
    );
}

const DELETE: Command = Command::DeleteAtCaret {
    forward: true,
    by_word: false,
};

fn with_text(text: &str) -> Engine {
    engine_with(paragraphs(text))
}

/// A mirror that is kept up to date by the patches alone.
pub(super) struct Mirror {
    pub(super) nodes: Vec<A11yNode>,
}

impl Mirror {
    pub(super) fn of(e: &mut Engine) -> Self {
        let mut mirror = Mirror { nodes: Vec::new() };
        mirror.follow(e);
        mirror
    }

    /// The patches of the last command; the copy is then what reading the
    /// whole document gives.
    pub(super) fn follow(&mut self, e: &mut Engine) -> Vec<A11yPatch> {
        let patches = e.build_a11y_delta();
        apply_patches(&mut self.nodes, patches.clone());
        let whole = e.in_view(|e| e.build_a11y_nodes());
        assert_eq!(lines(&self.nodes), lines(&whole));
        assert!(self.nodes == whole, "the whole nodes");
        patches
    }

    pub(super) fn after(&mut self, e: &mut Engine, cmd: Command) -> Vec<A11yPatch> {
        ok(e, cmd);
        self.follow(e)
    }
}

/// The nodes the patches replace, put in (`+`) and take away (`-`).
fn places(patches: &[A11yPatch]) -> Vec<String> {
    let place = |p: &A11yPatch| match p {
        A11yPatch::Update { index, .. } => format!("{index}"),
        A11yPatch::Insert { index, .. } => format!("+{index}"),
        A11yPatch::Remove { index } => format!("-{index}"),
        A11yPatch::UpdateRegion { index, id, .. } => format!("{index}/{id}"),
        other => panic!("{other:?}"),
    };
    patches.iter().map(place).collect()
}

#[test]
fn text_somebody_put_in_or_struck_says_so() {
    let mut e = with_text("one two three");
    let (author, date) = ("Omar".to_owned(), String::new());
    let identity = Command::SetReviewIdentity {
        author,
        date,
        next_only: false,
    };
    ok(&mut e, identity);
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    ok(&mut e, select(top(0, 4), top(0, 4)));
    typed(&mut e, "new ");
    ok(&mut e, select(top(0, 8), top(0, 11)));
    ok(&mut e, DELETE);
    assert_eq!(
        lines(&e.build_a11y_nodes()),
        ["one [+Omar|new ][-Omar|two] three"]
    );
    /* What a view leaves out of the page is not read. */
    let view = bridge::MarkupView::NoMarkup;
    ok(&mut e, Command::SetMarkupView { view });
    let mut shown = Mirror::of(&mut e);
    assert_eq!(lines(&shown.nodes), ["one new  three"]);
    let view = bridge::MarkupView::AllMarkup;
    shown.after(&mut e, Command::SetMarkupView { view });
    assert_eq!(lines(&shown.nodes), ["one [+Omar|new ][-Omar|two] three"]);
    shown.after(&mut e, Command::AcceptAllRevisions);
    assert_eq!(lines(&shown.nodes), ["one new  three"]);
}

#[test]
fn a_comment_stands_behind_its_paragraph_and_the_text_names_it() {
    let mut e = with_text("one two three\nfour\nfive");
    let mut m = Mirror::of(&mut e);
    ok(&mut e, select(top(0, 4), top(0, 7)));
    comment(&mut e, "why");
    assert_eq!(places(&m.follow(&mut e)), ["0", "+1"]);
    assert_eq!(
        lines(&m.nodes),
        ["one [#1|two] three", "comment-1: Sara: why", "four", "five"]
    );
    /* Typing sends its own paragraph, and reads no other block. */
    ok(&mut e, select(top(1, 4), top(1, 4)));
    typed(&mut e, "!");
    assert_eq!(places(&m.follow(&mut e)), ["2"]);
    assert_eq!(e.a11y_cache.as_ref().unwrap().read, 1);
    ok(&mut e, select(top(0, 0), top(0, 0)));
    typed(&mut e, "x");
    assert_eq!(places(&m.follow(&mut e)), ["0"]);
    assert_eq!(e.a11y_cache.as_ref().unwrap().read, 1);
    /* What is said in the thread. */
    let (parent_id, text, author) = (1, "because".into(), "Omar".into());
    let answer = Command::ReplyToComment {
        parent_id,
        text,
        author,
    };
    assert_eq!(places(&m.after(&mut e, answer)), ["1"]);
    let edit = Command::EditComment {
        id: 1,
        text: "why so".into(),
    };
    assert_eq!(places(&m.after(&mut e, edit)), ["1"]);
    let (id, resolved) = (1, true);
    m.after(&mut e, Command::ResolveComment { id, resolved });
    assert_eq!(
        lines(&m.nodes)[..2],
        [
            "xone [#1|two] three",
            "comment-1: Sara: why so / Omar: because (resolved)"
        ]
    );
    let gone = m.after(&mut e, Command::DeleteComment { id: 1 });
    assert_eq!(places(&gone), ["0", "-1"]);
    m.after(&mut e, Command::Undo);
    m.after(&mut e, Command::Redo);
    assert_eq!(lines(&m.nodes), ["xone two three", "four!", "five"]);
}

/// Over several paragraphs, moved by edits in front of it, inside it and at its
/// ends: the copy that follows is the copy that is read anew.
#[test]
fn a_comment_over_paragraphs_follows_every_edit() {
    let mut e = with_text("one\ntwo\nthree\nfour\nfive\nsix");
    let mut m = Mirror::of(&mut e);
    ok(&mut e, select(top(1, 1), top(3, 2)));
    comment(&mut e, "these");
    m.follow(&mut e);
    assert_eq!(
        lines(&m.nodes),
        [
            "one",
            "t[#1|wo]",
            "comment-1: Sara: these",
            "[#1|three]",
            "[#1|fo]ur",
            "five",
            "six"
        ]
    );
    let enter = || Command::SplitParagraph { at: None };
    for (place, cmd) in [
        (top(0, 1), enter()),
        (top(0, 0), DELETE),
        (top(2, 1), enter()),
        (top(4, 2), enter()),
        (top(3, 0), DELETE),
        (top(6, 1), enter()),
        (top(1, 0), enter()),
    ] {
        ok(&mut e, select(place.clone(), place));
        m.after(&mut e, cmd);
    }
    /* Across its beginning, then all of it, and back. */
    ok(&mut e, select(top(2, 0), top(4, 1)));
    m.after(&mut e, DELETE);
    ok(&mut e, select(top(0, 0), top(5, 0)));
    m.after(&mut e, DELETE);
    for _ in 0..6 {
        m.after(&mut e, Command::Undo);
    }
    for _ in 0..3 {
        m.after(&mut e, Command::Redo);
    }
}

#[test]
fn in_a_cell_the_thread_is_told_in_the_cell() {
    let mut e = with_text("before\nafter");
    let at = top(1, 0).path;
    let (rows, cols) = (2, 2);
    ok(&mut e, Command::InsertTable { at, rows, cols });
    let block = |idx| PathStep::Block { idx };
    let cell = |offset| BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![block(1), PathStep::Cell { row: 1, col: 0 }, block(0)],
        },
        offset,
    };
    ok(&mut e, select(cell(0), cell(0)));
    typed(&mut e, "tea");
    let mut m = Mirror::of(&mut e);
    ok(&mut e, select(cell(0), cell(3)));
    comment(&mut e, "or coffee");
    m.follow(&mut e);
    assert_eq!(
        lines(&m.nodes),
        [
            "before",
            "",
            "",
            "[#1|tea]",
            "comment-1: Sara: or coffee",
            "",
            "after"
        ]
    );
    /* Its own region alone. */
    let (id, resolved) = (1, true);
    let patches = m.after(&mut e, Command::ResolveComment { id, resolved });
    assert_eq!(places(&patches), ["1/comment-1"]);
}

/// The comments and changes a file brings into the stories outside the body.
#[test]
fn headers_notes_and_text_boxes_tell_theirs() {
    let bytes = format_docx::test_fixtures::story_comments_docx();
    let mut e = engine_with(format_docx::read_docx(&bytes).expect("it opens").document);
    let told = lines(&e.build_a11y_nodes());
    let thread = |id: u32| format!("comment-{id}: Reviewer: comment {id}");
    for (marked, id) in [
        ("the [#0|body]1i", 0),
        ("the [#1|head]", 1),
        ("the [#4|foot]", 4),
        ("the [#5|end]", 5),
        ("the [#6|boxed]", 6),
        ("the [#7|inner]", 7),
        ("the [#8|cell]", 8),
        ("the [#3|e]nd", 3),
    ] {
        let of = |line: &String| {
            line.starts_with(&format!("{}:", thread(id).split(':').next().unwrap()))
        };
        assert_eq!(told.iter().filter(|l| of(l)).count(), 1, "{id}: {told:#?}");
        assert!(
            told.iter().any(|l| l.contains(marked)),
            "{marked}: {told:#?}"
        );
    }
    /* Number 2 answers number 1. */
    let answered = format!("{} / Reviewer: comment 2", thread(1));
    assert!(told.contains(&answered), "{told:#?}");
    assert!(
        !told.iter().any(|l| l.starts_with("comment-2")),
        "{told:#?}"
    );
    /* A tracked change in the header. */
    let mut m = Mirror::of(&mut e);
    let enter = Command::EnterHeaderFooter {
        page: 0,
        area: bridge::HeaderFooterArea::Header,
        slot: None,
    };
    m.after(&mut e, enter);
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    typed(&mut e, "new ");
    m.follow(&mut e);
    let told = lines(&m.nodes);
    assert!(
        told.iter().any(|l| l.starts_with("[+You|new ]the")),
        "{told:#?}"
    );
    /* A note is read again alone (issue #1337), its comment with it. */
    let doc = e.undo.current();
    let notes: Vec<engine::NoteAnchor> = doc
        .note_references_under(doc.hidden_text())
        .iter()
        .map(|r| r.anchor)
        .collect();
    assert_eq!(notes.len(), 2);
    for note in notes {
        ok(&mut e, Command::ExitHeaderFooter);
        m.follow(&mut e);
        e.enter_note_story(note, 0, 0);
        typed(&mut e, "more ");
        m.follow(&mut e);
        let told = lines(&m.nodes);
        assert!(told.iter().any(|l| l.contains("[+You|more ]")), "{told:#?}");
    }
}
