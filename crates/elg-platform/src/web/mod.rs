//! The web as a platform: a page is the window system, a canvas is a window, and the browser calls
//! the program when something happens, so the loop is run by it a turn at a time.
//!
//! What can be said without a browser is here on every target, and is tested on all of them: how the
//! keys, buttons and the wheel of the DOM are told ([`translate`]), how events are kept for the next
//! turn ([`queue`]), and when the next turn is to be run ([`plan`]).

pub mod aria;
pub mod plan;
pub mod queue;
pub mod translate;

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

// What talks to the browser, which only a page has.
#[cfg(target_arch = "wasm32")]
mod accessibility;
#[cfg(target_arch = "wasm32")]
mod clipboard;
#[cfg(target_arch = "wasm32")]
mod dom;
#[cfg(target_arch = "wasm32")]
mod drops;
#[cfg(target_arch = "wasm32")]
mod init;
#[cfg(target_arch = "wasm32")]
mod listen;
#[cfg(target_arch = "wasm32")]
mod platform;
#[cfg(target_arch = "wasm32")]
mod schedule;
#[cfg(target_arch = "wasm32")]
mod shared;
#[cfg(target_arch = "wasm32")]
mod storage;
#[cfg(target_arch = "wasm32")]
mod text_field;
#[cfg(target_arch = "wasm32")]
mod window;

#[cfg(target_arch = "wasm32")]
pub use init::{
    default_mount, explain_missing_webgpu, init, mark, mark_state, query_param, show_failure,
};
#[cfg(target_arch = "wasm32")]
pub use platform::WebPlatform;
#[cfg(target_arch = "wasm32")]
pub use schedule::Scheduler;
#[cfg(target_arch = "wasm32")]
pub use storage::{keep, read_kept};
