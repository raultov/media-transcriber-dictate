//! Reads a WAV file that is already in the format Whisper decodes.

use std::path::Path;

use media_transcriber_core::{SAMPLE_RATE, i16_to_f32};

use crate::error::DictateError;

/// Reads a 16 kHz mono 16-bit PCM WAV file as normalised samples.
///
/// Nothing is resampled or mixed down: another format is refused with the
/// ffmpeg command that converts it, so the samples are exactly the ones
/// `media-transcriber-mcp` decodes after its own ffmpeg step.
pub fn read_pcm16k_mono(path: &Path) -> Result<Vec<f32>, DictateError> {
    let mut reader = hound::WavReader::open(path).map_err(|e| {
        DictateError::InvalidInput(format!("Cannot read the WAV file {path:?}: {e}"))
    })?;
    let spec = reader.spec();
    let expected = spec.sample_rate == SAMPLE_RATE
        && spec.channels == 1
        && spec.bits_per_sample == 16
        && spec.sample_format == hound::SampleFormat::Int;
    if !expected {
        return Err(DictateError::InvalidInput(format!(
            "{path:?} is {} Hz, {} channel(s), {}-bit {:?}; expected {SAMPLE_RATE} Hz mono 16-bit PCM. \
             Convert it with: ffmpeg -i <input> -ar {SAMPLE_RATE} -ac 1 -c:a pcm_s16le <output>.wav",
            spec.sample_rate, spec.channels, spec.bits_per_sample, spec.sample_format
        )));
    }
    reader
        .samples::<i16>()
        .map(|s| s.map(i16_to_f32))
        .collect::<Result<Vec<f32>, _>>()
        .map_err(|e| DictateError::InvalidInput(format!("Cannot read samples from {path:?}: {e}")))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Writes `samples` as a WAV file with the given rate and channels.
    pub(crate) fn write_wav(path: &Path, sample_rate: u32, channels: u16, samples: &[i16]) {
        let spec = hound::WavSpec {
            channels,
            sample_rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for &s in samples {
            writer.write_sample(s).unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn test_reads_and_normalises_16k_mono() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.wav");
        write_wav(&path, 16_000, 1, &[i16::MIN, 0, i16::MAX]);
        assert_eq!(
            read_pcm16k_mono(&path).unwrap(),
            [-1.0, 0.0, 32767.0 / 32768.0]
        );
    }

    #[test]
    fn test_refuses_other_formats_with_the_conversion_command() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cd.wav");
        write_wav(&path, 44_100, 2, &[0; 8]);
        let err = read_pcm16k_mono(&path).unwrap_err();
        assert!(matches!(err, DictateError::InvalidInput(_)), "{err:?}");
        let message = err.to_string();
        assert!(message.contains("44100 Hz, 2 channel(s)"), "{message}");
        assert!(
            message.contains("ffmpeg -i <input> -ar 16000 -ac 1"),
            "{message}"
        );
    }

    #[test]
    fn test_missing_file() {
        let err = read_pcm16k_mono(Path::new("/nope/missing.wav")).unwrap_err();
        assert!(matches!(err, DictateError::InvalidInput(_)), "{err:?}");
        assert!(err.to_string().contains("missing.wav"));
    }
}
