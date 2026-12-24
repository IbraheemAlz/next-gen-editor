//! What a small `.doc` can make its import keep (issue #661, point 3): for
//! each kind of dense file its size, the most memory its import held and what
//! the document keeps, beside the 2 GiB a page of the browser has.
//!
//! `cargo run --manifest-path fuzz/Cargo.toml --release --example doc_memory`

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use format_doc::test_builder::{DocSpec, Para, Run, build, run, sprm};

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

struct Counting;

#[global_allocator]
static ALLOC: Counting = Counting;

// SAFETY: every method hands the caller's layout to `System` unchanged; the
// counters never unwind.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        PEAK.fetch_max(
            LIVE.fetch_add(layout.size(), Relaxed) + layout.size(),
            Relaxed,
        );
        // SAFETY: forwarded unchanged.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        // SAFETY: forwarded unchanged.
        unsafe { System.dealloc(ptr, layout) }
    }
}

const MIB: usize = 1 << 20;

fn measure(name: &str, spec: DocSpec) {
    let file = build(&spec);
    drop(spec);
    let before = LIVE.load(Relaxed);
    PEAK.store(before, Relaxed);
    let start = std::time::Instant::now();
    let read = format_doc::read_doc(&file);
    let ms = start.elapsed().as_millis();
    let peak = PEAK.load(Relaxed) - before;
    let kept = LIVE.load(Relaxed).saturating_sub(before);
    let end = match &read {
        Ok(import) => format!("{} blocks", import.document.blocks.len()),
        Err(e) => format!("refused: {e}"),
    };
    println!(
        "{name}: file {} KiB, peak {} MiB, kept {} MiB, {ms} ms, {end}",
        file.len() / 1024,
        peak / MIB,
        kept / MIB
    );
}

/// `n` runs of one character, every other one formatted by `chpx`.
fn runs(n: usize, chpx: &[Vec<u8>]) -> DocSpec {
    let runs: Vec<Run> = (0..n)
        .map(|i| run("x", chpx[i % chpx.len()].clone()))
        .collect();
    DocSpec::new(vec![Para::new(runs, Vec::new())])
}

fn paragraphs(n: usize, papx: &[u8]) -> DocSpec {
    DocSpec::new(
        (0..n)
            .map(|_| Para::new(Vec::new(), papx.to_vec()))
            .collect(),
    )
}

/// `sprmPChgTabs` with `n` new stops.
fn tabs(n: u16) -> Vec<u8> {
    let mut b = vec![0x15, 0xC6, 2 + 3 * n as u8, 0, n as u8];
    b.extend((0..n).flat_map(|i| (200 * (i + 1)).to_le_bytes()));
    b.extend((0..n).map(|_| 0x01));
    b
}

fn main() {
    let effects: Vec<u8> = [0x0838, 0x0839, 0x0854, 0x0858, 0x2A53]
        .into_iter()
        .flat_map(|op: u16| [op.to_le_bytes()[0], op.to_le_bytes()[1], 1])
        .collect();
    println!(
        "a run {} bytes, a paragraph {} bytes, a cell {} bytes",
        size_of::<engine::StyleRun>(),
        size_of::<engine::Paragraph>(),
        size_of::<engine::TableCell>()
    );
    measure("paragraphs, empty", paragraphs(199_000, &[]));
    measure("paragraphs, 20 tab stops", paragraphs(199_000, &tabs(20)));
    measure("runs, bold", runs(990_000, &[Vec::new(), sprm::bold(true)]));
    measure("runs, effects", runs(990_000, &[Vec::new(), effects]));
}
