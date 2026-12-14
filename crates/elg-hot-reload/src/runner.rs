//! Building the app: a command that the app gives, run in a shell, with what it says kept for the
//! panel that shows it. A build ends with the program that started it: the process group that the
//! shell leads is ended, with the tools the build started.

use elg_platform::process::ProcessTree;
use std::io::{BufRead, BufReader};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// How a build ended, and what it said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildResult {
    pub success: bool,
    /// The lines of the output and of the errors, in the order they came.
    pub output: Vec<String>,
}

/// A build that is running, or that ended and was not asked yet how.
pub struct Build {
    child: Child,
    /// The process and what it started, which end together.
    tree: ProcessTree,
    output: Arc<Mutex<Vec<String>>>,
    reader: Option<JoinHandle<()>>,
    ended: bool,
}

impl Build {
    /// Starts `command` in a shell, in `folder` if there is one. None when the shell cannot be
    /// started.
    pub fn start(command: &str, folder: Option<&std::path::Path>) -> Option<Self> {
        let (reader, writer) = std::io::pipe().ok()?;
        let mut shell = elg_platform::process::shell_command(command);

        shell
            .stdin(Stdio::null())
            .stdout(writer.try_clone().ok()?)
            .stderr(writer);

        if let Some(folder) = folder {
            shell.current_dir(folder);
        }

        let child = shell.spawn().ok()?;
        let tree = ProcessTree::of(&child);

        // The writers are in the command, which is dropped with it: the reader ends when the build
        // and what it started have closed theirs.
        drop(shell);

        let output = Arc::new(Mutex::new(Vec::new()));
        let lines = output.clone();
        let reader = std::thread::Builder::new()
            .name("elg-hot-reload-build".into())
            .spawn(move || {
                for line in BufReader::new(reader).lines().map_while(Result::ok) {
                    lines.lock().unwrap_or_else(|e| e.into_inner()).push(line);
                }
            })
            .ok();

        Some(Self {
            child,
            tree,
            output,
            reader,
            ended: false,
        })
    }

    /// What the build has said so far.
    pub fn output(&self) -> Vec<String> {
        self.output
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// How it ended, once it has, and then only once: all that it said is in the result.
    pub fn finished(&mut self) -> Option<BuildResult> {
        if self.ended {
            return None;
        }

        let status = self.child.try_wait().ok()??;

        self.ended = true;

        // All the output is read before it is told.
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }

        Some(BuildResult {
            success: status.success(),
            output: self.output(),
        })
    }

    /// Ends the build and what it started.
    pub fn stop(&mut self) {
        if !self.ended {
            self.tree.kill();
            let _ = self.child.kill();
            let _ = self.child.wait();

            self.ended = true;
        }

        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

impl Drop for Build {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn finish(mut build: Build) -> BuildResult {
        let limit = Instant::now() + Duration::from_secs(10);

        loop {
            if let Some(result) = build.finished() {
                return result;
            }

            assert!(Instant::now() < limit, "the build did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_build_that_succeeds_says_so_with_its_output() {
        if !elg_platform::process::POSIX {
            return;
        }

        let build = Build::start("echo compiling; echo done", None).expect("a shell");

        assert_eq!(
            finish(build),
            BuildResult {
                success: true,
                output: vec!["compiling".to_owned(), "done".to_owned()]
            }
        );
    }

    #[test]
    fn a_build_that_fails_says_so_and_its_errors_are_with_the_rest_of_its_output() {
        if !elg_platform::process::POSIX {
            return;
        }

        let build = Build::start("echo one; echo oops >&2; exit 3", None).expect("a shell");
        let result = finish(build);

        assert!(!result.success);
        assert_eq!(result.output, ["one", "oops"]);
    }

    #[test]
    fn all_the_output_of_a_build_that_says_much_just_before_it_ends_is_kept() {
        if !elg_platform::process::POSIX {
            return;
        }

        let build = Build::start("seq 1 20000; exit 1", None).expect("a shell");
        let result = finish(build);

        assert!(!result.success);
        assert_eq!(result.output.len(), 20000);
        assert_eq!(result.output.last().map(String::as_str), Some("20000"));
    }

    #[test]
    fn a_build_that_is_dropped_ends_with_what_it_started() {
        if !elg_platform::process::POSIX {
            return;
        }

        let build = Build::start("sleep 60 & echo $!; wait", None).expect("a shell");
        let limit = Instant::now() + Duration::from_secs(10);

        while build.output().is_empty() && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(5));
        }

        let sleeper: u32 = build.output()[0].parse().expect("a pid");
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

        let started = Instant::now();

        drop(build);

        // The reader is let go of at once: nothing that the build started holds its pipe.
        assert!(started.elapsed() < Duration::from_secs(10));

        let limit = Instant::now() + Duration::from_secs(5);

        while alive(sleeper) && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(!alive(sleeper), "the sleep outlived the build");
    }

    #[test]
    fn a_build_runs_in_the_folder_it_is_given() {
        if !elg_platform::process::POSIX {
            return;
        }

        let folder = std::env::temp_dir();
        let build = Build::start("pwd", Some(&folder)).expect("a shell");
        let result = finish(build);
        let said = std::fs::canonicalize(&result.output[0]).unwrap();

        assert_eq!(said, std::fs::canonicalize(&folder).unwrap());
    }
}
