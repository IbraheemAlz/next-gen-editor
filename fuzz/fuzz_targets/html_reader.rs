#![no_main]
//! Fuzz the reader of pasted HTML and of `.html` files (issue #1145). The
//! body is `engine_fuzz::run_html_reader`, also driven by
//! `examples/smoke.rs` on stable Rust.

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    engine_fuzz::run_html_reader(data);
});
