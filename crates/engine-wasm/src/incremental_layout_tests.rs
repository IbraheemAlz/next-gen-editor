//! Issue #922 — the layout made from the last one is the layout made in full.
//!
//! Two engines get the same random commands on the same random document. One
//! lays out as it does for a user, the other in full every time; after every
//! command their pages are compared box for box.

use super::*;
use crate::incremental_layout::{FullLayouts, same_page, tally};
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

struct Twins {
    quick: Engine,
    full: Engine,
    /// Every page the quick one gave a name, by its name.
    named: HashMap<u64, PageBox>,
    /// What the quick one's deltas have made of the screen reader's mirror.
    mirror: Vec<A11yNode>,
}

impl Twins {
    /// Two engines on `doc`, laid out `depth` points deep.
    fn new(doc: DocumentTree, depth: f32) -> Self {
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

    /// Both do the same; the full one borrows what the other has shaped (the
    /// caches go by content, so they are the same for both).
    fn in_full<T>(&mut self, f: impl FnOnce(&mut Engine) -> T) -> T {
        let _full = FullLayouts::on();
        std::mem::swap(&mut self.quick.layout_cache, &mut self.full.layout_cache);
        let out = f(&mut self.full);
        std::mem::swap(&mut self.quick.layout_cache, &mut self.full.layout_cache);
        out
    }

    fn apply(&mut self, cmd: &Command, what: &str) {
        let a = block_on(self.quick.apply(cmd.clone()));
        let b = self.in_full(|e| block_on(e.apply(cmd.clone())));
        assert_eq!(format!("{a:?}"), format!("{b:?}"), "{what}: the reply");
        self.compare(what);
    }

    fn compare(&mut self, what: &str) {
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
fn first_difference<T: std::fmt::Debug>(a: &T, b: &T) -> String {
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

fn select(a: BridgeLogicalPos, b: BridgeLogicalPos) -> Command {
    Command::SetSelection {
        range: BridgeLogicalRange {
            start: a,
            end: b.clone(),
        },
        caret: b,
    }
}

fn range_at(at: &BridgeLogicalPos) -> BridgeLogicalRange {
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
fn something(rng: &mut Rng, doc: &DocumentTree) -> Vec<Command> {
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

/// How many objects find no rest on the pages of `e` and are held
/// (`layout::WrapConvergence`).
fn held(e: &Engine) -> usize {
    let snapshot = e.layout_snapshot.borrow();
    let notes = &snapshot.as_ref().expect("a layout").info.degradations;
    let oscillates = LayoutDegradeReason::WrapOscillation;
    notes.iter().filter(|n| n.reason == oscillates).count()
}

/// Random commands on the document of `seed`. Not on one whose objects find no
/// rest: nothing is made from such a layout, both engines do the same (#1341).
fn run(seed: u64, blocks: usize, steps: usize, with: With, depth: f32) {
    /* Issue #1071 — of small tables too, only the changed rows. */
    kept_table::SHORTEST.with(|n| n.set(2));
    let mut rng = Rng::new(seed);
    let doc = varied_document(&mut rng, blocks, with);
    let mut twins = Twins::new(doc, depth);
    twins.compare(&format!("seed {seed}: opened"));
    if held(&twins.quick) > 0 {
        return;
    }
    for step in 0..steps {
        let doc = twins.quick.undo.current().clone();
        let more_shown = depth < 1.0e6 && rng.chance(15);
        for cmd in something(&mut rng, &doc) {
            let name = format!("{cmd:?}");
            let name: String = name.chars().take(160).collect();
            twins.apply(&cmd, &format!("seed {seed} step {step}: {name}"));
        }
        if more_shown {
            for e in [&mut twins.quick, &mut twins.full] {
                e.lazy_layout.min_target_y += 700.0;
            }
            twins.compare(&format!("seed {seed} step {step}: a longer band"));
        }
    }
}

/// Whether enough layouts of this thread were made from the last one.
fn enough() -> bool {
    tally().kept > 2 && tally().joined > 2
}

/// The seeds of a test, then the ones behind them until they are [`enough`]:
/// what a seed stands for changes with every new thing in `varied_document`.
/// `SEEDS=200` tries that many from there, `SEED=7` one.
fn more(seeds: &[u64]) -> impl Iterator<Item = u64> {
    let number = |name| std::env::var(name).ok().and_then(|n| n.parse::<u64>().ok());
    let (seeds, spare) = match (number("SEED"), number("SEEDS")) {
        (Some(one), _) => (vec![one], 0),
        (None, Some(many)) => ((seeds[0]..seeds[0] + many).collect(), 0),
        (None, None) => (seeds.to_vec(), 8),
    };
    let next = seeds[seeds.len() - 1] + 1;
    let behind = (next..next + spare).take_while(|_| !enough());
    seeds.into_iter().chain(behind)
}

/// Every layout of this thread held what it was made from.
fn nothing_was_lost() {
    let tally = tally();
    println!("{tally:?}");
    assert_eq!(tally.lost, 0, "a rule is missing");
    assert!(enough(), "{tally:?}");
}

#[test]
fn a_layout_made_from_the_last_one_is_the_one_made_in_full() {
    for seed in more(&[10]) {
        run(seed, 30, 16, With::EVERYTHING, 1.0e9);
    }
    nothing_was_lost();
}

#[test]
fn a_band_made_from_the_last_one_is_the_one_made_in_full() {
    for seed in more(&[5, 3]) {
        run(seed, 30, 16, With::EVERYTHING, 700.0);
    }
    nothing_was_lost();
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
        });
    }
    steps.push(Command::Undo);
    for (i, cmd) in steps.iter().enumerate() {
        twins.apply(cmd, &format!("step {i}"));
    }
    assert_eq!(twins.quick.undo.current().note_references().len(), 3);
}
/// Issue #1080 — what joins a page moves the text above it. (Seed 42 had a page
/// with the top line of a table and nothing else, issue #168.)
#[test]
fn aligned_pages_are_laid_out_as_in_full() {
    let with = With {
        aligned: true,
        ..With::EVERYTHING
    };
    for seed in more(&[41]) {
        run(seed, 20, 8, with, 1.0e9);
        run(seed + 1, 20, 8, with, 700.0);
    }
    nothing_was_lost();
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
    for seed in more(&[5]) {
        run(seed, 20, 8, with, 1.0e9);
        run(seed + 1, 20, 8, with, 700.0);
    }
    nothing_was_lost();
}

/// Issue #1148 — the page of a review view is another document, made anew for
/// every edit.
#[test]
fn a_review_view_made_from_the_last_one_is_the_one_made_in_full() {
    for seed in more(&[2, 4]) {
        let mut rng = Rng::new(seed);
        let doc = varied_document(&mut rng, 30, With::default());
        let mut twins = Twins::new(doc, 1.0e9);
        twins.apply(&Command::ToggleTrackChanges { enabled: true }, "recording");
        for step in 0..24 {
            let what = format!("seed {seed} step {step}");
            if step % 5 == 4 {
                let view = *rng.pick(&[
                    MarkupView::SimpleMarkup,
                    MarkupView::SimpleMarkup,
                    MarkupView::NoMarkup,
                    MarkupView::Original,
                    MarkupView::AllMarkup,
                ]);
                twins.apply(
                    &Command::SetMarkupView { view },
                    &format!("{what}: {view:?}"),
                );
            }
            /* Places are those of the page. */
            let page = match twins.quick.lens() {
                Some(lens) => (**lens.shown()).clone(),
                None => twins.quick.undo.current().clone(),
            };
            for cmd in something(&mut rng, &page) {
                let name: String = format!("{cmd:?}").chars().take(160).collect();
                twins.apply(&cmd, &format!("{what}: {name}"));
            }
        }
    }
    nothing_was_lost();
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
    for seed in more(&[10, 15]) {
        kept_table::SHORTEST.with(|n| n.set(2));
        let mut rng = Rng::new(seed);
        let doc = varied_document(&mut rng, 30, With::EVERYTHING);
        let depth = if seed % 3 == 0 { 700.0 } else { 1.0e9 };
        let mut twins = Twins::new(doc, depth);
        twins.compare(&format!("seed {seed}: opened"));
        for step in 0..8 {
            let what = format!("seed {seed} step {step}");
            let doc = twins.quick.undo.current().clone();
            let notes = notes_of(&doc);
            let mut cmds = if notes.is_empty() || rng.chance(25) {
                something(&mut rng, &doc)
            } else {
                let note = *rng.pick(&notes);
                let entered = enter_note(&mut twins.quick, note);
                assert_eq!(twins.in_full(|e| enter_note(e, note)), entered, "{what}");
                if !entered {
                    continue;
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
                let name: String = format!("{cmd:?}").chars().take(160).collect();
                twins.apply(&cmd, &format!("{what}: {name}"));
            }
        }
    }
    assert!(notes_written > 5, "{notes_written}");
    nothing_was_lost();
}

/// Issue #235 — sections of other margins on one page: its notes are as wide
/// as the page, what goes on behind it as the next one.
#[test]
fn notes_of_a_shared_page_are_laid_out_as_in_full() {
    for margins in [[20.0, 100.0], [100.0, 20.0]] {
        let lines = [&[&[1][..]][..], &[&[2], &[], &[3], &[]]];
        let doc = page_note_width_tests::document(margins, lines, &[30, 260, 12]);
        let mut twins = Twins::new(doc.clone(), 1.0e9);
        twins.compare("opened");
        for block in [0, 1, 4] {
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
    assert_eq!(tally().lost, 0, "a rule is missing");
    assert!(tally().kept > 0, "{:?}", tally());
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

/// Issue #1337 — a letter in a note costs the pages of the note, and the
/// screen reader the one paragraph that refers to it.
#[test]
fn a_letter_in_a_note_lays_out_its_own_pages() {
    let doc = pages_with_notes();
    let notes = notes_of(&doc);
    assert_eq!(notes.len(), 3);
    for note in notes {
        let mut e = test_engine_with_doc(doc.clone());
        e.lazy_layout.min_target_y = 1.0e9;
        let lay = |e: &mut Engine| {
            let target = e.band_target();
            e.ensure_layout_snapshot(e.scale(), true, target)
                .expect("a layout");
            e.build_a11y_delta();
            tally()
        };
        lay(&mut e);
        assert!(enter_note(&mut e, note));
        for cmd in [type_text("a"), type_text("b"), Command::Undo] {
            let before = lay(&mut e);
            let evt = block_on(e.apply(cmd.clone()));
            assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
            let after = lay(&mut e);
            let pages = after.pages - before.pages;
            let fresh = after.fresh_pages - before.fresh_pages;
            assert_eq!(after.lost, 0, "{note:?} {cmd:?}");
            assert!(
                pages > 40 && (1..=3).contains(&fresh),
                "{note:?} {cmd:?}: {fresh} of {pages}"
            );
            let read = e.a11y_cache.as_ref().expect("a mirror").read;
            assert_eq!(read, 1, "{note:?} {cmd:?}: blocks read");
        }
    }
}

/// Issue #1337 — and the screen reader a header's own node.
#[test]
fn a_letter_in_a_header_reads_the_header() {
    let mut e = test_engine_with_doc(pages_with_notes());
    e.lazy_layout.min_target_y = 1.0e9;
    let mut apply = |cmd| {
        let evt = block_on(e.apply(cmd));
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
        e.build_a11y_delta();
        e.a11y_cache.as_ref().expect("a mirror").read
    };
    apply(Command::EnterHeaderFooter {
        page: 0,
        area: HeaderFooterArea::Header,
        slot: None,
    });
    for letter in ["a", "b"] {
        assert_eq!(apply(type_text(letter)), 1, "{letter}");
    }
}

/// Plain pages, where an edit leaves most of them alone.
#[test]
fn an_edit_in_a_longer_text_lays_out_its_own_pages() {
    for seed in more(&[4]) {
        run(seed, 150, 16, With::default(), 1.0e9);
    }
    nothing_was_lost();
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
    for seed in more(&[2]) {
        let mut rng = Rng::new(seed);
        let doc = varied_document(&mut rng, 60, With::default());
        let mut twins = Twins::new(doc, 1.0e9);
        twins.compare(&format!("seed {seed}: opened"));
        for step in 0..60 {
            let blocks = twins.quick.undo.current().blocks.len();
            let at = bpos_top(rng.below(blocks) as u32, 0);
            let edge = rng.chance(75).then(|| line.clone());
            let borders = bridge::BridgeCellBorders {
                top: edge.clone(),
                left: edge.clone(),
                bottom: edge.clone(),
                right: edge,
                ..Default::default()
            };
            let cmd = Command::SetParagraphBorders {
                range: Some(range_at(&at)),
                borders,
                edges: None,
            };
            twins.apply(&cmd, &format!("seed {seed} step {step}"));
        }
    }
    nothing_was_lost();
}
