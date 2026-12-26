//! previewbench <model> <list.tsv>: what a live preview costs and how much its text loses.
//! For each `path<TAB>lang`, at each moment of AT seconds, transcribes what was said so far as the final pass does
//! (beam 5, whole window), and its last seconds as each preview configuration would.
//! CONFIGS is a list of `seconds:audio_ctx:beam`; T the threads. Prints TSV: lang, moment, config, ms, text, path.
use std::time::Instant;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};
fn run(ctx: &WhisperContext, pcm: &[f32], lang: &str, audio_ctx: i32, beam: i32, threads: i32, preview: bool) -> (String, u128) {
    let t = Instant::now();
    let mut state = ctx.create_state().unwrap();
    let mut p = FullParams::new(if beam > 1 { SamplingStrategy::BeamSearch { beam_size: beam, patience: -1.0 } } else { SamplingStrategy::Greedy { best_of: 1 } });
    p.set_language(Some(lang)); p.set_n_threads(threads); p.set_audio_ctx(audio_ctx); p.set_suppress_nst(true);
    p.set_print_progress(false); p.set_print_realtime(false); p.set_print_special(false); p.set_print_timestamps(false);
    if preview { p.set_no_timestamps(true); p.set_single_segment(true); p.set_temperature_inc(0.0); p.set_max_tokens(80); }
    state.full(p, pcm).unwrap();
    let text: String = state.as_iter().map(|s| s.to_str_lossy().unwrap().into_owned()).collect();
    (text.replace(['\t', '\n'], " ").trim().to_string(), t.elapsed().as_millis())
}
fn main() {
    let mut args = std::env::args().skip(1);
    let (model, list) = (args.next().unwrap(), args.next().unwrap());
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or(d.into());
    let threads: i32 = env("T", "4").parse().unwrap();
    let at: Vec<f32> = env("AT", "4 8 12").split(' ').map(|s| s.parse().unwrap()).collect();
    let configs: Vec<(f32, i32, i32)> = env("CONFIGS", "8:0:1 8:512:1").split(' ').map(|c| { let v: Vec<&str> = c.split(':').collect(); (v[0].parse().unwrap(), v[1].parse().unwrap(), v[2].parse().unwrap()) }).collect();
    let final_too = env("FINAL", "1") == "1";
    whisper_rs::install_logging_hooks();
    let ctx = WhisperContext::new_with_params(&model, WhisperContextParameters::default()).unwrap();
    for line in std::fs::read_to_string(list).unwrap().lines() {
        let (path, lang) = line.split_once('\t').unwrap();
        let pcm: Vec<f32> = hound::WavReader::open(path).unwrap().samples::<i16>().map(|s| f32::from(s.unwrap()) / 32768.0).collect();
        for &d in &at {
            let n = (d * 16000.0) as usize;
            if pcm.len() < n { continue; }
            if final_too { let (text, ms) = run(&ctx, &pcm[..n], lang, 0, 5, threads, false); println!("{lang}\t{d}\tfinal\t{ms}\t{text}\t{path}"); }
            for &(secs, audio_ctx, beam) in &configs {
                let from = n.saturating_sub((secs * 16000.0) as usize);
                let (text, ms) = run(&ctx, &pcm[from..n], lang, audio_ctx, beam, threads, true);
                println!("{lang}\t{d}\t{secs}:{audio_ctx}:{beam}\t{ms}\t{text}\t{path}");
            }
        }
    }
}
