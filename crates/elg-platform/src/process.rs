//! Child processes: what a program that starts a build needs to end it, with what the build started.

/// Whether this system has a POSIX shell and process groups, which the tests of what runs a build need.
pub const POSIX: bool = cfg!(unix);

/// A command that runs `command` in the shell of the system. Where processes have groups it leads
/// one of its own, so that [`ProcessTree`] can end it with what it started.
pub fn shell_command(command: &str) -> std::process::Command {
    #[cfg(unix)]
    {
        let mut shell = std::process::Command::new("sh");

        shell.arg("-c").arg(command);
        std::os::unix::process::CommandExt::process_group(&mut shell, 0);

        shell
    }

    #[cfg(not(unix))]
    {
        let mut shell = std::process::Command::new("cmd");

        shell.arg("/C").arg(command);

        shell
    }
}

/// A process that was started and what it started, which can be ended together. A build tool starts
/// other processes, and ending only the first would leave them running.
///
/// On Unix that is the process group that [`shell_command`] makes the shell the leader of. On Windows it
/// is a job object that the process is put in just after it starts: a process that it started before
/// that is not in it. Dropping this does not end anything.
pub struct ProcessTree {
    #[cfg(unix)]
    group: u32,
    #[cfg(windows)]
    job: windows::Job,
}

impl ProcessTree {
    /// The tree of `child`, which was started by [`shell_command`].
    pub fn of(child: &std::process::Child) -> Self {
        #[cfg(unix)]
        {
            Self { group: child.id() }
        }

        #[cfg(windows)]
        {
            Self {
                job: windows::Job::holding(child),
            }
        }

        #[cfg(not(any(unix, windows)))]
        {
            let _ = child;

            Self {}
        }
    }

    /// Ends the process and all that is in its tree. A tree that is gone is not an error.
    pub fn kill(&self) {
        #[cfg(unix)]
        {
            let Ok(group) = i32::try_from(self.group) else {
                return;
            };

            // SAFETY: `killpg` only sends a signal; a group that is gone is an error that is ignored.
            unsafe {
                let _ = killpg(group, SIGKILL);
            }
        }

        #[cfg(windows)]
        self.job.terminate();
    }
}

#[cfg(unix)]
const SIGKILL: i32 = 9;

#[cfg(unix)]
unsafe extern "C" {
    fn killpg(group: i32, signal: i32) -> i32;
}

/// The job objects of Windows, as far as ending a tree of processes needs them.
#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;

    type Handle = *mut c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> Handle;
        fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        fn TerminateJobObject(job: Handle, exit_code: u32) -> i32;
        fn CloseHandle(object: Handle) -> i32;
    }

    /// A job object with a process in it, or none where there could not be one.
    pub struct Job(Handle);

    impl Job {
        pub fn holding(child: &std::process::Child) -> Self {
            // SAFETY: no attributes and no name are given, which makes an unnamed job of the default
            // security; a null handle says that it could not be made.
            let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };

            if job.is_null() {
                return Self(job);
            }

            // SAFETY: both handles are open: the job was just made, and `child` has its own.
            let assigned = unsafe { AssignProcessToJobObject(job, child.as_raw_handle()) };

            if assigned == 0 {
                // The process is gone, or is in a job that does not let it be moved: there is nothing
                // to end with this, and `Child::kill` ends the shell.
                // SAFETY: the handle was made above and is closed once.
                unsafe { CloseHandle(job) };

                return Self(std::ptr::null_mut());
            }

            Self(job)
        }

        pub fn terminate(&self) {
            if !self.0.is_null() {
                // SAFETY: the handle is open until this is dropped; ending a job that is empty is not
                // an error that matters.
                unsafe { TerminateJobObject(self.0, 1) };
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: the handle is open, and is closed once. A process in the job that is still
                // running goes on: closing a handle does not end a job.
                unsafe { CloseHandle(self.0) };
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::ProcessTree;
    use std::os::unix::process::CommandExt;
    use std::process::Command;
    use std::time::{Duration, Instant};

    #[test]
    fn a_group_is_ended_with_the_processes_the_leader_started() {
        // The shell starts a sleep of its own and says which it is.
        let mut leader = Command::new("sh")
            .arg("-c")
            .arg("sleep 30 & echo $!; wait")
            .process_group(0)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("a shell");
        let mut line = String::new();

        std::io::BufRead::read_line(
            &mut std::io::BufReader::new(leader.stdout.take().expect("its output")),
            &mut line,
        )
        .expect("the pid");

        let sleeper: u32 = line.trim().parse().expect("a number");
        let alive = |pid: u32| {
            // `ps` says nothing of a process that is gone, and Z of one that is dead and not yet waited for.
            std::process::Command::new("ps")
                .args(["-o", "stat=", "-p", &pid.to_string()])
                .output()
                .map(|output| {
                    let state = String::from_utf8_lossy(&output.stdout);
                    let state = state.trim();

                    !state.is_empty() && !state.starts_with('Z')
                })
                .unwrap_or(false)
        };

        assert!(alive(sleeper));

        ProcessTree::of(&leader).kill();

        // Looked at before the leader is waited for: the shell waits for its sleep, so waiting for
        // the shell first would be waiting for the sleep to end by itself, which it does.
        let limit = Instant::now() + Duration::from_secs(5);

        while alive(sleeper) && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(!alive(sleeper), "the sleep outlived its group");

        let _ = leader.wait();
    }
}
