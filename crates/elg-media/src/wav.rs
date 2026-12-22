//! Writing sound as a WAV file.

/// The bytes of a WAV file of 16 bit PCM that holds `samples`, interleaved, between -1 and 1 (what
/// is outside is held to them). An empty sound is a file of a header.
pub fn encode_wav(samples: &[f32], sample_rate: u32, channels: u16) -> Vec<u8> {
    let channels = channels.max(1);
    let sample_rate = sample_rate.max(1);
    // Standard RIFF/WAV headers store 32-bit chunk sizes: cap at what fits in `36 + data_length`.
    let max_samples = ((u32::MAX - 36) / 2) as usize;
    let written = &samples[..samples.len().min(max_samples)];
    let data_length = (written.len() * 2) as u32;
    let block_align = channels.saturating_mul(2);
    let byte_rate = sample_rate.saturating_mul(u32::from(block_align));
    let mut bytes = Vec::with_capacity(44 + written.len() * 2);

    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_length).to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16_u32.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(&byte_rate.to_le_bytes());
    bytes.extend_from_slice(&block_align.to_le_bytes());
    bytes.extend_from_slice(&16_u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_length.to_le_bytes());

    for sample in written {
        // A sample that is not a number is silence.
        let value = if sample.is_nan() { 0.0 } else { *sample };
        let pcm = (value.clamp(-1.0, 1.0) * 32767.0).round() as i16;

        bytes.extend_from_slice(&pcm.to_le_bytes());
    }

    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_sound_is_a_valid_header_of_44_bytes() {
        let bytes = encode_wav(&[], 16000, 1);

        assert_eq!(bytes.len(), 44);
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(&bytes[36..40], b"data");
    }

    #[test]
    fn samples_are_16_bit_little_endian_and_held_to_the_range() {
        let bytes = encode_wav(&[0.0, 1.0, -1.0, 2.0, f32::NAN, 0.5], 8000, 2);

        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 36 + 12);
        assert_eq!(u16::from_le_bytes(bytes[22..24].try_into().unwrap()), 2);
        assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), 8000);
        assert_eq!(u32::from_le_bytes(bytes[28..32].try_into().unwrap()), 32000);
        assert_eq!(u16::from_le_bytes(bytes[32..34].try_into().unwrap()), 4);

        let pcm: Vec<i16> = bytes[44..]
            .chunks(2)
            .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
            .collect();

        assert_eq!(pcm, [0, 32767, -32767, 32767, 0, 16384]);
    }

    #[test]
    fn extreme_sample_rate_and_channels_do_not_overflow() {
        let bytes = encode_wav(&[0.0], u32::MAX, u16::MAX);
        assert_eq!(bytes.len(), 46);
        let zero_ch = encode_wav(&[], 0, 0);
        assert_eq!(zero_ch.len(), 44);
    }
}
