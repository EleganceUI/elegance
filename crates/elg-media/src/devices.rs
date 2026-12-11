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
    let host = cpal::default_host();
    let default = host.default_output_device().and_then(|d| d.name().ok());

    // Only the devices that can play are outputs.
    list(host.output_devices().into_iter().flatten(), default)
}

/// The inputs there are, or none when there is no audio system.
pub fn audio_input_devices() -> Vec<AudioDevice> {
    let host = cpal::default_host();
    let default = host.default_input_device().and_then(|d| d.name().ok());

    list(host.input_devices().into_iter().flatten(), default)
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
    fn devices_can_be_listed_where_there_are_none() {
        // Whatever this machine has: the lists are made, and the default is among its devices.
        for devices in [audio_output_devices(), audio_input_devices()] {
            assert!(devices.iter().filter(|device| device.is_default).count() <= 1);
        }
    }
}
