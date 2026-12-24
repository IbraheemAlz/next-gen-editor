//! Writes what random editing sessions save as `.docx`, for a check against
//! the ECMA-376 schemas (issue #107, `xmllint --schema`), and prints what
//! `package_check` finds in them.
//!
//!   cargo run --manifest-path fuzz/Cargo.toml --example docx-dump -- DIR [N] [FIRST]
//!
//! Session `k` is the command sequence `rpc_command` makes of the seed `k`,
//! so a finding is reproduced by its number. Beside `s<k>.docx` stands
//! `s<k>.txt`, the commands one per line.

use std::io::Write as _;

use arbitrary::Unstructured;
use bridge::{Command, DocFormat, Event};

/// Bytes a session is made of: enough for some sixty commands.
const SEED_BYTES: usize = 6000;

/// xorshift64*, the same source as `smoke.rs`.
fn bytes_of(seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut out = Vec::with_capacity(SEED_BYTES);
    while out.len() < SEED_BYTES {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        out.extend_from_slice(&x.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes());
    }
    out
}

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = std::path::PathBuf::from(args.next().expect("a directory to write to"));
    let count: u64 = args.next().map_or(200, |n| n.parse().expect("a number"));
    let first: u64 = args.next().map_or(1, |n| n.parse().expect("a number"));
    /* `STEPS=1` saves after every command too: which one broke it? */
    let steps = std::env::var_os("STEPS").is_some();
    std::fs::create_dir_all(&dir).expect("the directory");
    let mut written = 0;
    for k in first..first + count {
        let data = bytes_of(k);
        let mut u = Unstructured::new(&data);
        let text = engine_fuzz::command_gen::gen_seed_text(&mut u);
        let mut engine = engine_wasm::Engine::new_headless(engine::DocumentTree::from_text(&text));
        let mut log = Vec::new();
        for cmd in engine_fuzz::command_gen::gen_command_sequence(&mut u, 64) {
            /* A session that leaves its document has nothing to save, and the
            file of one with a password is no package to look into. */
            if matches!(
                cmd,
                Command::CloseDocument { .. }
                    | Command::OpenDocument { .. }
                    | Command::LoadDocx { .. }
                    | Command::Recover { .. }
                    | Command::SetDocumentPassword { .. }
            ) {
                continue;
            }
            let line: String = format!("{cmd:?}").chars().take(400).collect();
            let evt = engine.apply_sync(cmd);
            let said: String = format!("{evt:?}").chars().take(60).collect();
            writeln!(log, "{line} -> {said}").expect("a line");
            if steps {
                let evt = engine.apply_sync(Command::SaveDocument {
                    format: DocFormat::Docx,
                });
                if let Event::DocumentSaved { bytes, .. } = evt {
                    let step = log.iter().filter(|b| **b == b'\n').count();
                    std::fs::write(dir.join(format!("s{k}-{step:02}.docx")), bytes)
                        .expect("the document");
                }
            }
        }
        let evt = engine.apply_sync(Command::SaveDocument {
            format: DocFormat::Docx,
        });
        if let Event::DocumentSaved { bytes, .. } = evt {
            for fault in engine_fuzz::package_check::package_faults(&bytes) {
                println!("s{k}: {fault}");
            }
            std::fs::write(dir.join(format!("s{k}.docx")), bytes).expect("the document");
            std::fs::write(dir.join(format!("s{k}.txt")), log).expect("the commands");
            written += 1;
        } else {
            println!("s{k}: not saved: {:.200}", format!("{evt:?}"));
        }
    }
    println!("{written} documents in {}", dir.display());
}
