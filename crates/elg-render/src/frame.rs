//! A frame for one window, and what became of it.

use crate::display::Scene;
use elg_paint::Color;
use std::sync::Arc;

/// Names a window to the render thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(pub u32);

/// A frame for one window: everything the render thread needs to draw it.
#[derive(Debug, Clone)]
pub struct WindowFrame {
    pub window: WindowId,
    /// The size of the window's image, in pixels. It is the window's own, which at a scale that is
    /// not whole is not the scene's size times the scale.
    pub pixel_size: (u32, u32),
    /// Pixels per point.
    pub scale: f32,
    /// Presents the window's kept image again when the frame has no damage. Without it, a frame
    /// with no damage presents nothing.
    pub show_again: bool,
    /// What backdrop blurs see under what was drawn before them, when the host shares no backdrop.
    pub background: Option<Color>,
    /// The sequence number [`FrameMailbox::post_frame`](crate::FrameMailbox::post_frame) gave the
    /// frame; it sets it.
    pub sequence: u64,
    /// Immutable, and shared with the renderer's record of the window's last frame.
    pub scene: Arc<Scene>,
}

impl WindowFrame {
    pub fn new(window: WindowId, pixel_size: (u32, u32), scale: f32, scene: Arc<Scene>) -> Self {
        Self {
            window,
            pixel_size,
            scale,
            show_again: false,
            background: None,
            sequence: 0,
            scene,
        }
    }
}

/// What became of a frame the UI thread built, as the render thread reports it. A frame that could
/// not be drawn or shown (its surface was lost or out of date, or the device was lost) has no
/// outcome: the next frame that is drawn answers for it, as for a frame the mailbox replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameOutcome {
    /// Submitted for presentation.
    Presented,
    /// Nothing changed, and nothing was to be shown again.
    NoDamage,
    /// The window was hidden or minimized.
    Hidden,
}

/// Whether the frame counts as presented: only [`FrameOutcome::Presented`] does.
pub fn was_presented(outcome: FrameOutcome) -> bool {
    outcome == FrameOutcome::Presented
}

/// The outcome of the frame of one window that carried `sequence`. It tells of every earlier frame
/// of that window that has no outcome of its own: the mailbox replaced it with this one, or it
/// could not be drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameResult {
    pub window: WindowId,
    pub sequence: u64,
    pub outcome: FrameOutcome,
}
