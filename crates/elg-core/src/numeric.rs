//! Numbers of any type, and saturating float to integer conversion.

/// Integer types that [`clamped_cast`] can produce.
pub trait ClampedInt: Copy + PartialOrd {
    /// The smallest value of the type.
    const MIN_VALUE: Self;
    /// The largest value of the type.
    const MAX_VALUE: Self;
    /// Widens to `f64`, losing nothing that matters for comparing against a float.
    fn to_f64(self) -> f64;
    /// Truncates toward zero, saturating to `MIN_VALUE..=MAX_VALUE`.
    fn from_f64(value: f64) -> Self;
}

macro_rules! clamped_int {
    ($($t:ty),*) => {$(
        impl ClampedInt for $t {
            const MIN_VALUE: Self = <$t>::MIN;
            const MAX_VALUE: Self = <$t>::MAX;
            fn to_f64(self) -> f64 { self as f64 }
            fn from_f64(value: f64) -> Self { value as $t }
        }
    )*};
}
clamped_int!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);

/// Converts `value` to an integer in `lo..=hi`, truncating toward zero.
///
/// NaN counts as 0 before the bounds apply, and infinities land on the bounds.
pub fn clamped_cast<I: ClampedInt>(value: f64, lo: I, hi: I) -> I {
    let n = I::from_f64(if value.is_nan() { 0.0 } else { value });
    if n <= lo {
        lo
    } else if n >= hi {
        hi
    } else {
        n
    }
}

/// Like [`clamped_cast`] with the full range of `I` as the bounds.
pub fn clamped_cast_full<I: ClampedInt>(value: f64) -> I {
    clamped_cast(value, I::MIN_VALUE, I::MAX_VALUE)
}

/// A number of any type: a length in points, where a plain `12` or `12.0` reads naturally, as in
/// `VStack(spacing: 12)`, or what a control such as a `Slider` edits.
pub trait Number: Copy {
    /// Whether it only holds whole numbers.
    const IS_WHOLE: bool;

    fn to_f32(self) -> f32;
    fn to_f64(self) -> f64;

    /// The number of this type that is the nearest to `number`.
    fn from_f64(number: f64) -> Self;
}

macro_rules! numbers {
    ($is_whole:literal, $nearest:expr, $($t:ty),*) => {$(
        impl Number for $t {
            const IS_WHOLE: bool = $is_whole;

            fn to_f32(self) -> f32 {
                self as f32
            }

            fn to_f64(self) -> f64 {
                self as f64
            }

            // Of what is beyond the ends of the type, `as` makes the ends of whole numbers, and infinity of the others.
            fn from_f64(number: f64) -> Self {
                let nearest: fn(f64) -> f64 = $nearest;

                (nearest(number) as $t).clamp(<$t>::MIN, <$t>::MAX)
            }
        }
    )*};
}

numbers!(
    true,
    f64::round,
    i8,
    i16,
    i32,
    i64,
    isize,
    u8,
    u16,
    u32,
    u64,
    usize
);
numbers!(false, |number| number, f32, f64);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nan_counts_as_zero_before_the_bounds() {
        assert_eq!(clamped_cast(f64::NAN, 1, 4), 1);
        assert_eq!(clamped_cast(f64::NAN, -3, 4), 0);
        assert_eq!(clamped_cast_full::<i32>(f64::NAN), 0);
    }

    #[test]
    fn infinities_and_out_of_range_values_saturate() {
        assert_eq!(clamped_cast_full::<i32>(f64::INFINITY), i32::MAX);
        assert_eq!(clamped_cast_full::<i32>(f64::NEG_INFINITY), i32::MIN);
        assert_eq!(clamped_cast_full::<u8>(-5.0), 0);
        assert_eq!(clamped_cast_full::<u8>(1e9), 255);
        assert_eq!(clamped_cast(9.0, 1, 4), 4);
    }

    #[test]
    fn values_truncate_toward_zero() {
        assert_eq!(clamped_cast_full::<i32>(2.9), 2);
        assert_eq!(clamped_cast_full::<i32>(-2.9), -2);
    }

    #[test]
    fn large_64_bit_bounds_do_not_lose_precision() {
        let pow53 = 1_i64 << 53;
        assert_eq!(clamped_cast(pow53 as f64, 0_i64, pow53 + 1), pow53);
        assert_eq!(
            clamped_cast((pow53 + 4) as f64, pow53 + 3, i64::MAX),
            pow53 + 4
        );
        assert_eq!(clamped_cast_full::<i64>(f64::INFINITY), i64::MAX);
        assert_eq!(clamped_cast_full::<u64>(f64::INFINITY), u64::MAX);
        assert_eq!(clamped_cast_full::<i64>(f64::NEG_INFINITY), i64::MIN);
    }
}
