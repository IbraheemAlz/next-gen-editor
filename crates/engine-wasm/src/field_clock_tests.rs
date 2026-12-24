//! Issues #751 / #793 — the clock a command read is replayed with it.
//!
//! The worker journals `SetRenderDate` right before the row of every
//! command that evaluates DATE / TIME fields (`CommandMeta::reads_clock`,
//! `ts/src/engine/render-clock.ts`). `Recover` resets the render clock, so
//! the replayed F9 has exactly the clock its own journal row carries.
//!
//! Gated on `fuzz-native` like the other tests that drive real `Command`s
//! through `Engine::apply_sync`.

use super::*;

fn clock(hour: u32, minute: u32) -> Command {
    Command::SetRenderDate {
        year: 2026,
        month: 12,
        day: 23,
        hour: Some(hour),
        minute: Some(minute),
        second: Some(7),
        utc_offset: None,
    }
}

fn time_doc() -> DocumentTree {
    let d = DocumentTree::from_text("At ");
    d.insert_field_at(
        engine::LogicalPos::new(engine::BlockPath::top(0), 3),
        "TIME \\@ \"h:mm:ss am/pm\"",
        "0:00:00",
    )
}

fn text(e: &Engine) -> String {
    e.undo.current().nth_paragraph(0).expect("p").text.clone()
}

fn replay(base: &DocumentTree, tail: &[Command]) -> Engine {
    let snapshot = Engine::new_headless(base.clone())
        .snapshot_bytes()
        .expect("snapshot");
    let mut e = Engine::new_headless(DocumentTree::from_text("other"));
    /* A clock from before the recovery must not leak into the replay. */
    e.apply_sync(clock(1, 1));
    let evt = e.apply_sync(Command::Recover {
        snapshot,
        log_tail: tail.to_vec(),
        renderer_downgrade: None,
        package: None,
    });
    let Event::Recovered {
        applied_commands, ..
    } = evt
    else {
        panic!("{evt:?}");
    };
    assert_eq!(applied_commands as usize, tail.len());
    e
}

/// Two F9s an hour apart, live and replayed: each stamps the time of its
/// own clock row, and an undo in between shows the first one again.
#[test]
fn a_replayed_f9_stamps_the_time_the_live_one_did() {
    let base = time_doc();
    let journal = [
        clock(9, 5),
        Command::UpdateFields,
        clock(10, 30),
        Command::UpdateFields,
    ];
    let mut live = Engine::new_headless(base.clone());
    let mut seen = Vec::new();
    for cmd in &journal {
        let evt = live.apply_sync(cmd.clone());
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
        seen.push(text(&live));
    }
    assert_eq!(seen[1], "At 9:05:07 am");
    assert_eq!(seen[3], "At 10:30:07 am");

    let mut back = replay(&base, &journal);
    assert_eq!(text(&back), text(&live));
    back.apply_sync(Command::Undo);
    assert_eq!(text(&back), "At 9:05:07 am");

    /* What #751 reported: without the clock row the replay keeps the
    cached text - which is why the row is never written alone. */
    assert_eq!(text(&replay(&base, &[Command::UpdateFields])), "At 0:00:00");
}

/// The value an inserted field starts with comes from the clock too.
#[test]
fn a_replayed_insert_field_shows_the_time_the_live_one_did() {
    let base = DocumentTree::from_text("At ");
    let tail = [
        clock(21, 5),
        Command::InsertField {
            at: Some(bpos_top(0, 3)),
            kind: bridge::FieldKind::Time,
        },
    ];
    assert_eq!(text(&replay(&base, &tail)), "At 9:05 pm");
}

/// Every command classified `reads_clock` answers with the clock in force:
/// the save and the export read the one installed right before them.
#[test]
fn a_save_reads_the_clock_installed_right_before_it() {
    let mut e = Engine::new_headless(time_doc());
    for (c, want) in [
        (clock(9, 5), "At 9:05:07 am"),
        (clock(22, 40), "At 10:40:07 pm"),
    ] {
        e.apply_sync(c);
        let Event::DocumentSaved { bytes, .. } = e.apply_sync(Command::SaveDocx) else {
            panic!("saved");
        };
        let doc = format_docx::read_docx(&bytes).expect("re-read").document;
        assert_eq!(doc.nth_paragraph(0).expect("p").text, want);
        assert_eq!(text(&e), "At 0:00:00", "the model is F9's to change");
    }
}
