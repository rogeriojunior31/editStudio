//! editStudio engine. UI-agnostic: front-ends call into this crate.

pub mod animation;
pub mod detect;
pub mod feedback;
pub mod follow;
pub mod fsutil;
pub mod geometry;
pub mod layout;
mod markup;
pub mod note;
pub mod page;
pub mod picker;
pub mod project;
pub mod review;
pub mod session;
pub mod smart_model;
pub mod target;

pub use detect::{detect_blocks, detect_table_blocks, is_oversized_detection, Candidate};
pub use feedback::{export_review, FeedbackBundle};
pub use geometry::{Handle, Point, Rect, RectF, Size};
pub use layout::{LayoutChange, LayoutError, LayoutGroup, LayoutMovement, LayoutPiece, LayoutState};
pub use note::{History, Note, ParentLink, ParentState, Pen, PenSize, Shape, MAX_STROKE_POINTS};
pub use page::Page;
pub use page::PreviousPage;
pub use picker::CandidatePicker;
pub use project::{load_project, page_image, save_project, ProjectError};
pub use review::Review;
pub use target::Target;

/// Images larger than this many pixels are rejected by the heavier analyses.
pub const MAX_PIXELS: i64 = 32_000_000;
