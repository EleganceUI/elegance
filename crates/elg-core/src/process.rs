//! What is one for the process, and is the same for everything in it that shares this crate.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::OnceLock;

/// A number that is the process's own, chosen at random when it is first asked for, and never 0.
///
/// A piece of code that has its own copy of this crate, and not the one of the process, gets another
/// number: that is what tells a module loaded into a process that it was built against the
/// framework the process runs, and not against a copy of it.
pub fn process_token() -> u64 {
    static TOKEN: OnceLock<u64> = OnceLock::new();

    *TOKEN.get_or_init(|| RandomState::new().hash_one(std::process::id()).max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_token_is_the_same_each_time_and_is_not_nothing() {
        assert_ne!(process_token(), 0);
        assert_eq!(process_token(), process_token());
    }
}
