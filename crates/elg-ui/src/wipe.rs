//! Overwriting text that must not stay in memory: what a secure text field holds.

use std::sync::atomic::{Ordering, compiler_fence};

/// Overwrites the memory of `text` with zeros, with writes that the compiler does not remove, and
/// releases it.
pub(crate) fn wipe(text: String) {
    wipe_bytes(text.into_bytes());
}

/// The same for a string that stays, which is left empty.
pub(crate) fn wipe_in_place(text: &mut String) {
    wipe(std::mem::take(text));
}

/// The same for bytes.
pub(crate) fn wipe_bytes(mut bytes: Vec<u8>) {
    zero(&mut bytes);

    std::hint::black_box(&bytes);
}

/// Sets every byte to zero, with writes that the compiler is not to remove.
pub(crate) fn zero(bytes: &mut [u8]) {
    for byte in bytes.iter_mut() {
        // SAFETY: `byte` is a valid reference, so it is valid to write through.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }

    compiler_fence(Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_byte_is_zeroed() {
        let mut bytes = *b"hunter2 and more";

        zero(&mut bytes);

        assert!(bytes.iter().all(|byte| *byte == 0));
    }

    #[test]
    fn a_string_that_stays_is_left_empty_and_a_released_one_is_not_a_problem() {
        let mut text = String::from("secret");

        wipe_in_place(&mut text);

        assert!(text.is_empty());

        wipe(String::from("more"));
        wipe(String::new());
    }
}
