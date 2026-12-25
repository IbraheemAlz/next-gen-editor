//! Issue #922 — the layout made from the last one is the layout made in full.
//!
//! Two engines get the same random commands on the same random document. One
//! lays out as it does for a user, the other in full every time; after every
//! command their pages are compared box for box.

use super::*;
use crate::incremental_layout::{FullLayouts, Tally, same_page, tally};
use crate::tests::test_engine_with_doc;
use crate::varied_documents::{Rng, With, varied_document};
use bridge::{HeaderFooterArea, ListKind, MarkupView, SectionBreakKind};
use engine::Block;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    match Box::pin(fut).as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

pub(crate) struct Twins {
    pub(crate) quick: Engine,
    full: Engine,
    /// Every page the quick one gave a name, by its name.
    named: HashMap<u64, PageBox>,
    /// What the quick one's deltas have made of the screen reader's mirror.
    mirror: Vec<A11yNode>,
}

impl Twins {
    /// Two engines on `doc`, laid out `depth` points deep.
    pub(crate) fn new(doc: DocumentTree, depth: f32) -> Self {
        let engine = |doc| {
            let mut e = test_engine_with_doc(doc);
            e.lazy_layout.min_target_y = depth;
            e
        };
        Self {
            quick: engine(doc.clone()),
            full: engine(doc),
            named: HashMap::new(),
            mirror: Vec::new(),
        }
    }

    /// Something is done to each of the two.
    pub(crate) fn each(&mut self, f: impl Fn(&mut Engine)) {
        f(&mut self.quick);
        f(&mut self.full);
    }

    /// Both do the same; the full one borrows what the other has shaped (the
    /// caches go by content, so they are the same for both).
    fn in_full<T>(&mut self, f: impl FnOnce(&mut Engine) -> T) -> T {
        let _full = FullLayouts::on();
        std::mem::swap(&mut self.quick.layout_cache, &mut self.full.layout_cache);
        let out = f(&mut self.full);
        std::mem::swap(&mut self.quick.layout_cache, &mut self.full.layout_cache);
        out
    }

    pub(crate) fn apply(&mut self, cmd: &Command, what: &str) {
        let a = block_on(self.quick.apply(cmd.clone()));
        let b = self.in_full(|e| block_on(e.apply(cmd.clone())));
        assert_eq!(format!("{a:?}"), format!("{b:?}"), "{what}: the reply");
        self.compare(what);
    }

    pub(crate) fn compare(&mut self, what: &str) {
        self.compare_pages(what);
        let delta = self.quick.build_a11y_delta();
        a11y_semantics_tests::apply_patches(&mut self.mirror, delta);
        let nodes = self.full.in_view(|e| e.build_a11y_nodes());
        assert!(
            self.mirror == nodes,
            "{what}: the mirror\n{}",
            first_difference(&self.mirror, &nodes)
        );
        /* Issue #1163 — what is kept for the marks over the pages. */
        let marks = |e: &mut Engine| {
            let pictures = e.in_view(|e| e.image_geometry()).expect("pictures");
            format!("{:?} {pictures:?}", e.comment_highlights_event())
        };
        let (quick, full) = (marks(&mut self.quick), self.in_full(marks));
        assert_eq!(quick, full, "{what}: the marks");
    }

    fn compare_pages(&mut self, what: &str) {
        let composing = self.quick.composition.is_some();
        for with_composition in if composing {
            &[true, false][..]
        } else {
            &[true]
        } {
            let lay = |e: &mut Engine| {
                e.in_view(|e| {
                    let target = e.band_target();
                    e.ensure_layout_snapshot(e.scale(), *with_composition, target)
                        .expect("a layout");
                });
            };
            lay(&mut self.quick);
            self.in_full(lay);
            let (a, b) = (
                self.quick.layout_snapshot.borrow(),
                self.full.layout_snapshot.borrow(),
            );
            let (a, b) = (a.as_ref().expect("quick"), b.as_ref().expect("full"));
            assert_eq!(a.pages.len(), b.pages.len(), "{what}: pages");
            for (i, (x, y)) in a.pages.iter().zip(&b.pages).enumerate() {
                assert!(
                    same_page(x, y),
                    "{what}: page {i}\n{}",
                    first_difference(x, y)
                );
            }
            for (i, (x, y)) in a.page_paths.iter().zip(&b.page_paths).enumerate() {
                assert_eq!(x, y, "{what}: paths of page {i}\n{:#?}", a.pages[i].blocks);
            }
            assert_eq!(
                (a.info.is_full_layout, a.info.remaining_blocks),
                (b.info.is_full_layout, b.info.remaining_blocks),
                "{what}: the end"
            );
            assert_eq!(a.info.open_from_page, b.info.open_from_page, "{what}: open");
            assert_eq!(a.info.degradations, b.info.degradations, "{what}: notes");
            for (i, (x, y)) in a.facts.iter().zip(&b.facts).enumerate() {
                assert_eq!(x.unnamed(), y.unnamed(), "{what}: facts of page {i}");
            }
            for (facts, page) in a.facts.iter().zip(&a.pages) {
                let known = self
                    .named
                    .entry(facts.stamp)
                    .or_insert_with(|| page.clone());
                /* The numbers of its paragraphs are not on it. */
                let shown = render::scene::build_single_page_scene;
                assert!(
                    same_page(known, page) || shown(known) == shown(page),
                    "{what}: two pages of one name"
                );
            }
        }
    }
}

/// Where two pages (or mirrors) differ, short enough to read.
pub(crate) fn first_difference<T: std::fmt::Debug>(a: &T, b: &T) -> String {
    let (a, b) = (format!("{a:#?}"), format!("{b:#?}"));
    let line = a.lines().zip(b.lines()).position(|(x, y)| x != y);
    let from = line.unwrap_or(0).saturating_sub(12);
    let part = |s: &str| s.lines().skip(from).take(20).collect::<Vec<_>>().join("\n");
    format!("quick:\n{}\nfull:\n{}", part(&a), part(&b))
}

/// Any place in the body's text.
pub(crate) fn place(rng: &mut Rng, doc: &DocumentTree) -> BridgeLogicalPos {
    let top = rng.below(doc.blocks.len());
    let mut steps = vec![BridgePathStep::Block { idx: top as u32 }];
    let mut block = &doc.blocks[top];
    while let Block::Table(t) = block {
        let row = rng.below(t.rows.len());
        let col = rng.below(t.rows[row].cells.len());
        let idx = rng.below(t.rows[row].cells[col].blocks.len());
        steps.push(BridgePathStep::Cell {
            row: row as u32,
            col: col as u32,
        });
        steps.push(BridgePathStep::Block { idx: idx as u32 });
        block = &t.rows[row].cells[col].blocks[idx];
    }
    let text = block.as_paragraph().map_or("", |p| &p.text);
    let stops: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let stop = rng.below(stops.len() + 1);
    BridgeLogicalPos {
        path: BridgeBlockPath { steps },
        offset: stops.get(stop).copied().unwrap_or(text.len()) as u32,
    }
}

pub(crate) fn select(a: BridgeLogicalPos, b: BridgeLogicalPos) -> Command {
    Command::SetSelection {
        range: BridgeLogicalRange {
            start: a,
            end: b.clone(),
        },
        caret: b,
    }
}

pub(crate) fn range_at(at: &BridgeLogicalPos) -> BridgeLogicalRange {
    BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    }
}

fn type_text(text: &str) -> Command {
    Command::InsertText {
        at: None,
        text: text.to_string(),
    }
}

/// A copied word with its footnote (issue #1086).
const PASTED_NOTE: &str = "<p>copied<a style=\"mso-footnote-id:ftn7\">\
    <sup style=\"mso-special-character:footnote\">7</sup></a> word</p>\
    <div style=\"mso-element:footnote-list\"><div style=\"mso-element:footnote\" id=\"ftn7\">\
    <p><a style=\"mso-footnote-id:ftn7\"><sup style=\"mso-special-character:footnote\">7</sup>\
    </a> a copied note</p></div></div>";

/// What a user may do next.
pub(crate) fn something(rng: &mut Rng, doc: &DocumentTree) -> Vec<Command> {
    let at = place(rng, doc);
    let caret = select(at.clone(), at.clone());
    let delete = |forward, by_word| Command::DeleteAtCaret { forward, by_word };
    let table = doc.blocks.iter().position(|b| b.as_table().is_some());
    match rng.below(28) {
        0..=4 => vec![caret, type_text("a"), type_text("b")],
        5 => vec![
            caret,
            type_text(&"many more words ".repeat(1 + rng.below(20))),
        ],
        6 | 7 => vec![caret, Command::SplitParagraph { at: None }],
        8 => vec![caret, delete(rng.chance(50), rng.chance(30))],
        9 => {
            /* To the start of a paragraph, and into the one in front. */
            let at = BridgeLogicalPos {
                offset: 0,
                ..at.clone()
            };
            vec![select(at.clone(), at), delete(false, false)]
        }
        10 => {
            let near = rng.below(3) as u32;
            let mut end = at.clone();
            if let [BridgePathStep::Block { idx }] = end.path.steps[..]
                && (idx + near) < doc.blocks.len() as u32
                && doc.blocks[(idx + near) as usize].as_paragraph().is_some()
            {
                end = BridgeLogicalPos {
                    path: BridgeBlockPath::top(idx + near),
                    offset: 0,
                };
            }
            vec![select(at, end), delete(false, false)]
        }
        11 => vec![Command::InsertPageBreak { at: Some(at) }],
        12 => {
            let kind = *rng.pick(&[
                SectionBreakKind::NextPage,
                SectionBreakKind::Continuous,
                SectionBreakKind::EvenPage,
                SectionBreakKind::OddPage,
            ]);
            vec![Command::InsertSectionBreak { at: Some(at), kind }]
        }
        13 => vec![caret, Command::InsertTableAtCaret { rows: 3, cols: 2 }],
        14 => {
            let Some(i) = table else { return vec![caret] };
            let table_path = BridgeBlockPath::top(i as u32);
            vec![if rng.chance(50) {
                Command::InsertRow {
                    table_path,
                    row: 0,
                    side: bridge::InsertSide::After,
                }
            } else {
                Command::DeleteRow { table_path, row: 0 }
            }]
        }
        15 => vec![Command::Undo],
        16 => vec![Command::Undo, Command::Undo, Command::Redo],
        17 => vec![Command::ToggleList {
            range: Some(range_at(&at)),
            kind: *rng.pick(&[ListKind::Bullet, ListKind::Number]),
        }],
        18 => vec![Command::SetParagraphSpacing {
            range: Some(range_at(&at)),
            before_pt: Some(3.0 * rng.below(8) as f32),
            after_pt: Some(3.0 * rng.below(8) as f32),
        }],
        19 => vec![Command::ApplyStyle {
            range: Some(range_at(&at)),
            style_id: Some((*rng.pick(&["Heading1", "Tight", "Quote"])).to_string()),
        }],
        20 => vec![Command::SetColumns {
            at: Some(at),
            count: 1 + rng.below(3) as u8,
            gutter_pt: 12.0,
            cols: Vec::new(),
            separator: None,
        }],
        21 if rng.chance(50) => vec![
            caret,
            Command::PasteHtml {
                html: PASTED_NOTE.to_string(),
                media: Vec::new(),
            },
        ],
        21 => vec![
            Command::InsertFootnote { at: Some(at) },
            type_text("a note"),
            Command::ExitHeaderFooter,
        ],
        22 => vec![Command::InsertField {
            at: Some(at),
            kind: *rng.pick(&[bridge::FieldKind::Page, bridge::FieldKind::NumPages]),
        }],
        23 => vec![
            caret,
            Command::BeginComposition { at: None },
            Command::UpdateComposition {
                text: "composed".to_string(),
                target_range: None,
            },
            Command::EndComposition {
                commit: rng.chance(60),
            },
        ],
        24 => vec![
            Command::EnterHeaderFooter {
                page: 0,
                area: HeaderFooterArea::Footer,
                slot: None,
            },
            type_text("x"),
            Command::ExitHeaderFooter,
        ],
        25 => vec![Command::InsertTextBox {
            at: Some(at),
            width_emu: 900_000,
            height_emu: 500_000,
        }],
        _ => {
            let (start, end) = ordered(at, place(rng, doc));
            let point = rng.chance(20);
            vec![Command::InsertComment {
                range: Some(BridgeLogicalRange {
                    end: if point { start.clone() } else { end },
                    start,
                }),
                text: "a comment".into(),
                author: "Ada".into(),
            }]
        }
    }
}

/// Layouts a test must have seen that kept pages in front, and as many of the
/// kind it is about ([`JOINED`], [`BANDS`]).
const ENOUGH: usize = 6;

/// Those that took pages from behind.
const JOINED: fn(&Tally) -> usize = |tally| tally.joined;

/// Those that put a header on the pages there were.
const BANDS: fn(&Tally) -> usize = |tally| tally.bands;

/// Random documents of `blocks` blocks, laid out `depth` points deep: `step`
/// is done `steps` times to the twins on each, from the seed `first` on, until
/// [`ENOUGH`] layouts were made from the one before, and so many of `kind`.
/// `SEEDS=200` takes that many documents, `SEED=7` this one.
///
/// Which document a seed makes changes with everything `varied_documents.rs`
/// learns, and some are laid out whole at every edit: with line numbers, with
/// notes numbered by their pages, with an object that has to be held (#1341).
/// Those are compared as they are opened and in three steps; then it is the
/// turn of the next one.
fn documents(
    first: u64,
    (blocks, with): (usize, With),
    depth: f32,
    steps: usize,
    kind: fn(&Tally) -> usize,
    mut step: impl FnMut(&mut Twins, &mut Rng, &str),
) {
    let number = |name| std::env::var(name).ok().and_then(|n| n.parse::<u64>().ok());
    let (seeds, asked) = match (number("SEED"), number("SEEDS")) {
        (Some(one), _) => (one..one + 1, true),
        (None, Some(many)) => (first..first + many, true),
        (None, None) => (first..first + 30, false),
    };
    /* Issue #1071 — of small tables too, only the changed rows. */
    kept_table::SHORTEST.with(|n| n.set(2));
    let before = tally();
    let enough =
        |now: Tally| now.kept >= before.kept + ENOUGH && kind(&now) >= kind(&before) + ENOUGH;
    let reused = || tally().kept + tally().joined;
    for seed in seeds {
        let mut rng = Rng::new(seed);
        let doc = varied_document(&mut rng, blocks, with);
        let mut twins = Twins::new(doc, depth);
        twins.compare(&format!("seed {seed}: opened"));
        let opened = reused();
        for i in 0..steps {
            if i == 3 && !asked && reused() == opened {
                break;
            }
            step(&mut twins, &mut rng, &format!("seed {seed} step {i}"));
        }
        let now = tally();
        println!("seed {seed}: {now:?}");
        assert_eq!(now.lost, 0, "seed {seed}: a rule is missing");
        if !asked && enough(now) {
            return;
        }
    }
    let now = tally();
    assert!(enough(now), "hardly anything to compare: {now:?}");
}

/// Something is done to the body, and now and then more of it is shown.
fn run(first: u64, blocks: usize, steps: usize, with: With, depth: f32) {
    documents(
        first,
        (blocks, with),
        depth,
        steps,
        JOINED,
        |twins, rng, what| {
            let doc = twins.quick.undo.current().clone();
            let more_shown = depth < 1.0e6 && rng.chance(15);
            for cmd in something(rng, &doc) {
                twins.apply(&cmd, &format!("{what}: {}", short(&cmd)));
            }
            if more_shown {
                for e in [&mut twins.quick, &mut twins.full] {
                    e.lazy_layout.min_target_y += 700.0;
                }
                twins.compare(&format!("{what}: a longer band"));
            }
        },
    );
}

/// The first words of a command.
fn short(cmd: &Command) -> String {
    format!("{cmd:?}").chars().take(160).collect()
}

#[test]
fn a_layout_made_from_the_last_one_is_the_one_made_in_full() {
    run(10, 30, 16, With::EVERYTHING, 1.0e9);
}

#[test]
fn a_band_made_from_the_last_one_is_the_one_made_in_full() {
    run(3, 30, 16, With::EVERYTHING, 700.0);
}

/// Issue #910 — the switch of hidden text, by itself and with the marks, turned
/// between the edits.
#[test]
fn a_layout_that_shows_hidden_text_is_the_one_made_in_full() {
    for depth in [1.0e9, 700.0] {
        documents(
            40,
            (30, With::EVERYTHING),
            depth,
            16,
            JOINED,
            |twins, rng, what| {
                if rng.chance(30) {
                    let marks = Command::SetFormattingMarks {
                        enabled: rng.chance(30),
                        names: Default::default(),
                        hidden_text: rng.chance(60),
                    };
                    twins.apply(&marks, &format!("{what}: {}", short(&marks)));
                }
                let doc = twins.quick.undo.current().clone();
                for cmd in something(rng, &doc) {
                    twins.apply(&cmd, &format!("{what}: {}", short(&cmd)));
                }
            },
        );
    }
}

/// Issue #1086 — a pasted note changes the numbers of those behind it, on
/// pages the paste does not touch.
#[test]
fn a_pasted_note_renumbers_the_pages_behind_it() {
    let text = "many words that fill a line of the page ".repeat(12);
    let doc = DocumentTree::from_paragraphs((0..40).map(|_| text.clone()));
    let mut twins = Twins::new(doc, 1.0e9);
    let mut steps = Vec::new();
    for idx in [38, 20] {
        steps.push(Command::InsertFootnote {
            at: Some(bpos_top(idx, 4)),
        });
        steps.push(type_text("a note"));
        steps.push(Command::ExitHeaderFooter);
    }
    for idx in [0, 21] {
        steps.push(select(bpos_top(idx, 4), bpos_top(idx, 4)));
        steps.push(Command::PasteHtml {
            html: PASTED_NOTE.to_string(),
            media: Vec::new(),
        });
    }
    steps.push(Command::Undo);
    for (i, cmd) in steps.iter().enumerate() {
        twins.apply(cmd, &format!("step {i}"));
    }
    assert_eq!(twins.quick.undo.current().note_references().len(), 3);
}

/// Issue #1080 — what joins a page moves the text above it.
#[test]
fn aligned_pages_are_laid_out_as_in_full() {
    let with = With {
        aligned: true,
        ..With::EVERYTHING
    };
    run(41, 20, 8, with, 1.0e9);
    run(61, 20, 8, with, 700.0);
}

/// Issue #185 — tables beside the text go with their paragraphs, and what they
/// take from the text with them.
#[test]
fn tables_beside_the_text_are_laid_out_as_in_full() {
    let some = With {
        beside: true,
        tables: true,
        sections: true,
        columns: true,
        fields: true,
        ..With::default()
    };
    let all = With {
        beside: true,
        ..With::EVERYTHING
    };
    run(61, 20, 8, some, 1.0e9);
    run(81, 20, 8, all, 700.0);
}

/// Issue #1079 — a note longer than a page has the pages between to itself.
#[test]
fn long_notes_are_laid_out_as_in_full() {
    let with = With {
        notes: true,
        long_notes: true,
        sections: true,
        columns: true,
        ..With::default()
    };
    run(5, 20, 8, with, 1.0e9);
    run(25, 20, 8, with, 700.0);
}

/// Issue #1148 — the page of a review view is another document, made anew for
/// every edit.
#[test]
fn a_review_view_made_from_the_last_one_is_the_one_made_in_full() {
    let mut steps = 0;
    let plain = (30, With::default());
    documents(2, plain, 1.0e9, 24, JOINED, |twins, rng, what| {
        if !twins.quick.tracking_changes {
            twins.apply(&Command::ToggleTrackChanges { enabled: true }, "recording");
        }
        steps += 1;
        if steps % 5 == 0 {
            let view = *rng.pick(&[
                MarkupView::SimpleMarkup,
                MarkupView::SimpleMarkup,
                MarkupView::NoMarkup,
                MarkupView::Original,
                MarkupView::AllMarkup,
            ]);
            let cmd = Command::SetMarkupView { view };
            twins.apply(&cmd, &format!("{what}: {view:?}"));
        }
        /* Places are those of the page. */
        let page = match twins.quick.lens() {
            Some(lens) => (**lens.shown()).clone(),
            None => twins.quick.undo.current().clone(),
        };
        for cmd in something(rng, &page) {
            twins.apply(&cmd, &format!("{what}: {}", short(&cmd)));
        }
    });
}

/// The first change of a document gives its page a bar; the other pages stay as
/// they are.
#[test]
fn the_first_tracked_letter_lays_out_its_own_page() {
    let text = "many words that fill a line of the page ".repeat(12);
    let doc = DocumentTree::from_paragraphs((0..90).map(|_| text.clone()));
    let mut twins = Twins::new(doc, 1.0e9);
    let at = bpos_top(60, 4);
    for cmd in [
        Command::ToggleTrackChanges { enabled: true },
        select(at.clone(), at),
    ] {
        twins.apply(&cmd, "a click");
    }
    for cmd in [type_text("a"), Command::Undo, Command::Redo] {
        let before = tally();
        twins.apply(&cmd, &format!("{cmd:?}"));
        let after = tally();
        let snap = twins.quick.layout_snapshot.borrow();
        let pages = snap.as_ref().expect("a layout").pages.len();
        /* The other engine lays out all of them. */
        let fresh = after.fresh_pages - before.fresh_pages - pages;
        assert_eq!(after.lost, 0, "{cmd:?}");
        assert!(
            pages > 12 && (1..=3).contains(&fresh),
            "{cmd:?}: {fresh} of {pages}"
        );
    }
}

/// Issue #1148 — and costs its own pages, wherever the document has changes.
#[test]
fn a_letter_in_a_review_view_lays_out_its_own_pages() {
    let text = "many words that fill a line of the page ".repeat(12);
    let mut doc = DocumentTree::from_paragraphs((0..300).map(|_| text.clone()));
    let (who, when) = ("Ada", "2026-12-24T00:00:00Z");
    for block in [0, 299] {
        let at = |offset| EnginePos::new(EngineBlockPath::top(block), offset);
        doc = doc.tracked_delete_range(at(5), at(11), who.into(), when.into());
        doc = doc.tracked_insert_text(at(20), "new ", who.into(), when.into());
    }
    let start = EnginePos::new(EngineBlockPath::top(0), 0);
    let head = DocumentTree::from_text("header");
    let head = head.tracked_insert_text(start, "new ", who.into(), when.into());
    doc.headers.insert("rId9".into(), head.blocks.to_vec());
    doc.body_section.header_refs.default = Some("rId9".into());
    /* In the third one nothing is edited. */
    for view in [MarkupView::SimpleMarkup, MarkupView::NoMarkup] {
        let mut e = test_engine_with_doc(doc.clone());
        e.lazy_layout.min_target_y = 1.0e9;
        let apply = |e: &mut Engine, cmd| {
            let evt = block_on(e.apply(cmd));
            assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
            e.build_a11y_delta();
        };
        apply(&mut e, Command::SetMarkupView { view });
        apply(&mut e, select(bpos_top(150, 4), bpos_top(150, 4)));
        let lay = |e: &mut Engine| {
            e.in_view(|e| {
                e.ensure_layout_snapshot(e.scale(), true, e.band_target())
                    .map(|_| ())
            })
            .expect("a layout");
            tally()
        };
        let before = lay(&mut e);
        apply(&mut e, type_text("a"));
        let after = lay(&mut e);
        let pages = after.pages - before.pages;
        let fresh = after.fresh_pages - before.fresh_pages;
        assert!(
            pages > 40 && (1..=3).contains(&fresh),
            "{view:?}: {fresh} of {pages}"
        );
        let mirror = e.a11y_cache.as_ref().expect("a mirror").read;
        assert_eq!(mirror, 1, "{view:?}");
    }
}

/// The notes `doc` refers to, each once.
fn notes_of(doc: &DocumentTree) -> Vec<engine::NoteAnchor> {
    let mut notes: Vec<_> = doc.note_references().iter().map(|r| r.anchor).collect();
    notes.dedup();
    notes
}

/// Put the caret into `note`, as a click on it does.
fn enter_note(e: &mut Engine, note: engine::NoteAnchor) -> bool {
    let story = engine::StoryRef::of(engine::StoryRoot::Note(note.kind, note.id as i32));
    let entry = e.story_entry(&story).unwrap_or_else(|e| panic!("{e:?}"));
    let there = entry.is_some();
    if let Some(entry) = entry {
        e.enter_story(entry);
    }
    there
}

/// Issue #1337 — a note stands on the page that refers to it, on the next ones
/// when it is long, behind the text when it is an endnote; in columns, in
/// sections of other widths, below the text or at the foot of the page.
#[test]
fn a_page_with_an_edited_note_is_laid_out_as_in_full() {
    let mut notes_written = 0;
    let mut step = |twins: &mut Twins, rng: &mut Rng, what: &str| {
        let doc = twins.quick.undo.current().clone();
        let notes = notes_of(&doc);
        let mut cmds = if notes.is_empty() {
            let at = Some(place(rng, &doc));
            vec![Command::InsertFootnote { at }, type_text("the first")]
        } else if rng.chance(25) {
            something(rng, &doc)
        } else {
            let note = *rng.pick(&notes);
            let entered = enter_note(&mut twins.quick, note);
            assert_eq!(twins.in_full(|e| enter_note(e, note)), entered, "{what}");
            if !entered {
                return;
            }
            notes_written += 1;
            twins.compare(&format!("{what}: into {note:?}"));
            let long = "a longer remark that goes on ".repeat(1 + rng.below(60));
            match rng.below(6) {
                0 | 1 => vec![type_text("a"), type_text("b")],
                2 => vec![type_text(&long), Command::Undo, Command::Redo],
                3 => vec![type_text(&long), type_text("c")],
                4 => vec![
                    Command::SplitParagraph { at: None },
                    type_text("d"),
                    Command::Undo,
                ],
                _ => vec![
                    Command::DeleteAtCaret {
                        forward: true,
                        by_word: true,
                    },
                    type_text("e"),
                ],
            }
        };
        cmds.push(Command::ExitHeaderFooter);
        for cmd in cmds {
            twins.apply(&cmd, &format!("{what}: {}", short(&cmd)));
        }
    };
    for (first, depth) in [(10, 1.0e9), (30, 700.0)] {
        documents(first, (30, With::EVERYTHING), depth, 8, JOINED, &mut step);
    }
    assert!(notes_written > 5, "{notes_written}");
}

/// Issue #235 — sections of other margins on one page: its notes are as wide
/// as the page, what goes on behind it as the next one.
#[test]
fn notes_of_a_shared_page_are_laid_out_as_in_full() {
    for margins in [[20.0, 100.0], [100.0, 20.0]] {
        let mut behind = vec![page_note_width_tests::PLAIN; 40];
        behind[0] = &[2];
        behind[2] = &[3];
        behind[30] = &[4];
        let notes = [30, 260, 12, 12];
        let doc = page_note_width_tests::document(margins, [&[&[1]], &behind], &notes);
        let mut twins = Twins::new(doc.clone(), 1.0e9);
        twins.compare("opened");
        for block in [0, 1, 4, 35] {
            for text in ["a", "words "] {
                let at = Some(bpos_top(block, 0));
                let text = text.repeat(20);
                let cmd = Command::InsertText { at, text };
                twins.apply(&cmd, &format!("{margins:?}: in line {block}"));
            }
        }
        for note in notes_of(&doc) {
            assert!(enter_note(&mut twins.quick, note));
            assert!(twins.in_full(|e| enter_note(e, note)));
            for cmd in [
                type_text("a"),
                type_text(&"more words ".repeat(40)),
                Command::Undo,
                Command::ExitHeaderFooter,
            ] {
                twins.apply(&cmd, &format!("{margins:?}: in {note:?}"));
            }
        }
    }
    let tally = tally();
    assert_eq!(tally.lost, 0, "a rule is missing");
    assert!(tally.kept > 0 && tally.joined > 0, "{tally:?}");
}

/// A document of some forty pages; notes on two of them.
fn pages_with_notes() -> DocumentTree {
    let text = "many words that fill a line of the page ".repeat(12);
    let mut e = test_engine_with_doc(DocumentTree::from_paragraphs(
        (0..300).map(|_| text.clone()),
    ));
    e.lazy_layout.min_target_y = 1.0e9;
    for cmd in [
        Command::InsertFootnote {
            at: Some(bpos_top(150, 4)),
        },
        type_text("a footnote"),
        Command::ExitHeaderFooter,
        Command::InsertFootnote {
            at: Some(bpos_top(20, 4)),
        },
        type_text("another one"),
        Command::ExitHeaderFooter,
        Command::InsertEndnote {
            at: Some(bpos_top(100, 4)),
        },
        type_text("an endnote"),
        Command::ExitHeaderFooter,
    ] {
        let evt = block_on(e.apply(cmd));
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    }
    e.undo.current().clone()
}

/// From here on the changes are tracked, and the page shows them as Word does
/// when it opens: it is another document then, made anew for every edit (issue
/// #1148).
fn review() -> [Command; 3] {
    [
        Command::ToggleTrackChanges { enabled: true },
        type_text("x"),
        Command::SetMarkupView {
            view: MarkupView::SimpleMarkup,
        },
    ]
}

/// What the page shows, a review view as well, is laid out down to its end.
fn lay_out_the_page(e: &mut Engine) {
    e.in_view(|e| {
        let target = e.band_target();
        e.ensure_layout_snapshot(e.scale(), true, target)
            .expect("a layout");
    });
}

/// Issue #1337 — a letter in a note costs the pages of the note, and the
/// screen reader the one paragraph that refers to it.
#[test]
fn a_letter_in_a_note_lays_out_its_own_pages() {
    let doc = pages_with_notes();
    let notes = notes_of(&doc);
    assert_eq!(notes.len(), 3);
    let plain = notes.iter().map(|&note| (note, false));
    for (note, reviewed) in plain.chain([(notes[0], true), (notes[2], true)]) {
        let mut e = test_engine_with_doc(doc.clone());
        e.lazy_layout.min_target_y = 1.0e9;
        let lay = |e: &mut Engine| {
            lay_out_the_page(e);
            e.build_a11y_delta();
            tally()
        };
        lay(&mut e);
        assert!(enter_note(&mut e, note));
        for cmd in review().into_iter().filter(|_| reviewed) {
            let evt = block_on(e.apply(cmd));
            assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
        }
        for cmd in [type_text("a"), type_text("b"), Command::Undo] {
            let before = lay(&mut e);
            let evt = block_on(e.apply(cmd.clone()));
            assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
            let after = lay(&mut e);
            let pages = after.pages - before.pages;
            let fresh = after.fresh_pages - before.fresh_pages;
            let what = format!("{note:?} {cmd:?}, reviewed: {reviewed}");
            assert_eq!(after.lost, 0, "{what}");
            assert!(
                pages > 40 && (1..=3).contains(&fresh),
                "{what}: {fresh} of {pages}"
            );
            let read = e.a11y_cache.as_ref().expect("a mirror").read;
            assert_eq!(read, 1, "{what}: blocks read");
        }
    }
}

/// Issue #1337 — a header or footer stands on every page of its sections, each
/// with its own number, on paper of other sizes. It may take room from their
/// text, have none of its own any more, or a logo between their lines.
#[test]
fn pages_with_an_edited_header_are_laid_out_as_in_full() {
    let mut step = |twins: &mut Twins, rng: &mut Rng, what: &str| {
        let doc = twins.quick.undo.current().clone();
        let mut cmds = if rng.chance(25) {
            something(rng, &doc)
        } else {
            let shown = twins.quick.layout_snapshot.borrow();
            let pages = shown.as_ref().map_or(1, |shown| shown.pages.len());
            let long = "a longer line of it ".repeat(1 + rng.below(8));
            let mut cmds = vec![Command::EnterHeaderFooter {
                page: rng.below(pages) as u32,
                area: *rng.pick(&[HeaderFooterArea::Header, HeaderFooterArea::Footer]),
                slot: None,
            }];
            let delete = |by_word| Command::DeleteAtCaret {
                forward: true,
                by_word,
            };
            cmds.extend(match rng.below(8) {
                0..=2 => vec![type_text("a"), type_text("b")],
                3 => vec![type_text(&long), Command::Undo, Command::Redo],
                4 => vec![
                    Command::SplitParagraph { at: None },
                    type_text("c"),
                    Command::Undo,
                ],
                5 => vec![
                    Command::InsertField {
                        at: None,
                        kind: *rng.pick(&[
                            bridge::FieldKind::Page,
                            bridge::FieldKind::NumPages,
                            bridge::FieldKind::ChapterTitle,
                        ]),
                    },
                    type_text("d"),
                ],
                6 => vec![
                    Command::SelectAll,
                    delete(false),
                    type_text("e"),
                    type_text("f"),
                ],
                _ => vec![delete(true), type_text("g")],
            });
            cmds
        };
        cmds.push(Command::ExitHeaderFooter);
        for cmd in cmds {
            twins.apply(&cmd, &format!("{what}: {}", short(&cmd)));
        }
    };
    for (first, depth) in [(10, 1.0e9), (30, 700.0)] {
        documents(first, (30, With::EVERYTHING), depth, 12, BANDS, &mut step);
    }
}

/// Issue #1337 — a letter in a header is put on the pages that show it, and
/// none of them is laid out for it; the screen reader reads the header alone.
/// Not either where it takes room from their text, as long as that is the same.
/// Issue #1379 — the number of a page is written into it for the ones that
/// somebody looks at.
#[test]
fn a_letter_in_a_header_lays_out_no_page_that_shows_it() {
    use HeaderFooterArea::{Footer, Header};
    for (area, lines, reviewed) in [
        (Header, 1, false),
        (Footer, 1, false),
        (Header, 7, false),
        (Header, 1, true),
    ] {
        let mut e = test_engine_with_doc(pages_with_notes());
        e.lazy_layout.min_target_y = 1.0e9;
        let mut apply = |cmd| {
            let evt = block_on(e.apply(cmd));
            assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
            lay_out_the_page(&mut e);
            e.build_a11y_delta();
            /* Two pages are on the screen. */
            let bars: Vec<u32> = match e.change_bars_on(|page| page < 2) {
                Some(Event::ChangeBars { bars }) => bars.iter().map(|b| b.page).collect(),
                _ => Vec::new(),
            };
            let shaped = tally().shaped_bands;
            let read = e.a11y_cache.as_ref().expect("a mirror").read;
            let mut texts = Vec::new();
            let mut high = true;
            for page in &e.layout_snapshot.borrow().as_ref().expect("pages").pages {
                let band = match area {
                    HeaderFooterArea::Header => &page.header,
                    _ => &page.footer,
                };
                let mut text = String::new();
                let mut add = |p: &ParagraphBox| {
                    p.fields.iter().for_each(|f| {
                        text += f.evaluated_text.as_deref().unwrap_or_default();
                        text.push('/');
                    });
                };
                band.iter().for_each(|b| b.for_each_paragraph(&mut add));
                texts.push(text);
                let height = band.as_ref().map_or(0.0, |b| b.content_height());
                high &= height > page.margins.top - page.header_offset;
            }
            (shaped, tally(), read, texts, high, bars)
        };
        apply(Command::EnterHeaderFooter {
            page: 0,
            area,
            slot: None,
        });
        let field = |kind| Command::InsertField { at: None, kind };
        let line = [type_text("a line"), Command::SplitParagraph { at: None }];
        let mut before = tally();
        for cmd in (1..lines)
            .flat_map(|_| line.clone())
            .chain([
                field(bridge::FieldKind::Page),
                type_text(" of "),
                field(bridge::FieldKind::NumPages),
            ])
            .chain(review().into_iter().filter(|_| reviewed))
        {
            (_, before, ..) = apply(cmd);
        }
        for cmd in [type_text("a"), type_text("b"), Command::Undo, Command::Redo] {
            let what = format!("{area:?} of {lines}, reviewed: {reviewed}, {cmd:?}");
            let (shaped, after, read, texts, high, bars) = apply(cmd);
            assert_eq!(high, lines > 1, "{what}");
            let fresh = after.fresh_pages - before.fresh_pages;
            let pages = after.pages - before.pages;
            assert_eq!((after.lost, after.bands), (0, before.bands + 1), "{what}");
            assert!(pages > 40 && fresh <= 3, "{what}: {fresh} of {pages}");
            assert_eq!(read, 1, "{what}: blocks read");
            let first = shaped - before.shaped_bands;
            let then = after.shaped_bands - shaped;
            /* Issue #1389 — the bars beside changed lines are asked of the
            two pages on the screen. */
            let on_screen: &[u32] = if reviewed { &[0, 1] } else { &[] };
            assert_eq!(bars, on_screen, "{what}: pages with a bar");
            let most = 4 + on_screen.len();
            assert!(first <= most, "{what}: {first} of {pages} shaped");
            assert!(first + then <= pages, "{what}: {first} and {then} shaped");
            assert!(first + then + fresh >= pages, "{what}: {then} read");
            for (i, text) in texts.iter().enumerate() {
                assert_eq!(*text, format!("{}/{pages}/", i + 1), "{what}");
            }
            before = after;
        }
    }
}

/// Plain pages, where an edit leaves most of them alone.
#[test]
fn an_edit_in_a_longer_text_lays_out_its_own_pages() {
    run(4, 150, 16, With::default(), 1.0e9);
    let tally = tally();
    assert!(tally.fresh_pages * 4 < tally.pages * 3, "{tally:?}");
}

/// A page of two paragraphs. The picture of the second one stands half a line
/// above it, over the right half of the first one's last line: a line that
/// reaches so far gives way, which moves the second paragraph and its picture
/// down, which gives the line its room back.
fn page_with_a_picture_above_its_paragraph(text: &str) -> [Block; 2] {
    let mut above = engine::Paragraph {
        text: text.into(),
        ..Default::default()
    };
    above.props.page_break_before = Some(true);
    above.direct_overrides.page_break_before = Some(true);
    let mut below = engine::Paragraph {
        text: "\u{FFFC}Below it.".into(),
        ..Default::default()
    };
    let half = 9026 / 2 * 635;
    below.inline_objects.push(engine::InlineObject {
        at: 0,
        kind: engine::InlineKind::Image {
            rel_id: "nge_img_1".into(),
            width_emu: half,
            height_emu: 6 * 12_700,
            media_key: None,
            framing: Default::default(),
        },
        anchor: Some(Box::new(engine::FloatAnchor {
            position_h: engine::HPosition {
                offset: engine::FloatOffset::Emu(half),
                ..Default::default()
            },
            position_v: engine::VPosition {
                offset: engine::FloatOffset::Emu(-6 * 12_700),
                ..Default::default()
            },
            wrap: engine::WrapKind::Square,
            ..Default::default()
        })),
        source_xml: None,
        drawing: None,
        look: None,
    });
    [Block::Paragraph(above), Block::Paragraph(below)]
}

/// Such a picture finds no rest and is held where it was
/// (`layout::WrapConvergence`): a page the flow did not make. Of two of them
/// the second one is held all the time, the first one now and then, as its
/// text is typed: neither may say that its picture stands where it is only
/// held.
#[test]
fn a_layout_with_a_held_float_is_made_in_full() {
    let words = "words of a line ";
    let mut doc = DocumentTree::from_blocks(
        page_with_a_picture_above_its_paragraph("")
            .into_iter()
            .chain(page_with_a_picture_above_its_paragraph(&words.repeat(5))),
    );
    doc.style_run_defaults.font_size = Some(12.0);
    let mut twins = Twins::new(doc, 1.0e9);
    let held = |e: &Engine| {
        let snapshot = e.layout_snapshot.borrow();
        let notes = &snapshot.as_ref().expect("a layout").info.degradations;
        let oscillates = LayoutDegradeReason::WrapOscillation;
        notes.iter().filter(|n| n.reason == oscillates).count()
    };
    twins.compare("opened");
    let at = crate::bpos_top(0, 0);
    twins.apply(&select(at.clone(), at), "the caret");
    let mut seen = Vec::new();
    for word in 0..20 {
        twins.apply(&type_text(words), &format!("the words {word}"));
        seen.push(held(&twins.quick));
    }
    println!("{:?}, held at once: {seen:?}", tally());
    seen.dedup();
    assert_eq!(seen[..5], [1, 2, 1, 2, 1], "held at once");
    assert_eq!(tally().lost, 0, "a rule is missing");
}

/// Issue #923 — a paragraph at the foot of a page keeps room for the bottom
/// line of its border box unless the box goes on in the next paragraph: what
/// changes there is laid out from the paragraph in front of it.
#[test]
fn boxes_of_borders_are_laid_out_as_in_full() {
    let line = bridge::BridgeBorderStroke {
        size_eighth_pt: 96,
        ..Default::default()
    };
    let plain = (60, With::default());
    documents(2, plain, 1.0e9, 60, JOINED, |twins, rng, what| {
        let blocks = twins.quick.undo.current().blocks.len();
        let at = bpos_top(rng.below(blocks) as u32, 0);
        let edge = rng.chance(75).then_some(line);
        let borders = bridge::BridgeCellBorders {
            top: edge,
            left: edge,
            bottom: edge,
            right: edge,
            ..Default::default()
        };
        let cmd = Command::SetParagraphBorders {
            range: Some(range_at(&at)),
            borders,
            edges: None,
        };
        twins.apply(&cmd, what);
    });
}

/// The notes of a document are read off every paragraph and cell of it. A
/// layout does that once, and hands it to each of its passes and to the boxes
/// behind them.
#[test]
fn a_layout_reads_the_notes_of_the_document_once() {
    use crate::note_numbers::WALKS;
    let mut e = test_engine_with_doc(pages_with_notes());
    e.lazy_layout.min_target_y = 1.0e9;
    let lay_out = |e: &Engine| {
        let target = e.band_target();
        let laid = e.ensure_layout_snapshot(e.scale(), true, target);
        laid.expect("layout");
    };
    lay_out(&e);
    for letter in ["a", "b"] {
        let evt = block_on(e.apply(type_text(letter)));
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
        e.retire_layout_snapshot();
        let (before, layouts) = (WALKS.with(std::cell::Cell::get), tally().layouts);
        lay_out(&e);
        assert_eq!(tally().layouts, layouts + 1, "it is laid out again");
        assert_eq!(WALKS.with(std::cell::Cell::get), before + 1);
    }
}

/// Issue #1357 — the part of a cut row below the break has what the one above
/// left of the height the row states: a line more there is one less here.
#[test]
fn a_cut_row_of_a_stated_height_is_laid_out_as_in_full() {
    use format_docx::test_fixtures::*;
    let lines = |n: usize| -> String { (0..n).map(|i| look_para(&format!("line {i}"))).collect() };
    let long = look_cell("", &["a"; 20].join("</w:t><w:br/><w:t>"));
    let rows = [
        look_row("<w:trHeight w:val=\"6000\"/>", &[long]),
        look_row("", &[look_cell("", "last")]),
    ];
    let table = look_table("<w:tblLayout w:type=\"fixed\"/>", &[3000], &rows);
    let body = format!("{}{table}{}", lines(36), lines(90));
    let doc = table_geometry_tests::open(&table_look_docx(&body, "", 15));
    let mut twins = Twins::new(doc.undo.current().clone(), 1.0e9);
    let path = |steps: Vec<BridgePathStep>| BridgeLogicalPos {
        path: BridgeBlockPath { steps },
        offset: 0,
    };
    let block = |idx: u32| BridgePathStep::Block { idx };
    let parts = |t: &Twins| -> Vec<f32> {
        let (pages, ..) = t.quick.build_pages(1.0, false, None).expect("lays out");
        let blocks = pages.iter().flat_map(|p| p.blocks.iter());
        let rows = blocks
            .filter_map(LayoutBlock::as_table)
            .flat_map(|t| &t.rows);
        let cut = rows.filter(|r| r.source_row == 0);
        cut.map(|r| r.size.height.round()).collect()
    };
    let mut seen = vec![parts(&twins)];
    /* The table goes down line by line over the end of the page. */
    let above = path(vec![block(3)]);
    twins.apply(&select(above.clone(), above), "the caret");
    for i in 0..16 {
        twins.apply(&Command::SplitParagraph { at: None }, &format!("line {i}"));
        seen.push(parts(&twins));
    }
    /* A text longer than the height, and a height that is more again. */
    let cell = BridgePathStep::Cell { row: 0, col: 0 };
    let table = path(vec![block(52)]);
    let inside = path(vec![block(52), cell, block(0)]);
    twins.apply(&select(inside.clone(), inside), "into the row");
    for i in 0..8 {
        twins.apply(&Command::SplitParagraph { at: None }, &format!("row {i}"));
        seen.push(parts(&twins));
    }
    let patch = bridge::TablePropertiesPatch {
        rows: Some(bridge::TableRowsPatch {
            height: Some(bridge::TableRowHeight::AtLeast { points: 500.0 }),
            ..Default::default()
        }),
        ..Default::default()
    };
    let table_path = table.path;
    twins.apply(&Command::SetTableProperties { table_path, patch }, "higher");
    seen.push(parts(&twins));
    for i in 0..25 {
        twins.apply(&Command::Undo, &format!("undo {i}"));
    }
    assert_eq!(parts(&twins), seen[0]);
    let cut = seen.iter().filter(|p| p.len() == 2);
    let cut: Vec<f32> = cut.map(|p| p.iter().sum()).collect();
    assert!(seen.contains(&vec![300.0]), "{seen:?}");
    assert!(cut.iter().filter(|&&h| h == 300.0).count() > 8, "{seen:?}");
    assert!(cut.iter().any(|&h| h > 300.0 && h < 500.0), "{seen:?}");
    assert_eq!(cut.last(), Some(&500.0), "{seen:?}");
}

/// Issue #1310 — the last row of a table goes along with the text below it, so
/// what happens to that text, or to the table, changes the page in front too.
#[test]
fn a_row_that_goes_on_with_the_text_below_is_laid_out_as_in_full() {
    use format_docx::test_fixtures::*;
    let row = |r: usize| {
        let cell = look_cell("", &format!("r{r}"));
        let keeps = cell.replacen("<w:p>", "<w:p><w:pPr><w:keepNext/></w:pPr>", 1);
        look_row("", &[if r > 27 { keeps } else { cell }])
    };
    let rows: Vec<String> = (0..30).map(row).collect();
    let fixed = "<w:tblLayout w:type=\"fixed\"/>";
    let lines = |n: usize| -> String { (0..n).map(|i| look_para(&format!("line {i}"))).collect() };
    let table = look_table(fixed, &[3000], &rows);
    let source = look_para("Source: the office");
    let body = format!("{}{table}{source}{}", lines(24), lines(90));
    let doc = table_geometry_tests::open(&table_look_docx(&body, "", 15));
    let mut twins = Twins::new(doc.undo.current().clone(), 1.0e9);
    let at = |idx: u32| BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![BridgePathStep::Block { idx }],
        },
        offset: 0,
    };
    let caret = |idx: u32| select(at(idx), at(idx));
    let parts = |t: &Twins| -> Vec<usize> {
        let (pages, ..) = t.quick.build_pages(1.0, false, None).expect("lays out");
        let tables = pages.iter().flat_map(|p| p.blocks.iter());
        tables
            .filter_map(LayoutBlock::as_table)
            .map(|t| t.rows.len())
            .collect()
    };
    let mut seen = vec![parts(&twins)];
    /* The table goes down line by line over the end of the page. */
    twins.apply(&caret(3), "the caret");
    for i in 0..12 {
        twins.apply(&Command::SplitParagraph { at: None }, &format!("line {i}"));
        seen.push(parts(&twins));
    }
    for i in 0..12 {
        twins.apply(&Command::Undo, &format!("undo {i}"));
    }
    /* The text below it gets longer, and shorter again. */
    twins.apply(&caret(25), "below");
    for i in 0..6 {
        twins.apply(
            &type_text(&"many more words ".repeat(9)),
            &format!("text {i}"),
        );
        seen.push(parts(&twins));
    }
    twins.apply(&Command::Undo, "the text back");
    seen.dedup();
    assert!(
        seen.contains(&vec![30]) && seen.contains(&vec![28, 2]),
        "{seen:?}"
    );
}
