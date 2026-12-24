//! Issue #368 — review mode in every story: typing, Backspace / Delete,
//! Enter, a paste, an IME commit and character formatting in a header, a
//! footer, a footnote, an endnote or a text box record the changes the
//! same keys record in the body, through the same recorders; the review
//! pane lists them with their story, Accept / Reject (one, or all) reach
//! them from anywhere, and they are saved and read back.
//!
//! Every test drives real `Command`s through `Engine::apply`. The real-UI
//! twin is `ts/e2e/tracked-stories.spec.ts`.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::HeaderFooterArea as Area;
use engine::RevisionKind::{Delete, FormatChange, Insert};
use engine::{RevisionSlot, StoryRef, StoryRoot};

const STORIES: [Area; 5] = [
    Area::Header,
    Area::Footer,
    Area::Footnote,
    Area::Endnote,
    Area::TextBox,
];

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let label = format!("{cmd:?}");
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{label}: {evt:?}");
    evt
}

fn type_text(e: &mut Engine, text: &str) {
    ok(
        e,
        Command::InsertText {
            at: None,
            text: text.into(),
        },
    );
}

fn key(e: &mut Engine, forward: bool) {
    ok(
        e,
        Command::DeleteAtCaret {
            forward,
            by_word: false,
        },
    );
}

fn enter(e: &mut Engine) {
    ok(e, Command::SplitParagraph { at: None });
}

fn track(e: &mut Engine, enabled: bool) {
    ok(e, Command::ToggleTrackChanges { enabled });
}

fn caret(e: &Engine) -> BridgeLogicalPos {
    e.selection.clone().expect("a selection").caret
}

/// Put the caret in the story of `area` over the body `"body text"`.
pub(super) fn enter_story(e: &mut Engine, area: Area) {
    match area {
        Area::Header | Area::Footer => ok(
            e,
            Command::EnterHeaderFooter {
                page: 0,
                area,
                slot: None,
            },
        ),
        Area::Footnote => ok(
            e,
            Command::InsertFootnote {
                at: Some(bpos_top(0, 4)),
            },
        ),
        Area::Endnote => ok(
            e,
            Command::InsertEndnote {
                at: Some(bpos_top(0, 4)),
            },
        ),
        Area::TextBox => ok(
            e,
            Command::InsertTextBox {
                at: Some(bpos_top(0, 4)),
                width_emu: 1_371_600,
                height_emu: 685_800,
            },
        ),
    };
}

/// The body `"body text"`, the caret in the story of `area` (the body for
/// `None`), which holds `text` typed with review mode off; then review
/// mode on. The offset is where that text starts (a note opens with its
/// own mark).
fn story_engine(area: Option<Area>, text: &str) -> (Engine, u32) {
    let body = if area.is_some() { "body text" } else { "" };
    let mut e = engine_with(DocumentTree::from_text(body));
    if let Some(area) = area {
        enter_story(&mut e, area);
    }
    let home = caret(&e).offset;
    type_text(&mut e, text);
    track(&mut e, true);
    (e, home)
}

/// Select from `(block, offset)` to `(block, offset)` of the edited tree,
/// offsets counted from where block 0's text starts (`home`).
fn select(e: &mut Engine, home: u32, from: (u32, u32), to: (u32, u32)) {
    let at = |(b, o): (u32, u32)| bpos_top(b, if b == 0 { o + home } else { o });
    ok(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: at(from),
                end: at(to),
            },
            caret: at(to),
        },
    );
}

/// What a story holds, comparable across stories: per paragraph its text,
/// its text revisions, its mark's revision kinds; then the caret. Offsets
/// and the text of block 0 start at `home`.
type Shape = (
    Vec<(
        String,
        Vec<(engine::RevisionKind, i64, i64, String)>,
        Vec<engine::RevisionKind>,
    )>,
    (u32, i64),
);

fn shape(e: &Engine, home: u32) -> Shape {
    let paras = e.with_selection_doc(|d| {
        d.blocks
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let p = b.as_paragraph().expect("a paragraph");
                let base = if i == 0 { home } else { 0 };
                (
                    p.text[base as usize..].to_string(),
                    p.revisions
                        .iter()
                        .map(|r| {
                            let at = |o: u32| i64::from(o) - i64::from(base);
                            (r.kind, at(r.start), at(r.end), r.author.clone())
                        })
                        .collect(),
                    p.mark_revisions.iter().map(|r| r.kind).collect(),
                )
            })
            .collect()
    });
    let c = caret(e);
    let block = c.path.last_block_index().expect("a block");
    {
        let base = if block == 0 { home } else { 0 };
        (paras, (block, i64::from(c.offset) - i64::from(base)))
    }
}

/// The story the caret is in, as the revision addresses name it.
fn active(e: &Engine) -> StoryRef {
    match &e.active_story {
        StoryTarget::Body => StoryRef::body(),
        StoryTarget::Header { rid, .. } => StoryRef::of(StoryRoot::Header(rid.clone())),
        StoryTarget::Footer { rid, .. } => StoryRef::of(StoryRoot::Footer(rid.clone())),
        StoryTarget::Note { kind, id, .. } => StoryRef::of(StoryRoot::Note(*kind, *id)),
        StoryTarget::TextBox { host, at, .. } => StoryRef {
            root: StoryRoot::Body,
            boxes: vec![(host.clone(), *at)],
        },
    }
}

/// `(story, kind)` of every pending change.
fn pending(e: &Engine) -> Vec<(StoryRef, engine::RevisionKind)> {
    e.undo
        .current()
        .revision_entries()
        .iter()
        .map(|r| (r.at.story.clone(), r.revision.kind))
        .collect()
}

fn selection_is_valid(e: &Engine) -> bool {
    let sel = e.selection.clone().expect("a selection");
    e.with_selection_doc(|d| {
        clamp_pos(d, sel.anchor.clone()) == sel.anchor
            && clamp_pos(d, sel.caret.clone()) == sel.caret
    })
}

/// The keys of the equivalence test, each with a name for the failure.
type Step = (&'static str, fn(&mut Engine, u32));

const SCRIPT: [Step; 13] = [
    ("type at the caret", |e, h| {
        select(e, h, (0, 5), (0, 5));
        type_text(e, "XY");
    }),
    ("type again: one insertion", |e, _| type_text(e, "Z")),
    ("Backspace over an own insertion", |e, _| key(e, false)),
    ("Backspace over original text", |e, h| {
        select(e, h, (0, 3), (0, 3));
        key(e, false);
        key(e, false);
    }),
    ("Delete original text", |e, h| {
        select(e, h, (0, 9), (0, 9));
        key(e, true);
    }),
    ("Enter", |e, h| {
        select(e, h, (0, 8), (0, 8));
        enter(e);
        type_text(e, "new");
    }),
    (
        "Backspace at the start of a paragraph after a plain mark",
        |e, h| {
            track(e, false);
            select(e, h, (1, 0), (1, 0));
            enter(e);
            track(e, true);
            key(e, false);
        },
    ),
    ("type over a selection", |e, h| {
        select(e, h, (0, 0), (0, 2));
        type_text(e, "Q");
    }),
    ("Delete across paragraphs", |e, h| {
        select(e, h, (0, 4), (1, 1));
        key(e, true);
    }),
    ("Enter over a selection", |e, h| {
        select(e, h, (1, 0), (1, 1));
        enter(e);
    }),
    ("paste two lines", |e, _| {
        ok(
            e,
            Command::PastePlain {
                text: "p1\np2".into(),
            },
        );
    }),
    ("an IME commit", |e, _| {
        ok(e, Command::BeginComposition { at: None });
        ok(
            e,
            Command::UpdateComposition {
                text: "に".into(),
                target_range: None,
            },
        );
        ok(e, Command::EndComposition { commit: true });
    }),
    ("Bold over a selection", |e, h| {
        select(e, h, (0, 0), (0, 3));
        ok(
            e,
            Command::ToggleFormatting {
                attr: bridge::FormattingToggle::Bold,
                underline_style: None,
            },
        );
    }),
];

#[test]
fn every_story_records_what_the_body_records() {
    for area in STORIES {
        let (mut body, _) = story_engine(None, "alpha beta gamma");
        let (mut story, home) = story_engine(Some(area), "alpha beta gamma");
        let body_text = story.undo.current().paragraph_text(0).map(str::to_owned);
        for (name, step) in SCRIPT {
            step(&mut body, 0);
            step(&mut story, home);
            assert_eq!(shape(&story, home), shape(&body, 0), "{area:?}: {name}");
        }
        let at = active(&story);
        assert!(!at.is_body(), "{area:?}: still in the story");
        let kinds = pending(&story);
        assert!(kinds.iter().all(|(s, _)| *s == at), "{area:?}: {kinds:?}");
        for kind in [Insert, Delete, FormatChange] {
            assert!(kinds.iter().any(|(_, k)| *k == kind), "{area:?}: {kind:?}");
        }
        assert_eq!(story.undo.current().paragraph_text(0), body_text.as_deref());

        /* And they resolve like the body's. */
        for accept in [true, false] {
            let cmd = || match accept {
                true => Command::AcceptAllRevisions,
                false => Command::RejectAllRevisions,
            };
            let before = shape(&story, home);
            ok(&mut body, cmd());
            ok(&mut story, cmd());
            let (now, was) = (shape(&story, home), shape(&body, 0));
            assert_eq!(now.0, was.0, "{area:?}: accept = {accept}");
            assert!(!story.undo.current().has_revisions(), "{area:?}");
            assert!(selection_is_valid(&story), "{area:?}");
            ok(&mut body, Command::Undo);
            ok(&mut story, Command::Undo);
            assert_eq!(shape(&story, home).0, before.0, "{area:?}: one undo step");
        }
    }
}

#[test]
fn reject_all_gives_a_story_its_text_back() {
    for area in STORIES {
        let (mut e, home) = story_engine(Some(area), "alpha beta");
        select(&mut e, home, (0, 0), (0, 6));
        key(&mut e, true);
        type_text(&mut e, "one");
        enter(&mut e);
        type_text(&mut e, "two");
        assert!(e.undo.current().has_revisions(), "{area:?}");
        ok(&mut e, Command::RejectAllRevisions);
        let (paras, _) = shape(&e, home);
        assert_eq!(
            paras,
            vec![("alpha beta".to_string(), vec![], vec![])],
            "{area:?}"
        );
    }
}

/// One change is accepted or rejected by its id from inside its story, from
/// the body and from another story — as one undo step that leaves every
/// other story's changes pending.
#[test]
fn one_change_resolves_by_id_from_any_story() {
    let area = Area::Header;
    let (mut e, _) = story_engine(Some(area), "head ");
    type_text(&mut e, "ONE");
    let header = active(&e);
    ok(&mut e, Command::ExitHeaderFooter);
    ok(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: bpos_top(0, 0),
                end: bpos_top(0, 0),
            },
            caret: bpos_top(0, 0),
        },
    );
    type_text(&mut e, "BODY ");
    ok(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: Area::Footer,
            slot: None,
        },
    );
    type_text(&mut e, "FOOT");
    let footer = active(&e);
    assert_eq!(
        pending(&e),
        vec![
            (StoryRef::body(), Insert),
            (header.clone(), Insert),
            (footer.clone(), Insert),
        ]
    );
    let id_of = |e: &Engine, at: &StoryRef| {
        let doc = e.undo.current();
        let entries = doc.revision_entries();
        let found = entries.iter().find(|r| r.at.story == *at).expect("listed");
        assert!(matches!(found.at.slot, RevisionSlot::Text(0)));
        found.id
    };
    let resolve = |e: &mut Engine, id: u32, accept: bool| {
        let (block, start, end, revision_id) = (0, 0, 0, Some(id));
        ok(
            e,
            if accept {
                Command::AcceptRevision {
                    block,
                    start,
                    end,
                    revision_id,
                }
            } else {
                Command::RejectRevision {
                    block,
                    start,
                    end,
                    revision_id,
                }
            },
        );
        assert!(selection_is_valid(e));
    };
    /* From the footer: the header's change. */
    let id = id_of(&e, &header);
    resolve(&mut e, id, false);
    assert_eq!(active(&e), footer, "the edited story stays");
    assert_eq!(
        pending(&e),
        vec![(StoryRef::body(), Insert), (footer.clone(), Insert)]
    );
    let StoryRoot::Header(rid) = &header.root else {
        unreachable!()
    };
    let text = |e: &Engine| {
        let p = e.undo.current().headers[rid][0].as_paragraph().unwrap();
        p.text.clone()
    };
    assert_eq!(text(&e), "head ");
    /* The footer's own, from inside it: the caret follows the text. */
    let id = id_of(&e, &footer);
    resolve(&mut e, id, false);
    assert_eq!(caret(&e), bpos_top(0, 0));
    /* From the body. */
    ok(&mut e, Command::Undo);
    ok(&mut e, Command::ExitHeaderFooter);
    let id = id_of(&e, &footer);
    resolve(&mut e, id, true);
    assert_eq!(pending(&e), vec![(StoryRef::body(), Insert)]);
    /* And the body's from inside the header. */
    ok(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: Area::Header,
            slot: None,
        },
    );
    let id = id_of(&e, &StoryRef::body());
    resolve(&mut e, id, false);
    assert_eq!(e.undo.current().paragraph_text(0), Some("body text"));
    assert_eq!(active(&e), header);
}

/// Accept All decides every story in ONE undo step.
#[test]
fn accept_all_reaches_every_story() {
    let mut e = engine_with(DocumentTree::from_text("body text"));
    track(&mut e, true);
    type_text(&mut e, "in the body ");
    for area in STORIES {
        enter_story(&mut e, area);
        type_text(&mut e, "in a story");
        ok(&mut e, Command::ExitHeaderFooter);
    }
    let stories: std::collections::HashSet<StoryRef> =
        pending(&e).into_iter().map(|(s, _)| s).collect();
    assert_eq!(stories.len(), 1 + STORIES.len());
    let depth = e.undo.depth();
    ok(&mut e, Command::AcceptAllRevisions);
    assert_eq!(e.undo.depth(), depth + 1);
    assert!(!e.undo.current().has_revisions());
    ok(&mut e, Command::Undo);
    assert_eq!(pending(&e).len(), stories.len());
}

/// Resolving a body change moves (or takes) the anchor of the text box
/// being edited: the editor leaves the box instead of typing into a
/// neighbour's story.
#[test]
fn a_body_decision_leaves_the_text_box_it_moves() {
    let mut e = engine_with(DocumentTree::from_text("body text"));
    track(&mut e, true);
    type_text(&mut e, "new ");
    /* The box itself is no change: it stays when all of them go (#830). */
    track(&mut e, false);
    ok(
        &mut e,
        Command::InsertTextBox {
            at: Some(bpos_top(0, 6)),
            width_emu: 1_371_600,
            height_emu: 685_800,
        },
    );
    track(&mut e, true);
    type_text(&mut e, "boxed");
    let boxed = active(&e);
    /* Its own change: the box stays open. */
    let id = e
        .undo
        .current()
        .revision_entries()
        .iter()
        .find(|r| r.at.story == boxed)
        .expect("listed")
        .id;
    ok(
        &mut e,
        Command::AcceptRevision {
            block: 0,
            start: 0,
            end: 0,
            revision_id: Some(id),
        },
    );
    assert_eq!(active(&e), boxed);
    ok(&mut e, Command::RejectAllRevisions);
    assert!(!e.story_active(), "back in the body");
    assert!(selection_is_valid(&e));
    type_text(&mut e, "!");
    let doc = e.undo.current();
    let (_, story) = doc
        .paragraph_at_path(&EngineBlockPath::top(0))
        .and_then(|p| {
            p.inline_objects.iter().find_map(|io| match &io.kind {
                engine::InlineKind::TextBox { story, .. } => Some((io.at, story)),
                _ => None,
            })
        })
        .expect("the box");
    assert_eq!(story.body[0].as_paragraph().unwrap().text, "boxed");
}

fn saved(e: &mut Engine) -> DocumentTree {
    let evt = ok(e, Command::SaveDocx);
    let Event::DocumentSaved { bytes, .. } = evt else {
        panic!("{evt:?}");
    };
    format_docx::read_docx(&bytes).expect("reopen").document
}

/// Saved and read back: the same changes, in the same stories.
#[test]
fn a_storys_changes_are_saved_and_read_back() {
    for area in STORIES {
        let (mut e, home) = story_engine(Some(area), "alpha beta");
        select(&mut e, home, (0, 0), (0, 5));
        key(&mut e, true);
        select(&mut e, home, (0, 10), (0, 10));
        type_text(&mut e, " gamma");
        enter(&mut e);
        type_text(&mut e, "delta");
        let shape_of = |d: &DocumentTree| -> Vec<_> {
            d.revision_entries()
                .iter()
                .map(|r| {
                    let text = r.paragraph.map(|p| p.text.clone());
                    let rv = r.revision;
                    let slot = std::mem::discriminant(&r.at.slot);
                    let root = std::mem::discriminant(&r.at.story.root);
                    let boxes = r.at.story.boxes.len();
                    (root, boxes, slot, rv.kind, rv.start, rv.end, text)
                })
                .collect()
        };
        let want = shape_of(e.undo.current());
        assert_eq!(want.len(), 4, "{area:?}: {want:?}");
        let mut reread = saved(&mut e);
        assert_eq!(shape_of(&reread), want, "{area:?}");
        reread = reread.resolve_all_revisions(false);
        assert!(!reread.has_revisions());
        let texts: Vec<String> = reread
            .story_blocks(
                &saved(&mut e)
                    .revision_entries()
                    .first()
                    .expect("listed")
                    .at
                    .story,
            )
            .expect("the story")
            .iter()
            .filter_map(|b| b.as_paragraph().map(|p| p.text.clone()))
            .collect();
        assert_eq!(texts.len(), 1, "{area:?}: {texts:?}");
        assert!(texts[0].ends_with("alpha beta"), "{area:?}: {texts:?}");
    }
}

/// `trackedChanges` protection admits what it can record: a story's text
/// edits too, now that they are recorded. The other modes still refuse.
#[test]
fn tracked_changes_protection_lets_a_story_record() {
    use bridge::ProtectionMode;
    for (mode, admitted) in [
        (ProtectionMode::TrackedChanges, true),
        (ProtectionMode::Forms, false),
        (ProtectionMode::ReadOnly, false),
        (ProtectionMode::Comments, false),
    ] {
        let mut e = engine_with(DocumentTree::from_text("body text"));
        ok(
            &mut e,
            Command::EnterHeaderFooter {
                page: 0,
                area: Area::Header,
                slot: None,
            },
        );
        /* The header is there, and open, when the document is protected. */
        ok(
            &mut e,
            Command::ProtectDocument {
                mode,
                password: None,
                seal: None,
                withheld: false,
            },
        );
        let evt = apply(
            &mut e,
            Command::InsertText {
                at: None,
                text: "h".into(),
            },
        );
        let refused = matches!(
            evt,
            Event::Error {
                kind: Some(bridge::ErrorKind::Protected),
                ..
            }
        );
        assert_eq!(refused, !admitted, "{mode:?}: {evt:?}");
        if admitted {
            assert_eq!(pending(&e), vec![(active(&e), Insert)]);
            let off = apply(&mut e, Command::ToggleTrackChanges { enabled: false });
            assert!(matches!(off, Event::Error { .. }), "{off:?}");
        }
    }
}

/// The review pane's rows: the body's first and without a story, every
/// other one naming its story by what `editing_story` calls it, a note with
/// its printed mark.
#[test]
fn the_pane_names_the_story_of_each_change() {
    let mut e = engine_with(DocumentTree::from_text("body text"));
    track(&mut e, true);
    type_text(&mut e, "in the body ");
    let mut want = vec![None];
    for area in STORIES {
        enter_story(&mut e, area);
        type_text(&mut e, "in a story");
        let story = e.bridge_story_ref().expect("a story");
        assert_eq!(story.area, area);
        let marker = match area {
            Area::Footnote => Some("1".to_string()),
            Area::Endnote => Some("i".to_string()),
            _ => None,
        };
        want.push(Some(review_story::RevisionStoryOut {
            area,
            rid: story.rid,
            marker,
        }));
        ok(&mut e, Command::ExitHeaderFooter);
    }
    /* Body text boxes are listed right after the body. */
    let boxed = want.pop().expect("the text box");
    want.insert(1, boxed);
    let rows = revision_rows(e.undo.current());
    let got: Vec<_> = rows.iter().map(|r| r.story.clone()).collect();
    assert_eq!(got, want);
    let ids: std::collections::HashSet<u32> = rows.iter().map(|r| r.revision_id).collect();
    assert_eq!(ids.len(), rows.len());
}

/// Four one-paragraph sections, each with a header of its own; `gone` are
/// the ones whose section break Bob deleted (the last has none).
fn four_sections(gone: &[usize]) -> DocumentTree {
    let texts = ["one", "two", "three", "four"].map(String::from);
    let mut doc = DocumentTree::from_paragraphs(texts);
    for i in 0..3_usize {
        let mut p = doc.nth_paragraph(i as u32).expect("a paragraph").clone();
        let mut section = engine::SectionProps::default();
        section.header_refs.default = Some(format!("h{i}"));
        p.section_end = Some(Box::new(section));
        if gone.contains(&i) {
            p.mark_revisions = vec![engine::Revision {
                start: 0,
                end: 0,
                kind: Delete,
                author: "Bob".into(),
                date: String::new(),
                id: None,
                prev_attrs: None,
                move_name: None,
            }];
        }
        doc.blocks.set(i, engine::Block::Paragraph(p));
    }
    doc.body_section.header_refs.default = Some("h3".into());
    for i in 0..4 {
        let head = DocumentTree::from_text(&format!("Head {i}"));
        let blocks = head.blocks.into_iter().collect();
        doc = doc.with_updated_header_part(&format!("h{i}"), blocks);
    }
    doc
}

/// Accepting the deletion of section breaks while a header is edited, every
/// combination: the header stays open, its text the one being typed into,
/// for as long as a section shows it; when its own section went, the caret
/// is back in the body - never in another section's header.
#[test]
fn a_decision_on_section_breaks_never_switches_headers() {
    for mask in 1..8_usize {
        let gone: Vec<usize> = (0..3).filter(|i| mask & (1 << i) != 0).collect();
        for edited in 0..4 {
            let mut e = engine_with(four_sections(&gone));
            let (page, area) = (edited as u32, Area::Header);
            ok(
                &mut e,
                Command::EnterHeaderFooter {
                    page,
                    area,
                    slot: None,
                },
            );
            let rid = format!("h{edited}");
            let header = StoryRef::of(StoryRoot::Header(rid.clone()));
            assert_eq!(active(&e), header);
            let evt = ok(&mut e, Command::AcceptAllRevisions);
            let why = format!("edited {edited}, breaks gone {gone:?}");
            let sections = e.undo.current().effective_sections();
            assert_eq!(sections.len(), 4 - gone.len(), "{why}");
            assert_eq!(e.story_active(), !gone.contains(&edited), "{why}");
            if e.story_active() {
                assert_eq!(active(&e), header, "{why}");
                let Event::SelectionChanged {
                    editing_story: Some(s),
                    ..
                } = &evt
                else {
                    panic!("{why}: {evt:?}");
                };
                let shown = &sections[s.section_index as usize].header_refs.default;
                assert_eq!(shown.as_deref(), Some(rid.as_str()), "{why}");
                assert_eq!(s.page, s.section_index, "{why}: one page a section");
            }
            assert!(selection_is_valid(&e), "{why}");
            type_text(&mut e, "X");
            for i in 0..4 {
                let head = e.undo.current().headers[&format!("h{i}")][0].clone();
                let typed = head.as_paragraph().unwrap().text.starts_with('X');
                assert_eq!(typed, i == edited && e.story_active(), "{why}: h{i}");
            }
        }
    }
}

/// The body text that referred to the note being edited is gone: nothing
/// shows the note any more, so the caret is back in the body.
#[test]
fn a_decision_that_removes_the_reference_leaves_the_note() {
    for accept in [true, false] {
        let (mut e, _) = story_engine(Some(Area::Footnote), "see there");
        ok(&mut e, Command::ExitHeaderFooter);
        /* `body` + the reference + ` text`. */
        let end = bpos_top(0, 7);
        ok(
            &mut e,
            Command::SetSelection {
                range: BridgeLogicalRange {
                    start: bpos_top(0, 2),
                    end: end.clone(),
                },
                caret: end,
            },
        );
        key(&mut e, true);
        let anchor = engine::NoteAnchor {
            kind: engine::NoteKind::Footnote,
            id: 1,
        };
        e.enter_note_story(anchor, 0, 0);
        ok(
            &mut e,
            if accept {
                Command::AcceptAllRevisions
            } else {
                Command::RejectAllRevisions
            },
        );
        assert_eq!(e.story_active(), !accept, "accept = {accept}");
        assert!(selection_is_valid(&e));
        let text = e.undo.current().paragraph_text(0).map(str::len);
        assert_eq!(text, Some(if accept { 7 } else { 12 }));
    }
}

/// Enter at the start of a header that opens with a table (issue #759 puts
/// an empty paragraph above it) is recorded there as in the body.
#[test]
fn enter_above_a_leading_table_is_recorded_in_a_story() {
    let (mut e, rid) = super::story_tab_tests::header_table_engine();
    track(&mut e, true);
    let blocks = |e: &Engine| e.undo.current().headers[&rid].len();
    let before = blocks(&e);
    enter(&mut e);
    assert_eq!(blocks(&e), before + 1);
    assert_eq!(pending(&e), vec![(active(&e), Insert)]);
    /* The mark in front of a table has nothing to merge with, in the body
    too (#674): rejected, it only loses its record. */
    ok(&mut e, Command::RejectAllRevisions);
    assert!(!e.undo.current().has_revisions());
    assert!(selection_is_valid(&e));
}
