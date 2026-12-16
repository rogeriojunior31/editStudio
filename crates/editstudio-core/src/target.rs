use crate::geometry::Rect;
use serde::{Deserialize, Serialize};

/// What an annotation points at, and how that region was found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    /// `manual`, `vision`, `window`, or a platform source such as `uia`.
    pub source: String,
    /// Stable, untranslated label written to feedback; translate only for display.
    pub label: String,
    /// Stable machine id of the finding method, e.g. `user-selection`, `table-cell`.
    pub method: String,
    pub control_type: Option<String>,
    pub automation_id: Option<String>,
    pub original_screen_bounds: Option<Rect>,
    pub clipped: bool,
}

impl Target {
    /// A region the user drew by hand.
    pub fn manual() -> Self {
        Self {
            source: "manual".into(),
            label: "Manual annotation".into(),
            method: "user-selection".into(),
            control_type: None,
            automation_id: None,
            original_screen_bounds: None,
            clipped: false,
        }
    }

    /// A region proposed by image analysis.
    pub fn vision(method: impl Into<String>, label: impl Into<String>) -> Self {
        Self { source: "vision".into(), method: method.into(), label: label.into(), ..Self::manual() }
    }
}

impl Default for Target {
    fn default() -> Self {
        Self::manual()
    }
}
