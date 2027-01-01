//! Whether a model is decoded on the GPU: only where it is faster than the
//! CPU.
//!
//! That is not always so. A small GPU that also draws the desktop takes
//! several times as long as the CPU, and a bad driver writes nonsense, hangs
//! or crashes. So dictations run on the CPU until `media-dictate warm-up` has
//! tried the GPU with their model, once, in a process of its own, and what
//! came of it is remembered.
//!
//! That also spares a dictation the longest wait: the first time, the driver
//! takes 5 to 10 s to compile the programs of the GPU. Then it keeps them,
//! and a new process has the GPU ready in some 0.3 s, while the user speaks.

use std::fs::{File, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use media_transcriber_core::{Backend, Engine, GpuSettings};
use serde::{Deserialize, Serialize};

use crate::error::DictateError;
use crate::models;

mod trial;
use trial::{CLIP_SECS, Missing, SAID, Step, Trial};
pub use trial::{run as run_trial, start_in_background};

/// The longest the GPU may take over each step of the trial. Compiling the
/// programs of them all takes some 15 s with the largest model, and minutes
/// while something else uses every core.
const GPU_LIMIT: Duration = Duration::from_secs(120);
/// The longest it may take to load the model on the CPU.
const LOAD_LIMIT: Duration = Duration::from_secs(60);
/// The CPU gets as long as the GPU took, and this at least: beyond it, it
/// has lost.
const CPU_LEAST: Duration = Duration::from_secs(2);
/// How long a failure of the GPU is remembered when something else may have
/// caused it, by taking all its memory or every core.
const FAILURE_LASTS: Duration = Duration::from_secs(24 * 60 * 60);
/// How long when it is its own: it crashed, or got the words wrong. Trying it
/// again may freeze the desktop that it draws, and only another driver helps.
const FAULT_LASTS: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// What is remembered from when a trial gets to the GPU until it ends.
const UNFINISHED: &str =
    "the trial of the GPU has not ended; `media-dictate warm-up --again` repeats it";
/// How long, if it never does. Claude Code, for one, ends it when it is closed.
const UNFINISHED_LASTS: Duration = Duration::from_secs(60 * 60);

/// What to decode a model on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    Cpu,
    /// The GPU, by its name: another one was not tried.
    Gpu(String),
    /// The CPU, until the GPU is tried.
    Untried,
}

/// What came of trying the GPU with a model.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    /// Whether the model is decoded on the GPU.
    pub gpu: bool,
    /// The GPU that was tried.
    pub device: Option<String>,
    /// The seconds each took over the same speech. The CPU has none when it
    /// was stopped, long after the GPU had finished.
    pub gpu_secs: Option<f64>,
    pub cpu_secs: Option<f64>,
    /// Why the GPU is of no use, unless it is only slower.
    pub problem: Option<String>,
    /// Whether that is the fault of the GPU, or of its driver.
    #[serde(default)]
    pub faulty: bool,
}

impl Verdict {
    /// The CPU, whatever the GPU may do.
    pub fn cpu(problem: &str) -> Self {
        Self::default().because(problem)
    }

    fn because(self, problem: impl Into<String>) -> Self {
        Self {
            gpu: false,
            problem: Some(problem.into()),
            ..self
        }
    }

    fn at_fault(self, problem: &str) -> Self {
        Self {
            faulty: true,
            ..self.because(problem)
        }
    }

    /// For a trial on `device` that may never end: the GPU may take the desktop
    /// down with it, or freeze the computer. But it is only at fault if the one
    /// `before` did not end either, as anyone may cut a trial short.
    fn unfinished(device: &str, before: Option<&Self>) -> Self {
        let verdict = Self {
            device: Some(device.to_string()),
            ..Self::default()
        };
        let did_not_end = |before: &Self| before.problem.as_deref() == Some(UNFINISHED);
        if before.is_some_and(|before| before.is_of(device) && did_not_end(before)) {
            verdict.at_fault(UNFINISHED)
        } else {
            verdict.because(UNFINISHED)
        }
    }

    fn is_of(&self, device: &str) -> bool {
        self.device.as_deref() == Some(device)
    }

    /// How long it stands.
    fn lasts(&self) -> Duration {
        match (self.problem.as_deref(), self.faulty) {
            (None, _) => Duration::MAX,
            (Some(_), true) => FAULT_LASTS,
            (Some(UNFINISHED), false) => UNFINISHED_LASTS,
            (Some(_), false) => FAILURE_LASTS,
        }
    }
}

impl std::fmt::Display for Verdict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let device = self.device.as_deref().unwrap_or("the GPU");
        let speech = format!("for {CLIP_SECS} s of speech");
        match (&self.problem, self.gpu_secs, self.cpu_secs) {
            (Some(problem), ..) => write!(f, "CPU: {problem}"),
            (None, Some(gpu), None) => {
                write!(f, "{device}: {gpu:.2} s {speech}, and the CPU far more")
            }
            (None, Some(gpu), Some(cpu)) if self.gpu => {
                write!(f, "{device}: {gpu:.2} s {speech}, and the CPU {cpu:.2} s")
            }
            (None, Some(gpu), Some(cpu)) => {
                write!(f, "CPU: {cpu:.2} s {speech}, and {device} {gpu:.2} s")
            }
            (None, None, _) => write!(f, "CPU"),
        }
    }
}

/// What is remembered of a trial. Another version of this tool may do better
/// or worse, and has the programs of the GPU compiled anew, so it tries again.
#[derive(Debug, Serialize, Deserialize)]
struct Record {
    version: String,
    /// The size of the model file, to tell another one with its name.
    size: u64,
    #[serde(flatten)]
    verdict: Verdict,
}

/// Where the trials are remembered, one file per model.
#[derive(Debug, Clone)]
struct Records {
    dir: PathBuf,
}

impl Records {
    /// In this tool's own cache. `None` without a home directory.
    fn open() -> Option<Self> {
        let cache = models::search_dirs().into_iter().next()?;
        Some(Self {
            dir: cache.join("gpu"),
        })
    }

    fn file(&self, model: &Path, extension: &str) -> PathBuf {
        let name = models::file_label(model);
        self.dir.join(format!("{name}.{extension}"))
    }

    /// `None` when there was no trial that still counts, and after a process
    /// died on the GPU.
    fn read(&self, model: &Path) -> Option<Verdict> {
        if self.left_behind(model).is_some() {
            return None;
        }
        let verdict = self.last(model)?;
        let file = std::fs::metadata(self.file(model, "json")).ok()?;
        let age = file.modified().ok()?.elapsed();
        let stale = age.is_ok_and(|age| age > verdict.lasts());
        (!stale).then_some(verdict)
    }

    /// What came of the last trial, even if it was long ago.
    fn last(&self, model: &Path) -> Option<Verdict> {
        let file = std::fs::read(self.file(model, "json")).ok()?;
        let record: Record = serde_json::from_slice(&file).ok()?;
        let same = record.version == env!("CARGO_PKG_VERSION")
            && record.size == std::fs::metadata(model).ok()?.len();
        same.then_some(record.verdict)
    }

    /// Whole or not at all: another process may be reading it. And on the disk
    /// before it returns: the GPU may freeze the computer next.
    fn write(&self, model: &Path, verdict: &Verdict) -> std::io::Result<()> {
        let record = Record {
            version: env!("CARGO_PKG_VERSION").to_string(),
            size: std::fs::metadata(model)?.len(),
            verdict: verdict.clone(),
        };
        let partial = self.file(model, &format!("part-{}", std::process::id()));
        let mut file = File::create(&partial)?;
        file.write_all(&serde_json::to_vec(&record)?)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(partial, self.file(model, "json"))?;
        // The name too, where a directory can be opened.
        let _ = File::open(&self.dir).and_then(|dir| dir.sync_all());
        if let Some(mark) = self.left_behind(model) {
            let _ = std::fs::remove_file(mark);
        }
        Ok(())
    }

    /// The mark of a process that died with `model` in use on the GPU: no one
    /// holds it, unlike that of a process that is still at it.
    fn left_behind(&self, model: &Path) -> Option<PathBuf> {
        let mark = self.file(model, IN_USE);
        let held = File::open(&mark).ok()?.try_lock();
        // It may have been taken away since it was opened.
        let left = !matches!(held, Err(TryLockError::WouldBlock)) && mark.exists();
        left.then_some(mark)
    }

    fn choose(&self, model: &Path) -> Choice {
        match self.read(model) {
            None => Choice::Untried,
            Some(Verdict {
                gpu: true,
                device: Some(device),
                ..
            }) => Choice::Gpu(device),
            Some(_) => Choice::Cpu,
        }
    }

    /// Waits for any other process that is trying this model. The lock lasts
    /// as long as the file is open.
    fn lock(&self, model: &Path) -> std::io::Result<File> {
        std::fs::create_dir_all(&self.dir)?;
        let file = File::create(self.file(model, "lock"))?;
        file.lock()?;
        Ok(file)
    }

    /// Tries the GPU with `model`, unless what is known of it still stands.
    fn try_out(&self, model: &Path, again: bool) -> std::io::Result<Verdict> {
        let _lock = self.lock(model)?;
        let known = self.read(model).filter(|_| !again);
        let trial = Trial::start(model)?;
        let verdict = self.watch(model, known.as_ref(), |limit| trial.next(limit));
        // Before anyone knows: until its process ends, NVIDIA's driver keeps
        // what it compiled locked, and a dictation would compile it all again.
        drop(trial);
        self.settle(model, known.as_ref(), &verdict)?;
        Ok(verdict)
    }

    /// Judges a trial, and leaves written that it has not ended as soon as it
    /// gets to a GPU that is not the `known` one. Or nothing would be if that
    /// took this process down, and it would go the same way each time.
    fn watch(
        &self,
        model: &Path,
        known: Option<&Verdict>,
        mut next: impl FnMut(Duration) -> Result<Step, Missing>,
    ) -> Verdict {
        let before = self.last(model);
        judge(known, |limit| {
            let step = next(limit);
            if let Ok(Step::Device { name }) = &step
                && !known.is_some_and(|known| known.is_of(name))
            {
                // If it cannot be written, neither can the verdict, which tells.
                let _ = self.write(model, &Verdict::unfinished(name, before.as_ref()));
            }
            step
        })
    }

    /// Remembers `verdict`, unless it is what was `known`: that keeps its date,
    /// or a failure would last for as long as the clients are opened every day.
    fn settle(
        &self,
        model: &Path,
        known: Option<&Verdict>,
        verdict: &Verdict,
    ) -> std::io::Result<()> {
        if known == Some(verdict) {
            return Ok(());
        }
        self.write(model, verdict)
    }
}

/// Extension of the file that is there while a model is in use on the GPU.
const IN_USE: &str = "in-use";

/// A model in use on the GPU, by this process. If it dies meanwhile, the file
/// stays behind, and the GPU is not used again until another trial.
#[derive(Debug)]
pub struct InUse {
    mark: PathBuf,
    /// Locked, which ends with the process.
    _held: File,
}

impl InUse {
    /// `None` when `engine` decodes on the CPU.
    pub fn new(engine: &Engine, model: &Path) -> Option<Self> {
        if !engine.gpu().uses_gpu() {
            return None;
        }
        Self::mark(&Records::open()?, model)
    }

    fn mark(records: &Records, model: &Path) -> Option<Self> {
        let mark = records.file(model, IN_USE);
        let mut options = File::options();
        options.write(true).create(true).truncate(false);
        let held = options.open(&mark).ok()?;
        // Shared: there may be a dictation in another window too.
        held.lock_shared().ok()?;
        Some(Self { mark, _held: held })
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.mark);
    }
}

/// What to decode `model` on.
pub fn choose(model: &Path) -> Choice {
    if !Backend::compiled().is_gpu() {
        return Choice::Cpu;
    }
    Records::open().map_or(Choice::Cpu, |records| records.choose(model))
}

/// The GPU in `settings`: the name its driver gives it, or its backend's.
pub fn name(settings: GpuSettings) -> Option<String> {
    let backend = || settings.backend.name().to_string();
    settings
        .uses_gpu()
        .then(|| settings.device_name().unwrap_or_else(backend))
}

/// Leaves the GPU untried with `model`: it failed, or it is another one.
pub fn forget(model: &Path) {
    if let Some(records) = Records::open() {
        let _ = std::fs::remove_file(records.file(model, "json"));
    }
}

/// Tries the GPU with `model` and remembers whether to use it. The same GPU
/// is not tried twice, unless `again`.
pub fn warm_up(model: &Path, again: bool) -> Result<Verdict, DictateError> {
    if !Backend::compiled().is_gpu() {
        return Ok(Verdict::cpu("built without GPU support"));
    }
    let records = Records::open()
        .ok_or_else(|| DictateError::Trial(std::io::Error::other("there is no home directory")))?;
    records.try_out(model, again).map_err(DictateError::Trial)
}

/// Follows a trial and decides. `next` waits for its next step, and `known`
/// is what came of the last one: it stands while the GPU is the same.
fn judge(
    known: Option<&Verdict>,
    mut next: impl FnMut(Duration) -> Result<Step, Missing>,
) -> Verdict {
    let mut verdict = Verdict::default();
    let mut limit = GPU_LIMIT;
    loop {
        match next(limit) {
            Ok(Step::NoGpu) => return verdict.because("no GPU was found"),
            Ok(Step::Device { name }) => {
                if let Some(known) = known.filter(|known| known.is_of(&name)) {
                    return known.clone();
                }
                verdict.device = Some(name);
            }
            Ok(Step::Compiled) => {}
            Ok(Step::Failed { why }) => return verdict.because(why),
            Ok(Step::Gpu { secs, text }) => {
                if !is_what_was_said(&text) {
                    return verdict.at_fault("the GPU got the words wrong");
                }
                verdict.gpu = true;
                verdict.gpu_secs = Some(secs);
                limit = LOAD_LIMIT;
            }
            Ok(Step::CpuReady) => {
                let gpu_secs = verdict.gpu_secs.unwrap_or_default();
                limit = Duration::from_secs_f64(gpu_secs).max(CPU_LEAST);
            }
            Ok(Step::Cpu { secs }) => {
                verdict.gpu = verdict.gpu_secs.is_some_and(|gpu_secs| gpu_secs < secs);
                verdict.cpu_secs = Some(secs);
                return verdict;
            }
            // The CPU is still at it.
            Err(_) if verdict.gpu => return verdict,
            Err(Missing::Slow) => {
                let secs = GPU_LIMIT.as_secs();
                return verdict.because(format!("the GPU took over {secs} s"));
            }
            Err(Missing::Gone) => {
                return verdict.at_fault("trying the GPU ended badly: its driver may be at fault");
            }
        }
    }
}

/// Whether `text` is the speech of the trial, give or take a few words. A
/// faulty driver leaves out most of it, or writes the same over and over.
fn is_what_was_said(text: &str) -> bool {
    let words = |text: &str| -> Vec<String> {
        text.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_string)
            .collect()
    };
    let (said, heard) = (words(SAID), words(text));
    let missing = said.iter().filter(|word| !heard.contains(word)).count();
    missing * 5 <= said.len() && heard.len().abs_diff(said.len()) * 5 <= said.len()
}

/// What `model` is decoded on and why, in a few words. `wanted` is whether
/// the settings allow the GPU.
pub fn describe(wanted: bool, model: Option<&Path>) -> String {
    if !wanted || !Backend::compiled().is_gpu() {
        return GpuSettings::from_flags(true, 0).describe();
    }
    let records = Records::open();
    let verdict = model.and_then(|model| records?.read(model));
    verdict.map_or_else(
        || "CPU, until the GPU is tried with this model: `media-dictate warm-up`".to_string(),
        |verdict| verdict.to_string(),
    )
}

#[cfg(test)]
mod tests;
