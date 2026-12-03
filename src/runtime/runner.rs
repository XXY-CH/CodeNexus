use std::io::{self, Read, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use rand_core::{OsRng, RngCore};

use super::{Result, RunResult, TestCase};

const OUTPUT_LIMIT: usize = 64 * 1024;
const DOCKER_TIMEOUT: Duration = Duration::from_secs(8);

// Python runs as PID 1 so the kernel stops the container's remaining processes
// when the supervisor exits, including when the worker or Docker client dies.
const SUPERVISOR: &str = r#"
import ctypes
import os
import signal
import sys
import time

def read_exact(size):
    data = bytearray()
    while len(data) < size:
        chunk = os.read(0, size - len(data))
        if not chunk:
            os._exit(125)
        data.extend(chunk)
    return data

# PR_SET_DUMPABLE disallows same-UID access to the supervisor through procfs.
if ctypes.CDLL(None).prctl(4, 0, 0, 0, 0) != 0:
    os._exit(125)
signal.signal(signal.SIGINT, signal.SIG_DFL)
deadline = time.monotonic() + 2
signal.signal(signal.SIGALRM, lambda *_: os._exit(124))
signal.alarm(2)
source = read_exact(int.from_bytes(read_exact(4), "big"))
try:
    code = compile(source.decode("utf-8"), "submission.py", "exec")
except SyntaxError:
    os._exit(43)
signal.alarm(0)
signal.signal(signal.SIGALRM, signal.SIG_DFL)

child = os.fork()
if child == 0:
    signal.signal(signal.SIGINT, signal.default_int_handler)
    sys.argv = ["submission.py"]
    try:
        exec(code, {"__name__": "__main__", "__file__": "submission.py"})
    except SystemExit as error:
        os._exit(0 if error.code is None or error.code == 0 else 1)
    except BaseException:
        os._exit(1)
    os._exit(0)

while time.monotonic() < deadline:
    pid, status = os.waitpid(child, os.WNOHANG)
    if pid != 0:
        os._exit(0 if os.WIFEXITED(status) and os.WEXITSTATUS(status) == 0 else 42)
    time.sleep(0.005)
os._exit(124)
"#;

pub fn evaluate(image: &str, source: &str, cases: &[TestCase]) -> Result<RunResult> {
    if cases.is_empty() {
        return Err(io::Error::other("Python judging requires at least one test case").into());
    }
    let source_len = u32::try_from(source.len())?;
    for case in cases {
        let mut stdin = Vec::with_capacity(4 + source.len() + case.input.len());
        stdin.extend(source_len.to_be_bytes());
        stdin.extend(source.as_bytes());
        stdin.extend(case.input.as_bytes());
        let result = run_case(image, stdin, &case.expected)?;
        if result != RunResult::Accepted {
            return Ok(result);
        }
    }
    Ok(RunResult::Accepted)
}

fn run_case(image: &str, stdin: Vec<u8>, expected: &str) -> Result<RunResult> {
    let mut random = [0; 16];
    OsRng.try_fill_bytes(&mut random)?;
    let name = format!("codenexus-python-{:032x}", u128::from_be_bytes(random));
    let mut create = Command::new("docker");
    create.args([
        "create",
        "--quiet",
        "--rm",
        "--interactive",
        "--pull=never",
        "--name",
        &name,
        "--network=none",
        "--ipc=none",
        "--read-only",
        "--user=65534:65534",
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges",
        "--pids-limit=32",
        "--memory=128m",
        "--memory-swap=128m",
        "--cpus=1",
        "--ulimit=nofile=64:64",
        "--ulimit=core=0:0",
        "--log-driver=none",
        "--no-healthcheck",
        "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=16m",
        "--workdir=/tmp",
        "--entrypoint=/usr/local/bin/python3",
    ]);
    // Docker can inject proxy settings (including credentials) from CLI config.
    for proxy in [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "FTP_PROXY",
        "ALL_PROXY",
        "NO_PROXY",
        "http_proxy",
        "https_proxy",
        "ftp_proxy",
        "all_proxy",
        "no_proxy",
    ] {
        create.args(["--env", &format!("{proxy}=")]);
    }
    create.args(["--", image, "-I", "-B", "-u", "-c", SUPERVISOR]);
    let result = (|| {
        if !matches!(
            run_command(&mut create, None)?,
            CommandResult::Exited(status, _) if status.success()
        ) {
            return Err(io::Error::other("Docker could not create the Python container").into());
        }
        let mut start = Command::new("docker");
        start.args(["start", "--attach", "--interactive", &name]);
        match run_command(&mut start, Some(stdin))? {
            CommandResult::Exited(status, stdout) => match status.code() {
                Some(0) if output_matches(&stdout, expected) => Ok(RunResult::Accepted),
                Some(0) => Ok(RunResult::WrongAnswer),
                Some(42 | 137) => Ok(RunResult::RuntimeError),
                Some(43) => Ok(RunResult::CompilationError),
                Some(124) => Ok(RunResult::TimeLimitExceeded),
                _ => Err(io::Error::other("Docker could not run the Python container").into()),
            },
            CommandResult::Overflow => Ok(RunResult::OutputLimitExceeded),
            CommandResult::Timeout => {
                Err(io::Error::other("Docker did not finish within the worker deadline").into())
            }
        }
    })();

    // This also handles a create/start failure or an interrupted attachment.
    let mut remove = Command::new("docker");
    remove.args(["rm", "--force", &name]);
    let _ = run_command(&mut remove, None);
    result
}

fn output_matches(actual: &[u8], expected: &str) -> bool {
    let Ok(actual) = std::str::from_utf8(actual) else {
        return false;
    };
    actual.lines().eq(expected.lines())
}

enum CommandResult {
    Exited(ExitStatus, Vec<u8>),
    Timeout,
    Overflow,
}

fn run_command(command: &mut Command, stdin: Option<Vec<u8>>) -> io::Result<CommandResult> {
    let mut child = command
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some((mut pipe, bytes)) = child.stdin.take().zip(stdin) {
        thread::spawn(move || {
            let _ = pipe.write_all(&bytes);
        });
    }
    let overflow = Arc::new(AtomicBool::new(false));
    let stdout = read_bounded(child.stdout.take().unwrap(), Arc::clone(&overflow));
    let stderr = read_bounded(child.stderr.take().unwrap(), Arc::clone(&overflow));
    let deadline = Instant::now() + DOCKER_TIMEOUT;
    loop {
        if overflow.load(Ordering::Acquire) {
            let _ = child.kill();
            child.wait()?;
            return Ok(CommandResult::Overflow);
        }
        if let Some(status) = child.try_wait()? {
            let stdout = stdout
                .join()
                .map_err(|_| io::Error::other("stdout reader panicked"))??;
            stderr
                .join()
                .map_err(|_| io::Error::other("stderr reader panicked"))??;
            if overflow.load(Ordering::Acquire) {
                return Ok(CommandResult::Overflow);
            }
            return Ok(CommandResult::Exited(status, stdout));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            child.wait()?;
            return Ok(CommandResult::Timeout);
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn read_bounded(
    pipe: impl Read + Send + 'static,
    overflow: Arc<AtomicBool>,
) -> thread::JoinHandle<io::Result<Vec<u8>>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        pipe.take((OUTPUT_LIMIT + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() > OUTPUT_LIMIT {
            overflow.store(true, Ordering::Release);
        }
        Ok(bytes)
    })
}
