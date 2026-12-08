//! Saturating float to integer conversion.

/// Integer types that [`clamped_cast`] can produce.
pub trait ClampedInt: Copy + PartialOrd {
    /// The smallest value of the type.
    const MIN_VALUE: Self;
    /// The largest value of the type.
    const MAX_VALUE: Self;
    /// Widens to `f64`, losing nothing that matters for comparing against a float.
    fn to_f64(self) -> f64;
    /// Truncates toward zero. The caller has already clamped `value` into range.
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

/// `std::max(a, b)` from C++: `b` when `a < b`, else `a`. A NaN `a` comes back as NaN and a NaN
/// `b` is ignored, unlike `f32::max`, which ignores either.
pub fn cpp_max<T: PartialOrd>(a: T, b: T) -> T {
    if a < b { b } else { a }
}

/// `std::min(a, b)` from C++: `b` when `b < a`, else `a`. A NaN `a` comes back as NaN and a NaN
/// `b` is ignored, unlike `f32::min`.
pub fn cpp_min<T: PartialOrd>(a: T, b: T) -> T {
    if b < a { b } else { a }
}

/// `std::clamp(v, lo, hi)` from C++: `lo` when `v < lo`, else `hi` when `hi < v`, else `v`. Never
/// panics, and a NaN `v` comes back as NaN, unlike `f32::clamp`.
pub fn cpp_clamp<T: PartialOrd>(v: T, lo: T, hi: T) -> T {
    if v < lo {
        lo
    } else if hi < v {
        hi
    } else {
        v
    }
}

/// Converts `value` to an integer in `lo..=hi`, truncating toward zero.
///
/// NaN counts as 0 before the bounds apply, and infinities land on the bounds.
pub fn clamped_cast<I: ClampedInt>(value: f64, lo: I, hi: I) -> I {
    let value = if value.is_nan() { 0.0 } else { value };
    if value <= lo.to_f64() {
        lo
    } else if value >= hi.to_f64() {
        hi
    } else {
        I::from_f64(value)
    }
}

/// Like [`clamped_cast`] with the full range of `I` as the bounds.
pub fn clamped_cast_full<I: ClampedInt>(value: f64) -> I {
    clamped_cast(value, I::MIN_VALUE, I::MAX_VALUE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cpp_comparisons_keep_a_nan_first_argument_and_drop_a_nan_second() {
        let nan = f64::NAN;
        assert!(
            cpp_max(nan, 0.0).is_nan()
                && cpp_min(nan, 0.0).is_nan()
                && cpp_clamp(nan, 0.0, 1.0).is_nan()
        );
        assert_eq!(
            (
                cpp_max(0.0, nan),
                cpp_min(2.0, nan),
                cpp_clamp(0.5, 0.0, nan)
            ),
            (0.0, 2.0, 0.5)
        );
        assert_eq!(
            cpp_clamp(5.0, 0.0, -1.0),
            -1.0,
            "crossed bounds do not panic"
        );
        assert_eq!(
            (cpp_max(1, 2), cpp_min(1, 2), cpp_clamp(-3, 0, 4)),
            (2, 1, 0)
        );
    }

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
}
