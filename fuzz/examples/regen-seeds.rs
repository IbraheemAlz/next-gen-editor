//! Issue #229 — rewrites the `rpc_command` corpus's #186/#187 regression
//! seeds from `command_gen::Scenario`'s explicit builder, instead of
//! hand-edited raw bytes that silently desync when an unrelated generator
//! arm's byte consumption changes (see `Scenario`'s doc comment in
//! `src/command_gen.rs` for the full story).
//!
//! Run this after touching anything upstream of `Scenario::seed_bytes`'s
//! encoding — `gen_seed_text`'s pool selection, `gen_command_sequence`'s
//! bucket dispatch, or the scenario fast path itself:
//!
//!   cargo run --manifest-path fuzz/Cargo.toml --example regen-seeds
//!
//! `command_gen::tests::committed_seed_bytes_match_scenario_builder` pins
//! the committed files to this output, so a decoding-contract change fails
//! that test loudly until this is re-run.

use engine_fuzz::command_gen::Scenario;
use std::path::Path;

fn main() {
    let corpus_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/rpc_command");
    for scenario in Scenario::ALL {
        let path = corpus_dir.join(scenario.corpus_file());
        let bytes = scenario.seed_bytes();
        std::fs::write(&path, &bytes)
            .unwrap_or_else(|e| panic!("failed to write {}: {e}", path.display()));
        println!(
            "wrote {} ({} bytes): {:02x?}",
            path.display(),
            bytes.len(),
            bytes
        );
    }
    /* Issue #318 — the 200-deep nested-table `layout_paginate` seed. */
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/layout_paginate/seed_nested_200");
    let bytes = engine_fuzz::layout_gen::nesting_seed(200);
    std::fs::write(&path, &bytes)
        .unwrap_or_else(|e| panic!("failed to write {}: {e}", path.display()));
    println!(
        "wrote {} ({} bytes): {:02x?}",
        path.display(),
        bytes.len(),
        bytes
    );
    println!(
        "regen-seeds: done — {} scenario seed(s) + the nesting seed rewritten",
        Scenario::ALL.len()
    );
    /* Issue #348 — the hostile `docx_reader` packages, pinned by
    `tests::hostile_docx_seeds_are_committed_and_typed`. */
    let docx_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/docx_reader");
    let hostile = engine_fuzz::hostile_docx_seeds();
    for (name, bytes, _) in &hostile {
        let path = docx_dir.join(name);
        std::fs::write(&path, bytes)
            .unwrap_or_else(|e| panic!("failed to write {}: {e}", path.display()));
        println!("wrote {} ({} bytes)", path.display(), bytes.len());
    }
    println!(
        "regen-seeds: done — {} hostile docx seed(s) rewritten",
        hostile.len()
    );
    /* Issue #468 — the well-formedness `docx_reader` packages, pinned by
    `tests::well_formed_seeds_are_committed`. */
    let wf = engine_fuzz::well_formed_docx_seeds();
    for (name, bytes, _) in &wf {
        let path = docx_dir.join(name);
        std::fs::write(&path, bytes)
            .unwrap_or_else(|e| panic!("failed to write {}: {e}", path.display()));
        println!("wrote {} ({} bytes)", path.display(), bytes.len());
    }
    println!(
        "regen-seeds: done — {} well-formedness docx seed(s) rewritten",
        wf.len()
    );
    /* Issue #564 — the raw-package `docx_roundtrip` seeds for a cell's
    blocks where no block may stand, pinned by
    `tests::cell_placement_seeds_are_committed`. */
    let rt_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/docx_roundtrip");
    let placement = engine_fuzz::cell_placement_docx_seeds();
    for (name, bytes, _) in &placement {
        let path = rt_dir.join(name);
        std::fs::write(&path, bytes)
            .unwrap_or_else(|e| panic!("failed to write {}: {e}", path.display()));
        println!("wrote {} ({} bytes)", path.display(), bytes.len());
    }
    println!(
        "regen-seeds: done — {} cell-placement docx_roundtrip seed(s) rewritten",
        placement.len()
    );
    /* Issue #636 — the raw-package `docx_roundtrip` seeds for the rels /
    content-types roots a save adds rows to, pinned by
    `tests::package_row_seeds_are_committed`. */
    let rows = engine_fuzz::package_row_docx_seeds();
    for (name, bytes, _) in &rows {
        let path = rt_dir.join(name);
        std::fs::write(&path, bytes)
            .unwrap_or_else(|e| panic!("failed to write {}: {e}", path.display()));
        println!("wrote {} ({} bytes)", path.display(), bytes.len());
    }
    println!(
        "regen-seeds: done — {} package-row docx_roundtrip seed(s) rewritten",
        rows.len()
    );
    /* Issue #1082 — the `metafile_play` seeds, pinned by
    `tests::metafile_seeds_are_committed`. */
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/metafile_play");
    std::fs::create_dir_all(&dir).expect("create corpus/metafile_play");
    for (name, bytes) in engine_fuzz::metafile_gen::seeds() {
        let path = dir.join(name);
        std::fs::write(&path, &bytes)
            .unwrap_or_else(|e| panic!("failed to write {}: {e}", path.display()));
        println!("wrote {} ({} bytes)", path.display(), bytes.len());
    }
    /* Issue #341 — the `snapshot_decode` seeds: engine snapshots in the
    v1 (`pkg-<len>-<fnv>`) and v2 (`sha256-`) package-key formats plus the
    hostile envelopes, pinned by `tests::snapshot_seeds_are_committed`. */
    let snap_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/snapshot_decode");
    std::fs::create_dir_all(&snap_dir).expect("create corpus/snapshot_decode");
    let seeds = engine_fuzz::snapshot_gen::snapshot_seeds();
    for (name, bytes) in &seeds {
        let path = snap_dir.join(name);
        std::fs::write(&path, bytes)
            .unwrap_or_else(|e| panic!("failed to write {}: {e}", path.display()));
        println!("wrote {} ({} bytes)", path.display(), bytes.len());
    }
    println!(
        "regen-seeds: done — {} snapshot_decode seed(s) rewritten",
        seeds.len()
    );
    /* Issue #567 — the `doc_reader` seeds, pinned by
    `tests::doc_seeds_are_committed`. */
    let doc_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/doc_reader");
    std::fs::create_dir_all(&doc_dir)
        .unwrap_or_else(|e| panic!("failed to create {}: {e}", doc_dir.display()));
    let doc_seeds = engine_fuzz::doc_gen::doc_seeds();
    for (name, bytes) in &doc_seeds {
        let path = doc_dir.join(name);
        std::fs::write(&path, bytes)
            .unwrap_or_else(|e| panic!("failed to write {}: {e}", path.display()));
        println!("wrote {} ({} bytes)", path.display(), bytes.len());
    }
    println!(
        "regen-seeds: done — {} doc_reader seed(s) rewritten",
        doc_seeds.len()
    );
}
