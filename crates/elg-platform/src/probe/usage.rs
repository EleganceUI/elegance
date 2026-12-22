//! What the process uses of the machine: the processor time it has had and the memory it holds.
//! Where the system tells it, which is Linux, macOS and Windows; elsewhere (the web) there is no answer.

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

    #[cfg(target_os = "macos")]
    {
        macos::usage()
    }

    #[cfg(windows)]
    {
        windows::usage()
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        None
    }
}

/// The times of the process and its working set, from `kernel32`, which every program on Windows is linked with.
#[cfg(windows)]
mod windows {
    use super::ProcessUsage;
    use std::ffi::c_void;

    /// `FILETIME`: hundreds of nanoseconds, in two halves.
    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    impl FileTime {
        fn seconds(&self) -> f64 {
            ((u64::from(self.high) << 32) | u64::from(self.low)) as f64 / 10_000_000.0
        }
    }

    /// `PROCESS_MEMORY_COUNTERS`.
    #[repr(C)]
    #[derive(Default)]
    struct MemoryCounters {
        size: u32,
        page_faults: u32,
        peak_working_set: usize,
        working_set: usize,
        quota_peak_paged_pool: usize,
        quota_paged_pool: usize,
        quota_peak_non_paged_pool: usize,
        quota_non_paged_pool: usize,
        pagefile: usize,
        peak_pagefile: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetProcessTimes(
            process: *mut c_void,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
        fn K32GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut MemoryCounters,
            size: u32,
        ) -> i32;
    }

    pub(super) fn usage() -> Option<ProcessUsage> {
        let (mut creation, mut exit, mut kernel, mut user) = Default::default();
        let mut counters = MemoryCounters {
            size: size_of::<MemoryCounters>() as u32,
            ..MemoryCounters::default()
        };

        // SAFETY: the handle is the pseudo-handle of this process, which needs no closing, and the structures are the
        // system's, which the calls fill; the size of the counters is given in them and as the last argument.
        let read = unsafe {
            let process = GetCurrentProcess();

            GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) != 0
                && K32GetProcessMemoryInfo(process, &mut counters, counters.size) != 0
        };

        read.then(|| ProcessUsage {
            cpu_seconds: kernel.seconds() + user.seconds(),
            resident_bytes: counters.working_set as u64,
        })
    }
}

/// The time from `getrusage` and the resident memory from the kernel's basic information of the task, both of the
/// system's C library, which every program on macOS is linked with.
#[cfg(target_os = "macos")]
mod macos {
    use super::ProcessUsage;

    /// `struct timeval`.
    #[repr(C)]
    #[derive(Default)]
    struct TimeVal {
        seconds: i64,
        microseconds: i32,
    }

    /// `struct rusage`: the two times, and fourteen counters that are not read.
    #[repr(C)]
    #[derive(Default)]
    struct ResourceUsage {
        user: TimeVal,
        system: TimeVal,
        counters: [i64; 14],
    }

    /// `struct mach_task_basic_info`.
    #[repr(C)]
    #[derive(Default)]
    struct TaskBasicInfo {
        virtual_size: u64,
        resident_size: u64,
        resident_size_max: u64,
        user_time: [i32; 2],
        system_time: [i32; 2],
        policy: i32,
        suspend_count: i32,
    }

    const RUSAGE_SELF: i32 = 0;
    const MACH_TASK_BASIC_INFO: u32 = 20;
    /// The size of `TaskBasicInfo` in 32-bit words, which `task_info` is given and fills up to.
    const BASIC_INFO_WORDS: u32 = (size_of::<TaskBasicInfo>() / size_of::<i32>()) as u32;

    unsafe extern "C" {
        fn getrusage(who: i32, usage: *mut ResourceUsage) -> i32;
        /// The port of this task, which `mach_task_self()` reads.
        static mach_task_self_: u32;
        fn task_info(task: u32, flavor: u32, info: *mut TaskBasicInfo, count: *mut u32) -> i32;
    }

    pub(super) fn usage() -> Option<ProcessUsage> {
        let mut times = ResourceUsage::default();

        // SAFETY: the structure is the system's `rusage`, which the call fills.
        if unsafe { getrusage(RUSAGE_SELF, &mut times) } != 0 {
            return None;
        }

        let mut info = TaskBasicInfo::default();
        let mut count = BASIC_INFO_WORDS;

        // SAFETY: the port is this task's, and the structure is `mach_task_basic_info`, of `count` words.
        let read =
            unsafe { task_info(mach_task_self_, MACH_TASK_BASIC_INFO, &mut info, &mut count) };

        if read != 0 {
            return None;
        }

        let seconds =
            |time: &TimeVal| time.seconds as f64 + f64::from(time.microseconds) / 1_000_000.0;

        Some(ProcessUsage {
            cpu_seconds: seconds(&times.user) + seconds(&times.system),
            resident_bytes: info.resident_size,
        })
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

    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    #[test]
    fn a_running_process_has_used_some_time_and_holds_some_memory() {
        // Some work, so that the time is more than none however coarse the clock of the system is.
        let mut sum = 0_u64;

        for index in 0..20_000_000_u64 {
            sum = sum.wrapping_add(std::hint::black_box(index));
        }

        std::hint::black_box(sum);

        let usage = process_usage().expect("the system says");

        assert!(usage.resident_bytes > 100_000);
        assert!(usage.cpu_seconds > 0.0, "{usage:?}");
    }
}
