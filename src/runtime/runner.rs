use std::io::{self, Read, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rand_core::{OsRng, RngCore};

use super::{Result, RunResult, TestCase};

mod checker;
pub use checker::{
    extract_answer_for_case, judge_answer_only_case, judge_case, judge_case_measured,
    judge_case_measured_io, run_program_capture, CapturedRun, LearnerProgram,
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
const DOCKER_TIMEOUT: Duration = Duration::from_secs(15);
const DOCKER_RM_TIMEOUT: Duration = Duration::from_secs(10);
const CONTAINER_LABEL_MANAGED: &str = "codenexus.managed=judge";
const CONTAINER_NAME_PREFIX: &str = "codenexus-judge-";
const RUN_FSIZE_LIMIT: &str = "--ulimit=fsize=16777216:16777216";
const COMPILE_FSIZE_LIMIT: &str = "--ulimit=fsize=33554432:33554432";

static CONTAINERS_SPAWNED: AtomicU64 = AtomicU64::new(0);
static CONTAINERS_RETRIED: AtomicU64 = AtomicU64::new(0);
static CONTAINERS_REAPED: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainerPoolStats {
    pub spawned: u64,
    pub retried: u64,
    pub reaped: u64,
    pub active: usize,
    pub limit: usize,
}

struct DockerSlotPool {
    limit: usize,
    active: Mutex<usize>,
    available: Condvar,
}

impl DockerSlotPool {
    fn new(limit: usize) -> Self {
        Self {
            limit: limit.clamp(1, 128),
            active: Mutex::new(0),
            available: Condvar::new(),
        }
    }

    fn acquire(&self) -> DockerSlotGuard<'_> {
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        while *active >= self.limit {
            active = self
                .available
                .wait(active)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        *active += 1;
        DockerSlotGuard { pool: self }
    }

    fn active_count(&self) -> usize {
        *self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

pub(super) struct DockerSlotGuard<'a> {
    pool: &'a DockerSlotPool,
}

impl Drop for DockerSlotGuard<'_> {
    fn drop(&mut self) {
        let mut active = self
            .pool
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *active = active.saturating_sub(1);
        self.pool.available.notify_one();
    }
}

fn global_docker_pool() -> &'static DockerSlotPool {
    static POOL: OnceLock<DockerSlotPool> = OnceLock::new();
    POOL.get_or_init(|| {
        let configured = std::env::var("CODENEXUS_DOCKER_MAX_CONCURRENT")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(16);
        DockerSlotPool::new(configured)
    })
}

pub(super) fn acquire_docker_slot() -> DockerSlotGuard<'static> {
    global_docker_pool().acquire()
}

fn docker_overhead_timeout() -> Duration {
    static OVERHEAD: OnceLock<Duration> = OnceLock::new();
    *OVERHEAD.get_or_init(|| {
        let secs = std::env::var("CODENEXUS_DOCKER_OVERHEAD_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .map(|s| s.clamp(5, 60))
            .unwrap_or(DOCKER_TIMEOUT.as_secs());
        Duration::from_secs(secs)
    })
}

pub fn container_pool_stats() -> ContainerPoolStats {
    let pool = global_docker_pool();
    ContainerPoolStats {
        spawned: CONTAINERS_SPAWNED.load(Ordering::Relaxed),
        retried: CONTAINERS_RETRIED.load(Ordering::Relaxed),
        reaped: CONTAINERS_REAPED.load(Ordering::Relaxed),
        active: pool.active_count(),
        limit: pool.limit,
    }
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn generate_container_name() -> Result<String> {
    let mut random = [0; 16];
    OsRng.try_fill_bytes(&mut random)?;
    Ok(format!(
        "{CONTAINER_NAME_PREFIX}{:032x}",
        u128::from_be_bytes(random)
    ))
}

fn select_stale_containers(ps_output: &str, now_secs: u64, max_age_secs: u64) -> Vec<String> {
    let mut stale = Vec::new();
    for line in ps_output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split('\t');
        let Some(name) = parts.next().map(str::trim) else {
            continue;
        };
        if !name.starts_with(CONTAINER_NAME_PREFIX)
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            continue;
        }
        let created_raw = parts.next().map(str::trim).unwrap_or("");
        let state = parts.next().map(str::trim).unwrap_or("");
        let is_dead_state = matches!(
            state.to_ascii_lowercase().as_str(),
            "exited" | "dead" | "created" | "removing"
        );
        let is_expired = created_raw
            .parse::<u64>()
            .ok()
            .is_some_and(|ts| now_secs.saturating_sub(ts) >= max_age_secs);
        if is_dead_state || is_expired {
            stale.push(name.to_owned());
        }
    }
    stale.sort();
    stale.dedup();
    stale
}

/// Remove dead, exited, or age-expired `codenexus-judge-*` containers so sustained
/// parallel judging never leaks overlayfs/cgroup/containerd slots across daemon glitches
/// or worker restarts.
pub fn reap_stale_containers(max_age_secs: u64) -> usize {
    let now = now_unix_secs();
    let mut candidates = Vec::new();

    let mut list_labeled = Command::new("docker");
    list_labeled.args([
        "ps",
        "-a",
        "--filter",
        &format!("label={CONTAINER_LABEL_MANAGED}"),
        "--format",
        "{{.Names}}\t{{.Label \"codenexus.created_at\"}}\t{{.State}}",
    ]);
    if let Ok(CommandResult::Exited(status, stdout, _)) =
        run_command(&mut list_labeled, None, 256 * 1024, DOCKER_RM_TIMEOUT)
    {
        if status.success() {
            candidates.extend(select_stale_containers(
                &String::from_utf8_lossy(&stdout),
                now,
                max_age_secs,
            ));
        }
    }

    // Also catch any unlabeled exited/dead judge containers from older binaries.
    let mut list_legacy = Command::new("docker");
    list_legacy.args([
        "ps",
        "-a",
        "--filter",
        &format!("name=^{CONTAINER_NAME_PREFIX}"),
        "--filter",
        "status=exited",
        "--filter",
        "status=dead",
        "--filter",
        "status=created",
        "--format",
        "{{.Names}}\t0\texited",
    ]);
    if let Ok(CommandResult::Exited(status, stdout, _)) =
        run_command(&mut list_legacy, None, 256 * 1024, DOCKER_RM_TIMEOUT)
    {
        if status.success() {
            candidates.extend(select_stale_containers(
                &String::from_utf8_lossy(&stdout),
                now,
                max_age_secs,
            ));
        }
    }

    candidates.sort();
    candidates.dedup();
    if candidates.is_empty() {
        return 0;
    }

    let mut reaped = 0usize;
    for chunk in candidates.chunks(32) {
        let mut rm = Command::new("docker");
        rm.args(["rm", "--force"]);
        rm.args(chunk);
        if let Ok(CommandResult::Exited(status, _, _)) =
            run_command(&mut rm, None, OUTPUT_LIMIT, DOCKER_RM_TIMEOUT)
        {
            if status.success() {
                reaped += chunk.len();
            } else {
                // Retry individually if one container vanished concurrently.
                for name in chunk {
                    if force_remove_container(name) {
                        reaped += 1;
                    }
                }
            }
        }
    }
    if reaped > 0 {
        CONTAINERS_REAPED.fetch_add(reaped as u64, Ordering::Relaxed);
    }
    reaped
}

/// Spawn a low-overhead maintenance thread that periodically reaps orphaned judge
/// containers while the worker or sample runner is alive.
pub fn spawn_container_reaper(interval_secs: u64, max_age_secs: u64, stop: Arc<AtomicBool>) {
    let interval_secs = interval_secs.clamp(15, 600);
    let max_age_secs = max_age_secs.clamp(30, 3600);
    let _ = thread::Builder::new()
        .name("docker-reaper".into())
        .spawn(move || {
            let initial = reap_stale_containers(max_age_secs);
            if initial > 0 {
                tracing::info!(reaped = initial, "reaped stale judge containers on startup");
            }
            let mut elapsed = 0u64;
            while !stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_secs(1));
                elapsed += 1;
                if elapsed >= interval_secs {
                    elapsed = 0;
                    let reaped = reap_stale_containers(max_age_secs);
                    if reaped > 0 {
                        tracing::warn!(reaped, "reaped orphaned judge containers during maintenance sweep");
                    }
                }
            }
        });
}

pub(super) fn force_remove_container(name: &str) -> bool {
    for attempt in 0..2 {
        let mut remove = Command::new("docker");
        remove.args(["rm", "--force", name]);
        if let Ok(CommandResult::Exited(status, _, stderr)) =
            run_command(&mut remove, None, OUTPUT_LIMIT, DOCKER_RM_TIMEOUT)
        {
            if status.success() {
                return true;
            }
            let msg = String::from_utf8_lossy(&stderr).to_ascii_lowercase();
            if msg.contains("no such container") {
                return false;
            }
        }
        if attempt == 0 {
            thread::sleep(Duration::from_millis(150));
        }
    }
    false
}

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
io_name = os.environ.get("CODENEXUS_IO_FILENAME", "")
is_file_io = bool(io_name) and not (len(sys.argv) > 2 and sys.argv[2] == 'interactive')
if is_file_io:
    in_chunks = []
    while True:
        chunk = os.read(0, 65536)
        if not chunk:
            break
        in_chunks.append(chunk)
    with open(f"/tmp/{io_name}.in", "wb") as f:
        for c in in_chunks:
            f.write(c)
signal.setitimer(signal.ITIMER_REAL, 0)
signal.signal(signal.SIGALRM, signal.SIG_DFL)

stderr_read, stderr_write = os.pipe()
child = os.fork()
if child == 0:
    os.close(stderr_read)
    os.dup2(stderr_write, 2)
    os.close(stderr_write)
    if is_file_io:
        devnull = os.open("/dev/null", os.O_RDWR)
        os.dup2(devnull, 0)
        os.dup2(devnull, 1)
        os.close(devnull)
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
    if status == 0 and is_file_io:
        out_path = f"/tmp/{io_name}.out"
        if os.path.isfile(out_path):
            try:
                with open(out_path, "rb") as f:
                    while True:
                        buf = f.read(65536)
                        if not buf:
                            break
                        write_all(1, buf)
            except OSError:
                pass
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
        let output = run_python(image, source, &case.input, limits, BATCH_STDOUT_LIMIT, None)?;
        let verdict = output.verdict(&case.expected);
        if verdict != RunResult::Accepted {
            return Ok(verdict);
        }
    }
    Ok(RunResult::Accepted)
}

fn io_env_flag(io_filename: Option<&str>) -> Result<Option<String>> {
    match io_filename {
        None => Ok(None),
        Some(name) => {
            super::validate_io_config(super::IoMode::File, Some(name))?;
            Ok(Some(format!("CODENEXUS_IO_FILENAME={name}")))
        }
    }
}

fn run_python(
    image: &str,
    source: &str,
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
    io_filename: Option<&str>,
) -> Result<CaseOutput> {
    let (mut run, name, mut stdin) =
        python_command(image, source, limits, false, input.len(), io_filename)?;
    stdin.extend_from_slice(input.as_bytes());
    run_learner(&mut run, &name, stdin, limits, stdout_limit)
}

fn python_command(
    image: &str,
    source: &str,
    limits: ExecutionLimits,
    interactive: bool,
    extra_stdin_bytes: usize,
    io_filename: Option<&str>,
) -> Result<(Command, String, Vec<u8>)> {
    validate_docker_image(image)?;
    let mut stdin = Vec::with_capacity(4 + source.len() + extra_stdin_bytes);
    stdin.extend_from_slice(&u32::try_from(source.len())?.to_be_bytes());
    stdin.extend_from_slice(source.as_bytes());
    let mem_arg = format!("--memory={}m", limits.memory_mib);
    let swap_arg = format!("--memory-swap={}m", limits.memory_mib);
    let io_env = io_env_flag(if interactive { None } else { io_filename })?;
    let mut flags: Vec<&str> = vec![
        &mem_arg,
        &swap_arg,
        RUN_FSIZE_LIMIT,
        "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=16m",
        "--entrypoint=/usr/local/bin/python3",
    ];
    if let Some(ref env) = io_env {
        flags.push("--env");
        flags.push(env.as_str());
    }
    let (mut run, name) = docker_container(&flags)?;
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

fn run_pypy(
    image: &str,
    source: &str,
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
    io_filename: Option<&str>,
) -> Result<CaseOutput> {
    let (mut run, name, mut stdin) =
        pypy_command(image, source, limits, false, input.len(), io_filename)?;
    stdin.extend_from_slice(input.as_bytes());
    run_learner(&mut run, &name, stdin, limits, stdout_limit)
}

fn pypy_command(
    image: &str,
    source: &str,
    limits: ExecutionLimits,
    interactive: bool,
    extra_stdin_bytes: usize,
    io_filename: Option<&str>,
) -> Result<(Command, String, Vec<u8>)> {
    validate_docker_image(image)?;
    let mut stdin = Vec::with_capacity(4 + source.len() + extra_stdin_bytes);
    stdin.extend_from_slice(&u32::try_from(source.len())?.to_be_bytes());
    stdin.extend_from_slice(source.as_bytes());
    let mem_arg = format!("--memory={}m", limits.memory_mib.max(64));
    let swap_arg = format!("--memory-swap={}m", limits.memory_mib.max(64));
    let io_env = io_env_flag(if interactive { None } else { io_filename })?;
    let mut flags: Vec<&str> = vec![
        &mem_arg,
        &swap_arg,
        RUN_FSIZE_LIMIT,
        "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=32m",
        "--entrypoint=/bin/sh",
    ];
    if let Some(ref env) = io_env {
        flags.push("--env");
        flags.push(env.as_str());
    }
    let (mut run, name) = docker_container(&flags)?;
    let mode = if interactive { "interactive" } else { "batch" };
    run.args([
        "--",
        image,
        "-c",
        r#"PY=$(command -v pypy3 || echo /usr/local/bin/pypy3); exec "$PY" -B -u -c "$1" "$2" "$3""#,
        "codenexus-pypy3",
        LEARNER_SUPERVISOR,
        &limits.time_ms.to_string(),
        mode,
    ]);
    Ok((run, name, stdin))
}

const NODE_RUN: &str = r#"
dd of=/tmp/submission.js bs="$1" count=1 iflag=fullblock 2>/dev/null || exit 125
test "$(wc -c < /tmp/submission.js)" -eq "$1" || exit 125
if [ "$3" = interactive ]; then
    printf R && read -r -t 10 -n 1 marker && [ "$marker" = G ] || exit 125
fi
if [ -n "$CODENEXUS_IO_FILENAME" ] && [ "$3" != interactive ]; then
    cat > "/tmp/${CODENEXUS_IO_FILENAME}.in" || exit 125
    timeout -s KILL "$2" node --max-old-space-size="$4" /tmp/submission.js < /dev/null > /dev/null
    status=$?
else
    timeout -s KILL "$2" node --max-old-space-size="$4" /tmp/submission.js
    status=$?
fi
if test -r /sys/fs/cgroup/memory.events && grep -Eq '^oom_kill [1-9][0-9]*$' /sys/fs/cgroup/memory.events; then
    out_status=44
else
    case "$status" in
        0) out_status=0 ;;
        124|137) out_status=124 ;;
        *) out_status=42 ;;
    esac
fi
if [ "$out_status" -eq 0 ] && [ -n "$CODENEXUS_IO_FILENAME" ] && [ "$3" != interactive ] && test -r "/tmp/${CODENEXUS_IO_FILENAME}.out"; then
    cat "/tmp/${CODENEXUS_IO_FILENAME}.out"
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

fn run_nodejs(
    image: &str,
    source: &str,
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
    io_filename: Option<&str>,
) -> Result<CaseOutput> {
    let (mut run, name, mut stdin) =
        nodejs_command(image, source, limits, false, input.len(), io_filename)?;
    stdin.extend_from_slice(input.as_bytes());
    run_learner(&mut run, &name, stdin, limits, stdout_limit)
}

fn nodejs_command(
    image: &str,
    source: &str,
    limits: ExecutionLimits,
    interactive: bool,
    extra_stdin_bytes: usize,
    io_filename: Option<&str>,
) -> Result<(Command, String, Vec<u8>)> {
    validate_docker_image(image)?;
    let heap_mib = limits.memory_mib.saturating_sub(32).max(32);
    let container_mib = limits.memory_mib.max(64);
    let mem_arg = format!("--memory={container_mib}m");
    let swap_arg = format!("--memory-swap={container_mib}m");
    let io_env = io_env_flag(if interactive { None } else { io_filename })?;
    let mut flags: Vec<&str> = vec![
        &mem_arg,
        &swap_arg,
        "--pids-limit=64",
        "--ulimit=nofile=128:128",
        RUN_FSIZE_LIMIT,
        "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=32m",
        "--entrypoint=/bin/sh",
    ];
    if let Some(ref env) = io_env {
        flags.push("--env");
        flags.push(env.as_str());
    }
    let (mut run, name) = docker_container(&flags)?;
    run.args([
        "--",
        image,
        "-c",
        NODE_RUN,
        "codenexus-nodejs",
        &source.len().to_string(),
        &format!("{}.{:03}s", limits.time_ms / 1000, limits.time_ms % 1000),
        if interactive { "interactive" } else { "batch" },
        &heap_mib.to_string(),
    ]);
    let mut stdin = Vec::with_capacity(source.len() + extra_stdin_bytes);
    stdin.extend_from_slice(source.as_bytes());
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
if [ -n "$CODENEXUS_IO_FILENAME" ] && [ "$3" != interactive ]; then
    cat > "/tmp/${CODENEXUS_IO_FILENAME}.in" || exit 125
    timeout -s KILL "$2" /bin/sh -c '/tmp/submission || exit 42' < /dev/null > /dev/null
    status=$?
else
    timeout -s KILL "$2" /bin/sh -c '/tmp/submission || exit 42'
    status=$?
fi
if test -r /sys/fs/cgroup/memory.events && grep -Eq '^oom_kill [1-9][0-9]*$' /sys/fs/cgroup/memory.events; then
    out_status=44
else
    case "$status" in
        0|42|124) out_status="$status" ;;
        137) out_status=124 ;;
        *) exit 125 ;;
    esac
fi
if [ "$out_status" -eq 0 ] && [ -n "$CODENEXUS_IO_FILENAME" ] && [ "$3" != interactive ] && test -r "/tmp/${CODENEXUS_IO_FILENAME}.out"; then
    cat "/tmp/${CODENEXUS_IO_FILENAME}.out"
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
if [ -n "$CODENEXUS_IO_FILENAME" ] && [ "$3" != interactive ]; then
    cat > "/tmp/${CODENEXUS_IO_FILENAME}.in" || exit 125
    timeout -s KILL "$2" java -Xms16m -Xmx"$4"m -XX:+UseSerialGC -XX:ActiveProcessorCount=1 -XX:CICompilerCount=2 -cp /tmp/submission.jar Main < /dev/null > /dev/null
    status=$?
else
    timeout -s KILL "$2" java -Xms16m -Xmx"$4"m -XX:+UseSerialGC -XX:ActiveProcessorCount=1 -XX:CICompilerCount=2 -cp /tmp/submission.jar Main
    status=$?
fi
if test -r /sys/fs/cgroup/memory.events && grep -Eq '^oom_kill [1-9][0-9]*$' /sys/fs/cgroup/memory.events; then
    out_status=44
else
    case "$status" in
        0) out_status=0 ;;
        124|137) out_status=124 ;;
        *) out_status=42 ;;
    esac
fi
if [ "$out_status" -eq 0 ] && [ -n "$CODENEXUS_IO_FILENAME" ] && [ "$3" != interactive ] && test -r "/tmp/${CODENEXUS_IO_FILENAME}.out"; then
    cat "/tmp/${CODENEXUS_IO_FILENAME}.out"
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

const CPP20_COMPILE: &str = r#"
test -x /usr/local/bin/g++ || exit 125
cat > submission.cpp || exit 125
timeout --signal=KILL 6s /usr/local/bin/g++ -O2 -std=c++20 -pipe -ftemplate-depth=128 -fconstexpr-depth=128 -fconstexpr-ops-limit=1000000 -fmax-errors=20 submission.cpp -o submission >&2
status=$?
case "$status" in
    0) cat submission || exit 125 ;;
    124|137) exit 124 ;;
    125|126|127) exit 125 ;;
    *) exit 43 ;;
esac
"#;

const C11_COMPILE: &str = r#"
test -x /usr/local/bin/gcc || exit 125
cat > submission.c || exit 125
timeout --signal=KILL 5s /usr/local/bin/gcc -O2 -std=c11 -pipe -fmax-errors=20 submission.c -o submission -lm >&2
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
if [ -n "$CODENEXUS_IO_FILENAME" ] && [ "$3" != interactive ]; then
    cat > "/tmp/${CODENEXUS_IO_FILENAME}.in" || exit 125
    timeout --kill-after=0.1s "$2" /bin/bash -c '/tmp/submission || exit 42' < /dev/null > /dev/null
    status=$?
else
    timeout --kill-after=0.1s "$2" /bin/bash -c '/tmp/submission || exit 42'
    status=$?
fi
if test -r /sys/fs/cgroup/memory.events && grep -Eq '^oom_kill [1-9][0-9]*$' /sys/fs/cgroup/memory.events; then exit 44; fi
if [ "$status" -eq 0 ] && [ -n "$CODENEXUS_IO_FILENAME" ] && [ "$3" != interactive ] && test -r "/tmp/${CODENEXUS_IO_FILENAME}.out"; then
    cat "/tmp/${CODENEXUS_IO_FILENAME}.out"
fi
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
    compile_gcc_script(image, source, CPP_COMPILE, "C++")
}

fn compile_gcc_script(
    image: &str,
    source: &str,
    script: &str,
    label: &str,
) -> Result<CompileOutcome> {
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
    run.args(["--", image, "--noprofile", "--norc", "-c", script]);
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
            _ => Err(io::Error::other(format!("Docker could not compile the {label} submission")).into()),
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
    Ok(run_cpp(image, program, &case.input, limits, BATCH_STDOUT_LIMIT, None)?.verdict(&case.expected))
}

fn run_cpp(
    image: &str,
    program: &CppProgram,
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
    io_filename: Option<&str>,
) -> Result<CaseOutput> {
    let (mut run, name, mut stdin) =
        cpp_command(image, program, limits, false, input.len(), io_filename)?;
    stdin.extend_from_slice(input.as_bytes());
    run_learner(&mut run, &name, stdin, limits, stdout_limit)
}

fn cpp_command(
    image: &str,
    program: &CppProgram,
    limits: ExecutionLimits,
    interactive: bool,
    extra_stdin_bytes: usize,
    io_filename: Option<&str>,
) -> Result<(Command, String, Vec<u8>)> {
    validate_cpp_image(image)?;
    let mem_arg = format!("--memory={}m", limits.memory_mib);
    let swap_arg = format!("--memory-swap={}m", limits.memory_mib);
    let io_env = io_env_flag(if interactive { None } else { io_filename })?;
    let mut flags: Vec<&str> = vec![
        &mem_arg,
        &swap_arg,
        RUN_FSIZE_LIMIT,
        "--tmpfs=/tmp:rw,exec,nosuid,nodev,size=16m",
        "--entrypoint=/bin/bash",
    ];
    if let Some(ref env) = io_env {
        flags.push("--env");
        flags.push(env.as_str());
    }
    let (mut run, name) = docker_container(&flags)?;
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
        Language::Python3 | Language::NodeJs | Language::PyPy3 => {
            Err("interpreted language does not use ahead-of-time compilation".into())
        }
        Language::Cpp => Ok(compile_cpp_output(image, source)?.map(CompiledProgram::Cpp)),
        Language::C11 => {
            Ok(compile_gcc_script(image, source, C11_COMPILE, "C11")?.map(CompiledProgram::Cpp))
        }
        Language::Cpp20 => {
            Ok(compile_gcc_script(image, source, CPP20_COMPILE, "C++20")?.map(CompiledProgram::Cpp))
        }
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
    io_filename: Option<&str>,
) -> Result<(Command, String, Vec<u8>)> {
    validate_docker_image(image)?;
    // Account for the binary stored in /tmp tmpfs so large Go/Rust artifacts do not
    // cause false pre-main OOM kills on low memory_mib limits.
    let artifact_mib = binary.len().div_ceil(1024 * 1024) as u32;
    let container_mib = limits.memory_mib.saturating_add(artifact_mib);
    let tmpfs_mib = artifact_mib.saturating_add(16).max(32);
    let mem_arg = format!("--memory={container_mib}m");
    let swap_arg = format!("--memory-swap={container_mib}m");
    let tmpfs_arg = format!("--tmpfs=/tmp:rw,exec,nosuid,nodev,size={tmpfs_mib}m");
    let io_env = io_env_flag(if interactive { None } else { io_filename })?;
    let mut flags: Vec<&str> = vec![
        &mem_arg,
        &swap_arg,
        RUN_FSIZE_LIMIT,
        &tmpfs_arg,
        "--entrypoint=/bin/sh",
    ];
    if let Some(ref env) = io_env {
        flags.push("--env");
        flags.push(env.as_str());
    }
    let (mut run, name) = docker_container(&flags)?;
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
    io_filename: Option<&str>,
) -> Result<(Command, String, Vec<u8>)> {
    validate_docker_image(image)?;
    let heap_mib = limits.memory_mib.saturating_sub(48).max(32);
    let container_mib = limits.memory_mib.max(96);
    let mem_arg = format!("--memory={container_mib}m");
    let swap_arg = format!("--memory-swap={container_mib}m");
    let io_env = io_env_flag(if interactive { None } else { io_filename })?;
    let mut flags: Vec<&str> = vec![
        &mem_arg,
        &swap_arg,
        "--pids-limit=64",
        "--ulimit=nofile=256:256",
        RUN_FSIZE_LIMIT,
        "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=32m",
        "--entrypoint=/bin/sh",
    ];
    if let Some(ref env) = io_env {
        flags.push("--env");
        flags.push(env.as_str());
    }
    let (mut run, name) = docker_container(&flags)?;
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
    io_filename: Option<&str>,
) -> Result<CaseOutput> {
    let (mut run, name, mut stdin) =
        elf_command(image, binary, limits, false, input.len(), io_filename)?;
    stdin.extend_from_slice(input.as_bytes());
    run_learner(&mut run, &name, stdin, limits, stdout_limit)
}

fn run_java(
    image: &str,
    jar: &[u8],
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
    io_filename: Option<&str>,
) -> Result<CaseOutput> {
    let (mut run, name, mut stdin) =
        java_command(image, jar, limits, false, input.len(), io_filename)?;
    stdin.extend_from_slice(input.as_bytes());
    run_learner(&mut run, &name, stdin, limits, stdout_limit)
}

fn docker_base_args(name: &str, resources: &[&str]) -> Vec<String> {
    let created_label = format!("codenexus.created_at={}", now_unix_secs());
    let mut args: Vec<String> = [
        "run",
        "--rm",
        "--interactive",
        "--pull=never",
        "--name",
        name,
        "--label",
        CONTAINER_LABEL_MANAGED,
        "--label",
        created_label.as_str(),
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
    let name = generate_container_name()?;
    let mut run = Command::new("docker");
    run.args(docker_base_args(&name, resources));
    Ok((run, name))
}

fn clone_command_with_new_name(template: &Command, old_name: &str, new_name: &str) -> Command {
    let mut cmd = Command::new(template.get_program());
    let mut replace_next = false;
    for arg in template.get_args() {
        if replace_next {
            cmd.arg(new_name);
            replace_next = false;
            continue;
        }
        if arg == "--name" {
            cmd.arg(arg);
            replace_next = true;
            continue;
        }
        if arg == old_name {
            cmd.arg(new_name);
        } else {
            cmd.arg(arg);
        }
    }
    cmd
}

fn is_normal_learner_exit(code: Option<i32>) -> bool {
    matches!(
        code,
        Some(0 | 42 | 43 | 44 | 90 | 124 | 132 | 134 | 137 | 214)
    )
}

fn is_transient_docker_error(result: &io::Result<CommandResult>) -> bool {
    match result {
        Err(_) => true,
        Ok(CommandResult::Exited(status, stdout, _)) => {
            matches!(status.code(), Some(125..=127)) && stdout.is_empty()
        }
        _ => false,
    }
}

fn run_container(
    run: &mut Command,
    name: &str,
    stdin: Vec<u8>,
    stdout_limit: usize,
    timeout: Duration,
) -> io::Result<CommandResult> {
    let _slot = acquire_docker_slot();
    let max_attempts = 3usize;
    let mut current_name = name.to_owned();
    let effective_timeout = timeout.max(docker_overhead_timeout());

    for attempt in 0..max_attempts {
        CONTAINERS_SPAWNED.fetch_add(1, Ordering::Relaxed);
        let result = if attempt == 0 {
            run_command(run, Some(stdin.clone()), stdout_limit, effective_timeout)
        } else {
            let mut retry_cmd = clone_command_with_new_name(run, name, &current_name);
            run_command(
                &mut retry_cmd,
                Some(stdin.clone()),
                stdout_limit,
                effective_timeout,
            )
        };
        let clean_exit = matches!(&result, Ok(CommandResult::Exited(status, _, _)) if is_normal_learner_exit(status.code()));
        if !clean_exit {
            // --rm handles completed runs. Interrupted or failed Docker clients can leave
            // a container running or dead; force-remove reliably before returning or retrying.
            force_remove_container(&current_name);
        }
        if attempt + 1 < max_attempts && is_transient_docker_error(&result) {
            CONTAINERS_RETRIED.fetch_add(1, Ordering::Relaxed);
            let backoff_ms = 60u64 * (attempt as u64 + 1) * (attempt as u64 + 1);
            thread::sleep(Duration::from_millis(backoff_ms));
            if let Ok(next_name) = generate_container_name() {
                current_name = next_name;
                continue;
            }
        }
        return result;
    }
    Err(io::Error::other("Docker container execution exhausted retries"))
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
            let _ = child.wait();
            let _ = stdout.join();
            let _ = stderr.join();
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
            let _ = child.wait();
            let _ = stdout.join();
            let _ = stderr.join();
            return Ok(CommandResult::Timeout);
        }
        thread::sleep(Duration::from_millis(poll_ms));
        poll_ms = (poll_ms + 1).min(8);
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
        assert!(C11_COMPILE.contains("-std=c11"));
        assert!(CPP20_COMPILE.contains("-std=c++20"));
        assert!(NODE_RUN.contains("CODENEXUS_IO_FILENAME"));
        assert!(LEARNER_SUPERVISOR.contains("CODENEXUS_IO_FILENAME"));
    }

    #[test]
    fn stale_container_selector_protects_fresh_active_containers() {
        let output = "\
codenexus-judge-aaaa\t1000\trunning
codenexus-judge-bbbb\t1950\trunning
codenexus-judge-cccc\t1999\texited
codenexus-judge-dddd\t1999\tdead
unrelated-postgres\t100\texited
";
        let stale = select_stale_containers(output, 2000, 120);
        assert_eq!(
            stale,
            vec![
                "codenexus-judge-aaaa",
                "codenexus-judge-cccc",
                "codenexus-judge-dddd",
            ]
        );
    }

    #[test]
    fn docker_slot_pool_bounds_parallel_concurrency() {
        use std::sync::atomic::AtomicUsize;
        let pool = Arc::new(DockerSlotPool::new(4));
        let in_flight = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::new();
        for _ in 0..16 {
            let pool = Arc::clone(&pool);
            let in_flight = Arc::clone(&in_flight);
            let peak = Arc::clone(&peak);
            handles.push(thread::spawn(move || {
                let _guard = pool.acquire();
                let cur = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(cur, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(8));
                in_flight.fetch_sub(1, Ordering::SeqCst);
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        assert!(peak.load(Ordering::SeqCst) <= 4);
        assert_eq!(pool.active_count(), 0);
    }

    #[test]
    fn answer_only_extractor_supports_single_json_and_delimited_cases() {
        assert_eq!(
            extract_answer_for_case("42\n", 0, 1).as_deref(),
            Some("42\n")
        );
        let json_arr = r#"["10", "20", 30]"#;
        assert_eq!(extract_answer_for_case(json_arr, 1, 3).as_deref(), Some("20"));
        assert_eq!(extract_answer_for_case(json_arr, 2, 3).as_deref(), Some("30"));
        let blocks = "=== CASE 1 ===\nalpha\n=== CASE 2 ===\nbeta\ngamma\n";
        assert_eq!(extract_answer_for_case(blocks, 0, 2).as_deref(), Some("alpha"));
        assert_eq!(
            extract_answer_for_case(blocks, 1, 2).as_deref(),
            Some("beta\ngamma")
        );
        assert_eq!(extract_answer_for_case(blocks, 2, 3), None);
    }
}
