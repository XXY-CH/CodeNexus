use codenexus_core::ide::Language;
use codenexus_core::runtime::{
    runner,
    store::{Claim, Store},
    Result, RunResult,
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

fn judge_claim(store: &mut Store, image: &str, claim: &Claim) -> Result<()> {
    let result = match evaluate_claim(store, image, claim)? {
        Some(Ok(result)) => result,
        Some(Err(error)) => {
            eprintln!(
                "{:?} execution infrastructure error: {error}",
                claim.language
            );
            RunResult::SystemError
        }
        None => return Ok(()),
    };
    store.finish(claim, result)?;
    Ok(())
}

fn evaluate_claim(
    store: &mut Store,
    image: &str,
    claim: &Claim,
) -> Result<Option<Result<RunResult>>> {
    let program = if claim.language == Language::Cpp {
        if !store.renew(claim, LEASE_SECONDS)? {
            return Ok(None);
        }
        match runner::compile_cpp(image, &claim.source) {
            Ok(Ok(program)) => Some(program),
            Ok(Err(result)) => return Ok(Some(Ok(result))),
            Err(error) => return Ok(Some(Err(error))),
        }
    } else {
        None
    };
    for case in &claim.cases {
        if !store.renew(claim, LEASE_SECONDS)? {
            return Ok(None);
        }
        let result = match &program {
            Some(program) => runner::evaluate_cpp_case(image, program, case),
            None => runner::evaluate(image, &claim.source, std::slice::from_ref(case)),
        };
        if !matches!(result, Ok(RunResult::Accepted)) {
            return Ok(Some(result));
        }
    }
    Ok(Some(Ok(RunResult::Accepted)))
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
                judge_claim(&mut store, image, &claim)?;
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
