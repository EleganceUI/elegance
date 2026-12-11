//! What the icon of the app can show: a badge and a progress bar.

/// What a progress bar on the icon says besides how far along it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProgressState {
    #[default]
    Normal,
    /// Windows: yellow; elsewhere drawn as normal.
    Paused,
    /// Windows: red; macOS: a red bar.
    Error,
    /// Busy, with no fraction: Windows animates it; macOS and Linux show it full.
    Indeterminate,
}

/// The fraction of a progress bar: from 0 to 1, and 0 for what is not a number. None stays none.
pub fn clamp_progress(fraction: Option<f64>) -> Option<f64> {
    fraction.map(|fraction| {
        if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            0.0
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fraction_is_held_to_0_and_1_and_what_is_not_a_number_is_0() {
        assert_eq!(clamp_progress(Some(0.25)), Some(0.25));
        assert_eq!(clamp_progress(Some(-3.0)), Some(0.0));
        assert_eq!(clamp_progress(Some(7.0)), Some(1.0));
        assert_eq!(clamp_progress(Some(f64::NAN)), Some(0.0));
        assert_eq!(clamp_progress(Some(f64::INFINITY)), Some(0.0));
        assert_eq!(clamp_progress(None), None);
    }
}
