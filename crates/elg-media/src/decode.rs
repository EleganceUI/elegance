//! Decoding the files that sounds are made of (WAV, FLAC and MP3), and bringing a sound to the
//! rate and channels of an output.

use std::io::Cursor;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

/// A sound held in memory: interleaved samples between -1 and 1.
pub(crate) struct Decoded {
    pub samples: Vec<f32>,
    pub rate: u32,
    pub channels: u16,
}

#[cfg(test)]
impl Decoded {
    fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels.max(1))
    }
}

/// An opened file, from which packets are decoded one after the other.
pub(crate) struct Opened {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    pub rate: u32,
    pub channels: u16,
    /// The length in seconds, where the file says.
    pub duration: Option<f64>,
}

impl Opened {
    /// Opens `source`, whose name `hint` has an extension of.
    pub fn open(source: Box<dyn MediaSource>, extension: Option<&str>) -> Result<Self, String> {
        let mut hint = Hint::new();

        if let Some(extension) = extension {
            hint.with_extension(extension);
        }

        let stream = MediaSourceStream::new(source, Default::default());
        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                stream,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )
            .map_err(|error| error.to_string())?;
        let format = probed.format;
        let track = format
            .default_track()
            .ok_or_else(|| "it has no sound".to_owned())?;
        let params = track.codec_params.clone();
        let id = track.id;
        let decoder = symphonia::default::get_codecs()
            .make(&params, &DecoderOptions::default())
            .map_err(|error| error.to_string())?;
        let rate = params
            .sample_rate
            .filter(|rate| *rate > 0)
            .ok_or("it does not say its rate")?;
        let channels = params
            .channels
            .map(|channels| channels.count() as u16)
            .filter(|count| *count > 0)
            .ok_or("it does not say its channels")?;
        let duration = match (params.n_frames, params.time_base) {
            (Some(frames), Some(base)) => {
                let time = base.calc_time(frames);

                Some(time.seconds as f64 + time.frac)
            }
            (Some(frames), None) => Some(frames as f64 / f64::from(rate)),
            _ => None,
        };

        Ok(Self {
            format,
            decoder,
            track: id,
            rate,
            channels,
            duration,
        })
    }

    /// The samples of the next packet, interleaved. `None` at the end of the file, and for what
    /// cannot be read.
    pub fn next(&mut self) -> Option<Vec<f32>> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                Err(_) => return None,
            };

            if packet.track_id() != self.track {
                continue;
            }

            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    let spec = *decoded.spec();
                    let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);

                    buffer.copy_interleaved_ref(decoded);

                    return Some(buffer.samples().to_vec());
                }
                // A packet that is bad is passed over; the rest may be fine.
                Err(SymphoniaError::DecodeError(_)) => continue,
                Err(_) => return None,
            }
        }
    }

    /// Goes to `seconds` from the start. Returns whether the file could.
    pub fn seek(&mut self, seconds: f64) -> bool {
        if !seconds.is_finite() {
            return false;
        }
        let clamped = seconds.clamp(0.0, (u64::MAX / 2) as f64);
        let whole = clamped.trunc() as u64;
        let frac = clamped.fract().clamp(0.0, 0.999_999_999);
        let time = Time::new(whole, frac);
        let sought = self.format.seek(
            SeekMode::Accurate,
            SeekTo::Time {
                time,
                track_id: Some(self.track),
            },
        );

        self.decoder.reset();

        sought.is_ok()
    }
}

/// Maximum number of decoded `f32` samples kept in memory by [`decode_bytes`] (~256 MiB).
const MAX_DECODED_SAMPLES: usize = 64 * 1024 * 1024;

/// Decodes a whole file held in `bytes`.
pub(crate) fn decode_bytes(bytes: Vec<u8>, extension: Option<&str>) -> Result<Decoded, String> {
    let mut opened = Opened::open(Box::new(Cursor::new(bytes)), extension)?;
    let mut samples = Vec::new();

    while let Some(packet) = opened.next() {
        if samples.len().saturating_add(packet.len()) > MAX_DECODED_SAMPLES {
            return Err("the sound is too long to decode into memory".to_owned());
        }
        samples.extend(packet);
    }

    if samples.is_empty() {
        return Err("it has no sound".to_owned());
    }

    Ok(Decoded {
        samples,
        rate: opened.rate,
        channels: opened.channels,
    })
}

/// Appends interleaved `samples` remixed to `to_channels` channels (1 or 2) into `out` without
/// per-frame allocations: mono duplicates to both sides, stereo averages into mono, and >2 channels
/// take the first two.
pub(crate) fn remix_into(samples: &[f32], from: u16, to: u16, out: &mut Vec<f32>) {
    let (from, to) = (usize::from(from.max(1)), usize::from(to.clamp(1, 2)));

    if from == to {
        out.extend_from_slice(samples);
        return;
    }

    let frames = samples.len() / from;
    out.reserve(frames * to);

    if to == 1 {
        let inv = 1.0 / from as f32;
        for frame in samples.chunks_exact(from) {
            out.push(frame.iter().sum::<f32>() * inv);
        }
    } else if from == 1 {
        for &sample in samples {
            out.push(sample);
            out.push(sample);
        }
    } else {
        for frame in samples.chunks_exact(from) {
            out.push(frame[0]);
            out.push(frame[1]);
        }
    }
}

/// Brings interleaved samples to `to_channels` channels, 1 or 2: a mono sound is heard on both
/// sides, a stereo one in mono as the mean, and more channels than two by their first two.
pub(crate) fn remix(samples: &[f32], from: u16, to: u16) -> Vec<f32> {
    let mut out = Vec::new();
    remix_into(samples, from, to, &mut out);
    out
}

/// Turns the sound of a rate into one of another by linear interpolation, one chunk after the
/// other: what is left between chunks is kept.
pub(crate) struct Resampler {
    channels: usize,
    /// How many frames of the input one frame of the output is.
    ratio: f64,
    /// Where the next output frame is, in frames from the start of `window`.
    position: f64,
    window: Vec<f32>,
}

impl Resampler {
    pub fn new(from_rate: u32, to_rate: u32, channels: u16) -> Self {
        Self {
            channels: usize::from(channels.max(1)),
            ratio: f64::from(from_rate.max(1)) / f64::from(to_rate.max(1)),
            position: 0.0,
            window: Vec::new(),
        }
    }

    /// Adds the resampled `input`, interleaved, to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let channels = self.channels;

        self.window.extend_from_slice(input);

        let frames = self.window.len() / channels;

        loop {
            let index = self.position.floor() as usize;

            if index + 1 >= frames {
                break;
            }

            let fraction = (self.position - index as f64) as f32;

            for channel in 0..channels {
                let before = self.window[index * channels + channel];
                let after = self.window[(index + 1) * channels + channel];

                out.push(before + (after - before) * fraction);
            }

            self.position += self.ratio;
        }

        // What is behind the next output is not needed again.
        let used = (self.position.floor() as usize).min(frames);

        self.window.drain(..used * channels);
        self.position -= used as f64;
    }

    /// Starts again, as for the start of a sound.
    pub fn reset(&mut self) {
        self.position = 0.0;
        self.window.clear();
    }
}

/// A whole sound brought to a rate and a number of channels.
pub(crate) fn convert(
    samples: &[f32],
    rate: u32,
    channels: u16,
    to_rate: u32,
    to_channels: u16,
) -> Vec<f32> {
    let mixed = remix(samples, channels, to_channels);
    let to_channels = to_channels.clamp(1, 2);

    if rate == to_rate {
        return mixed;
    }

    let mut resampler = Resampler::new(rate, to_rate, to_channels);
    let estimated =
        (mixed.len() as u64).saturating_mul(u64::from(to_rate)) / u64::from(rate.max(1));
    let cap = usize::try_from(estimated)
        .unwrap_or(mixed.len())
        .saturating_add(4);
    let mut out = Vec::with_capacity(cap);

    resampler.process(&mixed, &mut out);

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wav::encode_wav;

    fn sine(frames: usize, rate: u32) -> Vec<f32> {
        (0..frames)
            .map(|i| (i as f32 * 2.0 * std::f32::consts::PI * 440.0 / rate as f32).sin() * 0.5)
            .collect()
    }

    #[test]
    fn a_wav_decodes_to_its_samples_at_its_rate_and_channels() {
        let samples = sine(11025, 22050);
        let decoded = decode_bytes(encode_wav(&samples, 22050, 1), Some("wav")).unwrap();

        assert_eq!((decoded.rate, decoded.channels), (22050, 1));
        assert_eq!(decoded.frames(), 11025);
        assert!((decoded.frames() as f32 / decoded.rate as f32 - 0.5).abs() < 0.01);

        // 16 bit is what was written; what comes back is what was put in, to its precision.
        let worst = decoded
            .samples
            .iter()
            .zip(&samples)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);

        assert!(worst < 1e-3, "{worst}");
    }

    #[test]
    fn what_is_not_audio_is_not_decoded() {
        assert!(decode_bytes(vec![7; 100], None).is_err());
        assert!(decode_bytes(Vec::new(), Some("wav")).is_err());
        // A header with nothing after it has no sound.
        assert!(decode_bytes(encode_wav(&[], 8000, 1), Some("wav")).is_err());
    }

    #[test]
    fn a_file_is_opened_with_its_length_and_can_be_sought() {
        let samples = sine(8000, 8000);
        let mut opened = Opened::open(
            Box::new(Cursor::new(encode_wav(&samples, 8000, 1))),
            Some("wav"),
        )
        .unwrap();

        assert_eq!(
            opened.duration.map(|seconds| (seconds * 10.0).round()),
            Some(10.0)
        );
        assert!(opened.seek(0.5));

        let rest: usize = std::iter::from_fn(|| opened.next())
            .map(|packet| packet.len())
            .sum();

        // Half a second of 8000 samples a second is left, to the packet that the seek lands on.
        assert!((rest as i64 - 4000).abs() < 1200, "{rest}");
    }

    #[test]
    fn channels_are_mixed_to_the_two_or_one_an_output_has() {
        assert_eq!(remix(&[0.5, -0.5], 1, 2), [0.5, 0.5, -0.5, -0.5]);
        assert_eq!(remix(&[0.25, 0.75, 1.0, 0.0], 2, 1), [0.5, 0.5]);
        assert_eq!(
            remix(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], 3, 2),
            [1.0, 2.0, 4.0, 5.0]
        );
        assert_eq!(remix(&[0.1, 0.2], 2, 2), [0.1, 0.2]);
    }

    #[test]
    fn resampling_keeps_the_length_in_seconds_and_the_pitch() {
        let samples = sine(22050, 22050);
        let out = convert(&samples, 22050, 1, 48000, 1);

        // A second at 22050 is a second at 48000, to a frame.
        assert!((out.len() as i64 - 48000).abs() < 4, "{}", out.len());

        // The same tone: it crosses zero at the same rate.
        let crossings = |s: &[f32]| s.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();

        assert!((crossings(&out) as i64 - crossings(&samples) as i64).abs() <= 1);
    }

    #[test]
    fn a_sound_resampled_a_chunk_at_a_time_is_the_sound_resampled_whole() {
        let samples = sine(5000, 11025);
        let whole = convert(&samples, 11025, 1, 48000, 1);
        let mut chunked = Vec::new();
        let mut resampler = Resampler::new(11025, 48000, 1);

        for chunk in samples.chunks(333) {
            resampler.process(chunk, &mut chunked);
        }

        assert_eq!(whole.len(), chunked.len());
        assert!(
            whole
                .iter()
                .zip(&chunked)
                .all(|(a, b)| (a - b).abs() < 1e-4)
        );
    }

    #[test]
    fn non_finite_seek_does_not_panic() {
        let samples = sine(4000, 8000);
        let mut opened = Opened::open(
            Box::new(Cursor::new(encode_wav(&samples, 8000, 1))),
            Some("wav"),
        )
        .unwrap();

        assert!(!opened.seek(f64::INFINITY));
        assert!(!opened.seek(f64::NEG_INFINITY));
        assert!(!opened.seek(f64::NAN));
    }
}
