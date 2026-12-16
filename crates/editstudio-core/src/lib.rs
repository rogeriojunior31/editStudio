//! editStudio engine. UI-agnostic: front-ends call into this crate.

pub mod detect;
pub mod geometry;

pub use detect::{detect_blocks, detect_table_blocks, is_oversized_detection, Candidate};
pub use geometry::Rect;

/// Images larger than this many pixels are rejected by the heavier analyses.
pub const MAX_PIXELS: i64 = 32_000_000;
