//! The accent colour that the system gives its apps: the colour the user chose in the settings for
//! the highlights of controls. Where the system says none, or this build has no way to ask, there
//! is none.
//!
//! Reading it can wait for the system (on Linux it is a call on the session bus), so it is asked
//! for, and the answer is given to a function when it is there, from whichever thread has it.

use elg_paint::Color;

/// What is done with the accent of the system once it is known: `None` where it has none.
pub type AccentAnswer = Box<dyn FnOnce(Option<Color>) + Send>;

/// Asks the system for its accent colour and gives it to `done`. Where the system cannot say, or
/// this is built without `system`, `done` is called at once with `None`.
pub fn request_system_accent_color(done: AccentAnswer) {
    #[cfg(all(feature = "system", target_os = "linux"))]
    linux::request(done);

    #[cfg(all(feature = "system", any(target_os = "macos", windows)))]
    done(read_here());

    #[cfg(not(all(
        feature = "system",
        any(target_os = "linux", target_os = "macos", windows)
    )))]
    done(None);
}

/// The colour the portal gives for `org.freedesktop.appearance` `accent-color`: three numbers from 0
/// to 1, which older portals wrap in one more variant. Anything else, or a number outside the range,
/// is no colour.
#[cfg(all(feature = "system", target_os = "linux"))]
fn color_from_portal(value: &zbus::zvariant::Value<'_>) -> Option<Color> {
    use zbus::zvariant::Value;

    let mut inner = value;

    while let Value::Value(next) = inner {
        inner = next;
    }

    let Value::Structure(structure) = inner else {
        return None;
    };
    let mut channels = structure.fields().iter().map(|field| match field {
        Value::F64(channel) if (0.0..=1.0).contains(channel) => Some(*channel as f32),
        _ => None,
    });
    let (red, green, blue) = (channels.next()??, channels.next()??, channels.next()??);

    // Three and no more.
    if channels.next().is_some() {
        return None;
    }

    Some(Color::rgb(red, green, blue))
}

/// The colour of the `AccentColor` value that the settings of Windows keep under
/// `HKEY_CURRENT_USER\Software\Microsoft\Windows\DWM`: `0xAABBGGRR`. The alpha it has is not the
/// accent's.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn color_from_registry(value: u32) -> Color {
    let channel = |shift: u32| ((value >> shift) & 0xff) as f32 / 255.0;

    Color::rgb(channel(0), channel(8), channel(16))
}

#[cfg(all(feature = "system", target_os = "linux"))]
mod linux {
    use super::{AccentAnswer, color_from_portal};
    use elg_paint::Color;
    use zbus::blocking::Connection;

    /// Reads the setting on a thread of its own: the call waits for the portal, which may have to
    /// be started, and the answer comes from that thread.
    pub(super) fn request(done: AccentAnswer) {
        // Kept here as well, for the thread that cannot be made: the caller waits for an answer.
        let done = std::sync::Arc::new(std::sync::Mutex::new(Some(done)));
        let for_thread = done.clone();
        let spawned = std::thread::Builder::new()
            .name("Elegance accent colour".to_owned())
            .spawn(move || answer(&for_thread, read()));

        if let Err(error) = spawned {
            elg_core::log_warning(&format!("the accent colour cannot be read: {error}"));

            answer(&done, None);
        }
    }

    /// Gives the answer to the function that waits for it, the first time.
    fn answer(done: &std::sync::Mutex<Option<AccentAnswer>>, color: Option<Color>) {
        let taken = done.lock().unwrap_or_else(|e| e.into_inner()).take();

        if let Some(done) = taken {
            done(color);
        }
    }

    fn read() -> Option<Color> {
        let connection = Connection::session().ok()?;
        let reply = connection
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.Settings"),
                "ReadOne",
                &("org.freedesktop.appearance", "accent-color"),
            )
            .ok()?;
        let body = reply.body();
        let value: zbus::zvariant::Value<'_> = body.deserialize().ok()?;

        color_from_portal(&value)
    }
}

/// What macOS and Windows give at once, without waiting.
#[cfg(all(feature = "system", any(target_os = "macos", windows)))]
fn read_here() -> Option<Color> {
    #[cfg(target_os = "macos")]
    return macos::read();

    #[cfg(windows)]
    return windows::read();
}

#[cfg(all(feature = "system", target_os = "macos"))]
mod macos {
    use elg_paint::Color;
    use objc2_app_kit::{NSColor, NSColorSpace};

    /// `NSColor.controlAccentColor` in sRGB.
    pub(super) fn read() -> Option<Color> {
        let accent = NSColor::controlAccentColor();
        let srgb = accent.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;

        Some(Color::new(
            srgb.redComponent() as f32,
            srgb.greenComponent() as f32,
            srgb.blueComponent() as f32,
            srgb.alphaComponent() as f32,
        ))
    }
}

#[cfg(all(feature = "system", windows))]
mod windows {
    use super::color_from_registry;
    use elg_paint::Color;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

    /// The `AccentColor` of the settings of Windows. None where the user has never set one.
    pub(super) fn read() -> Option<Color> {
        let key: Vec<u16> = "Software\\Microsoft\\Windows\\DWM\0"
            .encode_utf16()
            .collect();
        let name: Vec<u16> = "AccentColor\0".encode_utf16().collect();
        let mut value: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;

        // SAFETY: `key` and `name` end in a zero, and `value` has the `size` bytes that are given.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&raw mut value).cast(),
                &mut size,
            )
        };

        (status == 0).then(|| color_from_registry(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registry_keeps_the_colour_as_aabbggrr_and_its_alpha_is_not_the_accents() {
        // R is the low byte: 0x12 0x34 0x56 are red, green and blue.
        let color = color_from_registry(0xFF56_3412);

        assert_eq!(
            color,
            Color::rgb(
                0x12 as f32 / 255.0,
                0x34 as f32 / 255.0,
                0x56 as f32 / 255.0
            )
        );
        assert_eq!(color, color_from_registry(0x0056_3412));
    }
}

#[cfg(all(test, feature = "system", target_os = "linux"))]
mod portal_tests {
    use super::*;
    use zbus::zvariant::Value;

    #[test]
    fn the_portal_gives_three_numbers_from_0_to_1_and_older_ones_wrap_them() {
        let plain = Value::new((0.25_f64, 0.5_f64, 1.0_f64));
        let wrapped = Value::Value(Box::new(Value::Value(Box::new(plain.clone()))));

        assert_eq!(color_from_portal(&plain), Some(Color::rgb(0.25, 0.5, 1.0)));
        assert_eq!(
            color_from_portal(&wrapped),
            Some(Color::rgb(0.25, 0.5, 1.0))
        );
    }

    #[test]
    fn a_portal_value_that_is_not_a_colour_is_none() {
        // Out of range, not enough or too many numbers, other types, a string.
        for value in [
            Value::new((1.5_f64, 0.0_f64, 0.0_f64)),
            Value::new((-0.1_f64, 0.0_f64, 0.0_f64)),
            Value::new((f64::NAN, 0.0_f64, 0.0_f64)),
            Value::new((0.1_f64, 0.2_f64)),
            Value::new((0.1_f64, 0.2_f64, 0.3_f64, 0.4_f64)),
            Value::new((1_i32, 2_i32, 3_i32)),
            Value::new("blue"),
        ] {
            assert_eq!(color_from_portal(&value), None, "{value:?}");
        }
    }
}
