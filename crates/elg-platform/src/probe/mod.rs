//! Standalone operating-system queries that do not belong to a window or a desktop service:
//! the system accent colour, system font files, and process CPU/memory usage.

mod accent;
mod fonts;
mod usage;

pub use accent::{AccentAnswer, request_system_accent_color};
pub use fonts::{
    emoji_font_candidates, fallback_font_candidates, system_font_candidates, system_font_file,
    warn_no_system_font,
};
pub use usage::{ProcessUsage, process_usage};
