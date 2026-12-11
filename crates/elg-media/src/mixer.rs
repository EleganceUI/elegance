//! The mixer: what the output is given, made of the sounds that play.

use std::sync::{Arc, Mutex};

/// A sound that is being played, and renders itself.
pub(crate) trait Source: Send {
    /// Adds the next frames of this sound to `out`, interleaved with `channels` channels (1 or 2).
    /// Returns whether there is more: a sound that is over is taken out of the mixer.
    fn render(&mut self, out: &mut [f32], channels: usize) -> bool;
}

/// The sounds that play now. The output calls [`render`](Self::render) for each block it needs.
#[derive(Default)]
pub(crate) struct Mixer {
    sources: Vec<Box<dyn Source>>,
}

impl Mixer {
    pub fn add(&mut self, source: Box<dyn Source>) {
        self.sources.push(source);
    }

    /// How many sounds play.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.sources.len()
    }

    /// Fills `out`, which is `channels` channels of frames, with the sounds that play, and drops
    /// the ones that end in it.
    pub fn render(&mut self, out: &mut [f32], channels: usize) {
        out.fill(0.0);
        self.sources
            .retain_mut(|source| source.render(out, channels));
    }
}

/// A sound in memory, played with a volume, a speed and a place between the two sides.
pub(crate) struct BufferSource {
    pub data: Arc<[f32]>,
    pub channels: usize,
    /// The frame that is next, with a fraction: at a speed other than one it lies between frames.
    pub position: f64,
    /// How many frames of the sound go by for each frame of the output.
    pub speed: f64,
    pub volume: f32,
    /// -1 is the left side alone and 1 the right, in stereo.
    pub pan: f32,
}

impl Source for BufferSource {
    fn render(&mut self, out: &mut [f32], channels: usize) -> bool {
        let frames = self.data.len() / self.channels.max(1);
        let (left, right) = if channels == 2 {
            ((1.0 - self.pan).min(1.0), (1.0 + self.pan).min(1.0))
        } else {
            (1.0, 1.0)
        };

        for frame in out.chunks_exact_mut(channels) {
            let index = self.position as usize;

            if index >= frames {
                return false;
            }

            let next = (index + 1).min(frames - 1);
            let fraction = (self.position - index as f64) as f32;

            for (channel, sample) in frame.iter_mut().enumerate() {
                let at = |frame: usize| {
                    self.data[frame * self.channels + channel.min(self.channels - 1)]
                };
                let value = at(index) + (at(next) - at(index)) * fraction;
                let side = if channels == 2 && channel == 0 {
                    left
                } else if channels == 2 {
                    right
                } else {
                    1.0
                };

                *sample += value * self.volume * side;
            }

            self.position += self.speed;
        }

        (self.position as usize) < frames
    }
}

/// The mixer that an output and what plays share.
pub(crate) type SharedMixer = Arc<Mutex<Mixer>>;

#[cfg(test)]
mod tests {
    use super::*;

    fn buffer(samples: &[f32], channels: usize) -> BufferSource {
        BufferSource {
            data: samples.into(),
            channels,
            position: 0.0,
            speed: 1.0,
            volume: 1.0,
            pan: 0.0,
        }
    }

    #[test]
    fn a_sound_plays_to_its_end_and_is_then_taken_out() {
        let mut mixer = Mixer::default();
        let mut out = [9.0; 4];

        mixer.add(Box::new(buffer(&[0.25, 0.5, 0.75], 1)));
        mixer.render(&mut out, 1);

        assert_eq!(out, [0.25, 0.5, 0.75, 0.0]);
        assert_eq!(mixer.len(), 0);
    }

    #[test]
    fn sounds_are_added_together_and_one_ending_leaves_the_others() {
        let mut mixer = Mixer::default();
        let mut out = [0.0; 3];

        mixer.add(Box::new(buffer(&[0.1, 0.1, 0.1, 0.1, 0.1, 0.1], 1)));
        mixer.add(Box::new(buffer(&[0.2], 1)));
        mixer.render(&mut out, 1);

        assert!((out[0] - 0.3).abs() < 1e-6 && (out[1] - 0.1).abs() < 1e-6);
        assert_eq!(mixer.len(), 1);
    }

    #[test]
    fn volume_scales_and_the_pan_of_a_stereo_sound_takes_down_the_far_side() {
        let mut mixer = Mixer::default();
        let mut out = [0.0; 2];
        let mut quiet = buffer(&[1.0, 1.0], 2);

        quiet.volume = 0.5;
        quiet.pan = 1.0;
        mixer.add(Box::new(quiet));
        mixer.render(&mut out, 2);

        // All the way to the right: nothing on the left.
        assert_eq!(out, [0.0, 0.5]);
    }

    #[test]
    fn a_mono_sound_is_heard_on_both_sides_of_a_stereo_output() {
        let mut mixer = Mixer::default();
        let mut out = [0.0; 4];

        mixer.add(Box::new(buffer(&[0.5, -0.5], 1)));
        mixer.render(&mut out, 2);

        assert_eq!(out, [0.5, 0.5, -0.5, -0.5]);
    }

    #[test]
    fn speed_skips_frames_and_reads_between_them() {
        let mut mixer = Mixer::default();
        let mut out = [0.0; 3];
        let mut fast = buffer(&[0.0, 1.0, 0.0, 1.0, 0.0, 1.0], 1);

        fast.speed = 1.5;
        mixer.add(Box::new(fast));
        mixer.render(&mut out, 1);

        // At 0, 1.5 and 3.0 frames: the first, half way between 1 and 0, and the fourth.
        assert!((out[0] - 0.0).abs() < 1e-6);
        assert!((out[1] - 0.5).abs() < 1e-6);
        assert!((out[2] - 1.0).abs() < 1e-6);
    }
}
