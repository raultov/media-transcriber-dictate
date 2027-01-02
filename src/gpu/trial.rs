//! The trial itself, in a process of its own: a driver that crashes or hangs
//! takes only that process with it. It writes each step on its stdout, as a
//! line of JSON, for the process that started it.

use std::io::{BufRead, BufReader, Cursor, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use media_transcriber_core::{
    DecodeOptions, Engine, EngineConfig, Language, ModelLoad, ModelSpec, Pcm16kMono,
    PreviewOptions, SAMPLE_RATE, i16_to_f32,
};
use serde::{Deserialize, Serialize};

use crate::error::DictateError;

/// The opening of a speech by John F. Kennedy, of 1961 and in the public
/// domain: the sample of whisper.cpp.
const CLIP: &[u8] = include_bytes!("../../assets/jfk.wav");
pub const CLIP_SECS: u32 = 11;
/// How much of it is heard for the first words of a dictation, in samples.
const FIRST_WORDS: usize = 2 * SAMPLE_RATE as usize;
/// What it says.
pub const SAID: &str = "And so, my fellow Americans, ask not what your country can do for you, \
                        ask what you can do for your country.";
/// A trial that goes on for longer than this has hung.
const LONGEST: Duration = Duration::from_secs(600);
/// How long to wait for its process once it is killed: one hung in the driver
/// may never end.
const ENDING: Duration = Duration::from_secs(5);

/// What the trial tells as it goes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum Step {
    /// There is nothing to try.
    NoGpu,
    Device {
        name: String,
    },
    /// The GPU could not load the model, or had no memory to go on with it.
    Failed {
        why: String,
    },
    /// One of the things a dictation does is ready on the GPU: the driver
    /// compiles what each needs the first time.
    Compiled,
    /// What the GPU heard in the clip, and how long it took once its
    /// programs were compiled.
    Gpu {
        secs: f64,
        text: String,
    },
    /// The model is loaded on the CPU, whose turn it is.
    CpuReady,
    Cpu {
        secs: f64,
    },
}

/// Why there was no next step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// It takes too long.
    Slow,
    /// The process ended.
    Gone,
}

/// A trial in progress. Dropping it ends its process, and waits for that.
pub struct Trial {
    process: Child,
    steps: Receiver<Step>,
}

impl Trial {
    pub fn start(model: &Path) -> std::io::Result<Self> {
        let mut process = warm_up_with(model)?
            .arg("--trial")
            .stdout(Stdio::piped())
            .spawn()?;
        let (sender, steps) = mpsc::channel();
        if let Some(stdout) = process.stdout.take() {
            std::thread::spawn(move || listen(BufReader::new(stdout), &sender));
        }
        Ok(Self { process, steps })
    }

    pub fn next(&self, limit: Duration) -> Result<Step, Missing> {
        self.steps.recv_timeout(limit).map_err(|end| match end {
            RecvTimeoutError::Timeout => Missing::Slow,
            RecvTimeoutError::Disconnected => Missing::Gone,
        })
    }
}

/// Passes on the steps in `lines` until their end, or that of the trial.
fn listen(lines: impl BufRead, steps: &Sender<Step>) {
    let lines = lines.lines().map_while(Result::ok);
    let _ = lines
        .filter_map(|line| serde_json::from_str(&line).ok())
        .try_for_each(|step| steps.send(step));
}

impl Drop for Trial {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let until = Instant::now() + ENDING;
        while matches!(self.process.try_wait(), Ok(None)) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Tries the GPU with `model` and does not wait for what comes of it. The
/// process goes on if this one ends.
pub fn start_in_background(model: &Path) -> std::io::Result<()> {
    let mut command = warm_up_with(model)?;
    // Out of reach of what a terminal sends to its processes.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut process = command.spawn()?;
    // Or it would stay as a zombie when it ends.
    std::thread::spawn(move || process.wait());
    Ok(())
}

/// `media-dictate warm-up` with `model`, which reads and writes nothing.
fn warm_up_with(model: &Path) -> std::io::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(["warm-up", "--model"])
        .arg(model)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Or Windows opens a console for it.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    Ok(command)
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The trial: decodes the clip on the GPU and then on the CPU, as a dictation
/// would, and writes each step to `out`.
pub fn run(model: &Path, out: &mut impl Write) -> Result<(), DictateError> {
    std::thread::spawn(|| {
        std::thread::sleep(LONGEST);
        // Not `exit`, which waits for the driver to clean up.
        std::process::abort();
    });
    let model = ModelSpec {
        whisper: model.to_path_buf(),
        vad: None,
    };
    let clip = clip()?;
    let mut engine = Engine::new(EngineConfig::default());
    let Some(name) = super::name(engine.gpu()) else {
        return tell(out, &Step::NoGpu);
    };
    tell(out, &Step::Device { name })?;
    let failure = match engine.load(&model) {
        Ok(ModelLoad::Loaded { gpu_fallback, .. }) => gpu_fallback,
        Ok(_) => None,
        Err(e) => Some(e.to_string()),
    };
    if let Some(why) = failure {
        return tell(out, &Step::Failed { why });
    }
    let heard = dictate(&mut engine, &model, &clip, out);
    if heard.is_err() {
        // If there is no memory for it, this takes it to the CPU.
        engine.load(&model)?;
    }
    if !engine.gpu().uses_gpu() {
        let why = "something else took the memory of the GPU while it was tried";
        return tell(out, &Step::Failed { why: why.into() });
    }
    let (secs, text) = heard?;
    drop(engine);
    tell(out, &Step::Gpu { secs, text })?;

    let mut engine = Engine::new(EngineConfig {
        no_gpu: true,
        ..EngineConfig::default()
    });
    engine.load(&model)?;
    tell(out, &Step::CpuReady)?;
    let (secs, _) = transcribe(&mut engine, &model, &clip)?;
    tell(out, &Step::Cpu { secs })
}

/// All that a dictation does, and then its text once more: what it says and
/// how long it takes.
fn dictate(
    engine: &mut Engine,
    model: &ModelSpec,
    clip: &[f32],
    out: &mut impl Write,
) -> Result<(f64, String), DictateError> {
    transcribe(engine, model, clip)?;
    tell(out, &Step::Compiled)?;
    // Its words start with little speech, whose language is detected.
    let detect = Language::detect(&["en", "es"])?;
    let words = PreviewOptions::new(detect, media_transcriber_core::default_threads());
    for speech in [&clip[..FIRST_WORDS], clip] {
        let speech = Pcm16kMono::try_new(speech)?;
        engine.preview(model, speech, &words, &std::sync::Arc::default())?;
        tell(out, &Step::Compiled)?;
    }
    transcribe(engine, model, clip)
}

fn tell(out: &mut impl Write, step: &Step) -> Result<(), DictateError> {
    serde_json::to_writer(&mut *out, step).map_err(std::io::Error::from)?;
    writeln!(out)?;
    out.flush()?;
    Ok(())
}

fn transcribe(
    engine: &mut Engine,
    model: &ModelSpec,
    clip: &[f32],
) -> Result<(f64, String), DictateError> {
    let options = DecodeOptions {
        language: english()?,
        fit_window: true,
        ..DecodeOptions::default()
    };
    let started = Instant::now();
    let transcript = engine.transcribe(model, Pcm16kMono::try_new(clip)?, &options, None)?;
    Ok((started.elapsed().as_secs_f64(), transcript.plain_text()))
}

fn english() -> Result<Language, DictateError> {
    Ok(Language::parse(Some("en"))?)
}

fn clip() -> Result<Vec<f32>, DictateError> {
    let invalid = |e: hound::Error| DictateError::InvalidInput(e.to_string());
    let mut wav = hound::WavReader::new(Cursor::new(CLIP)).map_err(invalid)?;
    debug_assert_eq!(wav.spec().sample_rate, SAMPLE_RATE);
    wav.samples::<i16>()
        .map(|sample| sample.map(i16_to_f32).map_err(invalid))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_the_clip_is_what_the_engine_takes() {
        let wav = hound::WavReader::new(Cursor::new(CLIP)).unwrap();
        let spec = wav.spec();
        assert_eq!((spec.sample_rate, spec.channels), (SAMPLE_RATE, 1));
        assert_eq!(clip().unwrap().len(), (CLIP_SECS * SAMPLE_RATE) as usize);
    }

    #[test]
    fn test_steps_travel_as_lines() {
        let steps = [
            Step::NoGpu,
            Step::Device {
                name: "Radeon".into(),
            },
            Step::Compiled,
            Step::Gpu {
                secs: 0.25,
                text: "one\ntwo".into(),
            },
            Step::CpuReady,
            Step::Cpu { secs: 1.5 },
        ];
        let mut out = Vec::new();
        for step in &steps {
            tell(&mut out, step).unwrap();
        }
        // Whatever else is written there is left out.
        out.extend(b"driver: hello\n");
        let (sender, heard) = mpsc::channel();
        listen(out.as_slice(), &sender);
        assert_eq!(heard.try_iter().collect::<Vec<_>>(), steps);
    }

    #[cfg(unix)]
    #[test]
    fn test_a_dropped_trial_has_ended() {
        let process = Command::new("sleep").arg("60").spawn().unwrap();
        let id = process.id().to_string();
        let mut signal = Command::new("kill");
        let signal = signal.args(["-0", &id]).stderr(Stdio::null());
        let (_, steps) = mpsc::channel();
        let trial = Trial { process, steps };
        assert!(signal.status().unwrap().success());
        drop(trial);
        assert!(!signal.status().unwrap().success());
    }
}
