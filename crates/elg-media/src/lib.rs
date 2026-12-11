//! Media: sound.
//!
//! Sounds are played by one mixer that the system's default output is given, files are decoded as
//! WAV, FLAC and MP3 by Symphonia, and the devices are reached through CPAL. What a view shows of
//! a player (its position, its state) is reactive state of the UI thread, which the threads that
//! work on audio update through [`Remote`].

mod audio;
mod decode;
mod devices;
mod mixer;
mod remote;
mod wav;

pub use audio::{AudioPlayer, PlayOptions, Sound};
pub use devices::{AudioDevice, audio_input_devices, audio_output_devices};
pub use remote::{Remote, RemoteSetter};
pub use wav::encode_wav;
