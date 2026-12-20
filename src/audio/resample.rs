//! Converts mono audio at the device's rate to the 16 kHz Whisper decodes.

use media_transcriber_core::SAMPLE_RATE;
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Indexing, Resampler};

/// Input frames per resampler call, about 21 ms at 48 kHz. The resampler
/// rounds it to a multiple of its block size.
const CHUNK_FRAMES: usize = 1024;

/// The resampler could not be built or failed while running.
#[derive(Debug, thiserror::Error)]
#[error("Cannot convert the audio to {SAMPLE_RATE} Hz: {0}")]
pub struct ResampleError(String);

/// Streaming conversion of mono audio to 16 kHz.
///
/// The audio can be pushed in blocks of any size as it is captured; the
/// result is the same as converting it in one go. [`To16k::finish`] flushes
/// the filter, so the last syllable is kept, and trims the output to the
/// length of the input, without the filter's delay at the start.
pub struct To16k {
    input_rate: u32,
    /// `None` when the input already is 16 kHz.
    fft: Option<FftState>,
    frames_in: u64,
    frames_out: u64,
}

struct FftState {
    resampler: Fft<f32>,
    /// Input not processed yet, shorter than one chunk between calls.
    pending: Vec<f32>,
    /// Output of one call.
    chunk_out: Vec<f32>,
    /// Output frames still to drop: the filter's delay.
    skip: usize,
}

impl To16k {
    pub fn new(input_rate: u32) -> Result<Self, ResampleError> {
        let fft = if input_rate == SAMPLE_RATE {
            None
        } else {
            let resampler = Fft::<f32>::new(
                usize::try_from(input_rate).map_err(|e| ResampleError(e.to_string()))?,
                SAMPLE_RATE as usize,
                CHUNK_FRAMES,
                1,
                FixedSync::Input,
            )
            .map_err(|e| ResampleError(e.to_string()))?;
            Some(FftState {
                pending: Vec::with_capacity(2 * resampler.input_frames_max()),
                chunk_out: vec![0.0; resampler.output_frames_max()],
                skip: resampler.output_delay(),
                resampler,
            })
        };
        Ok(Self {
            input_rate,
            fft,
            frames_in: 0,
            frames_out: 0,
        })
    }

    /// Converts `input` and appends what is ready to `out`.
    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<(), ResampleError> {
        self.frames_in += input.len() as u64;
        let before = out.len();
        match &mut self.fft {
            None => out.extend_from_slice(input),
            Some(state) => state.push(input, out)?,
        }
        self.frames_out += (out.len() - before) as u64;
        Ok(())
    }

    /// Flushes the filter into `out`, which then holds exactly the frames of
    /// the input converted to 16 kHz, together with what [`To16k::push`]
    /// appended.
    pub fn finish(mut self, out: &mut Vec<f32>) -> Result<(), ResampleError> {
        let expected = expected_frames(self.frames_in, self.input_rate);
        if let Some(state) = &mut self.fft {
            let before = out.len();
            state.flush(expected.saturating_sub(self.frames_out), out)?;
            self.frames_out += (out.len() - before) as u64;
        }
        let surplus = usize::try_from(self.frames_out.saturating_sub(expected)).unwrap_or(0);
        out.truncate(out.len().saturating_sub(surplus));
        Ok(())
    }
}

/// Frames that `frames_in` at `input_rate` last at 16 kHz, rounded.
pub fn expected_frames(frames_in: u64, input_rate: u32) -> u64 {
    let rate = u128::from(input_rate.max(1));
    let frames = (u128::from(frames_in) * u128::from(SAMPLE_RATE) + rate / 2) / rate;
    u64::try_from(frames).unwrap_or(u64::MAX)
}

impl FftState {
    fn push(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<(), ResampleError> {
        self.pending.extend_from_slice(input);
        let mut offset = 0;
        loop {
            let needed = self.resampler.input_frames_next();
            if self.pending.len() - offset < needed {
                break;
            }
            let indexing = Indexing {
                input_offset: offset,
                ..Indexing::new()
            };
            self.process(&indexing, out)?;
            offset += needed;
        }
        self.pending.drain(..offset);
        Ok(())
    }

    /// Processes what is pending as a last, partial chunk, then silence
    /// until `missing` more frames have come out.
    fn flush(&mut self, missing: u64, out: &mut Vec<f32>) -> Result<(), ResampleError> {
        let needed = self.resampler.input_frames_next();
        let partial = self.pending.len();
        self.pending.resize(needed.max(partial), 0.0);
        let mut produced = 0_u64;
        let mut partial_len = Some(partial);
        // Each silent chunk yields about one output chunk, so this bounds the
        // loop even if the resampler reported a delay it does not have.
        let max_calls = 3
            + self.skip / self.chunk_out.len().max(1)
            + 2 * (missing as usize) / self.chunk_out.len().max(1);
        for _ in 0..max_calls {
            if produced >= missing {
                break;
            }
            let indexing = Indexing {
                partial_len,
                ..Indexing::new()
            };
            let before = out.len();
            self.process(&indexing, out)?;
            produced += (out.len() - before) as u64;
            partial_len = Some(0);
        }
        self.pending.clear();
        Ok(())
    }

    /// One resampler call; appends its output to `out`, minus the delay.
    fn process(&mut self, indexing: &Indexing, out: &mut Vec<f32>) -> Result<(), ResampleError> {
        let error = |e: &dyn std::fmt::Display| ResampleError(e.to_string());
        let frames_in = self.pending.len();
        let input =
            InterleavedSlice::new(&self.pending[..], 1, frames_in).map_err(|e| error(&e))?;
        let capacity = self.chunk_out.len();
        let mut output = InterleavedSlice::new_mut(&mut self.chunk_out[..], 1, capacity)
            .map_err(|e| error(&e))?;
        let (_, written) = self
            .resampler
            .process_into_buffer(&input, &mut output, Some(indexing))
            .map_err(|e| error(&e))?;
        let dropped = self.skip.min(written);
        self.skip -= dropped;
        out.extend_from_slice(&self.chunk_out[dropped..written]);
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::f32::consts::TAU;

    /// `secs` of a sine at `freq` Hz and amplitude `amp`, sampled at `rate`.
    pub(crate) fn sine(rate: u32, freq: f32, amp: f32, secs: f32) -> Vec<f32> {
        let frames = (secs * rate as f32).round() as usize;
        (0..frames)
            .map(|i| amp * (TAU * freq * i as f32 / rate as f32).sin())
            .collect()
    }

    pub(crate) fn rms(samples: &[f32]) -> f32 {
        if samples.is_empty() {
            return 0.0;
        }
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    /// Converts `input` pushed in blocks of `block` frames.
    fn convert(rate: u32, input: &[f32], block: usize) -> Vec<f32> {
        let mut resampler = To16k::new(rate).unwrap();
        let mut out = Vec::new();
        for chunk in input.chunks(block.max(1)) {
            resampler.push(chunk, &mut out).unwrap();
        }
        resampler.finish(&mut out).unwrap();
        out
    }

    const RATES: [u32; 6] = [8_000, 16_000, 22_050, 32_000, 44_100, 48_000];

    #[test]
    fn test_length_is_exact_at_every_rate() {
        for rate in RATES {
            for secs in [0.01, 1.0, 2.5] {
                let input = sine(rate, 440.0, 0.5, secs);
                let out = convert(rate, &input, 480);
                assert_eq!(
                    out.len() as u64,
                    expected_frames(input.len() as u64, rate),
                    "{rate} Hz, {secs} s"
                );
            }
        }
    }

    #[test]
    fn test_amplitude_and_range_are_kept() {
        for rate in RATES {
            let out = convert(rate, &sine(rate, 440.0, 0.5, 1.0), 1000);
            // Away from the edges, where the filter fades in and out.
            let middle = &out[1_600..out.len() - 1_600];
            let expected = 0.5 / 2_f32.sqrt();
            assert!(
                (rms(middle) - expected).abs() < 0.01,
                "{rate} Hz: rms {}",
                rms(middle)
            );
            assert!(
                out.iter().all(|s| s.is_finite() && s.abs() <= 0.55),
                "{rate} Hz"
            );
        }
    }

    #[test]
    fn test_output_lines_up_with_the_input() {
        // Silence, then a tone from 0.5 s: the tone starts at 0.5 s in the
        // output too, so the filter delay was trimmed.
        for rate in [44_100, 48_000] {
            let mut input = vec![0.0; rate as usize / 2];
            input.extend(sine(rate, 1_000.0, 0.5, 0.5));
            let out = convert(rate, &input, 512);
            let onset = out.iter().position(|s| s.abs() > 0.1).unwrap();
            assert!(
                onset.abs_diff(8_000) <= 32,
                "{rate} Hz: tone starts at {onset}"
            );
        }
    }

    #[test]
    fn test_the_end_of_the_audio_is_kept() {
        // A tone only in the last 50 ms: its energy is in the last 50 ms of
        // the output, not lost in the filter.
        for rate in [44_100, 48_000] {
            let mut input = vec![0.0; rate as usize];
            input.extend(sine(rate, 1_000.0, 0.5, 0.05));
            let out = convert(rate, &input, 700);
            let tail = &out[out.len() - 800..];
            assert!(rms(tail) > 0.3, "{rate} Hz: tail rms {}", rms(tail));
        }
    }

    #[test]
    fn test_block_size_does_not_change_the_result() {
        for rate in [44_100, 48_000] {
            let input = sine(rate, 300.0, 0.4, 1.3);
            let whole = convert(rate, &input, input.len());
            for block in [1, 7, 441, 1_024, 4_800] {
                assert_eq!(
                    convert(rate, &input, block),
                    whole,
                    "{rate} Hz, blocks of {block}"
                );
            }
        }
    }

    #[test]
    fn test_16k_passes_through_unchanged() {
        let input = sine(16_000, 440.0, 0.5, 0.3);
        assert_eq!(convert(16_000, &input, 333), input);
    }

    #[test]
    fn test_empty_input_gives_nothing() {
        assert!(convert(48_000, &[], 100).is_empty());
    }

    #[test]
    fn test_expected_frames_rounds() {
        assert_eq!(expected_frames(48_000, 48_000), 16_000);
        assert_eq!(expected_frames(44_100, 44_100), 16_000);
        assert_eq!(expected_frames(1, 48_000), 0);
        assert_eq!(expected_frames(2, 48_000), 1);
        assert_eq!(expected_frames(u64::MAX, 8_000), u64::MAX);
    }
}
