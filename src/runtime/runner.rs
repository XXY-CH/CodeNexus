use std::io::{self, Read, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use rand_core::{OsRng, RngCore};

use super::{Result, RunResult, TestCase};

mod checker;
pub use checker::{judge_case, judge_case_measured, LearnerProgram};
mod diagnostics;
pub use diagnostics::{compilation_diagnostic, CompilationDiagnostic};
mod interactive;
pub use interactive::{judge_interactive_case, judge_interactive_case_measured};
mod sample;
pub(crate) use sample::{execute_judged_sample, SampleJudge};
pub use sample::{execute_public_sample, SampleExecution, TextPreview};

/// Limits on one execution of learner code. Compiler resources are independent.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct ExecutionLimits {
    time_ms: u32,
    memory_mib: u32,
}

impl ExecutionLimits {
    pub fn new(time_ms: u32, memory_mib: u32) -> Result<Self> {
        if !(50..=10000).contains(&time_ms) || !(16..=512).contains(&memory_mib) {
            return Err("execution limits require 50..10000 ms and 16..512 MiB".into());
        }
        Ok(Self {
            time_ms,
            memory_mib,
        })
    }

    pub fn time_ms(self) -> u32 {
        self.time_ms
    }
    pub fn memory_mib(self) -> u32 {
        self.memory_mib
    }
    fn duration(self) -> Duration {
        Duration::from_millis(u64::from(self.time_ms))
    }
}

impl Default for ExecutionLimits {
    fn default() -> Self {
        Self {
            time_ms: 2000,
            memory_mib: 128,
        }
    }
}

const OUTPUT_LIMIT: usize = 64 * 1024;
const BATCH_STDOUT_LIMIT: usize = super::store::MAX_CASE_BYTES;
const CPP_ARTIFACT_LIMIT: usize = 8 * 1024 * 1024;
const DOCKER_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Default)]
pub struct CaseMetrics {
    pub elapsed_ms: Option<u32>,
    pub peak_memory_bytes: Option<u64>,
}

fn elapsed_ms(start: Instant) -> u32 {
    start.elapsed().as_millis().min(u128::from(u32::MAX)) as u32
}

fn take_peak(stderr: &mut Vec<u8>) -> Option<u64> {
    let tail = stderr.strip_suffix(b"\n")?;
    let start = tail.iter().rposition(|b| *b == b'\n')?;
    let value = tail[start + 1..].strip_prefix(b"CODENEXUS_PEAK_BYTES=")?;
    let bytes = std::str::from_utf8(value).ok()?.parse().ok();
    stderr.truncate(start);
    bytes
}

// Python runs as PID 1 so the kernel stops the container's remaining processes
// when the supervisor exits, including when the worker or Docker client dies.
const LEARNER_SUPERVISOR: &str = r#"
import ctypes
import os
import selectors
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
seconds = int(sys.argv[1]) / 1000
deadline = time.monotonic() + seconds
signal.signal(signal.SIGALRM, lambda *_: os._exit(124))
signal.setitimer(signal.ITIMER_REAL, seconds)
cpp = len(sys.argv) > 3 and sys.argv[3] == 'cpp'
if not cpp:
    source = read_exact(int.from_bytes(read_exact(4), "big"))
    try:
        code = compile(source.decode("utf-8"), "submission.py", "exec")
    except SyntaxError as error:
        print(f"submission.py:{error.lineno}:{error.offset}: SyntaxError: {error.msg}", file=sys.stderr)
        os._exit(43)
if len(sys.argv) > 2 and sys.argv[2] == 'interactive':
    os.write(1, b'R')
    if read_exact(1) != b'G': os._exit(125)
    deadline = time.monotonic() + seconds
signal.setitimer(signal.ITIMER_REAL, 0)
signal.signal(signal.SIGALRM, signal.SIG_DFL)

stderr_read, stderr_write = os.pipe()
child = os.fork()
if child == 0:
    os.close(stderr_read)
    os.dup2(stderr_write, 2)
    os.close(stderr_write)
    if cpp:
        os.execv("/tmp/submission", ["/tmp/submission"])
    signal.signal(signal.SIGINT, signal.default_int_handler)
    sys.argv = ["submission.py"]
    try:
        exec(code, {"__name__": "__main__", "__file__": "submission.py"})
    except SystemExit as error:
        os._exit(0 if error.code is None or error.code == 0 else 1)
    except BaseException:
        os._exit(1)
    os._exit(0)

os.close(stderr_write)
os.set_blocking(stderr_read, False)
selector = selectors.DefaultSelector()
selector.register(stderr_read, selectors.EVENT_READ)
stderr_bytes = 0

def forward_stderr():
    global stderr_bytes
    if not selector.select(0):
        return
    data = os.read(stderr_read, 8192)
    if data:
        os.write(2, data)
        stderr_bytes += len(data)
    else:
        selector.unregister(stderr_read)

def finish(status):
    try:
        with open("/sys/fs/cgroup/memory.peak", encoding="ascii") as peak:
            value = int(peak.read())
    except (OSError, ValueError):
        value = 0
    # Forwarding stops before this trusted trailer. The child never inherits the
    # supervisor's stderr. Mark its presence in the supervisor's exit code.
    if value > 0:
        trailer = f"\nCODENEXUS_PEAK_BYTES={value}\n".encode("ascii")
        if stderr_bytes + len(trailer) <= 65536:
            os.write(2, trailer)
            os._exit(status + 90)
    os._exit(status)

while time.monotonic() < deadline:
    forward_stderr()
    pid, status = os.waitpid(child, os.WNOHANG)
    if pid != 0:
        for _ in range(9):
            forward_stderr()
        try:
            with open("/sys/fs/cgroup/memory.events", encoding="ascii") as events:
                if any(line.startswith("oom_kill ") and int(line.split()[1]) > 0 for line in events):
                    finish(44)
        except OSError:
            pass
        finish(0 if os.WIFEXITED(status) and os.WEXITSTATUS(status) == 0 else 42)
    time.sleep(0.005)
finish(124)
"#;

pub fn evaluate(image: &str, source: &str, cases: &[TestCase]) -> Result<RunResult> {
    evaluate_with_limits(image, source, cases, ExecutionLimits::default())
}

pub fn evaluate_with_limits(
    image: &str,
    source: &str,
    cases: &[TestCase],
    limits: ExecutionLimits,
) -> Result<RunResult> {
    if cases.is_empty() {
        return Err(io::Error::other("Python judging requires at least one test case").into());
    }
    for case in cases {
        let output = run_python(image, source, &case.input, limits, BATCH_STDOUT_LIMIT)?;
        let verdict = output.verdict(&case.expected);
        if verdict != RunResult::Accepted {
            return Ok(verdict);
        }
    }
    Ok(RunResult::Accepted)
}

fn run_python(
    image: &str,
    source: &str,
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
) -> Result<CaseOutput> {
    let (mut run, name, mut stdin) = python_command(image, source, limits, false)?;
    stdin.extend(input.as_bytes());
    run_learner(&mut run, &name, stdin, limits, stdout_limit)
}

fn python_command(
    image: &str,
    source: &str,
    limits: ExecutionLimits,
    interactive: bool,
) -> Result<(Command, String, Vec<u8>)> {
    let mut stdin = Vec::with_capacity(4 + source.len());
    stdin.extend(u32::try_from(source.len())?.to_be_bytes());
    stdin.extend(source.as_bytes());
    let (mut run, name) = docker_container(&[
        &format!("--memory={}m", limits.memory_mib),
        &format!("--memory-swap={}m", limits.memory_mib),
        "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=16m",
        "--entrypoint=/usr/local/bin/python3",
    ])?;
    run.args([
        "--",
        image,
        "-I",
        "-B",
        "-u",
        "-c",
        LEARNER_SUPERVISOR,
        &limits.time_ms.to_string(),
    ]);
    if interactive {
        run.arg("interactive");
    }
    Ok((run, name, stdin))
}

struct CaseOutput {
    failure: Option<RunResult>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    peak_memory_bytes: Option<u64>,
}

impl CaseOutput {
    fn verdict(&self, expected: &str) -> RunResult {
        self.failure.unwrap_or_else(|| {
            if output_matches(&self.stdout, expected) {
                RunResult::Accepted
            } else {
                RunResult::WrongAnswer
            }
        })
    }
}

fn run_learner(
    run: &mut Command,
    name: &str,
    stdin: Vec<u8>,
    limits: ExecutionLimits,
    stdout_limit: usize,
) -> Result<CaseOutput> {
    match run_container(
        run,
        name,
        stdin,
        stdout_limit,
        DOCKER_TIMEOUT + limits.duration(),
    )? {
        CommandResult::Exited(status, stdout, mut stderr) => {
            let (code, has_peak) = learner_exit(status.code());
            let failure = match code {
                Some(0) => None,
                Some(42 | 137) => Some(RunResult::RuntimeError),
                Some(43) => Some(RunResult::CompilationError),
                Some(44) => Some(RunResult::MemoryLimitExceeded),
                Some(124) => Some(RunResult::TimeLimitExceeded),
                _ => return Err(io::Error::other("Docker could not run the submission").into()),
            };
            Ok(CaseOutput {
                failure,
                stdout,
                peak_memory_bytes: has_peak.then(|| take_peak(&mut stderr)).flatten(),
                stderr,
            })
        }
        CommandResult::Overflow => Ok(CaseOutput {
            failure: Some(RunResult::OutputLimitExceeded),
            stdout: Vec::new(),
            stderr: Vec::new(),
            peak_memory_bytes: None,
        }),
        CommandResult::Timeout => {
            Err(io::Error::other("Docker exceeded the worker deadline").into())
        }
    }
}

pub struct CppProgram(Vec<u8>);

fn learner_exit(code: Option<i32>) -> (Option<i32>, bool) {
    match code {
        Some(code @ (90 | 132 | 134 | 214)) => (Some(code - 90), true),
        code => (code, false),
    }
}

// Keep judge-controlled exit codes separate from compiler and program exits.
const CPP_COMPILE: &str = r#"
test -x /usr/local/bin/g++ || exit 125
cat > submission.cpp || exit 125
timeout --signal=KILL 5s /usr/local/bin/g++ -O2 -std=c++17 -pipe submission.cpp -o submission >&2
status=$?
case "$status" in
    0) cat submission || exit 125 ;;
    124|137) exit 124 ;;
    125|126|127) exit 125 ;;
    *) exit 43 ;;
esac
"#;

const CPP_RUN: &str = r#"
dd of=/tmp/submission bs="$1" count=1 iflag=fullblock status=none || exit 125
test "$(stat -c %s /tmp/submission)" = "$1" || exit 125
chmod 500 /tmp/submission || exit 125
if test -x /usr/bin/python3; then
    exec /usr/bin/python3 -I -B -u -c "$4" "$5" "$3" cpp
fi
if [ "$3" = interactive ]; then
    printf R && read -r -t 10 -N 1 marker && [ "$marker" = G ] || exit 125
fi
timeout --kill-after=0.1s "$2" /bin/bash -c '/tmp/submission || exit 42'
status=$?
if test -r /sys/fs/cgroup/memory.events && grep -Eq '^oom_kill [1-9][0-9]*$' /sys/fs/cgroup/memory.events; then exit 44; fi
case "$status" in
    0|42|124) exit "$status" ;;
    137) exit 124 ;;
    *) exit 125 ;;
esac
"#;

pub fn validate_cpp_image(image: &str) -> Result<()> {
    let digest = image
        .strip_prefix("sha256:")
        .or_else(|| image.rsplit_once("@sha256:").map(|(_, digest)| digest));
    if !digest.is_some_and(|digest| {
        digest.len() == 64
            && digest
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    }) {
        return Err(
            "CODENEXUS_CPP_IMAGE must be a digest-pinned Docker reference or image ID".into(),
        );
    }
    Ok(())
}

pub fn compile_cpp(
    image: &str,
    source: &str,
) -> Result<std::result::Result<CppProgram, RunResult>> {
    Ok(compile_cpp_output(image, source)?.map_err(|(result, _)| result))
}

type CompileOutcome = std::result::Result<CppProgram, (RunResult, Vec<u8>)>;

fn compile_cpp_output(image: &str, source: &str) -> Result<CompileOutcome> {
    validate_cpp_image(image)?;
    let (mut run, name) = docker_container(&[
        "--memory=512m",
        "--memory-swap=512m",
        "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=32m",
        "--entrypoint=/bin/bash",
    ])?;
    run.args(["--", image, "--noprofile", "--norc", "-c", CPP_COMPILE]);
    match run_container(
        &mut run,
        &name,
        source.as_bytes().to_vec(),
        CPP_ARTIFACT_LIMIT,
        DOCKER_TIMEOUT,
    )? {
        CommandResult::Exited(status, artifact, stderr) => match status.code() {
            Some(0) if !artifact.is_empty() => Ok(Ok(CppProgram(artifact))),
            Some(43) => Ok(Err((RunResult::CompilationError, stderr))),
            Some(124) => Ok(Err((RunResult::TimeLimitExceeded, Vec::new()))),
            _ => Err(io::Error::other("Docker could not compile the C++ submission").into()),
        },
        CommandResult::Overflow => Ok(Err((
            RunResult::CompilationError,
            b"Compiler output limit exceeded".to_vec(),
        ))),
        CommandResult::Timeout => {
            Err(io::Error::other("Docker exceeded the compiler deadline").into())
        }
    }
}

pub fn evaluate_cpp_case(image: &str, program: &CppProgram, case: &TestCase) -> Result<RunResult> {
    evaluate_cpp_case_with_limits(image, program, case, ExecutionLimits::default())
}

pub fn evaluate_cpp_case_with_limits(
    image: &str,
    program: &CppProgram,
    case: &TestCase,
    limits: ExecutionLimits,
) -> Result<RunResult> {
    Ok(run_cpp(image, program, &case.input, limits, BATCH_STDOUT_LIMIT)?.verdict(&case.expected))
}

fn run_cpp(
    image: &str,
    program: &CppProgram,
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
) -> Result<CaseOutput> {
    let (mut run, name, mut stdin) = cpp_command(image, program, limits, false)?;
    stdin.extend(input.as_bytes());
    run_learner(&mut run, &name, stdin, limits, stdout_limit)
}

fn cpp_command(
    image: &str,
    program: &CppProgram,
    limits: ExecutionLimits,
    interactive: bool,
) -> Result<(Command, String, Vec<u8>)> {
    validate_cpp_image(image)?;
    let (mut run, name) = docker_container(&[
        &format!("--memory={}m", limits.memory_mib),
        &format!("--memory-swap={}m", limits.memory_mib),
        "--tmpfs=/tmp:rw,exec,nosuid,nodev,size=16m",
        "--entrypoint=/bin/bash",
    ])?;
    run.args([
        "--",
        image,
        "--noprofile",
        "--norc",
        "-c",
        CPP_RUN,
        "codenexus-cpp",
        &program.0.len().to_string(),
        &format!("{}.{:03}s", limits.time_ms / 1000, limits.time_ms % 1000),
        if interactive { "interactive" } else { "batch" },
        LEARNER_SUPERVISOR,
        &limits.time_ms.to_string(),
    ]);
    Ok((run, name, program.0.clone()))
}

fn docker_container(resources: &[&str]) -> Result<(Command, String)> {
    let mut random = [0; 16];
    OsRng.try_fill_bytes(&mut random)?;
    let name = format!("codenexus-judge-{:032x}", u128::from_be_bytes(random));
    let mut run = Command::new("docker");
    run.args([
        "run",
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
        "--cpus=1",
        "--ulimit=nofile=64:64",
        "--ulimit=core=0:0",
        "--log-driver=none",
        "--no-healthcheck",
        "--workdir=/tmp",
    ]);
    run.args(resources);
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
        run.args(["--env", &format!("{proxy}=")]);
    }
    Ok((run, name))
}

fn run_container(
    run: &mut Command,
    name: &str,
    stdin: Vec<u8>,
    stdout_limit: usize,
    timeout: Duration,
) -> io::Result<CommandResult> {
    let result = run_command(run, Some(stdin), stdout_limit, timeout);
    if !matches!(&result, Ok(CommandResult::Exited(status, _, _)) if matches!(status.code(), Some(0 | 42 | 43 | 44 | 90 | 124 | 132 | 134 | 137 | 214)))
    {
        // --rm handles completed runs. Interrupted Docker clients can leave a
        // container running, so clean up by its unpredictable per-case name.
        let mut remove = Command::new("docker");
        remove.args(["rm", "--force", name]);
        let _ = run_command(&mut remove, None, OUTPUT_LIMIT, DOCKER_TIMEOUT);
    }
    result
}

fn output_matches(actual: &[u8], expected: &str) -> bool {
    let Ok(actual) = std::str::from_utf8(actual) else {
        return false;
    };
    actual.lines().eq(expected.lines())
}

enum CommandResult {
    Exited(ExitStatus, Vec<u8>, Vec<u8>),
    Timeout,
    Overflow,
}

fn run_command(
    command: &mut Command,
    stdin: Option<Vec<u8>>,
    stdout_limit: usize,
    timeout: Duration,
) -> io::Result<CommandResult> {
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
    let stdout = read_bounded(
        child.stdout.take().unwrap(),
        stdout_limit,
        Arc::clone(&overflow),
    );
    let stderr = read_bounded(
        child.stderr.take().unwrap(),
        OUTPUT_LIMIT,
        Arc::clone(&overflow),
    );
    let deadline = Instant::now() + timeout;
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
            let stderr = stderr
                .join()
                .map_err(|_| io::Error::other("stderr reader panicked"))??;
            if overflow.load(Ordering::Acquire) {
                return Ok(CommandResult::Overflow);
            }
            return Ok(CommandResult::Exited(status, stdout, stderr));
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
    limit: usize,
    overflow: Arc<AtomicBool>,
) -> thread::JoinHandle<io::Result<Vec<u8>>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        pipe.take((limit + 1) as u64).read_to_end(&mut bytes)?;
        if bytes.len() > limit {
            overflow.store(true, Ordering::Release);
        }
        Ok(bytes)
    })
}
