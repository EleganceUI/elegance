//! The web as a platform: a page is the window system, a canvas is a window, and the browser calls
//! the program when something happens, so the loop is run by it a turn at a time.
//!
//! What can be said without a browser is here on every target, and is tested on all of them: how the
//! keys, buttons and the wheel of the DOM are told ([`translate`]), how events are kept for the next
//! turn ([`queue`]), when the next turn is to be run ([`plan`]), and what the file picker is asked for
//! ([`pick`]). What talks to the browser lives under `browser` (`#[cfg(target_arch = "wasm32")]`).

pub mod aria;
pub mod pick;
pub mod plan;
pub mod queue;
pub mod translate;

#[cfg(target_arch = "wasm32")]
mod browser;

#[cfg(target_arch = "wasm32")]
pub use browser::{
    Scheduler, WebDesktop, WebHistory, WebPlatform, WebStorage, default_mount,
    explain_missing_webgpu, init, keep, mark, mark_state, query_param, read_kept, show_failure,
};

/// Whether the browser says that its system is one of Apple's, by `navigator.platform` (`MacIntel`, `iPhone`,
/// `iPad`, ...: an iPad that asks for the pages of a desktop says it is a Mac, which its keyboard is like).
pub fn is_apple_platform(platform: &str) -> bool {
    ["Mac", "iPhone", "iPad", "iPod"]
        .iter()
        .any(|name| platform.starts_with(name))
}

/// Whether the page runs in a browser on one of Apple's systems, asked of the browser once; never outside a page.
pub(crate) fn on_apple_system() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        static APPLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

        *APPLE.get_or_init(|| {
            web_sys::window()
                .and_then(|window| window.navigator().platform().ok())
                .is_some_and(|platform| is_apple_platform(&platform))
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::is_apple_platform;

    #[test]
    fn the_platforms_of_apple_systems_are_told_from_the_others() {
        for apple in ["MacIntel", "MacPPC", "iPhone", "iPad", "iPhone Simulator"] {
            assert!(is_apple_platform(apple), "{apple}");
        }

        for other in ["Win32", "Linux x86_64", "Linux armv8l", "", "X11"] {
            assert!(!is_apple_platform(other), "{other}");
        }
    }
}
