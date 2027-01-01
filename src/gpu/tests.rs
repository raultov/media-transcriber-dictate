use super::*;

/// Judges a trial that takes these steps and then ends like `end`.
fn after(steps: Vec<Step>, end: Missing) -> Verdict {
    judge_knowing(None, steps, end)
}

fn judge_knowing(known: Option<&Verdict>, steps: Vec<Step>, end: Missing) -> Verdict {
    let mut steps = steps.into_iter();
    judge(known, |_| steps.next().ok_or(end))
}

fn device(name: &str) -> Step {
    Step::Device { name: name.into() }
}

fn gpu(secs: f64) -> Step {
    Step::Gpu {
        secs,
        text: SAID.to_uppercase(),
    }
}

fn whole_trial(gpu_secs: f64, cpu_secs: f64) -> Vec<Step> {
    vec![
        device("Radeon"),
        gpu(gpu_secs),
        Step::CpuReady,
        Step::Cpu { secs: cpu_secs },
    ]
}

#[test]
fn test_the_faster_one_is_chosen() {
    let fast = after(whole_trial(0.09, 0.34), Missing::Gone);
    assert!(fast.gpu);
    assert_eq!(
        fast.to_string(),
        "Radeon: 0.09 s for 11 s of speech, and the CPU 0.34 s"
    );
    let slow = after(whole_trial(1.2, 0.34), Missing::Gone);
    assert!(!slow.gpu);
    assert_eq!(
        slow.to_string(),
        "CPU: 0.34 s for 11 s of speech, and Radeon 1.20 s"
    );
}

#[test]
fn test_the_cpu_need_not_finish_to_lose() {
    let mut limits = Vec::new();
    let mut steps = vec![device("Radeon"), gpu(3.0), Step::CpuReady].into_iter();
    let verdict = judge(None, |limit| {
        limits.push(limit);
        steps.next().ok_or(Missing::Slow)
    });
    assert!(verdict.gpu);
    assert_eq!(verdict.cpu_secs, None);
    assert!(verdict.to_string().ends_with("and the CPU far more"));
    // As long as the GPU took.
    assert_eq!(limits.last(), Some(&Duration::from_secs(3)));
}

#[test]
fn test_what_the_driver_compiles_is_timed_apart() {
    let mut limits = Vec::new();
    let steps = vec![device("Radeon"), Step::Compiled, Step::Compiled, gpu(3.0)];
    let mut steps = steps.into_iter();
    let verdict = judge(None, |limit| {
        limits.push(limit);
        steps.next().ok_or(Missing::Slow)
    });
    assert!(verdict.gpu);
    assert_eq!(limits, [[GPU_LIMIT; 4].as_slice(), &[LOAD_LIMIT]].concat());
}

#[test]
fn test_a_gpu_that_fails_is_not_used() {
    let wrong = Step::Gpu {
        secs: 0.01,
        text: "!!!!!!!!".into(),
    };
    let failed = Step::Failed {
        why: "too little memory".into(),
    };
    let here = || device("Radeon");
    for (steps, end, problem, lasts) in [
        (
            vec![Step::NoGpu],
            Missing::Gone,
            "no GPU was found",
            FAILURE_LASTS,
        ),
        (
            vec![here(), wrong],
            Missing::Gone,
            "the words wrong",
            FAULT_LASTS,
        ),
        (
            vec![here(), failed],
            Missing::Gone,
            "too little memory",
            FAILURE_LASTS,
        ),
        // A busy computer does that too, while the programs are compiled.
        (vec![here()], Missing::Slow, "over 120 s", FAILURE_LASTS),
        (vec![here()], Missing::Gone, "ended badly", FAULT_LASTS),
        (vec![], Missing::Gone, "ended badly", FAULT_LASTS),
    ] {
        let verdict = after(steps, end);
        assert!(!verdict.gpu, "{verdict:?}");
        assert_eq!(verdict.lasts(), lasts, "{verdict:?}");
        let text = verdict.to_string();
        assert!(
            text.starts_with("CPU: ") && text.contains(problem),
            "{text}"
        );
    }
}

#[test]
fn test_the_same_gpu_is_not_tried_twice() {
    let known = after(whole_trial(1.2, 0.34), Missing::Gone);
    let again = |steps| judge_knowing(Some(&known), steps, Missing::Gone);
    // Whatever else the trial has to say.
    assert_eq!(again(vec![device("Radeon"), gpu(0.01)]), known);
    // Another one in its place, or none.
    let mut steps = whole_trial(0.09, 0.34);
    steps[0] = device("GeForce");
    let other = again(steps);
    assert_eq!(
        (other.gpu, other.device.as_deref()),
        (true, Some("GeForce"))
    );
    assert!(again(vec![Step::NoGpu]).problem.is_some());
}

#[test]
fn test_the_text_need_not_be_perfect() {
    assert!(is_what_was_said(SAID));
    assert!(is_what_was_said(
        "And so my fellow American ask not what your country can do for you, ask what you can do for your country"
    ));
    let half = &SAID[..SAID.len() / 2];
    for text in ["", half, &format!("{SAID} {SAID}"), "ask ask ask ask ask"] {
        assert!(!is_what_was_said(text), "{text}");
    }
}

/// A place to remember trials, and a model file.
fn records() -> (tempfile::TempDir, Records, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let records = Records {
        dir: dir.path().join("gpu"),
    };
    let model = dir.path().join("ggml-base.bin");
    std::fs::write(&model, b"weights").unwrap();
    drop(records.lock(&model).unwrap());
    (dir, records, model)
}

#[test]
fn test_a_trial_is_remembered_for_this_version_and_file() {
    let (dir, records, model) = records();
    assert_eq!(records.read(&model), None);
    let verdict = after(whole_trial(0.25, 1.0), Missing::Gone);
    records.write(&model, &verdict).unwrap();
    assert_eq!(records.read(&model), Some(verdict));
    assert_eq!(records.read(&dir.path().join("ggml-small.bin")), None);

    // Another file with its name.
    std::fs::write(&model, b"other weights").unwrap();
    assert_eq!(records.read(&model), None);
    std::fs::write(&model, b"weights").unwrap();
    assert!(records.read(&model).is_some());
    // Another version.
    let file = records.file(&model, "json");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace(env!("CARGO_PKG_VERSION"), "0.0.1")).unwrap();
    assert_eq!(records.read(&model), None);
    std::fs::write(&file, "{").unwrap();
    assert_eq!(records.read(&model), None);
}

/// Remembers `verdict` as if it had been written that long ago.
fn write_ago(records: &Records, model: &Path, verdict: &Verdict, ago: Duration) {
    records.write(model, verdict).unwrap();
    let file = File::options()
        .write(true)
        .open(records.file(model, "json"))
        .unwrap();
    file.set_modified(std::time::SystemTime::now() - ago)
        .unwrap();
}

#[test]
fn test_a_failure_is_not_remembered_for_ever() {
    let (_dir, records, model) = records();
    const DAY: Duration = Duration::from_secs(24 * 60 * 60);
    let chosen = |verdict: &Verdict, days: u32| {
        write_ago(&records, &model, verdict, DAY * days);
        records.choose(&model)
    };
    let no_memory = Step::Failed {
        why: "too little memory".into(),
    };
    let full = after(vec![device("Radeon"), no_memory], Missing::Gone);
    assert_eq!(chosen(&full, 0), Choice::Cpu);
    assert_eq!(chosen(&full, 2), Choice::Untried);
    // For longer when the GPU is at fault.
    let crashed = after(vec![device("Radeon")], Missing::Gone);
    assert_eq!(chosen(&crashed, 29), Choice::Cpu);
    assert_eq!(chosen(&crashed, 31), Choice::Untried);
    // One that is only slower stays so.
    let slow = after(whole_trial(1.2, 0.34), Missing::Gone);
    assert_eq!(chosen(&slow, 365), Choice::Cpu);
}

/// Follows a trial that takes the computer down after the GPU is known.
fn freeze(records: &Records, model: &Path, device_name: &str) -> Verdict {
    let known = records.read(model);
    let mut steps = vec![device(device_name)].into_iter();
    let _never_known = records.watch(model, known.as_ref(), |_| steps.next().ok_or(Missing::Gone));
    records.last(model).unwrap()
}

#[test]
fn test_a_trial_that_never_ends_is_not_repeated_each_time() {
    let (_dir, records, model) = records();
    let once = freeze(&records, &model, "Radeon");
    assert_eq!(records.choose(&model), Choice::Cpu);
    assert!(
        once.to_string()
            .starts_with("CPU: the trial of the GPU has")
    );
    // Someone may have cut it short.
    assert_eq!(once.lasts(), UNFINISHED_LASTS);
    // Another GPU has nothing to do with that.
    let other = freeze(&records, &model, "GeForce");
    assert_eq!(other.lasts(), UNFINISHED_LASTS);

    write_ago(&records, &model, &once, UNFINISHED_LASTS * 2);
    assert_eq!(records.choose(&model), Choice::Untried);
    let twice = freeze(&records, &model, "Radeon");
    assert_eq!(twice.lasts(), FAULT_LASTS);
    assert_eq!(records.choose(&model), Choice::Cpu);
}

#[test]
fn test_a_trial_that_ends_leaves_only_what_came_of_it() {
    let (_dir, records, model) = records();
    let watch = |steps: Vec<Step>, meanwhile: Choice| {
        let known = records.read(&model);
        let mut steps = steps.into_iter();
        let verdict = records.watch(&model, known.as_ref(), |_| {
            if steps.len() < 4 {
                assert_eq!(records.choose(&model), meanwhile);
            }
            steps.next().ok_or(Missing::Gone)
        });
        records.settle(&model, known.as_ref(), &verdict).unwrap();
    };
    watch(whole_trial(0.09, 0.34), Choice::Cpu);
    let gpu = Choice::Gpu("Radeon".into());
    assert_eq!(records.choose(&model), gpu);
    // What is known of the same GPU stands all the time.
    watch(whole_trial(0.09, 0.34), gpu.clone());
    assert_eq!(records.choose(&model), gpu);
}

#[test]
fn test_what_still_stands_keeps_its_date() {
    let (_dir, records, model) = records();
    let failed = after(vec![device("Radeon")], Missing::Gone);
    let written = || {
        let file = records.file(&model, "json");
        std::fs::metadata(file).unwrap().modified().unwrap()
    };
    write_ago(&records, &model, &failed, FAILURE_LASTS / 2);
    let before = written();
    // The client is opened again, with the same GPU.
    let known = records.read(&model);
    let again = judge_knowing(known.as_ref(), vec![device("Radeon")], Missing::Gone);
    records.settle(&model, known.as_ref(), &again).unwrap();
    assert_eq!(written(), before);
    // And with another one.
    let fast = after(whole_trial(0.09, 0.34), Missing::Gone);
    records.settle(&model, known.as_ref(), &fast).unwrap();
    assert!(written() > before);
    assert_eq!(records.choose(&model), Choice::Gpu("Radeon".into()));
}

#[test]
fn test_the_choice_follows_the_trial() {
    let (_dir, records, model) = records();
    assert_eq!(records.choose(&model), Choice::Untried);
    let slow = after(whole_trial(1.2, 0.34), Missing::Gone);
    records.write(&model, &slow).unwrap();
    assert_eq!(records.choose(&model), Choice::Cpu);
    let fast = after(whole_trial(0.09, 0.34), Missing::Gone);
    records.write(&model, &fast).unwrap();
    assert_eq!(records.choose(&model), Choice::Gpu("Radeon".into()));
}

#[test]
fn test_a_process_that_dies_on_the_gpu_leaves_it_untried() {
    let (_dir, records, model) = records();
    let fast = after(whole_trial(0.09, 0.34), Missing::Gone);
    records.write(&model, &fast).unwrap();
    drop(InUse::mark(&records, &model).unwrap());
    assert!(matches!(records.choose(&model), Choice::Gpu(_)));
    // It dies: its mark stays, and no one holds it.
    File::create(records.file(&model, IN_USE)).unwrap();
    assert_eq!(records.choose(&model), Choice::Untried);
    // Until another trial.
    records.write(&model, &fast).unwrap();
    assert!(matches!(records.choose(&model), Choice::Gpu(_)));
}

#[test]
fn test_the_gpu_can_be_in_use_twice() {
    let (_dir, records, model) = records();
    let fast = after(whole_trial(0.09, 0.34), Missing::Gone);
    records.write(&model, &fast).unwrap();
    let here = InUse::mark(&records, &model).unwrap();
    let there = InUse::mark(&records, &model).unwrap();
    assert!(matches!(records.choose(&model), Choice::Gpu(_)));
    // A trial meanwhile leaves the mark alone.
    records.write(&model, &fast).unwrap();
    assert!(records.file(&model, IN_USE).exists());
    drop(here);
    assert!(matches!(records.choose(&model), Choice::Gpu(_)));
    drop(there);
    assert!(!records.file(&model, IN_USE).exists());
    assert!(matches!(records.choose(&model), Choice::Gpu(_)));
}

#[test]
fn test_a_cpu_build_has_nothing_to_try() {
    if Backend::compiled().is_gpu() {
        return;
    }
    let model = Path::new("/no/such/model.bin");
    assert_eq!(choose(model), Choice::Cpu);
    let verdict = warm_up(model, false).unwrap();
    assert_eq!(verdict.to_string(), "CPU: built without GPU support");
    assert_eq!(
        describe(true, Some(model)),
        "CPU (built without GPU support)"
    );
    assert_eq!(name(GpuSettings::from_flags(false, 0)), None);
}
