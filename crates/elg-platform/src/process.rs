//! Child processes: what a program that starts a build needs to end it, with what the build started.

/// Ends the process `pid` and all that it started, if it was started as the leader of a group of its
/// own (`CommandExt::process_group(0)`). A build tool starts other processes, and ending only the
/// first would leave them running. Where processes have no groups only `pid` itself is meant, which
/// the caller ends with `Child::kill`: this does nothing there.
pub fn kill_process_group(pid: u32) {
    #[cfg(unix)]
    {
        let Ok(group) = i32::try_from(pid) else {
            return;
        };

        // SAFETY: `killpg` only sends a signal; a group that is gone is an error that is ignored.
        unsafe {
            let _ = killpg(group, SIGKILL);
        }
    }

    #[cfg(not(unix))]
    let _ = pid;
}

#[cfg(unix)]
const SIGKILL: i32 = 9;

#[cfg(unix)]
unsafe extern "C" {
    fn killpg(group: i32, signal: i32) -> i32;
}

#[cfg(all(test, unix))]
mod tests {
    use super::kill_process_group;
    use std::os::unix::process::CommandExt;
    use std::process::Command;
    use std::time::{Duration, Instant};

    #[test]
    fn a_group_is_ended_with_the_processes_the_leader_started() {
        // The shell starts a sleep of its own and says which it is.
        let mut leader = Command::new("sh")
            .arg("-c")
            .arg("sleep 60 & echo $!; wait")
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
            std::fs::read_to_string(format!("/proc/{pid}/stat"))
                .is_ok_and(|stat| !stat.contains(") Z"))
        };

        assert!(alive(sleeper));

        kill_process_group(leader.id());
        let _ = leader.wait();

        let limit = Instant::now() + Duration::from_secs(5);

        while alive(sleeper) && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(!alive(sleeper), "the sleep outlived its group");
    }
}
