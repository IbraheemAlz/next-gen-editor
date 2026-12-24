#![no_main]
//! Fuzz the player of Windows metafiles (`layout::metafile`, issue #1082):
//! the input as the file itself, and as the records of an EMF and a WMF with a
//! good header (`engine_fuzz::metafile_gen`). The body is
//! `engine_fuzz::run_metafile_play`, also driven by `examples/smoke.rs` on
//! stable Rust.

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    engine_fuzz::run_metafile_play(data);
});
