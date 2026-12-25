use std::io::{self, Read, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use rand_core::{OsRng, RngCore};

use super::{Result, RunResult, TestCase};

mod checker;
pub use checker::{
    judge_case, judge_case_measured, run_program_capture, CapturedRun, LearnerProgram,
};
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
const COMPILED_ARTIFACT_LIMIT: usize = 20 * 1024 * 1024;
const DOCKER_TIMEOUT: Duration = Duration::from_secs(8);
const RUN_FSIZE_LIMIT: &str = "--ulimit=fsize=16777216:16777216";
const COMPILE_FSIZE_LIMIT: &str = "--ulimit=fsize=33554432:33554432";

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

def write_all(fd, data):
    view = memoryview(data)
    written = 0
    while written < len(view):
        n = os.write(fd, view[written:])
        if n <= 0:
            break
        written += n
    return written

stderr_open = True

def forward_stderr(timeout=0.0):
    global stderr_bytes, stderr_open
    if not stderr_open:
        if timeout > 0:
            time.sleep(timeout)
        return
    if not selector.select(timeout):
        return
    data = os.read(stderr_read, 8192)
    if data:
        stderr_bytes += write_all(2, data)
    else:
        selector.unregister(stderr_read)
        stderr_open = False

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
            write_all(2, trailer)
            os._exit(status + 90)
    os._exit(status)

while True:
    now = time.monotonic()
    if now >= deadline:
        break
    forward_stderr(0.0)
    pid, status = os.waitpid(child, os.WNOHANG)
    if pid != 0:
        for _ in range(9):
            if not stderr_open:
                break
            forward_stderr(0.0)
        try:
            with open("/sys/fs/cgroup/memory.events", encoding="ascii") as events:
                if any(line.startswith("oom_kill ") and int(line.split()[1]) > 0 for line in events):
                    finish(44)
        except OSError:
            pass
        finish(0 if os.WIFEXITED(status) and os.WEXITSTATUS(status) == 0 else 42)
    remaining = deadline - time.monotonic()
    if remaining <= 0:
        break
    forward_stderr(min(0.005, remaining))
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
    let (mut run, name, mut stdin) = python_command(image, source, limits, false, input.len())?;
    stdin.extend_from_slice(input.as_bytes());
    run_learner(&mut run, &name, stdin, limits, stdout_limit)
}

fn python_command(
    image: &str,
    source: &str,
    limits: ExecutionLimits,
    interactive: bool,
    extra_stdin_bytes: usize,
) -> Result<(Command, String, Vec<u8>)> {
    validate_docker_image(image)?;
    let mut stdin = Vec::with_capacity(4 + source.len() + extra_stdin_bytes);
    stdin.extend_from_slice(&u32::try_from(source.len())?.to_be_bytes());
    stdin.extend_from_slice(source.as_bytes());
    let (mut run, name) = docker_container(&[
        &format!("--memory={}m", limits.memory_mib),
        &format!("--memory-swap={}m", limits.memory_mib),
        RUN_FSIZE_LIMIT,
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
pub struct JavaProgram(Vec<u8>);
pub struct RustProgram(Vec<u8>);
pub struct GoProgram(Vec<u8>);

pub enum CompiledProgram {
    Cpp(CppProgram),
    Java(JavaProgram),
    Rust(RustProgram),
    Go(GoProgram),
}

impl CompiledProgram {
    pub fn as_learner(&self) -> LearnerProgram<'_> {
        match self {
            Self::Cpp(p) => LearnerProgram::Cpp(p),
            Self::Java(p) => LearnerProgram::Java(p),
            Self::Rust(p) => LearnerProgram::Rust(p),
            Self::Go(p) => LearnerProgram::Go(p),
        }
    }
}

const RUST_COMPILE: &str = r#"
cat > /tmp/submission.rs || exit 125
timeout -s KILL 15 rustc -O -C debuginfo=0 --edition 2021 /tmp/submission.rs -o /tmp/submission >&2
status=$?
case "$status" in
    0) cat /tmp/submission || exit 125 ;;
    124|137) exit 124 ;;
    125|126|127) exit 125 ;;
    *) exit 43 ;;
esac
"#;

const GO_COMPILE: &str = r#"
mkdir -p /tmp/src /tmp/gocache /tmp/gopath || exit 125
cat > /tmp/src/main.go || exit 125
printf 'module submission\ngo 1.21\n' > /tmp/src/go.mod || exit 125
cd /tmp/src && HOME=/tmp GOCACHE=/tmp/gocache GOPATH=/tmp/gopath GOMAXPROCS=1 CGO_ENABLED=0 timeout -s KILL 15 go build -p 1 -o /tmp/submission . >&2
status=$?
case "$status" in
    0) cat /tmp/submission || exit 125 ;;
    124|137) exit 124 ;;
    125|126|127) exit 125 ;;
    *) exit 43 ;;
esac
"#;

const JAVA_COMPILE: &str = r#"
mkdir -p /tmp/jbuild || exit 125
cat > /tmp/jbuild/Main.java || exit 125
timeout -s KILL 15 javac -J-Xmx256m -J-XX:+UseSerialGC -J-XX:ActiveProcessorCount=1 -J-XX:CICompilerCount=2 -encoding UTF-8 -d /tmp/jbuild /tmp/jbuild/Main.java >&2
status=$?
case "$status" in
    0) (cd /tmp/jbuild && jar -J-Xmx128m -J-XX:+UseSerialGC -J-XX:ActiveProcessorCount=1 cf /tmp/submission.jar *.class) && cat /tmp/submission.jar || exit 125 ;;
    124|137) exit 124 ;;
    125|126|127) exit 125 ;;
    *) exit 43 ;;
esac
"#;

const ELF_RUN: &str = r#"
dd of=/tmp/submission bs="$1" count=1 iflag=fullblock 2>/dev/null || exit 125
test "$(wc -c < /tmp/submission)" -eq "$1" || exit 125
chmod 500 /tmp/submission || exit 125
if test -x /usr/bin/python3; then
    exec /usr/bin/python3 -I -B -u -c "$4" "$5" "$3" cpp
fi
if [ "$3" = interactive ]; then
    printf R && read -r -t 10 -n 1 marker && [ "$marker" = G ] || exit 125
fi
timeout -s KILL "$2" /bin/sh -c '/tmp/submission || exit 42'
status=$?
if test -r /sys/fs/cgroup/memory.events && grep -Eq '^oom_kill [1-9][0-9]*$' /sys/fs/cgroup/memory.events; then
    out_status=44
else
    case "$status" in
        0|42|124) out_status="$status" ;;
        137) out_status=124 ;;
        *) exit 125 ;;
    esac
fi
if test -r /sys/fs/cgroup/memory.peak; then
    peak=$(cat /sys/fs/cgroup/memory.peak 2>/dev/null)
    case "$peak" in
        ''|*[!0-9]*) ;;
        *) printf '\nCODENEXUS_PEAK_BYTES=%s\n' "$peak" >&2; exit $((out_status + 90)) ;;
    esac
fi
exit "$out_status"
"#;

const JAVA_RUN: &str = r#"
dd of=/tmp/submission.jar bs="$1" count=1 iflag=fullblock 2>/dev/null || exit 125
test "$(wc -c < /tmp/submission.jar)" -eq "$1" || exit 125
if [ "$3" = interactive ]; then
    printf R && read -r -t 10 -n 1 marker && [ "$marker" = G ] || exit 125
fi
timeout -s KILL "$2" java -Xms16m -Xmx"$4"m -XX:+UseSerialGC -XX:ActiveProcessorCount=1 -XX:CICompilerCount=2 -cp /tmp/submission.jar Main
status=$?
if test -r /sys/fs/cgroup/memory.events && grep -Eq '^oom_kill [1-9][0-9]*$' /sys/fs/cgroup/memory.events; then
    out_status=44
else
    case "$status" in
        0) out_status=0 ;;
        124|137) out_status=124 ;;
        *) out_status=42 ;;
    esac
fi
if test -r /sys/fs/cgroup/memory.peak; then
    peak=$(cat /sys/fs/cgroup/memory.peak 2>/dev/null)
    case "$peak" in
        ''|*[!0-9]*) ;;
        *) printf '\nCODENEXUS_PEAK_BYTES=%s\n' "$peak" >&2; exit $((out_status + 90)) ;;
    esac
fi
exit "$out_status"
"#;

fn learner_exit(code: Option<i32>) -> (Option<i32>, bool) {
    match code {
        Some(code @ (90 | 132 | 134 | 214)) => (Some(code - 90), true),
        code => (code, false),
    }
}

// Keep judge-controlled exit codes separate from compiler and program exits.
// Compiler resource caps defend against template/constexpr recursion and diagnostic bombs.
const CPP_COMPILE: &str = r#"
test -x /usr/local/bin/g++ || exit 125
cat > submission.cpp || exit 125
timeout --signal=KILL 5s /usr/local/bin/g++ -O2 -std=c++17 -pipe -ftemplate-depth=128 -fconstexpr-depth=128 -fconstexpr-ops-limit=1000000 -fmax-errors=20 submission.cpp -o submission >&2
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

/// Reject malformed, empty, or flag-like Docker image references before passing them to `docker run`.
/// When `CODENEXUS_REQUIRE_IMAGE_DIGEST=1` is enabled, enforces immutable `@sha256:` / `sha256:` pinning
/// uniformly across all judge languages.
pub fn validate_docker_image(image: &str) -> Result<()> {
    if image.is_empty()
        || image.len() > 256
        || image.starts_with('-')
        || !image.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b':' | b'/' | b'-' | b'@')
        })
    {
        return Err("Docker image reference must be a valid non-flag image name or digest".into());
    }
    if std::env::var("CODENEXUS_REQUIRE_IMAGE_DIGEST")
        .ok()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    {
        return validate_pinned_digest(image);
    }
    Ok(())
}

fn validate_pinned_digest(image: &str) -> Result<()> {
    let digest = if let Some(digest) = image.strip_prefix("sha256:") {
        Some(digest)
    } else if let Some((repo, digest)) = image.rsplit_once("@sha256:") {
        if repo.is_empty()
            || repo.contains('@')
            || repo.starts_with(['-', '/', ':', '.'])
            || repo.ends_with(['/', ':'])
        {
            None
        } else {
            Some(digest)
        }
    } else {
        None
    };
    if !digest.is_some_and(|digest| {
        digest.len() == 64
            && digest
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    }) {
        return Err("Docker image must be a digest-pinned Docker reference or image ID".into());
    }
    Ok(())
}

pub fn validate_cpp_image(image: &str) -> Result<()> {
    validate_docker_image(image)?;
    validate_pinned_digest(image)
}

pub fn compile_cpp(
    image: &str,
    source: &str,
) -> Result<std::result::Result<CppProgram, RunResult>> {
    Ok(compile_cpp_output(image, source)?.map_err(|(result, _)| result))
}

/// Compile C++ source once and return any source-only compilation diagnostic on failure.
pub fn compile_cpp_with_diagnostic(
    image: &str,
    source: &str,
) -> Result<std::result::Result<CppProgram, (RunResult, Option<CompilationDiagnostic>)>> {
    Ok(
        compile_cpp_output(image, source)?.map_err(|(result, stderr)| {
            let diagnostic = if result == RunResult::CompilationError {
                diagnostics::from_stderr(&stderr)
            } else {
                None
            };
            (result, diagnostic)
        }),
    )
}

type CompileOutcome = std::result::Result<CppProgram, (RunResult, Vec<u8>)>;

fn compile_cpp_output(image: &str, source: &str) -> Result<CompileOutcome> {
    validate_cpp_image(image)?;
    let (mut run, name) = docker_container(&[
        "--memory=512m",
        "--memory-swap=512m",
        "--pids-limit=64",
        "--ulimit=nofile=256:256",
        COMPILE_FSIZE_LIMIT,
        "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=32m",
        "--entrypoint=/bin/bash",
    ])?;
    run.args(["--", image, "--noprofile", "--norc", "-c", CPP_COMPILE]);
    match run_container(
        &mut run,
        &name,
        source.as_bytes().to_vec(),
        CPP_ARTIFACT_LIMIT,
        Duration::from_secs(15),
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
    let (mut run, name, mut stdin) = cpp_command(image, program, limits, false, input.len())?;
    stdin.extend_from_slice(input.as_bytes());
    run_learner(&mut run, &name, stdin, limits, stdout_limit)
}

fn cpp_command(
    image: &str,
    program: &CppProgram,
    limits: ExecutionLimits,
    interactive: bool,
    extra_stdin_bytes: usize,
) -> Result<(Command, String, Vec<u8>)> {
    validate_cpp_image(image)?;
    let (mut run, name) = docker_container(&[
        &format!("--memory={}m", limits.memory_mib),
        &format!("--memory-swap={}m", limits.memory_mib),
        RUN_FSIZE_LIMIT,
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
    let mut stdin = Vec::with_capacity(program.0.len() + extra_stdin_bytes);
    stdin.extend_from_slice(&program.0);
    Ok((run, name, stdin))
}

pub fn compile_for_language_with_diagnostic(
    image: &str,
    language: crate::ide::Language,
    source: &str,
) -> Result<std::result::Result<CompiledProgram, (RunResult, Option<CompilationDiagnostic>)>> {
    Ok(
        compile_for_language_output(image, language, source)?.map_err(|(result, stderr)| {
            let diagnostic = if result == RunResult::CompilationError {
                diagnostics::from_stderr(&stderr)
            } else {
                None
            };
            (result, diagnostic)
        }),
    )
}

pub(super) fn compile_for_language_output(
    image: &str,
    language: crate::ide::Language,
    source: &str,
) -> Result<std::result::Result<CompiledProgram, (RunResult, Vec<u8>)>> {
    use crate::ide::Language;
    match language {
        Language::Python3 => Err("python3 does not use ahead-of-time compilation".into()),
        Language::Cpp => Ok(compile_cpp_output(image, source)?.map(CompiledProgram::Cpp)),
        Language::Rust => {
            validate_docker_image(image)?;
            let (mut run, name) = docker_container(&[
                "--memory=1024m",
                "--memory-swap=1024m",
                "--pids-limit=64",
                "--ulimit=nofile=256:256",
                COMPILE_FSIZE_LIMIT,
                "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=128m",
                "--entrypoint=/bin/sh",
            ])?;
            run.args(["--", image, "-c", RUST_COMPILE]);
            compile_shell_artifact(&mut run, &name, source, COMPILED_ARTIFACT_LIMIT, "Rust")
                .map(|res| res.map(|bytes| CompiledProgram::Rust(RustProgram(bytes))))
        }
        Language::Go => {
            validate_docker_image(image)?;
            let (mut run, name) = docker_container(&[
                "--memory=1024m",
                "--memory-swap=1024m",
                "--pids-limit=64",
                "--ulimit=nofile=256:256",
                COMPILE_FSIZE_LIMIT,
                "--tmpfs=/tmp:rw,exec,nosuid,nodev,size=128m",
                "--entrypoint=/bin/sh",
            ])?;
            run.args(["--", image, "-c", GO_COMPILE]);
            compile_shell_artifact(&mut run, &name, source, COMPILED_ARTIFACT_LIMIT, "Go")
                .map(|res| res.map(|bytes| CompiledProgram::Go(GoProgram(bytes))))
        }
        Language::Java => {
            validate_docker_image(image)?;
            let (mut run, name) = docker_container(&[
                "--memory=512m",
                "--memory-swap=512m",
                "--pids-limit=64",
                "--ulimit=nofile=256:256",
                COMPILE_FSIZE_LIMIT,
                "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=64m",
                "--entrypoint=/bin/sh",
            ])?;
            run.args(["--", image, "-c", JAVA_COMPILE]);
            compile_shell_artifact(&mut run, &name, source, CPP_ARTIFACT_LIMIT, "Java")
                .map(|res| res.map(|bytes| CompiledProgram::Java(JavaProgram(bytes))))
        }
    }
}

type CompiledArtifactResult = std::result::Result<Vec<u8>, (RunResult, Vec<u8>)>;

fn compile_shell_artifact(
    run: &mut Command,
    name: &str,
    source: &str,
    limit: usize,
    label: &str,
) -> Result<CompiledArtifactResult> {
    match run_container(
        run,
        name,
        source.as_bytes().to_vec(),
        limit,
        Duration::from_secs(20),
    )? {
        CommandResult::Exited(status, artifact, stderr) => match status.code() {
            Some(0) if !artifact.is_empty() => Ok(Ok(artifact)),
            Some(43) => Ok(Err((RunResult::CompilationError, stderr))),
            Some(124) => Ok(Err((RunResult::TimeLimitExceeded, Vec::new()))),
            _ => Err(
                io::Error::other(format!("Docker could not compile the {label} submission")).into(),
            ),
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

fn elf_command(
    image: &str,
    binary: &[u8],
    limits: ExecutionLimits,
    interactive: bool,
    extra_stdin_bytes: usize,
) -> Result<(Command, String, Vec<u8>)> {
    validate_docker_image(image)?;
    // Account for the binary stored in /tmp tmpfs so large Go/Rust artifacts do not
    // cause false pre-main OOM kills on low memory_mib limits.
    let artifact_mib = binary.len().div_ceil(1024 * 1024) as u32;
    let container_mib = limits.memory_mib.saturating_add(artifact_mib);
    let tmpfs_mib = artifact_mib.saturating_add(16).max(32);
    let (mut run, name) = docker_container(&[
        &format!("--memory={container_mib}m"),
        &format!("--memory-swap={container_mib}m"),
        RUN_FSIZE_LIMIT,
        &format!("--tmpfs=/tmp:rw,exec,nosuid,nodev,size={tmpfs_mib}m"),
        "--entrypoint=/bin/sh",
    ])?;
    run.args([
        "--",
        image,
        "-c",
        ELF_RUN,
        "codenexus-elf",
        &binary.len().to_string(),
        &format!("{}.{:03}s", limits.time_ms / 1000, limits.time_ms % 1000),
        if interactive { "interactive" } else { "batch" },
        LEARNER_SUPERVISOR,
        &limits.time_ms.to_string(),
    ]);
    let mut stdin = Vec::with_capacity(binary.len() + extra_stdin_bytes);
    stdin.extend_from_slice(binary);
    Ok((run, name, stdin))
}

fn java_command(
    image: &str,
    jar: &[u8],
    limits: ExecutionLimits,
    interactive: bool,
    extra_stdin_bytes: usize,
) -> Result<(Command, String, Vec<u8>)> {
    validate_docker_image(image)?;
    let heap_mib = limits.memory_mib.saturating_sub(48).max(32);
    let container_mib = limits.memory_mib.max(96);
    let (mut run, name) = docker_container(&[
        &format!("--memory={container_mib}m"),
        &format!("--memory-swap={container_mib}m"),
        "--pids-limit=64",
        "--ulimit=nofile=256:256",
        RUN_FSIZE_LIMIT,
        "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=32m",
        "--entrypoint=/bin/sh",
    ])?;
    run.args([
        "--",
        image,
        "-c",
        JAVA_RUN,
        "codenexus-java",
        &jar.len().to_string(),
        &format!("{}.{:03}s", limits.time_ms / 1000, limits.time_ms % 1000),
        if interactive { "interactive" } else { "batch" },
        &heap_mib.to_string(),
    ]);
    let mut stdin = Vec::with_capacity(jar.len() + extra_stdin_bytes);
    stdin.extend_from_slice(jar);
    Ok((run, name, stdin))
}

fn run_elf(
    image: &str,
    binary: &[u8],
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
) -> Result<CaseOutput> {
    let (mut run, name, mut stdin) = elf_command(image, binary, limits, false, input.len())?;
    stdin.extend_from_slice(input.as_bytes());
    run_learner(&mut run, &name, stdin, limits, stdout_limit)
}

fn run_java(
    image: &str,
    jar: &[u8],
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
) -> Result<CaseOutput> {
    let (mut run, name, mut stdin) = java_command(image, jar, limits, false, input.len())?;
    stdin.extend_from_slice(input.as_bytes());
    run_learner(&mut run, &name, stdin, limits, stdout_limit)
}

fn docker_base_args(name: &str, resources: &[&str]) -> Vec<String> {
    let mut args: Vec<String> = [
        "run",
        "--rm",
        "--interactive",
        "--pull=never",
        "--name",
        name,
        "--network=none",
        "--ipc=none",
        "--read-only",
        "--user=65534:65534",
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges:true",
        "--pids-limit=32",
        "--cpus=1",
        "--ulimit=nofile=64:64",
        "--ulimit=core=0:0",
        "--log-driver=none",
        "--no-healthcheck",
        "--workdir=/tmp",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    args.extend(resources.iter().map(|flag| (*flag).to_owned()));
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
        args.push("--env".to_owned());
        args.push(format!("{proxy}="));
    }
    args
}

fn docker_container(resources: &[&str]) -> Result<(Command, String)> {
    let mut random = [0; 16];
    OsRng.try_fill_bytes(&mut random)?;
    let name = format!("codenexus-judge-{:032x}", u128::from_be_bytes(random));
    let mut run = Command::new("docker");
    run.args(docker_base_args(&name, resources));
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
    fn normalize(s: &str) -> Vec<&str> {
        let mut lines: Vec<&str> = s
            .lines()
            .map(|line| line.trim_end_matches([' ', '\t']))
            .collect();
        while lines.last().is_some_and(|line| line.is_empty()) {
            lines.pop();
        }
        lines
    }
    let Ok(actual) = std::str::from_utf8(actual) else {
        return false;
    };
    normalize(actual) == normalize(expected)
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
    let stdout_overflow = Arc::new(AtomicBool::new(false));
    let stdout = read_bounded(
        child.stdout.take().unwrap(),
        stdout_limit,
        Arc::clone(&stdout_overflow),
    );
    // Cap stderr independently while preserving the trailing bytes (e.g. CODENEXUS_PEAK_BYTES=)
    // so noisy learner stderr never falsely triggers stdout OutputLimitExceeded.
    let stderr = read_stderr_capped(child.stderr.take().unwrap(), OUTPUT_LIMIT);
    let deadline = Instant::now() + timeout;
    let mut poll_ms = 1u64;
    loop {
        if stdout_overflow.load(Ordering::Acquire) {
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
            if stdout_overflow.load(Ordering::Acquire) {
                return Ok(CommandResult::Overflow);
            }
            return Ok(CommandResult::Exited(status, stdout, stderr));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            child.wait()?;
            return Ok(CommandResult::Timeout);
        }
        thread::sleep(Duration::from_millis(poll_ms));
        poll_ms = (poll_ms + 1).min(5);
    }
}

fn read_stderr_capped(
    mut pipe: impl Read + Send + 'static,
    limit: usize,
) -> thread::JoinHandle<io::Result<Vec<u8>>> {
    const TAIL_RESERVE: usize = 128;
    thread::spawn(move || {
        let mut head = Vec::new();
        let mut tail = Vec::new();
        let mut buf = [0u8; 4096];
        let mut truncated = false;
        loop {
            let n = pipe.read(&mut buf)?;
            if n == 0 {
                break;
            }
            let chunk = &buf[..n];
            if !truncated {
                let avail = limit.saturating_sub(head.len());
                if chunk.len() <= avail {
                    head.extend_from_slice(chunk);
                } else {
                    head.extend_from_slice(&chunk[..avail]);
                    truncated = true;
                }
            }
            if truncated {
                tail.extend_from_slice(chunk);
                if tail.len() > TAIL_RESERVE {
                    let drop_n = tail.len() - TAIL_RESERVE;
                    tail.drain(..drop_n);
                }
            }
        }
        if truncated {
            let keep = limit.saturating_sub(tail.len());
            head.truncate(keep);
            head.extend_from_slice(&tail);
        }
        Ok(head)
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_matches_normalizes_trailing_spaces_and_blank_lines() {
        assert!(output_matches(b"1 2  \r\n3\t\n\n", "1 2\n3\n"));
        assert!(!output_matches(b"1  2\n", "1 2\n"));
        assert!(!output_matches(b" 1 2\n", "1 2\n"));
    }

    #[test]
    fn docker_sandbox_enforces_isolation_and_resource_hardening_flags() {
        let args = docker_base_args(
            "codenexus-judge-test",
            &[
                "--memory=128m",
                "--memory-swap=128m",
                RUN_FSIZE_LIMIT,
                "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=16m",
            ],
        );
        for required in [
            "--rm",
            "--pull=never",
            "--network=none",
            "--ipc=none",
            "--read-only",
            "--user=65534:65534",
            "--cap-drop=ALL",
            "--security-opt=no-new-privileges:true",
            "--pids-limit=32",
            "--ulimit=nofile=64:64",
            "--ulimit=core=0:0",
            RUN_FSIZE_LIMIT,
            "--memory=128m",
            "--memory-swap=128m",
            "--log-driver=none",
        ] {
            assert!(
                args.iter().any(|arg| arg == required),
                "missing required sandbox flag: {required}"
            );
        }
        assert!(args.iter().any(|arg| arg == "HTTP_PROXY="));
        assert!(args.iter().any(|arg| arg == "HTTPS_PROXY="));
    }

    #[test]
    fn image_validators_reject_flag_injection_and_malformed_digests() {
        let digest = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert!(validate_docker_image("public.ecr.aws/docker/library/python:3.12-alpine").is_ok());
        assert!(validate_docker_image("").is_err());
        assert!(validate_docker_image("--privileged").is_err());
        assert!(validate_docker_image("python:3.12 --privileged").is_err());
        assert!(validate_docker_image("python:3.12\n--privileged").is_err());

        assert!(validate_cpp_image(&format!("sha256:{digest}")).is_ok());
        assert!(validate_cpp_image(&format!("gcc@sha256:{digest}")).is_ok());
        assert!(validate_cpp_image(&format!(
            "public.ecr.aws/docker/library/gcc@sha256:{digest}"
        ))
        .is_ok());
        // Reject unpinned, flag-like, or empty-repo digest references.
        assert!(validate_cpp_image("gcc:14").is_err());
        assert!(validate_cpp_image(&format!("@sha256:{digest}")).is_err());
        assert!(validate_cpp_image(&format!("-bad@sha256:{digest}")).is_err());
        assert!(validate_cpp_image(&format!("bad name@sha256:{digest}")).is_err());
        assert!(validate_cpp_image(&format!("a@b@sha256:{digest}")).is_err());
    }

    #[test]
    fn cpp_compile_script_enforces_compiler_bomb_caps() {
        for flag in [
            "-ftemplate-depth=",
            "-fconstexpr-depth=",
            "-fconstexpr-ops-limit=",
            "-fmax-errors=",
        ] {
            assert!(
                CPP_COMPILE.contains(flag),
                "CPP_COMPILE missing bomb protection flag: {flag}"
            );
        }
    }

    #[test]
    fn multi_language_compile_scripts_enforce_timeouts_and_exit_codes() {
        for (name, script) in [
            ("RUST_COMPILE", RUST_COMPILE),
            ("GO_COMPILE", GO_COMPILE),
            ("JAVA_COMPILE", JAVA_COMPILE),
        ] {
            assert!(script.contains("timeout "), "{name} missing timeout cap");
            assert!(script.contains("exit 43"), "{name} missing CE exit code 43");
            assert!(
                script.contains("exit 124"),
                "{name} missing TLE exit code 124"
            );
        }
        assert!(GO_COMPILE.contains("CGO_ENABLED=0"));
        assert!(JAVA_COMPILE.contains("javac"));
        assert!(JAVA_RUN.contains("oom_kill"));
    }
}
