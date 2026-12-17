//! A review: the pages looked at together, plus comments about all of them.

use crate::page::Page;

/// Most pages in one review.
pub const MAX_PAGES: usize = 64;
/// Longest comment, in characters.
pub const MAX_COMMENT_CHARS: usize = 10_000;

/// A set of pages reviewed together, plus comments about the whole set.
#[derive(Debug, Clone, Default)]
pub struct Review {
    pub title: String,
    /// Comments that apply across pages (shared components, global style).
    pub notes: Vec<String>,
    pub pages: Vec<Page>,
    /// Revision this review was loaded at (0: never saved). Saving checks it.
    pub revision: u64,
}

impl Review {
    pub fn page(&self, id: &str) -> Option<&Page> {
        self.pages.iter().find(|p| p.id == id)
    }

    pub fn page_mut(&mut self, id: &str) -> Option<&mut Page> {
        self.pages.iter_mut().find(|p| p.id == id)
    }
}

/// Page ids are also folder and file names: `[A-Za-z0-9._-]`, 1–128 chars,
/// not starting with a dot.
pub fn valid_page_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with('.')
        && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}
