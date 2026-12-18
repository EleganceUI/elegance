//! The frames that exist at once, which `Config::max_frames` bounds.

use crate::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// How many frames hold a slot, and how many of them are quarantined.
#[derive(Default)]
pub(crate) struct Counts {
    pub active: AtomicUsize,
    pub quarantined: AtomicUsize,
}

/// One frame's slot, given back when it drops. A quarantined frame never drops its permit, so it
/// keeps its slot for the life of the process.
pub(crate) struct Permit(Arc<Counts>);

impl Permit {
    /// Takes a slot, or says `Busy` when all `limit` are in use.
    pub fn new(counts: &Arc<Counts>, limit: usize) -> Result<Self, Error> {
        let mut active = counts.active.load(Ordering::Acquire);

        loop {
            if active >= limit {
                return Err(Error::Busy);
            }

            let taken = counts.active.compare_exchange_weak(
                active,
                active + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            );

            match taken {
                Ok(_) => return Ok(Self(counts.clone())),
                Err(now) => active = now,
            }
        }
    }

    /// Keeps the slot for good, and counts it as quarantined.
    pub fn quarantine(self) {
        self.0.quarantined.fetch_add(1, Ordering::AcqRel);
        std::mem::forget(self);
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_is_held_until_its_permit_drops() {
        let counts = Arc::new(Counts::default());
        let one = Permit::new(&counts, 2).unwrap();
        let two = Permit::new(&counts, 2).unwrap();

        assert!(matches!(Permit::new(&counts, 2), Err(Error::Busy)));

        drop(one);

        assert!(Permit::new(&counts, 2).is_ok());

        drop(two);

        assert_eq!(counts.active.load(Ordering::Acquire), 0);
    }

    #[test]
    fn a_quarantined_slot_is_never_given_back() {
        let counts = Arc::new(Counts::default());
        let permit = Permit::new(&counts, 1).unwrap();

        permit.quarantine();

        assert_eq!(counts.active.load(Ordering::Acquire), 1);
        assert_eq!(counts.quarantined.load(Ordering::Acquire), 1);
        assert!(matches!(Permit::new(&counts, 1), Err(Error::Busy)));
    }

    #[test]
    fn threads_that_take_slots_never_exceed_the_budget() {
        let counts = Arc::new(Counts::default());
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let counts = counts.clone();

                std::thread::spawn(move || {
                    for _ in 0..1000 {
                        if let Ok(permit) = Permit::new(&counts, 3) {
                            assert!(counts.active.load(Ordering::Acquire) <= 3);
                            std::thread::yield_now();
                            drop(permit);
                        }
                    }
                })
            })
            .collect();

        for thread in threads {
            thread.join().unwrap();
        }

        assert_eq!(counts.active.load(Ordering::Acquire), 0);
    }
}
