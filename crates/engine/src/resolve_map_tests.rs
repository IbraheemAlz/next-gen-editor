//! Issue #47 — the notes the resolver takes lead every position there and
//! back: over random tracked edits, each shown character is the stored one
//! the map names, and nothing falls off the document.

use crate::{
    Block, BlockPath, DocumentTree, LogicalPos, Paragraph, PathStep, Reach, ResolveMap, Revision,
    RevisionKind, RevisionPick, RowDelete, StoryRef, StoryRoot,
};

const DATE: &str = "2026-12-24T00:00:00Z";

/// A small deterministic generator (xorshift64*).
pub(crate) struct Rng(pub(crate) u64);

impl Rng {
    pub(crate) fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % n.max(1)
    }
}

pub(crate) fn change(kind: RevisionKind) -> Revision {
    Revision {
        start: 0,
        end: 0,
        kind,
        author: "A".into(),
        date: DATE.into(),
        id: None,
        prev_attrs: None,
        move_name: None,
    }
}

/// Every paragraph of `doc` with its path (cells included).
fn paragraphs(doc: &DocumentTree) -> Vec<(BlockPath, Paragraph)> {
    let mut out = Vec::new();
    crate::nesting::for_each_paragraph_nested(&doc.blocks, &mut |path, p| {
        out.push((path, p.clone()));
    });
    out
}

pub(crate) fn random_pos(rng: &mut Rng, doc: &DocumentTree) -> LogicalPos {
    let all = paragraphs(doc);
    let (path, p) = &all[rng.below(all.len())];
    let at = rng.below(p.text.len() + 1) as u32;
    LogicalPos::new(path.clone(), p.snap_offset(at))
}

fn ordered(a: LogicalPos, b: LogicalPos) -> (LogicalPos, LogicalPos) {
    let key = a.path.cmp_doc_order(&b.path).then(a.offset.cmp(&b.offset));
    if key.is_gt() { (b, a) } else { (a, b) }
}

/// Body text around a 3 x 2 table, some paragraphs Arabic.
pub(crate) fn random_doc(rng: &mut Rng) -> DocumentTree {
    const WORDS: [&str; 6] = ["alpha ", "نص ", "b", "gamma-", "é", "عربي"];
    let mut texts = Vec::new();
    for _ in 0..3 + rng.below(5) {
        let mut t = String::new();
        for _ in 0..rng.below(4) {
            t.push_str(WORDS[rng.below(WORDS.len())]);
        }
        texts.push(t);
    }
    let at = rng.below(texts.len()) as u32;
    let mut d = DocumentTree::from_paragraphs(texts).insert_table(BlockPath::top(at), 3, 2);
    for row in 0..3 {
        for col in 0..2 {
            let path = BlockPath {
                steps: vec![
                    PathStep::Block(at),
                    PathStep::Cell { row, col },
                    PathStep::Block(0),
                ],
            };
            if d.paragraph_at_path(&path).is_some() {
                d = d.insert_text(LogicalPos::new(path, 0), WORDS[rng.below(WORDS.len())]);
            }
        }
    }
    d
}

/// One random tracked edit by one of two authors.
pub(crate) fn edit(rng: &mut Rng, d: &DocumentTree) -> DocumentTree {
    let author = ["A", "B"][rng.below(2)];
    let at = random_pos(rng, d);
    match rng.below(7) {
        0 | 1 => d.tracked_insert_text(
            at,
            ["x", "نو", "yz "][rng.below(3)],
            author.into(),
            DATE.into(),
        ),
        2 => d.tracked_split_paragraph(at, author, DATE),
        3 => {
            let tables: Vec<u32> = (0..d.blocks.len() as u32)
                .filter(|&i| matches!(d.blocks[i as usize], Block::Table(_)))
                .collect();
            let Some(&t) = tables.first() else {
                return d.clone();
            };
            let path = BlockPath::top(t);
            let rows = d.table_at_path(&path).map_or(0, |t| t.rows.len());
            let row = rng.below(rows);
            if rng.below(2) == 0 {
                d.tracked_insert_row(path, row, author, DATE)
            } else {
                d.tracked_delete_row(path, row as u32, author, DATE)
            }
        }
        _ => {
            let (start, end) = ordered(at, random_pos(rng, d));
            let rows = [RowDelete::Remove, RowDelete::Clear][rng.below(2)];
            d.try_tracked_delete_range_rows(start, end, author, DATE, rows)
                .map_or_else(|_| d.clone(), |t| t.doc)
        }
    }
}

/// `before` resolved as `after`: every shown place has a stored one that
/// shows there, every character is its stored self, every stored position
/// stands somewhere.
fn check(before: &DocumentTree, after: &DocumentTree, map: &ResolveMap, seed: u64) {
    let body = StoryRef::body();
    for (path, p) in paragraphs(after) {
        let stops: Vec<u32> = (0..=p.text.len() as u32)
            .filter(|&o| p.text.is_char_boundary(o as usize))
            .collect();
        for &o in &stops {
            let shown = LogicalPos::new(path.clone(), o);
            for reach in [Reach::Caret, Reach::Start, Reach::End] {
                let stored = map.before(&body, &shown, reach);
                let sp = before.paragraph_at_path(&stored.path).unwrap_or_else(|| {
                    panic!("seed {seed}: {shown:?} -> {stored:?}: no paragraph")
                });
                assert!(
                    sp.text.is_char_boundary(stored.offset as usize),
                    "seed {seed}: {shown:?} -> {stored:?}"
                );
                let back = map.after(after, &body, &stored);
                assert_eq!(
                    back.pos, shown,
                    "seed {seed}: {reach:?} by way of {stored:?}"
                );
                assert!(back.exact, "seed {seed}: {stored:?} is a place that shows");
            }
            /* The character behind `o`, and the one in front. */
            if let Some(c) = p.text[o as usize..].chars().next() {
                let at = map.before(&body, &shown, Reach::Start);
                let text = &before.paragraph_at_path(&at.path).expect("para").text;
                assert_eq!(
                    text[at.offset as usize..].chars().next(),
                    Some(c),
                    "seed {seed}"
                );
            }
            if let Some(c) = p.text[..o as usize].chars().next_back() {
                for reach in [Reach::End, Reach::Caret] {
                    let at = map.before(&body, &shown, reach);
                    let text = &before.paragraph_at_path(&at.path).expect("para").text;
                    assert_eq!(
                        text[..at.offset as usize].chars().next_back(),
                        Some(c),
                        "seed {seed}"
                    );
                }
            }
        }
    }
    for (path, p) in paragraphs(before) {
        for o in (0..=p.text.len() as u32).filter(|&o| p.text.is_char_boundary(o as usize)) {
            let placed = map.after(after, &body, &LogicalPos::new(path.clone(), o));
            let at = after
                .paragraph_at_path(&placed.pos.path)
                .unwrap_or_else(|| panic!("seed {seed}: {path:?}@{o} -> {placed:?}"));
            assert!(
                at.text.is_char_boundary(placed.pos.offset as usize),
                "seed {seed}: {path:?}@{o} -> {placed:?}"
            );
        }
    }
}

#[test]
fn every_position_finds_its_way_there_and_back() {
    for seed in 1..=600u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut d = random_doc(&mut rng);
        for _ in 0..1 + rng.below(10) {
            d = edit(&mut rng, &d);
        }
        for accept in [true, false] {
            let (after, map) = d.resolve_revisions_mapped(accept, &RevisionPick::All);
            assert!(!after.has_revisions(), "seed {seed}");
            check(&d, &after, &map, seed);
            /* One decision at a time maps like all of them at once. */
            let entries = d.revision_entries();
            if !entries.is_empty() {
                let one = entries[rng.below(entries.len())].at.clone();
                let pick = RevisionPick::Only([one].into_iter().collect());
                let (after, map) = d.resolve_revisions_mapped(accept, &pick);
                check(&d, &after, &map, seed);
            }
        }
    }
}

fn pos(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

/// `abc[del def]` + a deleted mark + `[del gh]ij`: one shown paragraph.
#[test]
fn a_paragraph_without_its_mark_runs_on_in_the_next_one() {
    let d = DocumentTree::from_paragraphs(["abcdef".into(), "ghij".into(), "k".into()])
        .tracked_delete_range(pos(0, 3), pos(1, 2), "A".into(), DATE.into());
    let (after, map) = d.resolve_revisions_mapped(true, &RevisionPick::All);
    assert_eq!(after.to_plain_text(), "abcij\nk");
    let body = StoryRef::body();
    let there = |p: LogicalPos| map.after(&after, &body, &p);
    assert_eq!(there(pos(0, 3)).pos, pos(0, 3));
    assert!(there(pos(0, 3)).exact);
    assert_eq!(there(pos(0, 5)).pos, pos(0, 3), "inside the deletion");
    assert!(!there(pos(0, 5)).exact);
    assert_eq!(there(pos(1, 1)).pos, pos(0, 3));
    assert_eq!(there(pos(1, 3)).pos, pos(0, 4), "behind the i");
    assert_eq!(there(pos(2, 1)).pos, pos(1, 1), "one block up");
    let back = |p: LogicalPos, reach| map.before(&body, &p, reach);
    assert_eq!(back(pos(0, 3), Reach::Caret), pos(0, 3), "behind the c");
    assert_eq!(back(pos(0, 3), Reach::End), pos(0, 3));
    assert_eq!(
        back(pos(0, 3), Reach::Start),
        pos(1, 2),
        "in front of the i"
    );
    assert_eq!(back(pos(1, 0), Reach::Caret), pos(2, 0));
}

/// A caret at the start of what is left of a paragraph stands beside its
/// first character; in a paragraph nothing is left of, behind what went.
#[test]
fn a_caret_at_a_paragraphs_start_stands_beside_the_text_that_shows() {
    let d = DocumentTree::from_paragraphs(["abcdef".into(), "gone".into(), "k".into()])
        .tracked_delete_range(pos(0, 0), pos(0, 3), "A".into(), DATE.into())
        .tracked_delete_range(pos(1, 0), pos(1, 4), "A".into(), DATE.into());
    let (after, map) = d.resolve_revisions_mapped(true, &RevisionPick::All);
    assert_eq!(after.to_plain_text(), "def\n\nk");
    let body = StoryRef::body();
    assert_eq!(map.before(&body, &pos(0, 0), Reach::Caret), pos(0, 3));
    assert_eq!(map.before(&body, &pos(0, 0), Reach::End), pos(0, 0));
    assert_eq!(map.before(&body, &pos(1, 0), Reach::Caret), pos(1, 4));
}

/// A deleted row, a deleted table and a table that was all there was.
#[test]
fn rows_and_tables_that_went_leave_the_caret_beside_them() {
    let cell = |t: u32, row: u32, col: u32| BlockPath {
        steps: vec![
            PathStep::Block(t),
            PathStep::Cell { row, col },
            PathStep::Block(0),
        ],
    };
    let table = || {
        DocumentTree::from_paragraphs(["a".into(), "b".into()]).insert_table(
            BlockPath::top(1),
            3,
            2,
        )
    };
    let body = StoryRef::body();
    let d = table().tracked_delete_row(BlockPath::top(1), 1, "A", DATE);
    let (after, map) = d.resolve_revisions_mapped(true, &RevisionPick::All);
    let there = |p: BlockPath| map.after(&after, &body, &LogicalPos::new(p, 0));
    assert_eq!(
        there(cell(1, 1, 1)).pos.path,
        cell(1, 1, 0),
        "the row below moved up"
    );
    assert!(!there(cell(1, 1, 1)).exact);
    assert_eq!(there(cell(1, 2, 1)).pos.path, cell(1, 1, 1));
    assert_eq!(
        map.before(&body, &LogicalPos::new(cell(1, 1, 1), 0), Reach::Caret)
            .path,
        cell(1, 2, 1)
    );
    /* A rectangle keeps the rows of it that show. */
    let t = BlockPath::top(1);
    let rows = |rows| map.rows_after(&after, &body, &t, rows).map(|(_, r)| r);
    assert_eq!(rows((0, 1)), Some((0, 0)));
    assert_eq!(rows((1, 2)), Some((1, 1)));
    assert_eq!(rows((0, 2)), Some((0, 1)));
    assert_eq!(rows((1, 1)), None, "the row that went");
    assert_eq!(map.rows_before(&body, &t, (0, 1)), (t.clone(), (0, 2)));
    assert_eq!(map.rows_before(&body, &t, (1, 1)), (t.clone(), (2, 2)));

    let d = table()
        .tracked_delete_whole_table(&BlockPath::top(1), "A", DATE)
        .expect("a table")
        .doc;
    let (after, map) = d.resolve_revisions_mapped(true, &RevisionPick::All);
    assert_eq!(after.to_plain_text(), "a\nb");
    let gone = map.after(&after, &body, &LogicalPos::new(cell(1, 0, 0), 0));
    assert_eq!((gone.pos, gone.exact), (pos(1, 0), false));
    assert_eq!(map.rows_after(&after, &body, &t, (0, 2)), None);
    assert_eq!(map.before(&body, &pos(1, 1), Reach::Caret), pos(2, 1));
}

/// The box a paragraph anchors moves with its text, and goes with it.
#[test]
fn a_text_boxs_story_is_found_again_by_its_anchor() {
    let d = DocumentTree::from_paragraphs(["abcd".into()]);
    let (d, _, _) = d.insert_text_box_at(pos(0, 4), 1_000_000, 500_000);
    let boxed = |at: u32| StoryRef {
        root: StoryRoot::Body,
        boxes: vec![(BlockPath::top(0), at)],
    };
    assert!(d.story_blocks(&boxed(4)).is_some());
    let cut = d.tracked_delete_range(pos(0, 1), pos(0, 3), "A".into(), DATE.into());
    let (after, map) = cut.resolve_revisions_mapped(true, &RevisionPick::All);
    assert_eq!(map.story_after(&after, &boxed(4)), Some(boxed(2)));
    assert_eq!(map.story_before(&boxed(2)), boxed(4));
    let all = d.tracked_delete_range(pos(0, 3), pos(0, 7), "A".into(), DATE.into());
    let (after, map) = all.resolve_revisions_mapped(true, &RevisionPick::All);
    assert_eq!(map.story_after(&after, &boxed(4)), None);
}

/// A paragraph several of whose changes were made at once and which keeps
/// one of them pending maps by what went, not by what is recorded.
#[test]
fn only_what_goes_moves_a_position() {
    let mut d = DocumentTree::from_paragraphs(["one two three".into()]);
    if let Some(Block::Paragraph(p)) = d.blocks.get_mut(0) {
        p.revisions = vec![
            Revision {
                start: 0,
                end: 4,
                ..change(RevisionKind::Delete)
            },
            Revision {
                start: 4,
                end: 8,
                ..change(RevisionKind::Insert)
            },
        ];
    }
    let entries = d.revision_entries();
    let second = entries[1].at.clone();
    let pick = RevisionPick::Only([second].into_iter().collect());
    let (after, map) = d.resolve_revisions_mapped(true, &pick);
    assert!(map.is_identity());
    assert_eq!(after.to_plain_text(), d.to_plain_text());
}
