use codenexus_core::ide::Language;
use codenexus_core::runtime::{
    runner,
    store::{Claim, JudgeFault, Store},
    Result, RunResult, RuntimeError, Subtask,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::{env, thread, time::Duration};

const LEASE_SECONDS: i32 = 60;
const IDLE_DELAY: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Serve,
    Once,
    Drain,
}

struct Images {
    python: String,
    cpp: Option<String>,
}

fn judge_claim(store: &mut Store, image: &str, checker_image: &str, claim: &Claim) -> Result<()> {
    match evaluate_claim(store, image, checker_image, claim)? {
        Some(Ok((RunResult::CompilationError, _))) => {
            if !store.renew(claim, LEASE_SECONDS)? {
                return Ok(());
            }
            // Collect only source-only compiler diagnostics. The hidden-case execution
            // never contributes stdout/stderr to the owner-facing result.
            match runner::compilation_diagnostic(image, claim.language, &claim.source) {
                Ok(Some(diagnostic)) => {
                    store.finish_compilation_error(claim, &diagnostic)?;
                }
                Ok(None) => {
                    store.finish(claim, RunResult::CompilationError)?;
                }
                Err(error) => {
                    eprintln!("compiler diagnostics unavailable: {error}");
                    store.finish(claim, RunResult::CompilationError)?;
                }
            }
        }
        Some(Ok((result, points))) => {
            store.finish_scored(claim, result, points)?;
        }
        Some(Err((reason, error))) => {
            eprintln!(
                "{:?} execution infrastructure error: {error}",
                claim.language
            );
            store.finish_system_error(claim, reason)?;
        }
        None => {}
    }
    Ok(())
}

type Evaluation = std::result::Result<(RunResult, u16), (JudgeFault, RuntimeError)>;

fn evaluate_claim(
    store: &mut Store,
    image: &str,
    checker_image: &str,
    claim: &Claim,
) -> Result<Option<Evaluation>> {
    let program = if claim.language == Language::Cpp {
        if !store.renew(claim, LEASE_SECONDS)? {
            return Ok(None);
        }
        match runner::compile_cpp(image, &claim.source) {
            Ok(Ok(program)) => Some(program),
            Ok(Err(result)) => return Ok(Some(Ok((result, 0)))),
            Err(error) => return Ok(Some(Err((JudgeFault::CompilerInfrastructure, error)))),
        }
    } else {
        None
    };
    let traditional = [Subtask {
        case_count: u16::try_from(claim.cases.len())?,
        score_basis_points: 10_000,
    }];
    let groups = if claim.subtasks.is_empty() {
        &traditional[..]
    } else {
        &claim.subtasks
    };
    let mut cases = claim.cases.iter();
    let mut first_failure = None;
    let mut score = 0;
    for group in groups {
        let mut passed = true;
        for case in cases.by_ref().take(usize::from(group.case_count)) {
            if !passed {
                continue;
            }
            if !store.renew(claim, LEASE_SECONDS)? {
                return Ok(None);
            }
            let learner = match &program {
                Some(binary) => runner::LearnerProgram::Cpp(binary),
                None => runner::LearnerProgram::Python(&claim.source),
            };
            let checker = claim
                .checker_source
                .as_deref()
                .map(|source| (checker_image, source));
            let verdict = match &claim.interactor_source {
                Some(interactor) => runner::judge_interactive_case(
                    image,
                    learner,
                    case,
                    claim.limits,
                    checker_image,
                    interactor,
                ),
                None => runner::judge_case(image, learner, case, claim.limits, checker),
            };
            match verdict {
                Ok(RunResult::Accepted) => {}
                Ok(failure) => {
                    first_failure.get_or_insert(failure);
                    passed = false;
                }
                Err(fault) => return Ok(Some(Err(fault))),
            }
        }
        if passed {
            score += group.score_basis_points;
        }
    }
    Ok(Some(Ok((
        first_failure.unwrap_or(RunResult::Accepted),
        score,
    ))))
}

fn process_queue(mut store: Store, images: &Images, mode: Mode, stop: &AtomicBool) -> Result<()> {
    let mut prefer_cpp = false;
    while !stop.load(Ordering::Relaxed) {
        let python = (Language::Python3, images.python.as_str());
        let cpp = images.cpp.as_deref().map(|image| (Language::Cpp, image));
        let queues = if prefer_cpp {
            [cpp, Some(python)]
        } else {
            [Some(python), cpp]
        };
        let mut processed = false;
        for (language, image) in queues.into_iter().flatten() {
            if let Some(claim) = store.claim_for(language, LEASE_SECONDS)? {
                judge_claim(&mut store, image, &images.python, &claim)?;
                prefer_cpp = language == Language::Python3;
                processed = true;
                break;
            }
        }
        match (processed, mode) {
            (true, Mode::Once) | (false, Mode::Once | Mode::Drain) => break,
            (false, Mode::Serve) => thread::sleep(IDLE_DELAY),
            _ => {}
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let mode = match env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => Mode::Serve,
        [arg] if arg == "--once" => Mode::Once,
        [arg] if arg == "--drain" => Mode::Drain,
        _ => return Err("usage: codenexus-worker [--once | --drain]".into()),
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
    let images = Images {
        python: env::var("CODENEXUS_PYTHON_IMAGE")?,
        cpp,
    };
    let mut first = Store::connect(&url)?;
    first.init()?;
    let stop = AtomicBool::new(false);
    if mode == Mode::Once || count == 1 {
        return process_queue(first, &images, mode, &stop);
    }
    let mut connections = vec![first];
    for _ in 1..count {
        connections.push(Store::connect(&url)?);
    }
    run_pool(connections, &images, mode)
}

fn run_pool(connections: Vec<Store>, images: &Images, mode: Mode) -> Result<()> {
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        let mut workers = Vec::with_capacity(connections.len());
        for store in connections {
            let stop = &stop;
            workers.push(scope.spawn(move || {
                let _shutdown = ShutdownOnExit { mode, stop };
                process_queue(store, images, mode, stop)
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
