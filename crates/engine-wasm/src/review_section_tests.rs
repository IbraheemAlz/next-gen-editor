//! Issue #967 — page setup, columns, page borders and line numbers in review
//! mode: every command that changes a section, on a section inside the
//! document and on the last one, goes through the whole life of a record
//! ([`crate::review_record_tests`]).

use crate::review_record_tests::{check, done, open, p, parts, save};
use crate::story_tab_tests::apply;
use crate::*;
use bridge::{
    BridgePageMargins, ChangeTarget, HeaderFooterArea, LineNumberRestart, LineNumberingPatch,
    MarkupView, PageBorderPages, PageBorderSides, PageBordersPatch, PageOrientation,
};
use format_docx::test_fixtures as fixtures;

fn sect_pr(kind: &str) -> String {
    format!(
        "<w:sectPr w:rsidR=\"00C3\">{kind}<w:pgSz w:w=\"11906\" w:h=\"16838\" w:code=\"9\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/><w:paperSrc w:first=\"7\"/>\
         <w:cols w:space=\"708\"/><w:docGrid w:linePitch=\"360\"/></w:sectPr>"
    )
}

/// Two sections of one page each.
fn two_sections() -> Vec<u8> {
    let first = format!(
        "<w:p><w:pPr>{}</w:pPr><w:r><w:t>The first section.</w:t></w:r></w:p>",
        sect_pr("")
    );
    let body = format!("{}{first}{}", p("Begins."), p("The last section."));
    fixtures::settings_docx(&body, &sect_pr("<w:type w:val=\"nextPage\"/>"), "", "")
}

fn margins(left_pt: f32) -> BridgePageMargins {
    let inch = Some(72.0);
    BridgePageMargins {
        top_pt: inch,
        right_pt: inch,
        bottom_pt: inch,
        left_pt: Some(left_pt),
    }
}

fn set_margins(at: Option<BridgeLogicalPos>, left_pt: f32) -> Command {
    let inch = 72.0;
    Command::SetPageMargins {
        at,
        top_pt: inch,
        right_pt: inch,
        bottom_pt: inch,
        left_pt,
    }
}

/// Every command that changes the section at `at`.
fn commands(at: Option<BridgeLogicalPos>) -> Vec<Command> {
    let columns = |count, separator| Command::SetColumns {
        at: at.clone(),
        count,
        gutter_pt: 36.0,
        cols: Vec::new(),
        separator,
    };
    vec![
        set_margins(at.clone(), 36.0),
        Command::SetPageOrientation {
            at: at.clone(),
            orientation: PageOrientation::Landscape,
        },
        columns(2, None),
        columns(3, Some(true)),
        Command::SetSectionDirection {
            at: at.clone(),
            direction: Direction::Rtl,
        },
        Command::SetPageBorders {
            at: at.clone(),
            borders: PageBordersPatch {
                sides: Some(PageBorderSides {
                    top: true,
                    left: true,
                    bottom: true,
                    right: true,
                }),
                ..Default::default()
            },
            pages: PageBorderPages::ThisSection,
        },
        Command::SetLineNumbering {
            at: at.clone(),
            numbering: Some(LineNumberingPatch {
                restart: Some(LineNumberRestart::EachPage),
                count_by: Some(5),
                ..Default::default()
            }),
        },
        Command::SetPageSetup {
            at,
            apply_to: Default::default(),
            paper: None,
            orientation: Some(PageOrientation::Landscape),
            direction: Some(Direction::Rtl),
            margins: Some(margins(36.0)),
            mirror_margins: None,
            vertical_alignment: None,
        },
    ]
}

fn track(e: &mut Engine) {
    done(apply(e, Command::ToggleTrackChanges { enabled: true }));
}

fn caret(e: &mut Engine, block: u32) {
    let at = bpos_top(block, 0);
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    done(apply(e, Command::SetSelection { range, caret: at }));
}

fn sections(e: &Engine) -> Vec<engine::SectionProps> {
    e.undo.stored().section_props().cloned().collect()
}

#[test]
fn every_change_of_a_section_is_recorded() {
    for block in [1, 2] {
        for cmd in commands(Some(bpos_top(block, 0))) {
            check(&two_sections(), &|e| done(apply(e, cmd.clone())));
        }
        let numbering = Command::SetPageNumbering {
            format: "lowerRoman".into(),
            start_at: Some(4),
            chapter: Some(bridge::CaptionChapter {
                level: 1,
                separator: bridge::ChapterSeparator::Colon,
            }),
        };
        for cmd in [
            Command::SetTitlePage {
                enabled: true,
                slot: None,
            },
            numbering,
        ] {
            check(&two_sections(), &|e| {
                caret(e, block);
                done(apply(e, cmd.clone()));
            });
        }
    }
}

/// A command for every section the selection touches (issue #998): a record
/// each, and one undo step.
#[test]
fn a_change_of_two_sections_is_two_records_and_one_step() {
    for cmd in commands(None) {
        check(&two_sections(), &|e| {
            let (start, end) = (bpos_top(1, 2), bpos_top(2, 5));
            let caret = end.clone();
            let range = BridgeLogicalRange { start, end };
            done(apply(e, Command::SetSelection { range, caret }));
            done(apply(e, cmd.clone()));
            let made = e.undo.stored().revision_entries().len();
            assert_eq!(made, if e.tracking_changes { 2 } else { 0 }, "{cmd:?}");
        });
    }
}

/// All of them, one after the other: one record, of how it was at first.
#[test]
fn a_section_has_one_record() {
    let source = two_sections();
    let all = |e: &mut Engine| {
        for cmd in commands(Some(bpos_top(1, 0))) {
            done(apply(e, cmd));
        }
    };
    let mut e = open(&source);
    let before = parts(&save(&mut e));
    track(&mut e);
    all(&mut e);
    let rows = revision_rows(e.undo.stored());
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    let (kind, about) = (row.kind, row.formatted);
    assert_eq!((kind, about), ("format", Some("section")));
    assert_eq!((row.block, row.start, row.end), (1, 18, 18));
    done(apply(&mut e, Command::RejectAllRevisions));
    done(apply(
        &mut e,
        Command::ToggleTrackChanges { enabled: false },
    ));
    crate::review_record_tests::assert_same_package(&before, &parts(&save(&mut e)), "rejected");
}

/// Mirrored margins are the document's; the bars, the pane and "next change"
/// know the last section as they do the others.
#[test]
fn a_page_setup_with_mirrored_margins_records_the_section_alone() {
    let mut e = open(&two_sections());
    track(&mut e);
    let was = sections(&e);
    let setup = |margins, mirror_margins| Command::SetPageSetup {
        at: Some(bpos_top(2, 0)),
        apply_to: Default::default(),
        paper: None,
        orientation: None,
        direction: None,
        margins,
        mirror_margins,
        vertical_alignment: None,
    };
    done(apply(&mut e, setup(None, Some(true))));
    assert!(!e.undo.stored().has_revisions());
    done(apply(&mut e, setup(Some(margins(36.0)), Some(false))));
    done(apply(&mut e, setup(Some(margins(54.0)), Some(true))));
    let rows = revision_rows(e.undo.stored());
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].block, rows[0].formatted), (2, Some("section")));

    let bar_pages = |e: &mut Engine| match e.change_bars_event() {
        Some(Event::ChangeBars { bars }) => bars.iter().map(|b| b.page).collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    assert_eq!(bar_pages(&mut e), [1]);
    let view = MarkupView::SimpleMarkup;
    done(apply(&mut e, Command::SetMarkupView { view }));
    assert_eq!(bar_pages(&mut e), [1]);

    let to = ChangeTarget::Next;
    done(apply(&mut e, Command::GoToChange { to }));
    let sel = e.selection.clone().expect("a selection");
    assert_eq!(sel.caret, bpos_top(2, 17));
    let (accept, changes) = (false, None);
    done(apply(
        &mut e,
        Command::ResolveSelectedChanges { accept, changes },
    ));
    assert_eq!(sections(&e), was);
    assert!(e.undo.stored().settings.mirror_margins);
}

/// "Different first page" is a property of the section; with a header open it
/// is the same command.
#[test]
fn a_first_page_of_its_own_is_recorded_from_its_header() {
    let mut e = open(&fixtures::page_margins_docx(1440, 1440, 2, 0));
    let area = HeaderFooterArea::Header;
    let (page, slot) = (0, None);
    done(apply(
        &mut e,
        Command::EnterHeaderFooter { page, area, slot },
    ));
    track(&mut e);
    done(apply(
        &mut e,
        Command::SetTitlePage {
            enabled: true,
            slot: None,
        },
    ));
    done(apply(&mut e, Command::ExitHeaderFooter));
    assert_eq!(revision_rows(e.undo.stored()).len(), 1);
    done(apply(&mut e, Command::RejectAllRevisions));
    assert!(sections(&e).iter().all(|s| !s.title_pg));
}

/// Moving the margins there and back is no change: the record goes with it,
/// also when Track Changes was turned off in between.
#[test]
fn a_change_taken_back_leaves_no_record() {
    let mut e = open(&two_sections());
    let before = parts(&save(&mut e));
    for tracked_back in [true, false] {
        track(&mut e);
        let at = Some(bpos_top(0, 0));
        done(apply(&mut e, set_margins(at.clone(), 36.0)));
        assert!(e.undo.stored().has_revisions());
        let enabled = tracked_back;
        done(apply(&mut e, Command::ToggleTrackChanges { enabled }));
        done(apply(&mut e, set_margins(at, 72.0)));
        assert!(!e.undo.stored().has_revisions());
        let enabled = false;
        done(apply(&mut e, Command::ToggleTrackChanges { enabled }));
        let after = parts(&save(&mut e));
        crate::review_record_tests::assert_same_package(&before, &after, "taken back");
    }
}
