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

fn judge_claim(store: &mut Store, image: &str, claim: &Claim) -> Result<()> {
    let mut result = RunResult::Accepted;
    for case in &claim.cases {
        if !store.renew(claim, LEASE_SECONDS)? {
            return Ok(());
        }
        result = runner::evaluate(image, &claim.source, std::slice::from_ref(case)).unwrap_or_else(
            |error| {
                eprintln!("Python execution infrastructure error: {error}");
                RunResult::SystemError
            },
        );
        if result != RunResult::Accepted {
            break;
        }
    }
    store.finish(claim, result)?;
    Ok(())
}

fn process_queue(mut store: Store, image: &str, mode: Mode, stop: &AtomicBool) -> Result<()> {
    while !stop.load(Ordering::Relaxed) {
        match store.claim(LEASE_SECONDS)? {
            Some(claim) => judge_claim(&mut store, image, &claim)?,
            None if mode == Mode::Serve => thread::sleep(IDLE_DELAY),
            None => break,
        }
        if mode == Mode::Once {
            break;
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
    if !(1..=16).contains(&count) {
        return Err("CODENEXUS_WORKER_CONCURRENCY must be between 1 and 16".into());
    }
    let url = env::var("CODENEXUS_DATABASE_URL")?;
    let image = env::var("CODENEXUS_PYTHON_IMAGE")?;
    let mut first = Store::connect(&url)?;
    first.init()?;
    let stop = AtomicBool::new(false);
    if mode == Mode::Once || count == 1 {
        return process_queue(first, &image, mode, &stop);
    }
    let mut connections = vec![first];
    for _ in 1..count {
        connections.push(Store::connect(&url)?);
    }
    run_pool(connections, &image, mode)
}

fn run_pool(connections: Vec<Store>, image: &str, mode: Mode) -> Result<()> {
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        let mut workers = Vec::with_capacity(connections.len());
        for store in connections {
            let stop = &stop;
            workers.push(scope.spawn(move || {
                let _shutdown = ShutdownOnExit { mode, stop };
                process_queue(store, image, mode, stop)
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
