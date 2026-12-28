use codenexus_core::ide::Language;
use codenexus_core::runtime::{
    runner,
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

const LEASE_SECONDS: i32 = 60;
const MIN_IDLE_DELAY: Duration = Duration::from_millis(15);
const MAX_IDLE_DELAY: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Serve,
    Once,
    Drain,
    CheckLanguages,
}

struct Images {
    python: String,
    cpp: Option<String>,
    c11: Option<String>,
    java: Option<String>,
    rust: Option<String>,
    go: Option<String>,
    nodejs: Option<String>,
    pypy3: Option<String>,
}

impl Images {
    fn image_for(&self, language: Language) -> Option<&str> {
        match language {
            Language::Python3 => Some(self.python.as_str()),
            Language::Cpp | Language::Cpp20 => self.cpp.as_deref(),
            Language::C11 => self.c11.as_deref().or(self.cpp.as_deref()),
            Language::Java => self.java.as_deref(),
            Language::Rust => self.rust.as_deref(),
            Language::Go => self.go.as_deref(),
            Language::NodeJs => self.nodejs.as_deref(),
            Language::PyPy3 => self.pypy3.as_deref(),
        }
    }
}

fn judge_hack(store: &mut Store, images: &Images, hack: &HackClaim) -> Result<()> {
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
            "no compatible reference solution or worker image available",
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
    let expected_output =
        match runner::run_program_capture(ref_img, ref_learner, &hack.hack_input, hack.limits) {
            Ok(captured) if captured.failure.is_none() => {
                match String::from_utf8(captured.stdout) {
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
                }
            }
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
            "target submission language image is not configured on this worker",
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
    let checker = hack
        .checker_source
        .as_deref()
        .map(|src| (images.python.as_str(), src));
    let case = TestCase {
        input: hack.hack_input.clone(),
        expected: expected_output.clone(),
    };
    match runner::judge_case(target_img, target_learner, &case, hack.limits, checker) {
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

fn judge_claim(store: &mut Store, image: &str, checker_image: &str, claim: &Claim) -> Result<()> {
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
        for _ in 0..group.case_count {
            let case_index = details.cases.len();
            let mut record = JudgeCaseRecord {
                case_index,
                group_index,
                state: CaseState::Skipped,
                verdict: None,
                elapsed_ms: None,
                peak_memory_bytes: None,
            };
            if !passed || aborted {
                details.cases.push(record);
                continue;
            }
            let Some(case) = store.renew_and_claim_case(claim, LEASE_SECONDS, case_index)? else {
                return Ok(());
            };
            let checker = claim
                .checker_source
                .as_deref()
                .map(|source| (checker_image, source));
            let mut metrics = runner::CaseMetrics::default();
            let verdict = if claim.answer_only {
                let extracted =
                    runner::extract_answer_for_case(&claim.source, case_index, claim.case_count);
                metrics.elapsed_ms = Some(0);
                runner::judge_answer_only_case(extracted.as_deref(), &case, checker)
            } else {
                let learner = match (&program, claim.language) {
                    (Some(compiled), _) => compiled.as_learner(),
                    (None, Language::NodeJs) => runner::LearnerProgram::NodeJs(&claim.source),
                    (None, Language::PyPy3) => runner::LearnerProgram::PyPy3(&claim.source),
                    (None, _) => runner::LearnerProgram::Python(&claim.source),
                };
                match &claim.interactor_source {
                    Some(interactor) => runner::judge_interactive_case_measured(
                        image,
                        learner,
                        &case,
                        claim.limits,
                        checker_image,
                        interactor,
                        &mut metrics,
                    ),
                    None => runner::judge_case_measured_io(
                        image,
                        learner,
                        &case,
                        claim.limits,
                        checker,
                        claim.io_filename.as_deref(),
                        &mut metrics,
                    ),
                }
            };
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
            record.state = CaseState::Judged;
            record.verdict = Some(verdict);
            record.elapsed_ms = metrics.elapsed_ms;
            record.peak_memory_bytes = metrics.peak_memory_bytes;
            details.cases.push(record);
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

fn process_queue(mut store: Store, images: &Images, mode: Mode, stop: &AtomicBool) -> Result<()> {
    let mut start_idx: usize = 0;
    let mut idle_delay = MIN_IDLE_DELAY;
    let mut active_queues: Vec<(Language, &str)> =
        vec![(Language::Python3, images.python.as_str())];
    if let Some(img) = images.cpp.as_deref() {
        active_queues.push((Language::Cpp, img));
        active_queues.push((Language::Cpp20, img));
    }
    if let Some(img) = images.image_for(Language::C11) {
        active_queues.push((Language::C11, img));
    }
    if let Some(img) = images.java.as_deref() {
        active_queues.push((Language::Java, img));
    }
    if let Some(img) = images.rust.as_deref() {
        active_queues.push((Language::Rust, img));
    }
    if let Some(img) = images.go.as_deref() {
        active_queues.push((Language::Go, img));
    }
    if let Some(img) = images.nodejs.as_deref() {
        active_queues.push((Language::NodeJs, img));
    }
    if let Some(img) = images.pypy3.as_deref() {
        active_queues.push((Language::PyPy3, img));
    }
    let queue_len = active_queues.len();
    while !stop.load(Ordering::Relaxed) {
        let mut processed = false;
        for offset in 0..queue_len {
            let idx = (start_idx + offset) % queue_len;
            let (language, image) = active_queues[idx];
            if let Some(claim) = store.claim_for(language, LEASE_SECONDS)? {
                judge_claim(&mut store, image, &images.python, &claim)?;
                start_idx = (idx + 1) % queue_len;
                processed = true;
                idle_delay = MIN_IDLE_DELAY;
                break;
            }
        }
        if !processed {
            if let Some(hack) = store.claim_hack(LEASE_SECONDS)? {
                judge_hack(&mut store, images, &hack)?;
                processed = true;
                idle_delay = MIN_IDLE_DELAY;
            }
        }
        match (processed, mode) {
            (true, Mode::Once) | (false, Mode::Once | Mode::Drain) => break,
            (false, Mode::Serve) => {
                thread::sleep(idle_delay);
                idle_delay = (idle_delay * 2).min(MAX_IDLE_DELAY);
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

    let mode = match env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => Mode::Serve,
        [arg] if arg == "--once" => Mode::Once,
        [arg] if arg == "--drain" => Mode::Drain,
        [arg] if arg == "--check-languages" => Mode::CheckLanguages,
        _ => return Err("usage: codenexus-worker [--once | --drain | --check-languages]".into()),
    };
    let count: usize = env::var("CODENEXUS_WORKER_CONCURRENCY")
        .unwrap_or_else(|_| "1".to_owned())
        .parse()?;
    if !(1..=64).contains(&count) {
        return Err("CODENEXUS_WORKER_CONCURRENCY must be between 1 and 64".into());
    }
    let url = env::var("CODENEXUS_DATABASE_URL")?;
    let cpp = match env::var("CODENEXUS_CPP_IMAGE") {
        Ok(image) => {
            runner::validate_cpp_image(&image)?;
            Some(image)
        }
        Err(env::VarError::NotPresent) => None,
        Err(error) => return Err(error.into()),
    };
    let optional_image = |var: &str| -> Result<Option<String>> {
        match env::var(var) {
            Ok(image) if !image.trim().is_empty() => {
                runner::validate_docker_image(&image)?;
                Ok(Some(image))
            }
            Ok(_) | Err(env::VarError::NotPresent) => Ok(None),
            Err(error) => Err(error.into()),
        }
    };
    let c11 = match env::var("CODENEXUS_C_IMAGE") {
        Ok(image) if !image.trim().is_empty() => {
            runner::validate_cpp_image(&image)?;
            Some(image)
        }
        Ok(_) | Err(env::VarError::NotPresent) => None,
        Err(error) => return Err(error.into()),
    };
    let java = optional_image("CODENEXUS_JAVA_IMAGE")?;
    let rust = optional_image("CODENEXUS_RUST_IMAGE")?;
    let go = optional_image("CODENEXUS_GO_IMAGE")?;
    let nodejs = optional_image("CODENEXUS_NODE_IMAGE")?;
    let pypy3 = optional_image("CODENEXUS_PYPY_IMAGE")?;
    let python = env::var("CODENEXUS_PYTHON_IMAGE")?;
    runner::validate_docker_image(&python)?;
    let images = Images {
        python,
        cpp,
        c11,
        java,
        rust,
        go,
        nodejs,
        pypy3,
    };
    let mut first = Store::connect(&url)?;
    first.init()?;
    if mode == Mode::CheckLanguages {
        return check_languages(&mut first, &images);
    }
    let stop = Arc::new(AtomicBool::new(false));
    if mode == Mode::Serve {
        install_signal_handler(Arc::clone(&stop));
        runner::spawn_container_reaper(60, 120, Arc::clone(&stop));
    } else if mode == Mode::Drain {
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

fn check_languages(store: &mut Store, images: &Images) -> Result<()> {
    let languages = store.enabled_judge_languages()?;
    let case = TestCase {
        input: String::new(),
        expected: "42".into(),
    };
    if runner::evaluate(&images.python, "print(42)", std::slice::from_ref(&case))?
        != RunResult::Accepted
    {
        return Err("the Python worker image did not pass the judge probe".into());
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
            .map_err(|_| format!("the {id} worker image could not compile the judge probe"))?;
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
            return Err(format!("the {id} worker image did not pass the judge probe").into());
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
            return Err(format!("the {id} worker image did not pass the judge probe").into());
        }
    }
    println!("{}", languages.join(","));
    Ok(())
}

fn run_pool(
    connections: Vec<Store>,
    images: &Images,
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
