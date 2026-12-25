//! `render` — backend-agnostic display list + Canvas2D backend.
//!
//! Phase 3 batch 1: `scene` (display list + page scene builder), `atlas`
//! (LRU glyph cache), `canvas2d_backend` (display-list interpreter). The
//! Vello (WebGPU) backend lands in batch 2 (PHASE_3_RENDER_RTL.md §9.2).

/* The model of a table asks for it, see `engine`. */
#![recursion_limit = "256"]

pub mod atlas;
pub mod backend;
pub mod canvas2d_backend;
mod canvas2d_cut;
mod canvas2d_path;
mod canvas2d_text;
mod color_canvas;
pub mod dirty;
#[cfg(test)]
mod drawing_tests;
#[cfg(test)]
mod mark_row_tests;
pub mod outline;
#[cfg(test)]
mod painted_line_tests;
pub mod path;
pub mod scene;
mod synth;
mod text_lines;
#[cfg(test)]
mod text_lines_tests;
pub mod vello_backend;
pub mod washout;
