//! Issue #1323 — what a reviewer sees beside and in the text, for one who does
//! not see it: the tracked change a run is part of, and the comments on it.
//!
//! A thread is a region of its own behind the paragraph its text begins in
//! ([`A11yNode::Comment`]), as a footnote is; the runs it is on name it. In
//! the body the ranges are [`DocumentTree::comment_ranges`], in every other
//! story the marks in its paragraphs.

use super::*;
use crate::word_guides::GuidedWord;
use bridge::{A11yChange, A11yChangeKind, A11yComment, A11yReply};
use engine::{CommentAnchorKind, CommentDef, CommentRange, Revision, RevisionKind};

/// The change the letter at byte `at` is part of. Of a deletion inside
/// somebody's insertion the deletion: that is what the reader has to know.
pub(crate) fn change_at(p: &engine::Paragraph, at: u32) -> Option<&Revision> {
    p.revisions
        .iter()
        .filter(|r| r.kind.wraps_text() && r.start <= at && at < r.end)
        .max_by_key(|r| r.kind.removes_on_accept())
}

fn a11y_change(r: &Revision) -> A11yChange {
    A11yChange {
        kind: match r.kind {
            RevisionKind::Delete => A11yChangeKind::Deleted,
            RevisionKind::MoveFrom => A11yChangeKind::MovedAway,
            RevisionKind::MoveTo => A11yChangeKind::MovedHere,
            RevisionKind::Insert | RevisionKind::FormatChange => A11yChangeKind::Inserted,
        },
        author: told_name(&r.author),
    }
}

/// Issue #1434 — how many threads one run names, and how long the name of an
/// author (or the tip of a link, issue #1092) in it may be. Every run has its
/// own copy of both, and the file says how many there are: 6,200 comments over
/// 6,200 paragraphs, 64 KB, were 38 million names. Nobody listens to more than
/// some: they are those that begin last, the nearest to the text, and the page
/// says the others in the list of comments, which has every one. Word takes 255
/// characters for a name.
const MAX_THREADS_OF_RUN: usize = 16;
const MAX_NAME_CHARS: usize = 255;

/// `name` as far as [`MAX_NAME_CHARS`].
pub(crate) fn told_name(name: &str) -> String {
    name.chars().take(MAX_NAME_CHARS).collect()
}

/// What the text of a run is besides text.
#[derive(Default, PartialEq)]
pub(crate) struct RunFacts {
    pub(crate) link: Option<bridge::A11yLink>,
    pub(crate) change: Option<A11yChange>,
    pub(crate) comments: Vec<String>,
    pub(crate) guide: Option<bridge::A11yGuide>,
}

impl RunFacts {
    pub(crate) fn at(
        p: &engine::Paragraph,
        links: &[engine::ParagraphLink],
        guides: &[GuidedWord],
        comments: &[Commented],
        at: u32,
    ) -> Self {
        let link = links.iter().find(|l| l.start <= at && at < l.end);
        let over = guides.partition_point(|(word, _)| word.end <= at);
        let over = guides.get(over).filter(|(word, _)| word.start <= at);
        let on = comments.iter().rev().filter(|c| c.lo <= at && at < c.hi);
        let on = on.take(MAX_THREADS_OF_RUN).map(|c| region_name(c.id));
        let mut comments: Vec<String> = on.collect();
        comments.reverse();
        RunFacts {
            link: link.map(a11y_delta::a11y_link),
            change: change_at(p, at).map(a11y_change),
            comments,
            guide: over.map(|(_, guide)| guide.clone()),
        }
    }

    /// Whether `r` says the same.
    pub(crate) fn of(&self, r: &A11yRun) -> bool {
        self.link == r.link
            && self.change == r.change
            && self.comments == r.comments
            && self.guide == r.guide
    }
}

/// Where the facts of the text of `p` change.
pub(crate) fn edges<'a>(
    p: &'a engine::Paragraph,
    links: &'a [engine::ParagraphLink],
    guides: &'a [GuidedWord],
    comments: &'a [Commented],
) -> impl Iterator<Item = u32> + 'a {
    let changes = p.revisions.iter().filter(|r| r.kind.wraps_text());
    links
        .iter()
        .flat_map(|l| [l.start, l.end])
        .chain(changes.flat_map(|r| [r.start, r.end]))
        .chain(guides.iter().flat_map(|(word, _)| [word.start, word.end]))
        .chain(comments.iter().flat_map(|c| [c.lo, c.hi]))
}

/// The name of a thread's region, which the runs it is on point to.
fn region_name(id: u32) -> String {
    format!("comment-{id}")
}

/// A thread on a stretch of one paragraph.
#[derive(Debug, PartialEq)]
pub(crate) struct Commented {
    lo: u32,
    hi: u32,
    id: u32,
    /// Its text begins here.
    begins: bool,
}

impl Commented {
    /// Paragraph `was` reads as `is`, with other results in its fields: the
    /// thread stays on what it is on, on a letter of it at least.
    pub(crate) fn follow(&mut self, was: &engine::Paragraph, is: &engine::Paragraph) {
        self.lo = was.offset_after_update(is, self.lo);
        self.hi = was.offset_after_update(is, self.hi);
        if self.lo >= self.hi {
            self.lo = is.snap_offset(self.hi.saturating_sub(1));
        }
    }
}

/// The threads met while a story is read from its first paragraph on.
#[derive(Default)]
pub(crate) struct StoryThreads {
    /// Their text goes on in the next paragraph.
    open: Vec<u32>,
    told: Vec<u32>,
}

/// The comment threads of a document.
pub(crate) struct Threads<'d> {
    defs: &'d HashMap<u32, CommentDef>,
    /// The answers to each, in the order they were written.
    answers: std::cell::OnceCell<HashMap<u32, Vec<u32>>>,
    /// Those of the body, by the blocks their text begins and ends in.
    at: HashMap<u32, Vec<&'d CommentRange>>,
    /// Those with whole blocks between the two.
    over: Vec<&'d CommentRange>,
}

fn block_of(pos: &engine::LogicalPos) -> u32 {
    match pos.path.steps.first() {
        Some(EnginePathStep::Block(i)) => *i,
        _ => 0,
    }
}

/// The path `push_a11y_block` spells as text.
pub(crate) fn body_path(spelled: &str) -> EngineBlockPath {
    let number = |s: &str| s.parse().unwrap_or(0);
    let step = |s: &str| match s.split_once('x') {
        Some((row, col)) => EnginePathStep::Cell {
            row: number(row),
            col: number(col),
        },
        None => EnginePathStep::Block(number(s)),
    };
    EngineBlockPath {
        steps: spelled.split('.').map(step).collect(),
    }
}

/// The marks of comments in a paragraph of a story, and where they stand.
fn comment_marks(p: &engine::Paragraph) -> impl Iterator<Item = (engine::CommentAnchor, u32)> + '_ {
    let markup = p.source_markup.as_deref();
    markup
        .filter(|m| m.offsets_valid(p.text.len()))
        .into_iter()
        .flat_map(|m| &m.markers)
        .filter_map(move |m| Some((m.comment?, p.snap_offset(m.at))))
}

/// The comment `id` answers, in the end; itself when it answers none.
fn root_of(defs: &HashMap<u32, CommentDef>, id: u32) -> u32 {
    let mut root = id;
    /* A file can name comments that answer each other. */
    for _ in 0..8 {
        match defs.get(&root).and_then(|d| d.parent_id) {
            Some(parent) if defs.contains_key(&parent) => root = parent,
            _ => break,
        }
    }
    root
}

impl<'d> Threads<'d> {
    pub(crate) fn of(doc: &'d DocumentTree) -> Self {
        let mut threads = Threads {
            defs: &doc.comment_defs,
            answers: std::cell::OnceCell::new(),
            at: HashMap::new(),
            over: Vec::new(),
        };
        for range in doc.comment_ranges.iter() {
            if !threads.begins_one(range.id) {
                continue;
            }
            let (first, last) = (block_of(&range.start), block_of(&range.end));
            threads.at.entry(first).or_default().push(range);
            if last != first {
                threads.at.entry(last).or_default().push(range);
            }
            if last > first + 1 {
                threads.over.push(range);
            }
        }
        threads
    }

    /// Whether `id` is a comment that answers no other.
    fn begins_one(&self, id: u32) -> bool {
        self.defs.contains_key(&id) && root_of(self.defs, id) == id
    }

    /// The threads on `p`, the paragraph at `path` of the body or the next one
    /// of a `story`.
    pub(crate) fn on(
        &self,
        p: &engine::Paragraph,
        path: &str,
        story: Option<&RefCell<StoryThreads>>,
    ) -> Vec<Commented> {
        if self.defs.is_empty() {
            return Vec::new();
        }
        let mut here = match story {
            None => self.in_body(p, path),
            Some(story) => self.in_story(p, &mut story.borrow_mut()),
        };
        /* One on a place is on the letter behind it, at the end of the text on
        the last one. */
        for c in here.iter_mut().filter(|c| c.lo == c.hi) {
            match p.text[c.lo as usize..].chars().next() {
                Some(next) => c.hi += next.len_utf8() as u32,
                None => c.lo -= p.text.chars().next_back().map_or(0, char::len_utf8) as u32,
            }
        }
        engine::sort::by_key(&mut here, |c| (c.lo, c.id));
        here
    }

    fn in_body(&self, p: &engine::Paragraph, path: &str) -> Vec<Commented> {
        if self.at.is_empty() {
            return Vec::new();
        }
        let path = body_path(path);
        let top = match path.steps.first() {
            Some(EnginePathStep::Block(i)) => *i,
            _ => return Vec::new(),
        };
        let near = self.at.get(&top).into_iter().flatten();
        let over = |r: &&&CommentRange| block_of(&r.start) < top && top < block_of(&r.end);
        near.chain(self.over.iter().filter(over))
            .filter_map(|r| {
                let start = r.start.path.cmp_doc_order(&path);
                let end = r.end.path.cmp_doc_order(&path);
                if start.is_gt() || end.is_lt() {
                    return None;
                }
                let lo = match start.is_eq() {
                    true => p.snap_offset(r.start.offset),
                    false => 0,
                };
                let hi = match end.is_eq() {
                    true => p.snap_offset(r.end.offset),
                    false => p.text.len() as u32,
                };
                Some(Commented {
                    lo,
                    hi: hi.max(lo),
                    id: r.id,
                    begins: start.is_eq(),
                })
            })
            .collect()
    }

    fn in_story(&self, p: &engine::Paragraph, story: &mut StoryThreads) -> Vec<Commented> {
        let len = p.text.len() as u32;
        let goes_on = |&id: &u32| Commented {
            lo: 0,
            hi: len,
            id,
            begins: false,
        };
        let mut here: Vec<Commented> = story.open.iter().map(goes_on).collect();
        for (mark, at) in comment_marks(p) {
            let id = mark.id;
            let starts = !story.told.contains(&id) && self.begins_one(id);
            match mark.kind {
                CommentAnchorKind::RangeEnd => {
                    story.open.retain(|open| *open != id);
                    if let Some(c) = here.iter_mut().find(|c| c.id == id) {
                        c.hi = at.max(c.lo);
                    }
                }
                /* A comment on a place has its reference alone. */
                CommentAnchorKind::RangeStart | CommentAnchorKind::Reference if starts => {
                    let range = mark.kind == CommentAnchorKind::RangeStart;
                    if range {
                        story.open.push(id);
                    }
                    story.told.push(id);
                    here.push(Commented {
                        lo: at,
                        hi: if range { len } else { at },
                        id,
                        begins: true,
                    });
                }
                _ => {}
            }
        }
        here
    }

    /// The regions of the threads whose text begins `here`.
    pub(crate) fn regions(&self, here: &[Commented]) -> impl Iterator<Item = A11yNode> {
        here.iter()
            .filter(|c| c.begins)
            .filter_map(|c| self.region(c.id))
            .map(A11yNode::Comment)
    }

    fn answers(&self) -> &HashMap<u32, Vec<u32>> {
        self.answers.get_or_init(|| {
            let mut answers: HashMap<u32, Vec<u32>> = HashMap::new();
            for &id in self.defs.keys() {
                let root = root_of(self.defs, id);
                if root != id {
                    answers.entry(root).or_default().push(id);
                }
            }
            for of_one in answers.values_mut() {
                engine::sort::natural(of_one);
            }
            answers
        })
    }

    fn region(&self, id: u32) -> Option<A11yComment> {
        let def = self.defs.get(&id)?;
        let answer = |of: &u32| {
            self.defs.get(of).map(|d| A11yReply {
                author: d.author.clone(),
                text: d.text(),
            })
        };
        Some(A11yComment {
            id: region_name(id),
            author: def.author.clone(),
            text: def.text(),
            resolved: def.resolved,
            replies: (self.answers().get(&id).into_iter().flatten())
                .filter_map(answer)
                .collect(),
        })
    }
}

/// Whether the threads on the blocks an edit left alone are what they were:
/// it made the blocks `was` of `old` into the blocks `now` of `new`.
pub(crate) fn threads_go_on(
    (old, was): (&DocumentTree, &std::ops::Range<usize>),
    (new, now): (&DocumentTree, &std::ops::Range<usize>),
) -> bool {
    if !old.comment_defs.same(&new.comment_defs) {
        return false;
    }
    let by = new.blocks.len() as i64 - old.blocks.len() as i64;
    let place = |a: &engine::LogicalPos, b: &engine::LogicalPos| {
        let (at, to) = (block_of(a) as usize, block_of(b) as usize);
        if was.contains(&at) {
            return now.contains(&to);
        }
        let moved = if at < was.start { 0 } else { by };
        at as i64 + moved == to as i64
            && a.offset == b.offset
            && a.path.steps.get(1..) == b.path.steps.get(1..)
    };
    let (before, after) = (&old.comment_ranges, &new.comment_ranges);
    before.len() == after.len()
        && before
            .iter()
            .zip(after.iter())
            .all(|(a, b)| a.id == b.id && place(&a.start, &b.start) && place(&a.end, &b.end))
}

#[cfg(test)]
mod limit_tests {
    use super::*;

    /// Issue #1434 — what every run has a copy of does not grow with the file.
    #[test]
    fn a_run_names_some_threads_and_the_beginning_of_a_long_name() {
        let doc = engine::DocumentTree::from_paragraphs(["a word".to_owned()]);
        let engine::Block::Paragraph(p) = &doc.blocks[0] else {
            panic!("a paragraph");
        };
        let on = |lo, id| Commented {
            lo,
            hi: 6,
            id,
            begins: false,
        };
        let mut comments: Vec<Commented> = (0..300).map(|id| on(0, id)).collect();
        /* And one on the second word alone. */
        comments.push(on(2, 1_000));
        let first = RunFacts::at(p, &[], &[], &comments, 0);
        assert_eq!(first.comments.len(), MAX_THREADS_OF_RUN);
        assert_eq!(first.comments[0], "comment-284");
        let second = RunFacts::at(p, &[], &[], &comments, 2);
        assert_eq!(second.comments.len(), MAX_THREADS_OF_RUN);
        assert_eq!(second.comments[MAX_THREADS_OF_RUN - 1], "comment-1000");
        assert_eq!(told_name(&"A".repeat(100_000)).len(), MAX_NAME_CHARS);
        assert_eq!(told_name("Sara"), "Sara");
    }
}
