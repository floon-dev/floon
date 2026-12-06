//! Binary split layout of the panes in a tab.

use serde::{Deserialize, Serialize};

use crate::PaneId;

/// Direction in which a split divides its area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    /// Children side by side, divided by a vertical line.
    Horizontal,
    /// Children stacked, divided by a horizontal line.
    Vertical,
}

/// Child of a split.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Branch {
    First,
    Second,
}

/// Address of a split node: the branches taken from the root.
pub type SplitPath = Vec<Branch>;

/// A layout tree: either a single pane or a split into two sub-layouts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    Pane(PaneId),
    Split(Box<Split>),
}

/// Two layouts sharing an area.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Split {
    pub axis: Axis,
    /// Share of the first child, between [`Split::MIN_RATIO`] and [`Split::MAX_RATIO`].
    pub ratio: f32,
    pub first: Layout,
    pub second: Layout,
}

impl Split {
    pub const MIN_RATIO: f32 = 0.05;
    pub const MAX_RATIO: f32 = 0.95;

    /// `ratio` limited to the allowed range; `None` if it is not a number.
    #[must_use]
    pub fn valid_ratio(ratio: f32) -> Option<f32> {
        ratio.is_finite().then(|| ratio.clamp(Self::MIN_RATIO, Self::MAX_RATIO))
    }
}

impl Layout {
    /// Pane ids in reading order (left to right, top to bottom).
    #[must_use]
    pub fn panes(&self) -> Vec<PaneId> {
        let mut panes = Vec::new();
        self.collect(&mut panes);
        panes
    }

    /// The pane in reading order first.
    #[must_use]
    pub fn first_pane(&self) -> PaneId {
        match self {
            Self::Pane(id) => *id,
            Self::Split(split) => split.first.first_pane(),
        }
    }

    fn collect(&self, out: &mut Vec<PaneId>) {
        match self {
            Self::Pane(id) => out.push(*id),
            Self::Split(split) => {
                split.first.collect(out);
                split.second.collect(out);
            }
        }
    }

    #[must_use]
    pub fn contains(&self, pane: PaneId) -> bool {
        match self {
            Self::Pane(id) => *id == pane,
            Self::Split(split) => split.first.contains(pane) || split.second.contains(pane),
        }
    }

    /// Replaces `target` with a split of `target` and `new` (in that order).
    /// Returns whether `target` was found.
    pub fn split(&mut self, target: PaneId, axis: Axis, new: PaneId) -> bool {
        match self {
            Self::Pane(id) if *id == target => {
                *self = Self::Split(Box::new(Split {
                    axis,
                    ratio: 0.5,
                    first: Self::Pane(target),
                    second: Self::Pane(new),
                }));
                true
            }
            Self::Pane(_) => false,
            Self::Split(split) => {
                split.first.split(target, axis, new) || split.second.split(target, axis, new)
            }
        }
    }

    /// Removes `target`; its sibling takes over the space. Returns `None`
    /// if the layout would become empty (it was the only pane), otherwise
    /// the resulting layout.
    #[must_use]
    pub fn without(self, target: PaneId) -> Option<Self> {
        match self {
            Self::Pane(id) if id == target => None,
            Self::Pane(_) => Some(self),
            Self::Split(split) => {
                let Split { axis, ratio, first, second } = *split;
                match (first.without(target), second.without(target)) {
                    (Some(first), Some(second)) => {
                        Some(Self::Split(Box::new(Split { axis, ratio, first, second })))
                    }
                    (Some(remaining), None) | (None, Some(remaining)) => Some(remaining),
                    (None, None) => None,
                }
            }
        }
    }

    /// Keeps only the panes `keep` accepts; `None` if none is left. Shares
    /// that are not numbers in range are reset to halves.
    #[must_use]
    pub fn repaired(self, keep: &impl Fn(PaneId) -> bool) -> Option<Self> {
        match self {
            Self::Pane(id) => keep(id).then_some(self),
            Self::Split(split) => {
                let Split { axis, ratio, first, second } = *split;
                match (first.repaired(keep), second.repaired(keep)) {
                    (Some(first), Some(second)) => {
                        let ratio = Split::valid_ratio(ratio).unwrap_or(0.5);
                        Some(Self::Split(Box::new(Split { axis, ratio, first, second })))
                    }
                    (Some(remaining), None) | (None, Some(remaining)) => Some(remaining),
                    (None, None) => None,
                }
            }
        }
    }

    /// The split at `path`, if any.
    #[must_use]
    pub fn split_at_mut(&mut self, path: &[Branch]) -> Option<&mut Split> {
        let Self::Split(split) = self else { return None };
        match path.split_first() {
            None => Some(split),
            Some((Branch::First, rest)) => split.first.split_at_mut(rest),
            Some((Branch::Second, rest)) => split.second.split_at_mut(rest),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_and_remove_keep_reading_order() {
        let (a, b, c) = (PaneId::new(), PaneId::new(), PaneId::new());
        let mut layout = Layout::Pane(a);
        assert!(layout.split(a, Axis::Horizontal, b));
        assert!(layout.split(a, Axis::Vertical, c));
        assert_eq!(layout.panes(), vec![a, c, b]);

        let layout = layout.without(a).unwrap();
        assert_eq!(layout.panes(), vec![c, b]);
        let layout = layout.without(b).unwrap();
        assert_eq!(layout, Layout::Pane(c));
        assert_eq!(layout.without(c), None);
    }

    #[test]
    fn split_at_follows_the_path() {
        let (a, b, c) = (PaneId::new(), PaneId::new(), PaneId::new());
        let mut layout = Layout::Pane(a);
        layout.split(a, Axis::Horizontal, b);
        layout.split(b, Axis::Vertical, c);
        assert_eq!(layout.split_at_mut(&[]).unwrap().axis, Axis::Horizontal);
        assert_eq!(layout.split_at_mut(&[Branch::Second]).unwrap().axis, Axis::Vertical);
        assert!(layout.split_at_mut(&[Branch::First]).is_none());
    }
}
