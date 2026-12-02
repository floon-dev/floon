//! Short notifications in the bottom-right corner.

use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

use super::{ViewContext, floating_card, put, text_width};
use ratatui::{buffer::Buffer, layout::Rect, style::Style};

const VISIBLE_FOR: Duration = Duration::from_millis(2500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    /// Unique for the lifetime of the process.
    pub id: u64,
    pub message: String,
    pub kind: ToastKind,
    pub until: Instant,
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
        }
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
) -> Vec<(u64, Rect)> {
    let mut drawn = Vec::new();
    let mut bottom = area.bottom();
    for toast in toasts.iter().rev() {
        let width = text_width(&toast.message).saturating_add(4).min(area.width);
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
        put(buf, rect.x + 2, rect.y + 1, &toast.message, Style::new(), rect.right() - 2);
        drawn.push((toast.id, rect));
        bottom -= 3;
    }
    drawn
}
