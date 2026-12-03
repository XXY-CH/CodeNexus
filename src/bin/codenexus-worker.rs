use codenexus_core::runtime::{runner, store::Store, Result, RunResult};
use std::{env, thread, time::Duration};

// Each renewal covers one isolated run, including Docker setup and cleanup.
const LEASE_SECONDS: i32 = 60;

fn main() -> Result<()> {
    let once = match env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => false,
        [arg] if arg == "--once" => true,
        _ => return Err("usage: codenexus-worker [--once]".into()),
    };
    let mut store = Store::connect(&env::var("CODENEXUS_DATABASE_URL")?)?;
    let image = env::var("CODENEXUS_PYTHON_IMAGE")?;
    store.init()?;
    loop {
        if let Some(claim) = store.claim(LEASE_SECONDS)? {
            let mut result = RunResult::Accepted;
            for case in &claim.cases {
                if !store.renew(&claim, LEASE_SECONDS)? {
                    break;
                }
                result = match runner::evaluate(&image, &claim.source, std::slice::from_ref(case)) {
                    Ok(result) => result,
                    Err(error) => {
                        eprintln!("Python execution infrastructure error: {error}");
                        RunResult::SystemError
                    }
                };
                if result != RunResult::Accepted {
                    break;
                }
            }
            store.finish(&claim, result)?;
        } else if !once {
            thread::sleep(Duration::from_millis(300));
        }
        if once {
            return Ok(());
        }
    }
}
