use codenexus_core::ide::Language;
use codenexus_core::runtime::{
    runner::{self, Toolchains},
    store::{
        CaseState, Claim, HackClaim, JudgeAttemptDetails, JudgeCaseRecord, JudgeFault,
        JudgeGroupRecord, Store,
    },
    Result, RunResult, Subtask, TestCase,
};
use codenexus_core::similarity::Language as RefLanguage;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::{env, thread, time::Duration};
use tracing::error;

const LEASE_SECONDS: i32 = runner::JUDGE_LEASE_SECONDS;
const LEASE_RESCAN: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Serve,
    Once,
    Drain,
    CheckLanguages,
}

fn judge_hack(store: &mut Store, images: &Toolchains, hack: &HackClaim) -> Result<()> {
    let ref_choice = hack.references.iter().find_map(|r| {
        let lang = match r.language {
            RefLanguage::Python => Language::Python3,
            RefLanguage::Cpp => Language::Cpp,
        };
        images
            .image_for(lang)
            .map(|img| (lang, img, r.source.as_str()))
    });
    let Some((ref_lang, ref_img, ref_source)) = ref_choice else {
        return store.finish_hack(
            hack,
            "error",
            None,
            None,
            "no compatible reference solution or worker toolchain available",
        );
    };

    let ref_compiled = if ref_lang != Language::Python3 {
        match runner::compile_for_language_with_diagnostic(ref_img, ref_lang, ref_source) {
            Ok(Ok(program)) => Some(program),
            Ok(Err((verdict, _))) => {
                return store.finish_hack(
                    hack,
                    "error",
                    Some(verdict),
                    None,
                    "reference solution failed to compile",
                );
            }
            Err(err) => {
                error!(?ref_lang, "reference compile error during hack: {err}");
                return store.finish_hack(
                    hack,
                    "error",
                    Some(RunResult::SystemError),
                    None,
                    "reference compiler infrastructure error",
                );
            }
        }
    } else {
        None
    };

    let ref_learner = match &ref_compiled {
        Some(compiled) => compiled.as_learner(),
        None => runner::LearnerProgram::Python(ref_source),
    };
    let expected_output = match runner::run_program_capture_io(
        ref_img,
        ref_learner,
        &hack.hack_input,
        hack.limits.for_language(ref_lang),
        hack.io_filename.as_deref(),
    ) {
        Ok(captured) if captured.failure.is_none() => match String::from_utf8(captured.stdout) {
            Ok(out) => out,
            Err(_) => {
                return store.finish_hack(
                    hack,
                    "invalid_input",
                    None,
                    None,
                    "reference solution produced non-UTF-8 output",
                );
            }
        },
        Ok(captured) => {
            return store.finish_hack(
                hack,
                "invalid_input",
                captured.failure,
                None,
                "reference solution failed on hack input",
            );
        }
        Err((_, err)) => {
            error!("reference execution error during hack: {err}");
            return store.finish_hack(
                hack,
                "error",
                Some(RunResult::SystemError),
                None,
                "reference execution infrastructure error",
            );
        }
    };

    let Some(target_img) = images.image_for(hack.target_language) else {
        return store.finish_hack(
            hack,
            "error",
            None,
            Some(&expected_output),
            "target submission language toolchain is not configured on this worker",
        );
    };
    let target_compiled = if !hack.target_language.is_interpreted() {
        match runner::compile_for_language_with_diagnostic(
            target_img,
            hack.target_language,
            &hack.target_source,
        ) {
            Ok(Ok(program)) => Some(program),
            Ok(Err((verdict, _))) => {
                return store.finish_hack(
                    hack,
                    "succeeded",
                    Some(verdict),
                    Some(&expected_output),
                    "target submission failed to compile during hack verification",
                );
            }
            Err(err) => {
                error!(?hack.target_language, "target compile error during hack: {err}");
                return store.finish_hack(
                    hack,
                    "error",
                    Some(RunResult::SystemError),
                    Some(&expected_output),
                    "target compiler infrastructure error",
                );
            }
        }
    } else {
        None
    };

    let target_learner = match (&target_compiled, hack.target_language) {
        (Some(compiled), _) => compiled.as_learner(),
        (None, Language::NodeJs) => runner::LearnerProgram::NodeJs(&hack.target_source),
        (None, Language::PyPy3) => runner::LearnerProgram::PyPy3(&hack.target_source),
        (None, _) => runner::LearnerProgram::Python(&hack.target_source),
    };
    let python = images.python()?;
    let checker = hack.checker_source.as_deref().map(|src| (python, src));
    let case = TestCase {
        input: hack.hack_input.clone(),
        expected: expected_output.clone(),
    };
    match runner::judge_case_measured_io(
        target_img,
        target_learner,
        &case,
        hack.limits.for_language(hack.target_language),
        checker,
        hack.io_filename.as_deref(),
        &mut runner::CaseMetrics::default(),
    ) {
        Ok(RunResult::Accepted) => store.finish_hack(
            hack,
            "unsuccessful",
            Some(RunResult::Accepted),
            Some(&expected_output),
            "target submission passed the hack input",
        ),
        Ok(RunResult::SystemError) => store.finish_hack(
            hack,
            "error",
            Some(RunResult::SystemError),
            Some(&expected_output),
            "judge execution infrastructure error",
        ),
        Ok(verdict) => store.finish_hack(
            hack,
            "succeeded",
            Some(verdict),
            Some(&expected_output),
            "target submission failed on validated hack input",
        ),
        Err((_, err)) => {
            error!("target execution error during hack: {err}");
            store.finish_hack(
                hack,
                "error",
                Some(RunResult::SystemError),
                Some(&expected_output),
                "target execution infrastructure error",
            )
        }
    }
}

fn judge_claim(
    store: &mut Store,
    image: &str,
    checker_image: &str,
    claim: &Claim,
    case_concurrency: usize,
) -> Result<()> {
    let limits = claim.limits.for_language(claim.language);
    let mut details = JudgeAttemptDetails {
        attempt: claim.attempt,
        revision: claim.revision().to_owned(),
        verdict: RunResult::Accepted,
        score_basis_points: Some(0),
        groups: Vec::new(),
        cases: Vec::with_capacity(claim.case_count),
    };
    let mut fault = JudgeFault::Unspecified;
    let mut aborted = false;
    let mut compile_diagnostic = None;
    let program = if !claim.answer_only && !claim.language.is_interpreted() {
        if !store.renew(claim, LEASE_SECONDS)? {
            return Ok(());
        }
        match runner::compile_for_language_with_diagnostic(image, claim.language, &claim.source) {
            Ok(Ok(program)) => Some(program),
            Ok(Err((result, diagnostic))) => {
                aborted = true;
                details.verdict = result;
                compile_diagnostic = diagnostic;
                None
            }
            Err(error) => {
                error!(?claim.language, "compiler infrastructure error: {error}");
                aborted = true;
                details.verdict = RunResult::SystemError;
                fault = JudgeFault::CompilerInfrastructure;
                None
            }
        }
    } else {
        None
    };
    let traditional = [Subtask {
        case_count: u16::try_from(claim.case_count)?,
        score_basis_points: 10_000,
        depends_on: Vec::new(),
    }];
    let groups = if claim.subtasks.is_empty() {
        &traditional[..]
    } else {
        &claim.subtasks
    };
    let mut score = 0;
    let mut group_passed: Vec<bool> = Vec::with_capacity(groups.len());
    for (group_index, group) in groups.iter().enumerate() {
        let deps_satisfied = group
            .depends_on
            .iter()
            .all(|&dep| group_passed.get(usize::from(dep)).copied().unwrap_or(false));
        let mut passed = deps_satisfied;
        let end = details.cases.len() + usize::from(group.case_count);
        while passed && !aborted && details.cases.len() < end {
            let start = details.cases.len();
            let mut cases = Vec::new();
            for index in start..end.min(start + case_concurrency) {
                let Some(case) = store.renew_and_claim_case(claim, LEASE_SECONDS, index)? else {
                    return Ok(());
                };
                cases.push(case);
            }
            // No shared DB connection in the sandboxes. Join a bounded window
            // and reduce it in case order, even when a later case exits first.
            let run = |(offset, case): (usize, &TestCase)| {
                let case_index = start + offset;
                let program = program.as_ref();
                let checker = claim
                    .checker_source
                    .as_deref()
                    .map(|source| (checker_image, source));
                let mut metrics = runner::CaseMetrics::default();
                let verdict = if claim.answer_only {
                    let extracted = runner::extract_answer_for_case(
                        &claim.source,
                        case_index,
                        claim.case_count,
                    );
                    metrics.elapsed_ms = Some(0);
                    runner::judge_answer_only_case(extracted.as_deref(), case, checker)
                } else {
                    let learner = match (program, claim.language) {
                        (Some(compiled), _) => compiled.as_learner(),
                        (None, Language::NodeJs) => runner::LearnerProgram::NodeJs(&claim.source),
                        (None, Language::PyPy3) => runner::LearnerProgram::PyPy3(&claim.source),
                        (None, _) => runner::LearnerProgram::Python(&claim.source),
                    };
                    match &claim.interactor_source {
                        Some(interactor) => runner::judge_interactive_case_measured(
                            image,
                            learner,
                            case,
                            limits,
                            checker_image,
                            interactor,
                            &mut metrics,
                        ),
                        None => runner::judge_case_measured_io(
                            image,
                            learner,
                            case,
                            limits,
                            checker,
                            claim.io_filename.as_deref(),
                            &mut metrics,
                        ),
                    }
                };
                (metrics, verdict)
            };
            let outcomes = thread::scope(|scope| {
                let mut tasks = cases.iter().enumerate();
                let first = tasks.next().unwrap();
                let extra: Vec<_> = tasks.map(|task| scope.spawn(move || run(task))).collect();
                let mut outcomes = vec![run(first)];
                for handle in extra {
                    outcomes.push(handle.join().expect("case thread failed"));
                }
                outcomes
            });
            for (metrics, verdict) in outcomes {
                let verdict = match verdict {
                    Ok(verdict) => verdict,
                    Err((reason, error)) => {
                        error!(?claim.language, "execution infrastructure error: {error}");
                        fault = reason;
                        RunResult::SystemError
                    }
                };
                if verdict != RunResult::Accepted {
                    passed = false;
                    aborted = matches!(
                        verdict,
                        RunResult::SystemError | RunResult::CompilationError
                    );
                    if aborted || details.verdict == RunResult::Accepted {
                        details.verdict = verdict;
                    }
                }
                details.cases.push(JudgeCaseRecord {
                    case_index: details.cases.len(),
                    group_index,
                    state: CaseState::Judged,
                    verdict: Some(verdict),
                    elapsed_ms: metrics.elapsed_ms,
                    learner_wall_ms: metrics.learner_wall_ms,
                    cpu_time_us: metrics.cpu_time_us,
                    judged_cpu_time_us: metrics.judged_cpu_time_us,
                    peak_memory_bytes: metrics.peak_memory_bytes,
                });
                if !passed {
                    break;
                }
            }
        }
        for case_index in details.cases.len()..end {
            details.cases.push(JudgeCaseRecord {
                case_index,
                group_index,
                state: CaseState::Skipped,
                verdict: None,
                elapsed_ms: None,
                learner_wall_ms: None,
                cpu_time_us: None,
                judged_cpu_time_us: None,
                peak_memory_bytes: None,
            });
        }
        let earned = (!aborted).then_some(if passed { group.score_basis_points } else { 0 });
        group_passed.push(!aborted && passed);
        score += earned.unwrap_or(0);
        details.groups.push(JudgeGroupRecord {
            group_index,
            possible_basis_points: group.score_basis_points,
            earned_basis_points: earned,
        });
    }
    details.score_basis_points = match details.verdict {
        RunResult::SystemError => None,
        RunResult::CompilationError => Some(0),
        _ => Some(score),
    };
    let diagnostic = if details.verdict == RunResult::CompilationError {
        if compile_diagnostic.is_some() {
            compile_diagnostic
        } else if !matches!(claim.language, Language::Python3 | Language::PyPy3) {
            None
        } else {
            if !store.renew(claim, LEASE_SECONDS)? {
                return Ok(());
            }
            match runner::compilation_diagnostic(image, claim.language, &claim.source) {
                Ok(diagnostic) => diagnostic,
                Err(error) => {
                    error!("compiler diagnostics unavailable: {error}");
                    None
                }
            }
        }
    } else {
        None
    };
    store.finish_judged(claim, &details, fault, diagnostic.as_ref())?;
    Ok(())
}

fn process_queue(
    mut store: Store,
    images: &Toolchains,
    mode: Mode,
    stop: &AtomicBool,
) -> Result<()> {
    let mut start_idx: usize = 0;
    if mode == Mode::Serve {
        store.listen_for_judge_tasks()?;
    }
    let python = images.python()?;
    let case_concurrency = if images.is_native() {
        let parallelism: usize = env::var("CODENEXUS_CASE_CONCURRENCY")
            .unwrap_or_else(|_| "2".into())
            .parse()?;
        if !(1..=8).contains(&parallelism) {
            return Err("CODENEXUS_CASE_CONCURRENCY must be between 1 and 8".into());
        }
        let workers: usize = env::var("CODENEXUS_WORKER_CONCURRENCY")
            .unwrap_or_else(|_| "1".into())
            .parse()?;
        parallelism.min(64 / workers)
    } else {
        1
    };
    let active_queues: Vec<_> = [
        Language::Python3,
        Language::Cpp,
        Language::Cpp20,
        Language::C11,
        Language::Java,
        Language::Rust,
        Language::Go,
        Language::NodeJs,
        Language::PyPy3,
    ]
    .into_iter()
    .filter_map(|language| images.image_for(language).map(|image| (language, image)))
    .collect();
    let queue_len = active_queues.len();
    while !stop.load(Ordering::Relaxed) {
        let mut processed = false;
        for offset in 0..queue_len {
            let idx = (start_idx + offset) % queue_len;
            let (language, image) = active_queues[idx];
            let next = store.claim_for(language, LEASE_SECONDS)?;
            if let Some(claim) = next {
                judge_claim(&mut store, image, python, &claim, case_concurrency)?;
                start_idx = (idx + 1) % queue_len;
                processed = true;
                break;
            }
        }
        if !processed && (!images.is_native() || images.has_all_languages()) {
            if let Some(hack) = store.claim_hack(LEASE_SECONDS)? {
                judge_hack(&mut store, images, &hack)?;
                processed = true;
            }
        }
        match (processed, mode) {
            (true, Mode::Once) | (false, Mode::Once | Mode::Drain) => break,
            (false, Mode::Serve) => {
                store.wait_for_judge_tasks(LEASE_RESCAN)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    // Initialize tracing subscriber with environment filter
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let mode =
        match env::args().skip(1).collect::<Vec<_>>().as_slice() {
            [] => Mode::Serve,
            [arg] if arg == "--once" => Mode::Once,
            [arg] if arg == "--drain" => Mode::Drain,
            [arg] if arg == "--check-sandbox" => {
                let toolchains = Toolchains::configured()?;
                if !toolchains.is_native() {
                    return Err("--check-sandbox requires CODENEXUS_JUDGE_BACKEND=nsjail".into());
                }
                println!("nsjail Python probe passed");
                if toolchains.cpp.is_some() {
                    println!("nsjail C11, C++17 and C++20 probes passed");
                }
                if toolchains.has_all_languages() {
                    check_languages(&["java", "rust", "go", "nodejs", "pypy3"], &toolchains)?;
                }
                return Ok(());
            }
            [arg] if arg == "--check-languages" => Mode::CheckLanguages,
            _ => return Err(
                "usage: codenexus-worker [--once | --drain | --check-languages | --check-sandbox]"
                    .into(),
            ),
        };
    let count: usize = env::var("CODENEXUS_WORKER_CONCURRENCY")
        .unwrap_or_else(|_| "1".to_owned())
        .parse()?;
    if !(1..=64).contains(&count) {
        return Err("CODENEXUS_WORKER_CONCURRENCY must be between 1 and 64".into());
    }
    let url = env::var("CODENEXUS_DATABASE_URL")?;
    let images = Toolchains::configured()?;
    images.python()?;
    let mut first = Store::connect(&url)?;
    first.init()?;
    if mode == Mode::CheckLanguages {
        return check_languages(&first.enabled_judge_languages()?, &images);
    }
    let stop = Arc::new(AtomicBool::new(false));
    if mode == Mode::Serve {
        install_signal_handler(Arc::clone(&stop));
        if !images.is_native() {
            runner::spawn_container_reaper(60, 120, Arc::clone(&stop));
        }
    } else if mode == Mode::Drain && !images.is_native() {
        let reaped = runner::reap_stale_containers(120);
        if reaped > 0 {
            tracing::info!(reaped, "reaped stale judge containers before drain");
        }
    }
    if mode == Mode::Once || count == 1 {
        return process_queue(first, &images, mode, &stop);
    }
    let mut connections = vec![first];
    for _ in 1..count {
        connections.push(Store::connect(&url)?);
    }
    run_pool(connections, &images, mode, stop)
}

fn install_signal_handler(stop: Arc<AtomicBool>) {
    let _ = thread::Builder::new()
        .name("worker-signal".into())
        .spawn(move || {
            if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                rt.block_on(codenexus_core::runtime::shutdown_signal());
                stop.store(true, Ordering::Relaxed);
            }
        });
}

fn check_languages(languages: &[&str], images: &Toolchains) -> Result<()> {
    let case = TestCase {
        input: String::new(),
        expected: "42".into(),
    };
    if runner::evaluate(images.python()?, "print(42)", std::slice::from_ref(&case))?
        != RunResult::Accepted
    {
        return Err("the Python worker toolchain did not pass the judge probe".into());
    }
    let probes: &[(&str, Language, Option<&str>, &str, &str)] = &[
        (
            "cpp",
            Language::Cpp,
            images.cpp.as_deref(),
            "CODENEXUS_CPP_IMAGE",
            "#include <iostream>\nint main() { std::cout << 42; }",
        ),
        (
            "c11",
            Language::C11,
            images.image_for(Language::C11),
            "CODENEXUS_C_IMAGE or CODENEXUS_CPP_IMAGE",
            "#include <stdio.h>\nint main(void) { printf(\"42\"); return 0; }",
        ),
        (
            "cpp20",
            Language::Cpp20,
            images.cpp.as_deref(),
            "CODENEXUS_CPP_IMAGE",
            "#include <iostream>\nint main() { std::cout << 42; }",
        ),
        (
            "java",
            Language::Java,
            images.java.as_deref(),
            "CODENEXUS_JAVA_IMAGE",
            "class Main { public static void main(String[] a) { System.out.println(42); } }",
        ),
        (
            "rust",
            Language::Rust,
            images.rust.as_deref(),
            "CODENEXUS_RUST_IMAGE",
            "fn main() { println!(\"42\"); }",
        ),
        (
            "go",
            Language::Go,
            images.go.as_deref(),
            "CODENEXUS_GO_IMAGE",
            "package main\nimport \"fmt\"\nfunc main() { fmt.Println(42) }",
        ),
    ];
    for &(id, lang, img_opt, env_var, src) in probes {
        if !languages.contains(&id) {
            continue;
        }
        let image = img_opt.ok_or_else(|| {
            format!("{id} is enabled for submissions but this worker has no {env_var}")
        })?;
        let compiled = runner::compile_for_language_with_diagnostic(image, lang, src)?
            .map_err(|_| format!("the {id} worker toolchain could not compile the judge probe"))?;
        let mut metrics = runner::CaseMetrics::default();
        let verdict = runner::judge_case_measured(
            image,
            compiled.as_learner(),
            &case,
            runner::ExecutionLimits::default(),
            None,
            &mut metrics,
        )
        .map_err(|(_, err)| err)?;
        if verdict != RunResult::Accepted {
            return Err(format!("the {id} worker toolchain did not pass the judge probe").into());
        }
    }
    let interpreted_probes: &[(&str, Language, Option<&str>, &str, &str)] = &[
        (
            "nodejs",
            Language::NodeJs,
            images.nodejs.as_deref(),
            "CODENEXUS_NODE_IMAGE",
            "console.log(42);",
        ),
        (
            "pypy3",
            Language::PyPy3,
            images.pypy3.as_deref(),
            "CODENEXUS_PYPY_IMAGE",
            "print(42)",
        ),
    ];
    for &(id, lang, img_opt, env_var, src) in interpreted_probes {
        if !languages.contains(&id) {
            continue;
        }
        let image = img_opt.ok_or_else(|| {
            format!("{id} is enabled for submissions but this worker has no {env_var}")
        })?;
        let learner = match lang {
            Language::NodeJs => runner::LearnerProgram::NodeJs(src),
            _ => runner::LearnerProgram::PyPy3(src),
        };
        let mut metrics = runner::CaseMetrics::default();
        let verdict = runner::judge_case_measured(
            image,
            learner,
            &case,
            runner::ExecutionLimits::default(),
            None,
            &mut metrics,
        )
        .map_err(|(_, err)| err)?;
        if verdict != RunResult::Accepted {
            return Err(format!("the {id} worker toolchain did not pass the judge probe").into());
        }
    }
    println!("{}", languages.join(","));
    Ok(())
}

fn run_pool(
    connections: Vec<Store>,
    images: &Toolchains,
    mode: Mode,
    stop: Arc<AtomicBool>,
) -> Result<()> {
    thread::scope(|scope| {
        let mut workers = Vec::with_capacity(connections.len());
        for store in connections {
            let stop = Arc::clone(&stop);
            workers.push(scope.spawn(move || {
                let _shutdown = ShutdownOnExit { mode, stop: &stop };
                process_queue(store, images, mode, &stop)
            }));
        }
        for worker in workers {
            worker.join().map_err(|_| "worker thread panicked")??;
        }
        Ok(())
    })
}

// In serving mode a consumer only exits on shutdown or failure. Let its peers
// finish their current submissions before shutting down the whole process.
struct ShutdownOnExit<'a> {
    mode: Mode,
    stop: &'a AtomicBool,
}

impl Drop for ShutdownOnExit<'_> {
    fn drop(&mut self) {
        if self.mode == Mode::Serve {
            self.stop.store(true, Ordering::Relaxed);
        }
    }
}
