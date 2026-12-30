//! Short notifications in the bottom-right corner.

use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

use super::{ViewContext, fill_row, floating_card, put, text_width};
use crate::{
    actions::Action,
    hit::{Hit, HitMap},
};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

const VISIBLE_FOR: Duration = Duration::from_millis(2500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Error,
}

/// What a toast offers to do.
#[derive(Debug, Clone, PartialEq)]
pub struct ToastButton {
    pub label: &'static str,
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    /// Unique for the lifetime of the process.
    pub id: u64,
    pub message: String,
    pub kind: ToastKind,
    pub until: Instant,
    pub button: Option<ToastButton>,
}

impl Toast {
    #[must_use]
    pub fn new(message: impl Into<String>, kind: ToastKind) -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            message: message.into(),
            kind,
            until: Instant::now() + VISIBLE_FOR,
            button: None,
        }
    }

    /// A toast that offers to do something, behind what it says.
    #[must_use]
    pub fn with_button(self, label: &'static str, action: Action) -> Self {
        Self { button: Some(ToastButton { label, action }), ..self }
    }

    /// A toast shown for `duration`, for what needs longer to read.
    #[must_use]
    pub fn lasting(self, duration: Duration) -> Self {
        Self { until: Instant::now() + duration, ..self }
    }
}

/// Draws the toasts stacked upwards from the bottom of `area`;
/// returns where each visible toast was drawn.
pub fn render(
    toasts: &[Toast],
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Vec<(u64, Rect)> {
    let mut drawn = Vec::new();
    let mut bottom = area.bottom();
    for toast in toasts.iter().rev() {
        let button = toast.button.as_ref().map(|button| format!(" {} ", button.label));
        let offered = button.as_deref().map_or(0, |label| text_width(label) + 1);
        let width = text_width(&toast.message).saturating_add(4 + offered).min(area.width);
        if bottom < area.y + 3 || width < 5 {
            break;
        }
        let rect = Rect::new(area.right() - width, bottom - 3, width, 3);
        let color = match toast.kind {
            ToastKind::Info => ctx.theme.accent,
            ToastKind::Error => ctx.theme.danger,
        };
        floating_card(
            buf,
            rect,
            ("", rect.x, Style::new()),
            Style::new().fg(color),
            ctx.theme.surface,
        );
        let (y, end) = (rect.y + 1, rect.right() - 2);
        put(buf, rect.x + 2, y, &toast.message, Style::new(), end.saturating_sub(offered));
        if let Some(label) = button {
            // Its space before the frame is the card's.
            let x = (end + 1).saturating_sub(offered - 1).max(rect.x + 1);
            let style = Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD);
            let hit = Hit::Toast(toast.id);
            let at = put(buf, x, y, &label, style, end + 1);
            if ctx.hovered(hit) {
                fill_row(buf, at, ctx.theme.hover);
            }
            hits.add(at, hit);
        }
        drawn.push((toast.id, rect));
        bottom -= 3;
    }
    drawn
}
