//! What the process uses of the machine: the processor time it has had and the memory it holds.
//! Where the system tells it, which is Linux for now; elsewhere there is no answer.

/// What the process has used so far.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProcessUsage {
    /// The processor time of all its threads, user and system, in seconds since it began.
    pub cpu_seconds: f64,
    /// The memory it holds in RAM, in bytes.
    pub resident_bytes: u64,
}

/// What the process has used, or none where the system does not say.
pub fn process_usage() -> Option<ProcessUsage> {
    #[cfg(target_os = "linux")]
    {
        let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
        let status = std::fs::read_to_string("/proc/self/status").ok()?;

        Some(ProcessUsage {
            cpu_seconds: cpu_seconds_of(&stat)?,
            resident_bytes: resident_bytes_of(&status)?,
        })
    }

    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// The processor time in `/proc/self/stat`: its 14th and 15th fields, in ticks of 1/100 s (the
/// `USER_HZ` of every Linux), which come after the name of the program in brackets.
#[cfg(any(target_os = "linux", test))]
fn cpu_seconds_of(stat: &str) -> Option<f64> {
    let after_name = stat.get(stat.rfind(')')? + 1..)?;
    let fields: Vec<&str> = after_name.split_whitespace().collect();
    // The state is the first field after the name, and is the 3rd of the file: utime is the 14th.
    let user: f64 = fields.get(11)?.parse().ok()?;
    let system: f64 = fields.get(12)?.parse().ok()?;

    Some((user + system) / 100.0)
}

/// The resident memory in `/proc/self/status`: the line `VmRSS:` in kibibytes.
#[cfg(any(target_os = "linux", test))]
fn resident_bytes_of(status: &str) -> Option<u64> {
    let line = status.lines().find(|line| line.starts_with("VmRSS:"))?;
    let kibibytes: u64 = line.split_whitespace().nth(1)?.parse().ok()?;

    Some(kibibytes * 1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_and_the_memory_are_read_from_the_files_of_the_system() {
        // A name with spaces and a bracket in it does not shift the fields.
        let stat = "123 (my (odd) app) S 1 123 123 0 -1 4194560 100 0 0 0 250 50 0 0 20 0 4 0";

        assert_eq!(cpu_seconds_of(stat), Some(3.0));
        assert_eq!(
            resident_bytes_of("Name:\tapp\nVmRSS:\t   2048 kB\nThreads:\t4\n"),
            Some(2 * 1024 * 1024)
        );
        assert_eq!(resident_bytes_of("Name:\tapp\n"), None);
        assert_eq!(cpu_seconds_of("garbage"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_running_process_has_used_some_time_and_holds_some_memory() {
        let usage = process_usage().expect("Linux says");

        assert!(usage.resident_bytes > 100_000);
        assert!(usage.cpu_seconds >= 0.0);
    }
}
