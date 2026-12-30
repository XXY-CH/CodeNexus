use std::time::Instant;

use super::CaseMetrics;

pub(super) fn elapsed_ms(start: Instant) -> u32 {
    start.elapsed().as_millis().min(u128::from(u32::MAX)) as u32
}

pub(super) fn take_peak(stderr: &mut Vec<u8>) -> Option<u64> {
    let tail = stderr.strip_suffix(b"\n")?;
    let start = tail.iter().rposition(|b| *b == b'\n')?;
    let value = tail[start + 1..].strip_prefix(b"CODENEXUS_PEAK_BYTES=")?;
    let bytes = std::str::from_utf8(value).ok()?.parse().ok();
    stderr.truncate(start);
    bytes
}

// Only the batch supervisor uses +60. Never search learner diagnostics for
// additional fields after consuming a trailer (including legacy +90 peaks).
pub(super) fn batch_exit(code: Option<i32>, stderr: &mut Vec<u8>) -> (Option<i32>, CaseMetrics) {
    let mut metrics = CaseMetrics::default();
    if let Some(status) = batch_supervisor_status(code) {
        if let Some((wall, peak, cpu)) = take_batch_metrics(stderr) {
            metrics.learner_wall_ms = Some(wall);
            metrics.peak_memory_bytes = (peak > 0).then_some(peak);
            metrics.cpu_time_us = cpu.filter(|&v| v > 0);
        }
        return (Some(status), metrics);
    }
    let (status, has_peak) = learner_exit(code);
    if has_peak {
        metrics.peak_memory_bytes = take_peak(stderr);
    }
    (status, metrics)
}

pub(super) fn batch_supervisor_status(code: Option<i32>) -> Option<i32> {
    match code {
        Some(code @ (60 | 102 | 104 | 184)) => Some(code - 60),
        _ => None,
    }
}

pub(super) fn take_batch_metrics(stderr: &mut Vec<u8>) -> Option<(u32, u64, Option<u64>)> {
    let tail = stderr.strip_suffix(b"\n")?;
    let start = tail.iter().rposition(|b| *b == b'\n')?;
    let line = &tail[start + 1..];
    if let Some(record) = line.strip_prefix(b"CODENEXUS_BATCH_V2=") {
        let mut parts = std::str::from_utf8(record).ok()?.split(',');
        let wall = parts.next()?;
        let peak = parts.next()?;
        let cpu = parts.next()?;
        if parts.next().is_some()
            || !wall
                .bytes()
                .chain(peak.bytes())
                .chain(cpu.bytes())
                .all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let values = (
            wall.parse().ok()?,
            peak.parse().ok()?,
            Some(cpu.parse().ok()?),
        );
        stderr.truncate(start);
        return Some(values);
    }
    let record = line.strip_prefix(b"CODENEXUS_BATCH_V1=")?;
    let (wall, peak) = std::str::from_utf8(record).ok()?.split_once(',')?;
    if !wall.bytes().chain(peak.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let values = (wall.parse().ok()?, peak.parse().ok()?, None);
    stderr.truncate(start);
    Some(values)
}

// Python runs as PID 1 so the kernel stops the container's remaining processes
// when the supervisor exits, including when the worker or Docker client dies.
pub(super) const LEARNER_SUPERVISOR: &str = r#"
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
native = len(sys.argv) > 2 and sys.argv[2] == 'native'
interactive = len(sys.argv) > 2 and sys.argv[2] == 'interactive'
cpp = len(sys.argv) > 3 and sys.argv[3] == 'cpp'
native_elf = native and len(sys.argv) > 5 and sys.argv[5] == 'elf'

cpu_fd = None
cpu_limit_us = None
if native:
    seconds = int(sys.argv[1]) / 1000
    cpu_limit_us = int(sys.argv[3]) * 1000
    cpu_fd = int(sys.argv[4])
else:
    base_ms = int(sys.argv[1])
    if not interactive:
        try:
            fd = os.open("/sys/fs/cgroup/cpu.stat", os.O_RDONLY)
            val = None
            for line in os.pread(fd, 4096, 0).splitlines():
                if line.startswith(b'usage_usec ') and line[11:].isdigit():
                    val = int(line[11:])
                    break
            if val is not None:
                cpu_fd = fd
                cpu_limit_us = base_ms * 1000
            else:
                os.close(fd)
        except OSError:
            pass
    seconds = (base_ms * 3 + 500) / 1000 if cpu_fd is not None else base_ms / 1000

def group_cpu_us():
    # An open cgroup v2 seq_file must be reread from offset zero each time.
    try:
        for line in os.pread(cpu_fd, 4096, 0).splitlines():
            if line.startswith(b'usage_usec '):
                value = line[11:]
                if value.isdigit():
                    return int(value)
    except OSError:
        pass
    os._exit(125)

deadline = time.monotonic() + seconds
signal.signal(signal.SIGALRM, lambda *_: os._exit(124))
signal.setitimer(signal.ITIMER_REAL, seconds)
if native_elf:
    executable = os.memfd_create('submission', os.MFD_CLOEXEC)
    remaining = int.from_bytes(read_exact(4), 'big')
    while remaining:
        chunk = read_exact(min(remaining, 65536))
        if os.write(executable, chunk) != len(chunk):
            os._exit(125)
        remaining -= len(chunk)
elif not cpp:
    source = read_exact(int.from_bytes(read_exact(4), "big"))
    try:
        code = compile(source.decode("utf-8"), "submission.py", "exec")
    except SyntaxError as error:
        print(f"submission.py:{error.lineno}:{error.offset}: SyntaxError: {error.msg}", file=sys.stderr)
        os._exit(43)
if interactive:
    os.write(1, b'R')
    if read_exact(1) != b'G': os._exit(125)
    deadline = time.monotonic() + seconds
io_name = os.environ.get("CODENEXUS_IO_FILENAME", "")
is_file_io = bool(io_name) and not interactive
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
if native_elf:
    exec_read, exec_write = os.pipe()
if cpu_fd is not None:
    cpu_start_us = group_cpu_us()
started_ns = time.monotonic_ns()
child = os.fork()
if child == 0:
    if cpu_fd is not None:
        os.close(cpu_fd)
    os.close(stderr_read)
    os.dup2(stderr_write, 2)
    os.close(stderr_write)
    if is_file_io:
        devnull = os.open("/dev/null", os.O_RDWR)
        os.dup2(devnull, 0)
        os.dup2(devnull, 1)
        os.close(devnull)
    if native_elf:
        os.close(exec_read)
        try:
            os.execve(executable, ['/tmp/submission'], {})
        except BaseException:
            os.write(exec_write, b'!')
            os._exit(125)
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

if native_elf:
    os.close(executable)
    os.close(exec_write)
    if os.read(exec_read, 1):
        os._exit(125)
    os.close(exec_read)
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

def finish(status, stopped_ns):
    if status == 124 and not native:
        try:
            os.kill(child, signal.SIGKILL)
        except OSError:
            pass
        try:
            os.waitpid(child, 0)
        except OSError:
            pass
    if not native and status != 44:
        try:
            with open("/sys/fs/cgroup/memory.events", encoding="ascii") as events:
                if any(line.startswith("oom_kill ") and int(line.split()[1]) > 0 for line in events):
                    status = 44
        except OSError:
            pass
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
    if not interactive:
        wall_ms = (stopped_ns - started_ns) // 1_000_000
        if cpu_fd is not None and not native:
            used_us = max(1, group_cpu_us() - cpu_start_us)
            trailer = f"\nCODENEXUS_BATCH_V2={wall_ms},{value},{used_us}\n".encode("ascii")
        else:
            trailer = f"\nCODENEXUS_BATCH_V1={wall_ms},{value}\n".encode("ascii")
        if stderr_bytes + len(trailer) <= 65536:
            if write_all(2, trailer) == len(trailer):
                os._exit(status + 60)
            os._exit(status)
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
    if cpu_fd is not None:
        # Charge the last interval even when the child exited between polls.
        used_us = group_cpu_us() - cpu_start_us
        if used_us < 0:
            os._exit(125)
        if used_us >= cpu_limit_us or time.monotonic() >= deadline:
            break
    if pid != 0:
        stopped_ns = time.monotonic_ns()
        for _ in range(9):
            if not stderr_open:
                break
            forward_stderr(0.0)
        try:
            with open("/sys/fs/cgroup/memory.events", encoding="ascii") as events:
                if any(line.startswith("oom_kill ") and int(line.split()[1]) > 0 for line in events):
                    finish(44, stopped_ns)
        except OSError:
            pass
        finish(0 if os.WIFEXITED(status) and os.WEXITSTATUS(status) == 0 else 42, stopped_ns)
    remaining = deadline - time.monotonic()
    if remaining <= 0:
        break
    forward_stderr(min(0.005, remaining))
finish(124, time.monotonic_ns())
"#;

pub(super) const NODE_SUPERVISOR: &str = r#"
pub(super) const fs = require('fs');
pub(super) const { spawn } = require('child_process');
pub(super) const timeMs = Number(process.argv[1]);
pub(super) const heapMib = process.argv[2];
pub(super) const ioName = process.env.CODENEXUS_IO_FILENAME || '';
pub(super) const isFileIo = Boolean(ioName);
let cpuFd = null;
pub(super) const buf = Buffer.alloc(4096);
function readCpuUs() {
  const n = fs.readSync(cpuFd, buf, 0, buf.length, 0);
  const text = buf.toString('ascii', 0, n);
  for (const line of text.split('\n')) {
    if (line.startsWith('usage_usec ')) {
      const val = Number(line.slice(11));
      if (Number.isFinite(val)) return val;
    }
  }
  return null;
}
try {
  cpuFd = fs.openSync('/sys/fs/cgroup/cpu.stat', 'r');
  if (readCpuUs() === null) { fs.closeSync(cpuFd); cpuFd = null; }
} catch { cpuFd = null; }
pub(super) const cpuLimitUs = cpuFd !== null ? timeMs * 1000 : null;
pub(super) const wallLimitMs = cpuFd !== null ? timeMs * 3 + 500 : timeMs;
pub(super) const cpuStartUs = cpuFd !== null ? readCpuUs() : 0;
pub(super) const startedNs = process.hrtime.bigint();
pub(super) const child = spawn(process.execPath, [`--max-old-space-size=${heapMib}`, '/tmp/submission.js'], {
  stdio: [isFileIo ? 'ignore' : 'inherit', isFileIo ? 'ignore' : 'inherit', 'pipe'],
});
let stderrBytes = 0;
pub(super) const maxErr = 65536 - 128;
child.stderr.on('data', (chunk) => {
  if (stderrBytes >= maxErr) return;
  const slice = chunk.subarray(0, maxErr - stderrBytes);
  fs.writeSync(2, slice);
  stderrBytes += slice.length;
});
let timedOut = false;
pub(super) const timer = setInterval(() => {
  const elapsedMs = Number((process.hrtime.bigint() - startedNs) / 1000000n);
  if (elapsedMs >= wallLimitMs) {
    timedOut = true;
    try { child.kill('SIGKILL'); } catch {}
    return;
  }
  if (cpuFd !== null) {
    const cur = readCpuUs();
    if (cur !== null && cur - cpuStartUs >= cpuLimitUs) {
      timedOut = true;
      try { child.kill('SIGKILL'); } catch {}
    }
  }
}, 5);
child.on('close', (code) => {
  clearInterval(timer);
  const wallMs = Number((process.hrtime.bigint() - startedNs) / 1000000n);
  let outStatus = timedOut ? 124 : (code === 0 ? 0 : 42);
  try {
    const ev = fs.readFileSync('/sys/fs/cgroup/memory.events', 'ascii');
    if (/^oom_kill [1-9][0-9]*$/m.test(ev)) outStatus = 44;
  } catch {}
  if (outStatus === 0 && isFileIo) {
    try {
      const out = fs.readFileSync(`/tmp/${ioName}.out`);
      fs.writeSync(1, out);
    } catch {}
  }
  let peak = 0;
  try {
    const p = Number(fs.readFileSync('/sys/fs/cgroup/memory.peak', 'ascii').trim());
    if (Number.isFinite(p) && p > 0) peak = Math.floor(p);
  } catch {}
  const cpuUsed = cpuFd !== null ? Math.max(1, Math.floor((readCpuUs() ?? cpuStartUs) - cpuStartUs)) : 0;
  const trailer = cpuFd !== null
    ? `\nCODENEXUS_BATCH_V2=${wallMs},${peak},${cpuUsed}\n`
    : `\nCODENEXUS_BATCH_V1=${wallMs},${peak}\n`;
  fs.writeSync(2, trailer);
  process.exit(outStatus + 60);
});
"#;

pub(super) const NODE_RUN: &str = r#"
dd of=/tmp/submission.js bs="$1" count=1 iflag=fullblock 2>/dev/null || exit 125
test "$(wc -c < /tmp/submission.js)" -eq "$1" || exit 125
if [ "$3" = interactive ]; then
    printf R && read -r -t 10 -n 1 marker && [ "$marker" = G ] || exit 125
    timeout -s KILL "$2" node --max-old-space-size="$4" /tmp/submission.js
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
fi
if [ -n "$CODENEXUS_IO_FILENAME" ]; then
    cat > "/tmp/${CODENEXUS_IO_FILENAME}.in" || exit 125
fi
exec node -e "$6" "$5" "$4"
"#;

pub(super) const ELF_RUN: &str = r#"
dd of=/tmp/submission bs="$1" count=1 iflag=fullblock 2>/dev/null || exit 125
test "$(wc -c < /tmp/submission)" -eq "$1" || exit 125
chmod 500 /tmp/submission || exit 125
if test -x /usr/bin/python3; then
    exec /usr/bin/python3 -I -B -u -c "$4" "$5" "$3" cpp
fi
if [ "$3" = interactive ]; then
    printf R && read -r -t 10 -n 1 marker && [ "$marker" = G ] || exit 125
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
    exit "$out_status"
fi
if [ -n "$CODENEXUS_IO_FILENAME" ]; then
    cat > "/tmp/${CODENEXUS_IO_FILENAME}.in" || exit 125
fi
read_cpu_us() {
    _cpu=""
    if test -r /sys/fs/cgroup/cpu.stat; then
        while IFS=' ' read -r _k _v; do
            if [ "$_k" = "usage_usec" ]; then _cpu="$_v"; break; fi
        done < /sys/fs/cgroup/cpu.stat
    fi
}
now_ms() {
    read -r _up _ < /proc/uptime
    _s="${_up%.*}"
    _f="${_up#*.}"
    _f="${_f#0}"
    _now=$(( _s * 1000 + ${_f:-0} * 10 ))
}
read_cpu_us
if [ -n "$_cpu" ]; then
    cpu_start="$_cpu"
    cpu_limit=$(( $5 * 1000 ))
    wall_limit=$(( $5 * 3 + 500 ))
    now_ms
    t_start="$_now"
    if [ -n "$CODENEXUS_IO_FILENAME" ]; then
        /tmp/submission < /dev/null > /dev/null &
        pid=$!
    else
        exec 3<&0
        /tmp/submission <&3 3<&- &
        pid=$!
        exec 3<&-
    fi
    timed_out=0
    while kill -0 "$pid" 2>/dev/null; do
        now_ms
        if [ $(( _now - t_start )) -ge "$wall_limit" ]; then
            timed_out=1
            kill -KILL "$pid" 2>/dev/null
            break
        fi
        read_cpu_us
        if [ -n "$_cpu" ] && [ $(( _cpu - cpu_start )) -ge "$cpu_limit" ]; then
            timed_out=1
            kill -KILL "$pid" 2>/dev/null
            break
        fi
        sleep 0.005
    done
    wait "$pid"
    status=$?
    now_ms
    wall_ms=$(( _now - t_start ))
    [ "$wall_ms" -lt 0 ] && wall_ms=0
    read_cpu_us
    cpu_used=$(( _cpu - cpu_start ))
    [ "$cpu_used" -le 0 ] && cpu_used=1
    if [ "$timed_out" -eq 0 ] && [ "$cpu_used" -ge "$cpu_limit" ]; then
        timed_out=1
    fi
    if test -r /sys/fs/cgroup/memory.events && grep -Eq '^oom_kill [1-9][0-9]*$' /sys/fs/cgroup/memory.events; then
        out_status=44
    elif [ "$timed_out" -eq 1 ]; then
        out_status=124
    elif [ "$status" -eq 0 ]; then
        out_status=0
    else
        out_status=42
    fi
    if [ "$out_status" -eq 0 ] && [ -n "$CODENEXUS_IO_FILENAME" ] && test -r "/tmp/${CODENEXUS_IO_FILENAME}.out"; then
        cat "/tmp/${CODENEXUS_IO_FILENAME}.out"
    fi
    peak=0
    if test -r /sys/fs/cgroup/memory.peak; then
        _p=$(cat /sys/fs/cgroup/memory.peak 2>/dev/null)
        case "$_p" in ''|*[!0-9]*) ;; *) peak="$_p" ;; esac
    fi
    printf '\nCODENEXUS_BATCH_V2=%s,%s,%s\n' "$wall_ms" "$peak" "$cpu_used" >&2
    exit $((out_status + 60))
fi
if [ -n "$CODENEXUS_IO_FILENAME" ]; then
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
if [ "$out_status" -eq 0 ] && [ -n "$CODENEXUS_IO_FILENAME" ] && test -r "/tmp/${CODENEXUS_IO_FILENAME}.out"; then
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

pub(super) const JAVA_RUN: &str = r#"
dd of=/tmp/submission.jar bs="$1" count=1 iflag=fullblock 2>/dev/null || exit 125
test "$(wc -c < /tmp/submission.jar)" -eq "$1" || exit 125
if [ "$3" = interactive ]; then
    printf R && read -r -t 10 -n 1 marker && [ "$marker" = G ] || exit 125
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
    exit "$out_status"
fi
if [ -n "$CODENEXUS_IO_FILENAME" ]; then
    cat > "/tmp/${CODENEXUS_IO_FILENAME}.in" || exit 125
fi
read_cpu_us() {
    _cpu=""
    if test -r /sys/fs/cgroup/cpu.stat; then
        while IFS=' ' read -r _k _v; do
            if [ "$_k" = "usage_usec" ]; then _cpu="$_v"; break; fi
        done < /sys/fs/cgroup/cpu.stat
    fi
}
now_ms() {
    read -r _up _ < /proc/uptime
    _s="${_up%.*}"
    _f="${_up#*.}"
    _f="${_f#0}"
    _now=$(( _s * 1000 + ${_f:-0} * 10 ))
}
read_cpu_us
if [ -n "$_cpu" ]; then
    cpu_start="$_cpu"
    cpu_limit=$(( $5 * 1000 ))
    wall_limit=$(( $5 * 3 + 500 ))
    now_ms
    t_start="$_now"
    if [ -n "$CODENEXUS_IO_FILENAME" ]; then
        java -Xms16m -Xmx"$4"m -XX:+UseSerialGC -XX:ActiveProcessorCount=1 -XX:CICompilerCount=2 -cp /tmp/submission.jar Main < /dev/null > /dev/null &
        pid=$!
    else
        exec 3<&0
        java -Xms16m -Xmx"$4"m -XX:+UseSerialGC -XX:ActiveProcessorCount=1 -XX:CICompilerCount=2 -cp /tmp/submission.jar Main <&3 3<&- &
        pid=$!
        exec 3<&-
    fi
    timed_out=0
    while kill -0 "$pid" 2>/dev/null; do
        now_ms
        if [ $(( _now - t_start )) -ge "$wall_limit" ]; then
            timed_out=1
            kill -KILL "$pid" 2>/dev/null
            break
        fi
        read_cpu_us
        if [ -n "$_cpu" ] && [ $(( _cpu - cpu_start )) -ge "$cpu_limit" ]; then
            timed_out=1
            kill -KILL "$pid" 2>/dev/null
            break
        fi
        sleep 0.005
    done
    wait "$pid"
    status=$?
    now_ms
    wall_ms=$(( _now - t_start ))
    [ "$wall_ms" -lt 0 ] && wall_ms=0
    read_cpu_us
    cpu_used=$(( _cpu - cpu_start ))
    [ "$cpu_used" -le 0 ] && cpu_used=1
    if [ "$timed_out" -eq 0 ] && [ "$cpu_used" -ge "$cpu_limit" ]; then
        timed_out=1
    fi
    if test -r /sys/fs/cgroup/memory.events && grep -Eq '^oom_kill [1-9][0-9]*$' /sys/fs/cgroup/memory.events; then
        out_status=44
    elif [ "$timed_out" -eq 1 ]; then
        out_status=124
    elif [ "$status" -eq 0 ]; then
        out_status=0
    else
        out_status=42
    fi
    if [ "$out_status" -eq 0 ] && [ -n "$CODENEXUS_IO_FILENAME" ] && test -r "/tmp/${CODENEXUS_IO_FILENAME}.out"; then
        cat "/tmp/${CODENEXUS_IO_FILENAME}.out"
    fi
    peak=0
    if test -r /sys/fs/cgroup/memory.peak; then
        _p=$(cat /sys/fs/cgroup/memory.peak 2>/dev/null)
        case "$_p" in ''|*[!0-9]*) ;; *) peak="$_p" ;; esac
    fi
    printf '\nCODENEXUS_BATCH_V2=%s,%s,%s\n' "$wall_ms" "$peak" "$cpu_used" >&2
    exit $((out_status + 60))
fi
if [ -n "$CODENEXUS_IO_FILENAME" ]; then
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
if [ "$out_status" -eq 0 ] && [ -n "$CODENEXUS_IO_FILENAME" ] && test -r "/tmp/${CODENEXUS_IO_FILENAME}.out"; then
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

pub(super) fn learner_exit(code: Option<i32>) -> (Option<i32>, bool) {
    match code {
        Some(code @ (90 | 132 | 134 | 214)) => (Some(code - 90), true),
        code => (code, false),
    }
}

pub(super) const CPP_RUN: &str = r#"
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
