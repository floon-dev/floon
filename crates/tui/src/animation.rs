//! Short, optional animations: overlays (menus, dialogs, toasts) appear
//! and panels slide in.
//!
//! Animations never delay input: they only change how the next few frames
//! look. They are off when configured so and over SSH, where every extra
//! frame costs bandwidth.

use std::time::{Duration, Instant};

use model::SidebarSide;
use ratatui::{buffer::Buffer, layout::Rect, style::Color};
use tachyonfx::{EffectManager, Interpolation, Motion, fx};

use crate::panels::AreaId;

/// Time between frames while an animation runs.
pub const FRAME: Duration = Duration::from_millis(16);

/// How long an overlay takes to appear.
const APPEAR_MS: u32 = 140;

/// How long a panel takes to slide in.
const SLIDE_MS: u32 = 220;

/// What an animation belongs to; starting one replaces the previous one.
// `Default` is only required by `EffectManager`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Anim {
    #[default]
    Menu,
    Dialog,
    Toast(u64),
    Panel(AreaId),
}

#[derive(Default)]
pub struct Animations {
    enabled: bool,
    effects: EffectManager<Anim>,
    last_frame: Option<Instant>,
}

impl std::fmt::Debug for Animations {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Animations")
            .field("enabled", &self.enabled)
            .field("running", &self.is_running())
            .finish_non_exhaustive()
    }
}

impl Animations {
    #[must_use]
    pub fn new(enabled: bool) -> Self {
        let mut animations = Self::default();
        animations.set_enabled(enabled);
        animations
    }

    /// Runs them wherever the test does.
    #[cfg(test)]
    pub fn always() -> Self {
        Self { enabled: true, ..Self::default() }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled && !crate::desktop::over_ssh();
    }

    /// Lets an overlay that was just drawn at `area` appear smoothly.
    pub fn appear(&mut self, key: Anim, area: Rect) {
        if !self.enabled || area.is_empty() {
            return;
        }
        let effect = fx::coalesce((APPEAR_MS, Interpolation::QuadOut)).with_area(area);
        self.effects.add_unique_effect(key, effect);
    }

    /// Lets a panel that was just shown at `area` slide in from `side`,
    /// out of the `frame` color it sits on.
    pub fn slide_in(&mut self, id: AreaId, area: Rect, frame: Color) {
        if !self.enabled || area.is_empty() {
            return;
        }
        let motion = match id.side {
            SidebarSide::Left => Motion::LeftToRight,
            SidebarSide::Right => Motion::RightToLeft,
        };
        let effect = fx::sweep_in(motion, 8, 0, frame, (SLIDE_MS, Interpolation::QuadOut));
        self.effects.add_unique_effect(Anim::Panel(id), effect.with_area(area));
    }

    #[must_use]
    pub fn is_running(&self) -> bool {
        self.effects.is_running()
    }

    /// Advances all running animations and applies them to the frame.
    pub fn apply(&mut self, buf: &mut Buffer, area: Rect) {
        if !self.is_running() {
            self.last_frame = None;
            return;
        }
        let now = Instant::now();
        let elapsed = self.last_frame.map_or(Duration::ZERO, |last| now - last);
        self.last_frame = Some(now);
        self.effects.process_effects(elapsed.into(), buf, area);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_animations_never_run() {
        let mut animations = Animations::new(false);
        animations.appear(Anim::Menu, Rect::new(0, 0, 10, 5));
        assert!(!animations.is_running());
    }

    #[test]
    fn animations_finish() {
        let mut animations = Animations::always();
        let area = Rect::new(0, 0, 10, 5);
        animations.appear(Anim::Dialog, area);
        assert!(animations.is_running());
        let mut buf = Buffer::empty(area);
        animations.apply(&mut buf, area);
        animations.last_frame = Instant::now().checked_sub(Duration::from_secs(1));
        animations.apply(&mut buf, area);
        animations.apply(&mut buf, area);
        assert!(!animations.is_running());
    }
}
