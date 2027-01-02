//! What is left behind when this program crashes.

/// Keeps the memory of this process, and the audio in it, out of the reports
/// of its crashes, and of those of the processes it starts.
///
/// Most Linux systems save it on the disk. Ubuntu does in `/var/crash`, for the
/// programs in `/usr` and the like, and sends it if its servers ask for it;
/// others, in `/var/lib/systemd/coredump`. Of all the limits, this is the only
/// one with which the kernel does not hand it over: 0 is for the dumps that go
/// straight to a file.
#[cfg(target_os = "linux")]
pub fn keep_memory_out_of_reports() {
    use rustix::process::{Resource, Rlimit, setrlimit};
    let limit = Rlimit {
        current: Some(1),
        maximum: Some(1),
    };
    // It only fails where the limit cannot be raised from 0.
    let _ = setrlimit(Resource::Core, limit);
}

/// The reports of macOS have no memory in them, and those of Windows only the
/// stack.
#[cfg(not(target_os = "linux"))]
pub fn keep_memory_out_of_reports() {}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use rustix::process::{Resource, getrlimit};

    #[test]
    fn test_no_report_gets_the_memory() {
        super::keep_memory_out_of_reports();
        let limit = getrlimit(Resource::Core);
        assert!(limit.current.is_some_and(|bytes| bytes <= 1), "{limit:?}");
        assert_eq!(limit.current, limit.maximum);
    }
}
