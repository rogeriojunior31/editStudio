//! Hover selection over detected regions: the smallest region under the pointer
//! is offered first and the wheel steps outward (cell → row → table).

use crate::detect::Candidate;
use crate::geometry::Point;

/// Pointer movement (Manhattan, pixels) still treated as a trembling hand.
const NEARBY: i32 = 8;

#[derive(Debug, Default, Clone)]
pub struct CandidatePicker {
    levels: Vec<Candidate>,
    index: usize,
    anchor: Option<Point>,
    /// Level the wheel left the choice at. Kept across looks so a level asked for
    /// once stays on offer everywhere until asked for again.
    chosen: Option<usize>,
}

impl CandidatePicker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Recomputes the regions under `p`.
    ///
    /// `keep` means the pointer is being fine-tuned with the keys: the region on
    /// offer stays while the pointer is still inside it. `prefer_window` starts at
    /// the OS window container when one is present.
    pub fn update(&mut self, all: &[Candidate], p: Point, keep: bool, prefer_window: bool) {
        let previous = self.current().cloned();
        let nearby = self.anchor.is_some_and(|a| p.manhattan_to(a) <= NEARBY);

        let mut levels: Vec<Candidate> = Vec::new();
        for c in all {
            if c.bounds.contains(p) && !levels.iter().any(|o| o.bounds == c.bounds) {
                levels.push(c.clone());
            }
        }
        // Only pointer containment defines the hierarchy; overlapping regions that
        // do not contain each other are still useful alternatives.
        levels.sort_by_key(|c| c.bounds.area());
        self.levels = levels;

        let initial = if prefer_window {
            self.levels.iter().position(|c| c.target.source == "window").unwrap_or(0)
        } else {
            0
        };
        self.index = match self.chosen {
            Some(chosen) if !self.levels.is_empty() => chosen.min(self.levels.len() - 1),
            _ => initial,
        };
        // Stay with the region on offer while the pointer is still inside it: a
        // smaller region appearing underneath is not a request to switch.
        if let Some(prev) = previous {
            if nearby || (keep && prev.bounds.contains(p)) {
                if let Some(i) = self.levels.iter().position(|c| c.bounds == prev.bounds) {
                    self.index = i;
                }
            }
        }
        if !nearby {
            self.anchor = Some(p);
        }
    }

    /// Steps one level outward (`direction > 0`) or inward (`< 0`), and remembers it.
    pub fn step(&mut self, direction: i32) {
        if direction == 0 || self.levels.is_empty() {
            return;
        }
        self.index = if direction > 0 {
            (self.index + 1).min(self.levels.len() - 1)
        } else {
            self.index.saturating_sub(1)
        };
        self.chosen = Some(self.index);
    }

    /// Switches between the OS window container and the smallest region.
    pub fn toggle_window(&mut self) {
        if self.levels.len() < 2 {
            return;
        }
        if let Some(window) = self.levels.iter().position(|c| c.target.source == "window") {
            self.index = if self.index == window { 0 } else { window };
            self.chosen = Some(self.index);
        }
    }

    /// Clears the current look but keeps the remembered level.
    pub fn reset(&mut self) {
        self.levels.clear();
        self.index = 0;
        self.anchor = None;
    }

    /// Fresh start: also forgets the remembered level.
    pub fn forget(&mut self) {
        self.reset();
        self.chosen = None;
    }

    pub fn current(&self) -> Option<&Candidate> {
        self.levels.get(self.index)
    }

    /// 1-based level of the current region.
    pub fn level(&self) -> usize {
        self.index + 1
    }

    pub fn count(&self) -> usize {
        self.levels.len()
    }
}
