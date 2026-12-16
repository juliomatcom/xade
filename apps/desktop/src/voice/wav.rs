//! The audio format voice input speaks: 16 kHz mono 16-bit PCM in a canonical 44-byte WAV, the
//! one `whisper-cli` reads. The desktop encodes its microphone into it; the phone page builds the
//! same bytes, so `validate_wav` holds untrusted input to exactly this layout.

/// Samples per second of everything this module produces and accepts.
pub const SAMPLE_RATE: u32 = 16_000;
/// Longest recording; the capture stops here.
pub const MAX_DURATION_SECS: u64 = 300;
/// Largest WAV accepted from anywhere: five minutes of 16-bit audio is 9.6 MB.
pub const MAX_WAV_BYTES: usize = 10 * 1024 * 1024;
/// Recordings whose RMS (of full scale) is below this are treated as silence, not sent to the
/// model: Whisper invents text for silence.
pub const SILENCE_RMS_THRESHOLD: f32 = 0.005;

const HEADER_LEN: usize = 44;
const BYTES_PER_SAMPLE: usize = 2;
/// Bytes of audio per second, as the header's byte rate says.
const BYTE_RATE: u32 = SAMPLE_RATE * BYTES_PER_SAMPLE as u32;

/// Most channels that are averaged into one. A device with more (an audio interface, BlackHole,
/// an aggregate device) has the microphone on its first channel and silence on the rest, which an
/// average would attenuate by 1/N into nothing.
pub const MAX_MIXED_CHANNELS: usize = 2;

/// Turns interleaved `f32` frames at any rate into 16 kHz mono, a chunk at a time: one or two
/// channels are averaged, more than two are reduced to the first channel, and the rate is
/// converted by linear interpolation. The position carries across
/// `push` calls, so chunk boundaries leave no seam.
pub struct Resampler {
    channels: usize,
    /// Source frames per output sample.
    step: f64,
    /// The next output sample's position in source frames since the start.
    pos: f64,
    /// Source frames already consumed.
    consumed: u64,
    /// The last mono sample of the previous chunk, which the next output may interpolate from.
    prev: f32,
    passthrough: bool,
}

impl Resampler {
    pub fn new(channels: u16, src_rate: u32) -> Self {
        Resampler {
            channels: usize::from(channels.max(1)),
            step: f64::from(src_rate.max(1)) / f64::from(SAMPLE_RATE),
            pos: 0.0,
            consumed: 0,
            prev: 0.0,
            passthrough: src_rate == SAMPLE_RATE,
        }
    }

    /// Appends the 16 kHz samples that `samples` (whole frames of `channels`) completes to `out`.
    /// A trailing partial frame is dropped.
    pub fn push(&mut self, samples: &[f32], out: &mut Vec<i16>) {
        let ch = self.channels;
        let mono: Vec<f32> = samples
            .chunks_exact(ch)
            .map(|frame| {
                if ch > MAX_MIXED_CHANNELS {
                    frame[0]
                } else {
                    frame.iter().sum::<f32>() / ch as f32
                }
            })
            .collect();
        if mono.is_empty() {
            return;
        }
        if self.passthrough {
            out.extend(mono.iter().map(|s| to_i16(*s)));
            return;
        }
        let end = self.consumed + mono.len() as u64;
        let (consumed, prev) = (self.consumed, self.prev);
        // The sample at absolute frame `k`; only the one before this chunk is ever asked for.
        let at = |k: u64| match k.checked_sub(consumed) {
            Some(i) => mono[i as usize],
            None => prev,
        };
        loop {
            let i = self.pos.floor() as u64;
            if i + 1 >= end {
                break;
            }
            let frac = (self.pos - i as f64) as f32;
            let (a, b) = (at(i), at(i + 1));
            out.push(to_i16(a + (b - a) * frac));
            self.pos += self.step;
        }
        self.prev = mono[mono.len() - 1];
        self.consumed = end;
    }
}

fn to_i16(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16
}

/// `samples` (interleaved, `channels` per frame, at `src_rate`) as 16 kHz mono 16-bit.
pub fn mix_and_resample(samples: &[f32], channels: u16, src_rate: u32) -> Vec<i16> {
    let mut out = Vec::with_capacity(samples.len() / usize::from(channels.max(1)));
    Resampler::new(channels, src_rate).push(samples, &mut out);
    out
}

/// `pcm` in a 44-byte RIFF/WAVE header: PCM, mono, 16 kHz, 16-bit.
pub fn encode_wav(pcm: &[i16]) -> Vec<u8> {
    let data_len = (pcm.len() * BYTES_PER_SAMPLE) as u32;
    let mut wav = Vec::with_capacity(HEADER_LEN + pcm.len() * BYTES_PER_SAMPLE);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&BYTE_RATE.to_le_bytes());
    wav.extend_from_slice(&(BYTES_PER_SAMPLE as u16).to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for sample in pcm {
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}

/// The RMS of `pcm` as a fraction of full scale (`0.0` when empty).
pub fn rms_i16(pcm: &[i16]) -> f32 {
    if pcm.is_empty() {
        return 0.0;
    }
    let sum: f64 = pcm
        .iter()
        .map(|s| {
            let v = f64::from(*s) / 32768.0;
            v * v
        })
        .sum();
    (sum / pcm.len() as f64).sqrt() as f32
}

/// Whether `pcm` holds nothing worth transcribing.
pub fn is_silent(pcm: &[i16]) -> bool {
    rms_i16(pcm) < SILENCE_RMS_THRESHOLD
}

/// Whether the samples of a canonical WAV (after its 44-byte header) hold nothing worth
/// transcribing. Run on a recording that passed `validate_wav`, so whisper-cli never sees silence.
pub fn is_silent_wav(wav: &[u8]) -> bool {
    let pcm: Vec<i16> = wav
        .get(44..)
        .unwrap_or_default()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b))
        .collect();
    is_silent(&pcm)
}

/// Whether `pcm` is longer than half a second and every sample is exactly zero. A microphone
/// always has some noise: macOS hands an app digital zeros when it may not use the microphone.
pub fn is_digital_silence(pcm: &[i16]) -> bool {
    pcm.len() > (SAMPLE_RATE / 2) as usize && pcm.iter().all(|&s| s == 0)
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Accepts only the exact layout `encode_wav` writes: nothing is skipped, guessed or trusted
/// beyond what the length confirms. The bytes come from the network.
pub fn validate_wav(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > MAX_WAV_BYTES {
        return Err(format!("audio is larger than {MAX_WAV_BYTES} bytes"));
    }
    if bytes.len() <= HEADER_LEN {
        return Err("audio is empty or too short to be a WAV".into());
    }
    if &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("not a RIFF/WAVE file".into());
    }
    if &bytes[12..16] != b"fmt " || u32_at(bytes, 16) != 16 {
        return Err("the fmt chunk must come first and be 16 bytes".into());
    }
    if u16_at(bytes, 20) != 1 {
        return Err("audio must be PCM".into());
    }
    if u16_at(bytes, 22) != 1 {
        return Err("audio must be mono".into());
    }
    if u32_at(bytes, 24) != SAMPLE_RATE {
        return Err(format!("audio must be {SAMPLE_RATE} Hz"));
    }
    if u16_at(bytes, 34) != 16 {
        return Err("audio must be 16-bit".into());
    }
    if u32_at(bytes, 28) != BYTE_RATE || usize::from(u16_at(bytes, 32)) != BYTES_PER_SAMPLE {
        return Err("byte rate or block align does not match the format".into());
    }
    if &bytes[36..40] != b"data" {
        return Err("the data chunk must follow the fmt chunk".into());
    }
    let data_len = u32_at(bytes, 40) as usize;
    if data_len != bytes.len() - HEADER_LEN {
        return Err("data chunk size does not match the file length".into());
    }
    if !data_len.is_multiple_of(BYTES_PER_SAMPLE) {
        return Err("data chunk is not a whole number of samples".into());
    }
    if u32_at(bytes, 4) as usize != bytes.len() - 8 {
        return Err("RIFF size does not match the file length".into());
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn tone(len: usize, amplitude: f32) -> Vec<i16> {
        (0..len)
            .map(|i| to_i16(amplitude * (i as f32 * 0.3).sin()))
            .collect()
    }

    #[test]
    fn encodes_a_canonical_header_that_validates() {
        let wav = encode_wav(&tone(1000, 0.5));
        assert_eq!(wav.len(), 44 + 2000);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(u32_at(&wav, 24), 16_000);
        assert_eq!(validate_wav(&wav), Ok(()));
    }

    #[test]
    fn samples_round_trip_through_the_data_chunk() {
        let pcm = [0i16, 1, -1, i16::MAX, i16::MIN];
        let wav = encode_wav(&pcm);
        let back: Vec<i16> = wav[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        assert_eq!(back, pcm);
    }

    #[test]
    fn mono_at_16k_passes_through_unchanged() {
        let src: Vec<f32> = vec![0.0, 0.5, -0.5, 1.0];
        assert_eq!(
            mix_and_resample(&src, 1, 16_000),
            [0, 16384, -16384, i16::MAX]
        );
    }

    #[test]
    fn stereo_is_averaged_to_mono() {
        // Opposite channels cancel; equal channels keep their value.
        let src = [0.5f32, -0.5, 0.4, 0.4];
        assert_eq!(mix_and_resample(&src, 2, 16_000), [0, 13107]);
    }

    #[test]
    fn downsampling_48k_keeps_a_third_of_the_samples() {
        let src = vec![0.25f32; 48_000];
        let out = mix_and_resample(&src, 1, 48_000);
        assert!((15_998..=16_000).contains(&out.len()), "{}", out.len());
        assert!(out.iter().all(|s| *s == 8192));
    }

    #[test]
    fn upsampling_8k_interpolates() {
        let src = [0.0f32, 1.0, 0.0, 1.0];
        let out = mix_and_resample(&src, 1, 8_000);
        // Two output samples per source frame: the original and the midpoint between them.
        assert_eq!(&out[..4], [0, 16384, i16::MAX, 16384]);
    }

    #[test]
    fn chunked_pushes_equal_one_push() {
        let src: Vec<f32> = (0..9_600).map(|i| (i as f32 * 0.01).sin()).collect();
        let whole = mix_and_resample(&src, 2, 44_100);
        let mut r = Resampler::new(2, 44_100);
        let mut chunked = Vec::new();
        for part in src.chunks(480) {
            r.push(part, &mut chunked);
        }
        assert_eq!(whole, chunked);
    }

    #[test]
    fn a_trailing_partial_frame_is_dropped() {
        assert_eq!(mix_and_resample(&[0.5, 0.5, 0.5], 2, 16_000).len(), 1);
        assert!(mix_and_resample(&[], 2, 48_000).is_empty());
    }

    #[test]
    fn out_of_range_input_is_clamped() {
        assert_eq!(
            mix_and_resample(&[5.0, -5.0], 1, 16_000),
            [i16::MAX, -i16::MAX]
        );
    }

    #[test]
    fn silence_is_detected_by_rms() {
        assert!(is_silent(&[]));
        assert!(is_silent(&vec![0i16; 16_000]));
        // Faint noise stays below the threshold; speech-level audio does not.
        assert!(is_silent(&tone(16_000, 0.004)));
        assert!(!is_silent(&tone(16_000, 0.3)));
        assert_eq!(rms_i16(&[]), 0.0);
        assert!((rms_i16(&[16384, -16384]) - 0.5).abs() < 1e-3);
    }

    #[test]
    fn exact_zeros_for_over_half_a_second_are_digital_silence() {
        assert!(is_digital_silence(&vec![0i16; 8001]));
        assert!(!is_digital_silence(&vec![0i16; 8000]));
        let mut faint = vec![0i16; 16_000];
        faint[100] = 1;
        assert!(!is_digital_silence(&faint));
    }

    #[test]
    fn more_than_two_channels_keep_the_first_at_full_level() {
        // An 8-channel interface with the microphone on channel 0 and silence on the rest.
        let frames = 1_600;
        let mut src = Vec::new();
        for _ in 0..frames {
            src.extend_from_slice(&[0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        }
        let out = mix_and_resample(&src, 8, 16_000);
        assert_eq!(out.len(), frames);
        assert!(out.iter().all(|s| *s == to_i16(0.5)), "{:?}", &out[..4]);
        // Stereo is still the average of its two channels.
        let stereo = mix_and_resample(&[0.5, 0.1, 0.5, 0.1], 2, 16_000);
        assert_eq!(stereo, vec![to_i16(0.3); 2]);
    }

    fn valid() -> Vec<u8> {
        encode_wav(&tone(800, 0.5))
    }

    fn patched(at: usize, value: &[u8]) -> Vec<u8> {
        let mut wav = valid();
        wav[at..at + value.len()].copy_from_slice(value);
        wav
    }

    #[test]
    fn rejects_every_malformed_header_field() {
        let cases: [(&str, Vec<u8>); 12] = [
            ("not riff", patched(0, b"RIFX")),
            ("not wave", patched(8, b"WAVX")),
            ("fmt moved", patched(12, b"LIST")),
            ("fmt size", patched(16, &18u32.to_le_bytes())),
            ("float format", patched(20, &3u16.to_le_bytes())),
            ("stereo", patched(22, &2u16.to_le_bytes())),
            ("44.1 kHz", patched(24, &44_100u32.to_le_bytes())),
            ("byte rate", patched(28, &1u32.to_le_bytes())),
            ("block align", patched(32, &4u16.to_le_bytes())),
            ("8-bit", patched(34, &8u16.to_le_bytes())),
            ("data tag", patched(36, b"junk")),
            ("riff size", patched(4, &7u32.to_le_bytes())),
        ];
        for (name, wav) in cases {
            assert!(validate_wav(&wav).is_err(), "accepted: {name}");
        }
    }

    #[test]
    fn rejects_inconsistent_lengths_and_empty_audio() {
        // Declared data larger or smaller than what follows, and an odd byte count.
        assert!(validate_wav(&patched(40, &u32::MAX.to_le_bytes())).is_err());
        assert!(validate_wav(&patched(40, &10u32.to_le_bytes())).is_err());
        let mut odd = valid();
        odd.push(0);
        assert!(validate_wav(&odd).is_err());
        let mut truncated = valid();
        truncated.truncate(truncated.len() - 1);
        assert!(validate_wav(&truncated).is_err());
        // A header with no samples, and fewer bytes than a header.
        assert!(validate_wav(&encode_wav(&[])).is_err());
        assert!(validate_wav(&valid()[..20]).is_err());
        assert!(validate_wav(&[]).is_err());
    }

    #[test]
    fn rejects_oversized_audio_even_when_well_formed() {
        let big = encode_wav(&vec![1i16; MAX_WAV_BYTES / 2]);
        assert!(big.len() > MAX_WAV_BYTES);
        assert!(validate_wav(&big).unwrap_err().contains("larger"));
    }

    #[test]
    fn a_full_five_minutes_fits_the_cap() {
        let pcm = vec![0i16; (MAX_DURATION_SECS * u64::from(SAMPLE_RATE)) as usize];
        assert_eq!(validate_wav(&encode_wav(&pcm)), Ok(()));
    }
}
