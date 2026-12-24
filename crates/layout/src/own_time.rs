//! What a test costs, in processor time of its own thread. By the clock a test
//! that says how much work something may be fails on a machine that is busy with
//! other programs.

use std::time::{Duration, Instant};

/// An [`Instant`] that stands still while other threads run.
pub(crate) struct OwnTime {
    clock: Instant,
    worked: Option<Duration>,
}

impl OwnTime {
    pub(crate) fn now() -> Self {
        OwnTime {
            clock: Instant::now(),
            worked: worked(),
        }
    }

    /// How long this thread has worked since; by the clock where the system
    /// does not say.
    pub(crate) fn elapsed(&self) -> Duration {
        match (self.worked, worked()) {
            (Some(then), Some(now)) => now.saturating_sub(then),
            _ => self.clock.elapsed(),
        }
    }
}

/// How long this thread has worked in all: on Linux the fields 14 and 15 of
/// `/proc/thread-self/stat`, the time in the program and in the system for it,
/// in hundredths of a second (proc(5)). The second field is a name in brackets
/// that may hold anything.
fn worked() -> Option<Duration> {
    let stat = std::fs::read_to_string("/proc/thread-self/stat").ok()?;
    let (_, from_third) = stat.rsplit_once(')')?;
    let mut fields = from_third.split_whitespace().skip(11);
    let mut hundredths = || fields.next()?.parse::<u64>().ok();
    Some(Duration::from_millis(10 * (hundredths()? + hundredths()?)))
}

#[test]
fn waiting_is_no_work() {
    let time = OwnTime::now();
    if time.worked.is_none() {
        return;
    }
    std::thread::sleep(Duration::from_millis(400));
    assert!(time.elapsed() < Duration::from_millis(200));
    /* And reading the time is some. */
    let some = Duration::from_millis(200);
    assert!((0..10_000_000).any(|_| time.elapsed() >= some));
}
