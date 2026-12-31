//! PID 1 inside the learner jail. Compiled with rustc in the native image.
use std::env;
use std::ffi::{c_char, c_int};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{FileExt, PermissionsExt};
use std::process::{self, Command, Stdio};
use std::time::{Duration, Instant};

// Linux x86_64 and aarch64 have the same libc ABI here.
#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}
unsafe extern "C" {
    fn poll(fds: *mut PollFd, count: usize, timeout_ms: c_int) -> c_int;
    fn fexecve(fd: c_int, argv: *const *const c_char, envp: *const *const c_char) -> c_int;
    fn prctl(option: c_int, ...) -> c_int;
}

fn cpu_us(stats: &File) -> io::Result<u64> {
    let mut buffer = [0; 4096];
    let n = stats.read_at(&mut buffer, 0)?;
    std::str::from_utf8(&buffer[..n])
        .ok()
        .and_then(|s| s.lines().find_map(|line| line.strip_prefix("usage_usec ")))
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| io::Error::other("invalid cpu.stat"))
}

// Only the trusted loader can report syntax errors before the ready byte.
const PYTHON: &str = r#"
import os, sys
try:
    with open('submission.py', 'rb') as f:
        code = compile(f.read().decode('utf-8'), 'submission.py', 'exec')
except SyntaxError as e:
    print(f'submission.py:{e.lineno}:{e.offset}: SyntaxError: {e.msg}', file=sys.stderr)
    sys.exit(43)
os.write(2, b'\0')
sys.argv = ['submission.py']
exec(code, {'__name__': '__main__', '__file__': 'submission.py'})
"#;

fn argument<T: std::str::FromStr>(args: &mut env::Args) -> io::Result<T> {
    args.next()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| io::Error::other("supervisor argument"))
}

fn learner(runtime: &str, memory: u32) -> io::Result<Command> {
    let mut cmd = match runtime {
        "elf" => Command::new("/usr/bin/cn-supervisor"),
        "python" => Command::new("/usr/bin/python3"),
        "pypy" => Command::new("/usr/bin/pypy3"),
        "node" => Command::new("/usr/bin/node"),
        "java" => Command::new("/usr/bin/java"),
        _ => return Err(io::Error::other("unknown runtime")),
    };
    cmd.env_clear()
        .env("LANG", "C.UTF-8")
        .env("HOME", "/tmp")
        .stderr(Stdio::piped());
    match runtime {
        "elf" => {
            cmd.arg("exec");
        }
        "python" | "pypy" => {
            cmd.args(["-I", "-B"]);
            if runtime == "python" {
                cmd.arg("-S");
            }
            cmd.args(["-u", "-c", PYTHON]);
        }
        "node" => {
            cmd.arg(format!(
                "--max-old-space-size={}",
                memory.saturating_sub(32).max(32)
            ))
            .arg("submission.js");
        }
        "java" => {
            let java = fs::canonicalize("/usr/bin/java")?;
            cmd.env(
                "LD_LIBRARY_PATH",
                java.parent().unwrap().parent().unwrap().join("lib"),
            );
            cmd.arg("-Xms16m")
                .arg(format!("-Xmx{}m", memory.saturating_sub(48).max(32)))
                .args([
                    "-XX:+UseSerialGC",
                    "-XX:ActiveProcessorCount=1",
                    "-XX:CICompilerCount=2",
                    "-cp",
                    "/tmp/submission.jar",
                    "Main",
                ]);
        }
        _ => unreachable!(),
    }
    Ok(cmd)
}

fn transfer(mut reader: impl Read, mut writer: impl Write) -> io::Result<u64> {
    let mut buffer = [0; 32768];
    let mut total = 0;
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            return Ok(total);
        }
        writer.write_all(&buffer[..count])?;
        total += count as u64;
    }
}

fn supervise() -> io::Result<i32> {
    // SAFETY: PR_SET_DUMPABLE takes an unsigned long and no pointer arguments.
    if unsafe { prctl(4, 0usize, 0usize, 0usize, 0usize) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut args = env::args();
    args.next();
    if env::args().nth(1).as_deref() == Some("exec") {
        // Re-exec through this tiny launcher to use the sealed ELF directly
        // without mounting procfs or making a writable copy in the jail.
        args.next();
        let fd = argument::<i32>(&mut args)?;
        let argv = [c"/tmp/submission".as_ptr(), std::ptr::null()];
        let envp = [c"GOMAXPROCS=1".as_ptr(), std::ptr::null()];
        // SAFETY: fd is the inherited ELF. Close it across exec by duplicating
        // into a CLOEXEC descriptor. Both argument vectors are NUL terminated.
        let program = unsafe { File::from_raw_fd(fd) }.try_clone()?;
        unsafe { fexecve(program.as_raw_fd(), argv.as_ptr(), envp.as_ptr()) };
        return Err(io::Error::last_os_error());
    }
    let wall = Duration::from_millis(argument(&mut args)?);
    let limit_us = argument::<u64>(&mut args)? * 1000;
    let fd = argument::<i32>(&mut args)?;
    let runtime: String = argument(&mut args)?;
    let interactive = argument::<String>(&mut args)? == "interactive";
    let memory: u32 = argument(&mut args)?;
    let mut command = learner(&runtime, memory)?;
    if runtime == "elf" {
        command.arg(argument::<i32>(&mut args)?.to_string());
    } else if runtime == "java" {
        // The JVM needs a pathname. Read at explicit offsets so concurrent JVMs
        // sharing the same sealed file description never race on its cursor.
        let fd = argument::<i32>(&mut args)?;
        // SAFETY: nsjail passes the sole descriptor for this JAR to PID 1.
        let jar = unsafe { File::from_raw_fd(fd) };
        let mut output = File::create_new("submission.jar")?;
        let mut offset = 0;
        let mut buffer = [0; 32768];
        loop {
            let count = jar.read_at(&mut buffer, offset)?;
            if count == 0 {
                break;
            }
            output.write_all(&buffer[..count])?;
            offset += count as u64;
        }
        output.set_permissions(fs::Permissions::from_mode(0o400))?;
    }
    // SAFETY: nsjail passes an owned cpu.stat descriptor. The duplicate is
    // CLOEXEC and the original is closed before spawning the learner.
    let stats = unsafe { File::from_raw_fd(fd) }.try_clone()?;
    // SAFETY: PID 1 owns stdin. Read without buffering and leave it open.
    let mut pipe = std::mem::ManuallyDrop::new(unsafe { File::from_raw_fd(0) });
    let python = matches!(runtime.as_str(), "python" | "pypy");
    if python || runtime == "node" {
        let mut length = [0; 4];
        pipe.read_exact(&mut length)?;
        let n = u32::from_be_bytes(length) as u64;
        let mut source = File::create_new(if python {
            "submission.py"
        } else {
            "submission.js"
        })?;
        if transfer(&mut (&mut *pipe).take(n), &mut source)? != n {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
    }
    let io_name = env::var("CODENEXUS_IO_FILENAME").ok();
    if interactive {
        io::stdout().write_all(b"R")?;
        io::stdout().flush()?;
        let mut start = [0];
        pipe.read_exact(&mut start)?;
        if start != [b'G'] {
            return Err(io::Error::other("startup barrier"));
        }
    } else if let Some(name) = &io_name {
        transfer(&mut *pipe, &mut File::create_new(format!("{name}.in"))?)?;
        command.stdin(Stdio::null()).stdout(Stdio::null());
    }
    let baseline = cpu_us(&stats)?;
    let start = Instant::now();
    let mut child = command.spawn()?;
    let mut stderr = child.stderr.take().unwrap();
    let mut poll_fd = PollFd {
        fd: stderr.as_raw_fd(),
        events: 1,
        revents: 0,
    };
    let mut diagnostic = Vec::new();
    let mut status = None;
    let mut stopped = Duration::ZERO;
    let mut used = 0;
    let code = loop {
        if status.is_none() {
            status = child.try_wait()?;
            stopped = start.elapsed();
            used = cpu_us(&stats)?
                .checked_sub(baseline)
                .ok_or_else(|| io::Error::other("cpu counter"))?;
            if used >= limit_us || stopped >= wall {
                break 124;
            }
        }
        // Bound stderr independently, reserving room for a trusted metric trailer.
        let wait_ms = if status.is_some() {
            0
        } else {
            (wall - stopped).as_millis().min(5) as i32
        };
        // SAFETY: one live pollfd for the duration of the call.
        let ready = unsafe { poll(&mut poll_fd, 1, wait_ms) };
        if ready < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        if ready > 0 {
            let mut buffer = [0; 8192];
            let count = stderr.read(&mut buffer)?;
            if count == 0 {
                poll_fd.fd = -1;
            } else {
                diagnostic.extend_from_slice(&buffer[..count.min(65408 - diagnostic.len())]);
                if diagnostic.len() < 65408 {
                    continue;
                }
            }
        }
        if let Some(exit) = status {
            if python && !diagnostic.starts_with(&[0]) && exit.code() == Some(43) {
                break 43;
            }
            break if exit.success() { 0 } else { 42 };
        }
    };
    if code == 0 {
        if let Some(name) = io_name {
            let output = format!("{name}.out");
            if fs::symlink_metadata(&output).is_ok_and(|m| m.is_file()) {
                transfer(&mut File::open(output)?, &mut io::stdout())?;
            }
        }
    }
    let mut err = io::stderr().lock();
    if python && diagnostic.first() == Some(&0) {
        diagnostic.remove(0);
    }
    err.write_all(&diagnostic)?;
    if code == 43 {
        return Ok(code);
    }
    writeln!(err, "\nCODENEXUS_BATCH_V2={},0,{used}", stopped.as_millis())?;
    Ok(code + 60)
}

fn main() {
    process::exit(supervise().unwrap_or_else(|error| {
        eprintln!("supervisor: {error}");
        125
    }));
}
