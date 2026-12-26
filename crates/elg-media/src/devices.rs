//! The audio devices of the system.

use cpal::traits::{DeviceTrait, HostTrait};

/// An audio device: its id, which is what a stream or a recorder is asked to use, its name, and
/// whether it is the one the system uses unless it is told another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// The id of a device: its name in hexadecimal, which is the same wherever it is read.
pub(crate) fn id_of(name: &str) -> String {
    name.bytes().map(|byte| format!("{byte:02x}")).collect()
}

/// Whether the thread that holds the audio system was started and made its first use.
static AUDIO_SYSTEM_HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The audio host of the system, after the audio system is held (see [`hold_audio_system`]). Every
/// use of the host goes through it.
pub(crate) fn default_host() -> cpal::Host {
    hold_audio_system();

    cpal::default_host()
}

/// Holds the audio system for as long as the program runs, by making the first use of it on a thread
/// that does not end. On Windows `cpal` makes the enumerator of devices once for the process, in a
/// static, and initializes COM for the thread that makes it, and for the thread that builds a stream or
/// asks for the formats of a device; COM is let go of for a thread when it ends, and the enumerator can
/// be left dangling when no thread holds COM any more. A program with a window has COM held by the
/// thread that makes its windows (`winit` calls `OleInitialize` there, as it does unless drag and drop
/// is turned off); one without, and a test, which runs on a thread of its own, can make the enumerator
/// on a thread that ends. Elsewhere this starts the same thread, which makes the host once and waits.
///
/// The first caller waits until that first use is made, which can take as long as the audio service
/// takes to answer.
fn hold_audio_system() {
    static HELD: std::sync::Once = std::sync::Once::new();

    HELD.call_once(|| {
        let (ready, wait) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("elg-audio-system".to_owned())
            .spawn(move || {
                let _ = cpal::default_host().default_output_device();
                let _ = ready.send(());

                loop {
                    std::thread::park();
                }
            });

        // Waits until the first use is made, or until the thread that made it is gone.
        match spawned {
            Ok(_) => {
                let _ = wait.recv();

                AUDIO_SYSTEM_HELD.store(true, std::sync::atomic::Ordering::Release);
            }
            Err(error) => elg_core::log_warning(&format!(
                "the thread that holds the audio system could not be started: {error}"
            )),
        }
    });
}

fn list(devices: impl Iterator<Item = cpal::Device>, default: Option<String>) -> Vec<AudioDevice> {
    devices
        .filter_map(|device| device.name().ok())
        .map(|name| AudioDevice {
            id: id_of(&name),
            is_default: default.as_deref() == Some(name.as_str()),
            name,
        })
        .collect()
}

/// The outputs there are, or none when there is no audio system.
pub fn audio_output_devices() -> Vec<AudioDevice> {
    let host = default_host();
    let default = host.default_output_device().and_then(|d| d.name().ok());

    // Only the devices that can play are outputs.
    list(host.output_devices().into_iter().flatten(), default)
}

/// The inputs there are, or none when there is no audio system.
pub fn audio_input_devices() -> Vec<AudioDevice> {
    let host = default_host();
    let default = host.default_input_device().and_then(|d| d.name().ok());

    list(host.input_devices().into_iter().flatten(), default)
}

/// The output device with `id`, or the default for an empty id.
pub(crate) fn output_device(id: &str) -> Option<cpal::Device> {
    let host = default_host();

    if id.is_empty() {
        return host.default_output_device();
    }

    host.output_devices()
        .ok()?
        .find(|device| device.name().is_ok_and(|name| id_of(&name) == id))
}

/// The input device with `id`, or the default for an empty id.
pub(crate) fn input_device(id: &str) -> Option<cpal::Device> {
    let host = default_host();

    if id.is_empty() {
        return host.default_input_device();
    }

    host.input_devices()
        .ok()?
        .find(|device| device.name().is_ok_and(|name| id_of(&name) == id))
}

/// Picks the first F32 config from `supported`, using `default_rate` if supported or falling back
/// to its maximum sample rate.
fn pick_f32_config(
    supported: impl Iterator<Item = cpal::SupportedStreamConfigRange>,
    default_rate: cpal::SampleRate,
) -> Option<cpal::SupportedStreamConfig> {
    let config = supported
        .into_iter()
        .find(|c| c.sample_format() == cpal::SampleFormat::F32)?;

    Some(
        config
            .try_with_sample_rate(default_rate)
            .unwrap_or_else(|| config.with_max_sample_rate()),
    )
}

/// Selects an F32 output stream config on `device` at its default (or maximum) sample rate.
pub(crate) fn pick_f32_output_config(device: &cpal::Device) -> Option<cpal::SupportedStreamConfig> {
    let supported = device.supported_output_configs().ok()?;
    let wanted = device.default_output_config().ok()?;

    pick_f32_config(supported, wanted.sample_rate())
}

/// Selects an F32 input stream config on `device` at its default (or maximum) sample rate.
pub(crate) fn pick_f32_input_config(device: &cpal::Device) -> Option<cpal::SupportedStreamConfig> {
    let supported = device.supported_input_configs().ok()?;
    let wanted = device.default_input_config().ok()?;

    pick_f32_config(supported, wanted.sample_rate())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_of_a_device_is_its_name_in_hexadecimal() {
        assert_eq!(id_of("Speakers"), "537065616b657273");
        assert_eq!(id_of(""), "");
    }

    #[test]
    fn the_first_use_of_the_host_starts_the_thread_that_holds_the_audio_system() {
        let _ = default_host();

        assert!(AUDIO_SYSTEM_HELD.load(std::sync::atomic::Ordering::Acquire));
    }

    #[test]
    fn devices_can_be_listed_from_one_thread_after_another() {
        // Each thread ends before the next begins, as the threads of the tests do: the first of
        // them must not be the one that the enumerator of the system depends on for good.
        for _ in 0..3 {
            std::thread::spawn(|| {
                let _ = audio_output_devices();
                let _ = audio_input_devices();
            })
            .join()
            .expect("a thread that lists the devices");
        }
    }

    #[test]
    fn devices_can_be_listed_where_there_are_none() {
        // Whatever this machine has: the lists are made, and the default is among its devices.
        for devices in [audio_output_devices(), audio_input_devices()] {
            assert!(devices.iter().filter(|device| device.is_default).count() <= 1);
        }
    }
}
