//! Whether this is the process's main thread, which is the only one that the window system lets make the loop of
//! its windows.
//!
//! winit panics when the loop is made on another thread, so the platform asks before it asks winit, and a program
//! that runs an app on a thread of its own is told what it did wrong, as an error, and nothing panics.

/// Whether the thread that asks is the main thread of the process. Where the system has no way to say, it is taken
/// to be, and winit decides.
pub(super) fn is_main_thread() -> bool {
    imp::is_main_thread()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No window is made here, so nothing else in a run of the tests on a system without a display asks the
    /// question: this is what shows, on each system, that a thread that the program started is told apart.
    #[test]
    fn a_thread_that_the_program_started_is_not_the_main_one() {
        let here = std::thread::spawn(is_main_thread).join().unwrap();

        assert!(!here);
    }
}

#[cfg(target_os = "linux")]
mod imp {
    /// `/proc/thread-self` is a link to `<process id>/task/<thread id>`, and the main thread of a process has the
    /// id of the process.
    pub(super) fn is_main_thread() -> bool {
        let Ok(link) = std::fs::read_link("/proc/thread-self") else {
            return true;
        };

        is_main(&link.to_string_lossy()).unwrap_or(true)
    }

    /// Whether the thread of `link` is the main one: its id is the first part and the last.
    pub(super) fn is_main(link: &str) -> Option<bool> {
        let process = link.split('/').next()?;
        let thread = link.rsplit('/').next()?;

        (!process.is_empty() && !thread.is_empty()).then_some(process == thread)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_main_thread_has_the_id_of_its_process() {
            assert_eq!(is_main("1234/task/1234"), Some(true));
            assert_eq!(is_main("1234/task/1240"), Some(false));
            assert_eq!(is_main(""), None);
            assert_eq!(is_main("1234"), Some(true));
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    unsafe extern "C" {
        /// 1 on the main thread, 0 on another.
        fn pthread_main_np() -> i32;
    }

    pub(super) fn is_main_thread() -> bool {
        // SAFETY: a function of the system library that takes nothing and has no effect.
        unsafe { pthread_main_np() == 1 }
    }
}

#[cfg(windows)]
mod imp {
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows::Win32::System::Threading::GetCurrentThreadId;

    /// The id of the thread that the process began on.
    static MAIN_THREAD: AtomicU32 = AtomicU32::new(0);

    // The C runtime calls the functions of this section before the entry point of the program, on its first
    // thread, which is how that thread is known (winit does the same).
    #[used]
    #[unsafe(link_section = ".CRT$XCU")]
    static BEGIN: unsafe extern "C" fn() = {
        unsafe extern "C" fn begin() {
            // SAFETY: a function of the system that takes nothing and has no effect.
            MAIN_THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
        }

        begin
    };

    pub(super) fn is_main_thread() -> bool {
        let main = MAIN_THREAD.load(Ordering::Relaxed);

        // SAFETY: as above.
        main == 0 || main == unsafe { GetCurrentThreadId() }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Without it every thread is taken for the main one, and the check that a program is told what it did
        /// wrong never says it.
        #[test]
        fn the_thread_the_program_began_on_was_known_before_main_ran() {
            assert_ne!(MAIN_THREAD.load(Ordering::Relaxed), 0);
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod imp {
    pub(super) fn is_main_thread() -> bool {
        true
    }
}
