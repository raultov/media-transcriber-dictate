//! Audio input: the microphone, and WAV files for diagnostics.

pub mod capture;
pub mod mic;
pub mod playback;
pub mod resample;
#[cfg(test)]
pub mod synthetic;
pub mod wav;
