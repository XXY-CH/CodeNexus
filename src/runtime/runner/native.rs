//! Linux nsjail stdio execution. The operator provisions trusted rootfs images
//! for the selected languages. The cgroup parent must delegate cpu, memory and
//! pids. Run the probe before accepting work and propagate errors to the worker.
use super::{CaseOutput, CompileOutcome, CppProgram, ExecutionLimits, Result, RunResult};
use crate::ide::Language;
const GCC_ROOT: &str = "CODENEXUS_NATIVE_GCC_ROOTFS";
const JAVA_ROOT: &str = "CODENEXUS_NATIVE_JAVA_ROOTFS";
const RUST_ROOT: &str = "CODENEXUS_NATIVE_RUST_ROOTFS";
const GO_ROOT: &str = "CODENEXUS_NATIVE_GO_ROOTFS";
const NODE_ROOT: &str = "CODENEXUS_NATIVE_NODE_ROOTFS";
const PYPY_ROOT: &str = "CODENEXUS_NATIVE_PYPY_ROOTFS";

type NativeArtifact = Vec<u8>;
type NativeCompileOutcome = std::result::Result<NativeArtifact, (RunResult, Vec<u8>)>;
type NativeCompileResult = Result<NativeCompileOutcome>;

pub(super) fn language_enabled(language: Language) -> bool {
    let _ = language;
    false
}

pub(super) fn gcc_enabled() -> bool {
    std::env::var_os(GCC_ROOT).is_some_and(|path| !path.is_empty())
}

pub(super) fn compile(language: Language, source: &str) -> Result<CompileOutcome> {
    #[cfg(unix)]
    if cfg!(target_os = "linux") {
        return unix::compile(language, source);
    }
    Err("native GCC requires Linux".into())
}

pub(super) fn compile_elf(language: Language, source: &str) -> NativeCompileResult {
    unix::compile_elf(language, source)
}

pub(super) fn run_elf(
    language: Language,
    binary: &[u8],
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
) -> Result<CaseOutput> {
    let root = match language {
        Language::Rust => RUST_ROOT,
        Language::Go => GO_ROOT,
        _ => return Err("unsupported native ELF language".into()),
    };
    unix::execute_in(binary, input, limits, stdout_limit, unix::Stage::Elf, root)
}

pub(super) fn run_gcc(
    program: &CppProgram,
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
    io_filename: Option<&str>,
) -> Result<CaseOutput> {
    if io_filename.is_some() {
        return Err("native GCC requires standard I/O".into());
    }
    #[cfg(unix)]
    if cfg!(target_os = "linux") {
        return unix::execute(&program.0, input, limits, stdout_limit, unix::Stage::Elf);
    }
    Err("native GCC requires Linux".into())
}

pub(super) fn run_language(
    language: Language,
    source: &str,
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
) -> Result<CaseOutput> {
    let (stage, root) = match language {
        Language::NodeJs => (unix::Stage::Node, NODE_ROOT),
        Language::PyPy3 => (unix::Stage::PyPy, PYPY_ROOT),
        _ => return Err(format!("unsupported native interpreter {language:?}").into()),
    };
    unix::execute_in(source.as_bytes(), input, limits, stdout_limit, stage, root)
}

pub(super) fn run_java(
    jar: &[u8],
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
) -> Result<CaseOutput> {
    unix::execute_in(
        jar,
        input,
        limits,
        stdout_limit,
        unix::Stage::Java,
        JAVA_ROOT,
    )
}

pub(super) fn compile_java(source: &str) -> NativeCompileResult {
    unix::compile_java(source)
}

pub fn validate_config() -> Result<()> {
    let probe = r#"import os, socket
assert os.getuid() == os.getgid() == 65534
assert os.statvfs('/').f_flag & os.ST_RDONLY
assert not os.path.exists('/proc/self') and not os.path.exists('/sys/fs/cgroup')
assert os.getppid() == 1
with open('/tmp/probe', 'x') as f:
    f.write('ok')
try:
    socket.socket()
except PermissionError:
    print('ok')
"#;
    let output = run_python(probe, "", ExecutionLimits::default(), 32, None)?;
    if output.failure.is_some() || output.stdout != b"ok\n" || output.learner_wall_ms.is_none() {
        return Err("native Python sandbox probe failed".into());
    }
    if gcc_enabled() {
        for (language, source) in [
            (Language::C11, "#include <stdio.h>\nint main(void){puts(\"ok\");}"),
            (Language::Cpp, "#include <iostream>\nint main(){std::cout << \"ok\\n\";}"),
            (Language::Cpp20, "#include <iostream>\nint main(){static_assert(__cplusplus >= 202002L);std::cout << \"ok\\n\";}"),
        ] {
            let program = compile(language, source)?.map_err(|(_, stderr)| format!("native {language:?} probe compile failed: {}", String::from_utf8_lossy(&stderr)))?;
            let output = run_gcc(&program, "", ExecutionLimits::default(), 32, None)?;
            if output.failure.is_some() || output.stdout != b"ok\n" || output.learner_wall_ms.is_none() {
                return Err(format!("native {language:?} execution probe failed").into());
            }
        }
    }
    for (language, env, source) in [
        (
            Language::Java,
            JAVA_ROOT,
            r#"public class Main { public static void main(String[] a) { System.out.println("ok"); } }"#,
        ),
        (Language::Rust, RUST_ROOT, "fn main(){println!(\"ok\");}"),
        (
            Language::Go,
            GO_ROOT,
            "package main\nimport \"fmt\"\nfunc main(){fmt.Println(\"ok\")}",
        ),
        (Language::NodeJs, NODE_ROOT, "console.log('ok')"),
        (Language::PyPy3, PYPY_ROOT, "print('ok')"),
    ] {
        if language_enabled(language) {
            let output = probe_language(language, env, source)?;
            if output.failure.is_some()
                || output.stdout != b"ok\n"
                || output.learner_wall_ms.is_none()
            {
                return Err(format!("native {language:?} sandbox probe failed").into());
            }
        }
    }
    Ok(())
}

fn probe_language(language: Language, root_key: &str, source: &str) -> Result<CaseOutput> {
    if matches!(language, Language::Rust | Language::Go) {
        let binary = compile_elf(language, source)?.map_err(|(_, stderr)| {
            format!(
                "native {language:?} probe compile failed: {}",
                String::from_utf8_lossy(&stderr)
            )
        })?;
        return run_elf(language, &binary, "", ExecutionLimits::default(), 32);
    }
    if language == Language::Java {
        let jar = compile_java(source)?.map_err(|(_, stderr)| {
            format!(
                "native Java probe compile failed: {}",
                String::from_utf8_lossy(&stderr)
            )
        })?;
        return run_java(&jar, "", ExecutionLimits::default(), 32);
    }
    unix::execute_in(
        source.as_bytes(),
        "",
        ExecutionLimits::default(),
        32,
        unix::Stage::for_language(language),
        root_key,
    )
}

pub(super) fn run_python(
    source: &str,
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
    io_filename: Option<&str>,
) -> Result<CaseOutput> {
    if io_filename.is_some() {
        return Err("native Python requires standard I/O".into());
    }
    if !cfg!(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )) {
        return Err("native Python requires Linux x86_64 or aarch64".into());
    }
    #[cfg(unix)]
    return unix::execute(
        source.as_bytes(),
        input,
        limits,
        stdout_limit,
        unix::Stage::Python,
    );
    #[cfg(not(unix))]
    unreachable!()
}

#[cfg(unix)]
mod unix {
    use super::super::{batch_exit, run_command, CommandResult, RunResult, LEARNER_SUPERVISOR};
    use super::*;
    use rand_core::{OsRng, RngCore};
    use std::fs::{self, File, OpenOptions};
    use std::io::Write;
    use std::os::fd::AsRawFd;
    use std::os::unix::{fs::MetadataExt, process::CommandExt};
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, Instant};

    fn configured_path(key: &str) -> Result<PathBuf> {
        let path = PathBuf::from(std::env::var(key).map_err(|_| format!("missing {key}"))?);
        if !path.is_absolute() || path == Path::new("/") || path.canonicalize()? != path {
            return Err(format!("{key} must be a canonical absolute path below /").into());
        }
        Ok(path)
    }

    fn trusted(path: &Path) -> Result<()> {
        for entry in path.ancestors() {
            let meta = entry.symlink_metadata()?;
            if meta.uid() != 0 || meta.mode() & 0o022 != 0 || meta.is_symlink() {
                return Err("native toolchain requires root-owned protected paths".into());
            }
        }
        Ok(())
    }

    #[derive(Clone, Copy, PartialEq)]
    pub(super) enum Stage {
        Python,
        Compile,
        RustCompile,
        GoCompile,
        JavaCompile,
        Elf,
        Java,
        Node,
        PyPy,
    }

    impl Stage {
        pub(super) fn for_language(language: Language) -> Self {
            match language {
                Language::Java => Self::Java,
                Language::Rust | Language::Go => Self::Elf,
                Language::NodeJs => Self::Node,
                Language::PyPy3 => Self::PyPy,
                _ => Self::Python,
            }
        }
    }

    fn command(wall_ms: u32, stage: Stage) -> Result<Command> {
        let key = match stage {
            Stage::Python => "CODENEXUS_NATIVE_ROOTFS",
            Stage::Compile | Stage::Elf => GCC_ROOT,
            Stage::RustCompile => RUST_ROOT,
            Stage::GoCompile => GO_ROOT,
            Stage::Java | Stage::JavaCompile => JAVA_ROOT,
            Stage::Node => NODE_ROOT,
            Stage::PyPy => PYPY_ROOT,
        };
        command_for_root(wall_ms, stage, key)
    }

    fn command_for_root(wall_ms: u32, stage: Stage, key: &str) -> Result<Command> {
        let binary = configured_path("CODENEXUS_NSJAIL")?;
        let marker = match stage {
            Stage::Python => ".codenexus-python3",
            Stage::Compile | Stage::Elf => ".codenexus-gcc",
            Stage::RustCompile => ".codenexus-rust",
            Stage::GoCompile => ".codenexus-go",
            Stage::Java | Stage::JavaCompile => ".codenexus-java",
            Stage::Node => ".codenexus-nodejs",
            Stage::PyPy => ".codenexus-pypy3",
        };
        let root = configured_path(key)?;
        trusted(&binary)?;
        trusted(&root.join(marker))?;
        trusted(&root.join("tmp"))?;
        let check_tool = |name: &str| -> Result<()> {
            let tool = root.join(name).canonicalize()?;
            trusted(&tool)?;
            if !tool.starts_with(&root) || !tool.is_file() {
                return Err(format!("invalid native tool {name}").into());
            }
            Ok(())
        };
        if matches!(
            stage,
            Stage::Compile
                | Stage::RustCompile
                | Stage::GoCompile
                | Stage::JavaCompile
                | Stage::Java
                | Stage::Elf
                | Stage::Node
                | Stage::PyPy
        ) {
            check_tool("usr/bin/python3")?;
        }
        if stage == Stage::Node {
            check_tool("usr/bin/node")?;
        }
        if stage == Stage::PyPy {
            check_tool("usr/bin/pypy3")?;
        }
        if matches!(stage, Stage::Java | Stage::JavaCompile) {
            check_tool("usr/bin/java")?;
        }
        let compiling = matches!(
            stage,
            Stage::Compile | Stage::RustCompile | Stage::GoCompile | Stage::JavaCompile
        );
        if stage == Stage::Compile {
            check_tool("usr/bin/gcc")?;
            check_tool("usr/bin/g++")?;
        }
        if compiling {
            trusted(&root.join("dev/null"))?;
            if !root.join("dev/null").is_file() {
                return Err("expected /dev/null mount point".into());
            }
        }
        if stage == Stage::JavaCompile {
            check_tool("usr/bin/javac")?;
            check_tool("usr/bin/jar")?;
        }
        if stage == Stage::RustCompile {
            check_tool("usr/bin/rustc")?;
        }
        if stage == Stage::GoCompile {
            check_tool("usr/local/go/bin/go")?;
        }
        let host = fs::metadata("/")?;
        let jail = root.metadata()?;
        if (host.dev(), host.ino()) == (jail.dev(), jail.ino())
            || !binary.is_file()
            || binary.starts_with(&root)
            || fs::read_to_string(root.join(marker))?.trim() != "v1"
            || !root.join("tmp").is_dir()
        {
            return Err("invalid dedicated native rootfs or nsjail".into());
        }
        // nsjail binds recursively. Reject nested mounts, including host devices.
        let mounts = fs::read_to_string("/proc/self/mountinfo")?;
        if !mounts.lines().any(|line| {
            line.split_whitespace().nth(4) == Some("/sys/fs/cgroup") && line.contains(" - cgroup2 ")
        }) {
            return Err("expected cgroup v2 at /sys/fs/cgroup".into());
        }
        if root.to_string_lossy().contains([' ', '\\', '\t', '\n'])
            || mounts
                .lines()
                .filter_map(|line| line.split_whitespace().nth(4))
                .any(|mount| Path::new(mount) != root && Path::new(mount).starts_with(&root))
        {
            return Err("native rootfs requires a simple path without submounts".into());
        }
        let mut cmd = Command::new(binary);
        cmd.env_clear()
            .current_dir("/")
            .args(["-Mo", "--really_quiet", "--chroot"])
            .arg(root)
            .args([
                "--disable_proc",
                "--iface_no_lo",
                "--user",
                "65534:65534:1",
                "--group",
                "65534:65534:1",
                "--cwd",
                "/tmp",
                "--tmpfsmount",
                "/tmp",
                "--rlimit_core",
                "0",
                "--rlimit_fsize",
                if compiling { "32" } else { "4" },
                "--rlimit_nofile",
                if compiling { "256" } else { "32" },
                "--time_limit",
            ])
            .arg((wall_ms.div_ceil(1000) + 1).to_string())
            .arg("--seccomp_string")
            .arg(policy(stage));
        if compiling {
            cmd.args(["--bindmount", "/dev/null:/dev/null"]);
        }
        Ok(cmd)
    }

    fn policy(stage: Stage) -> String {
        let extra = match stage {
            Stage::Python => "",
            Stage::Elf => "memfd_create, execveat, clone { clone_flags == 0x3d0f00 },",
            Stage::Java | Stage::Node | Stage::PyPy => "memfd_create, execveat, clone { clone_flags == 0x3d0f00 },",
            Stage::Compile | Stage::RustCompile | Stage::GoCompile | Stage::JavaCompile if cfg!(target_arch = "x86_64") => "vfork, unlink, rename, chmod, fchmod, fchmodat, renameat, clone { clone_flags == 0x4111 || clone_flags == 0x3d0f00 },",
            Stage::Compile | Stage::RustCompile | Stage::GoCompile | Stage::JavaCompile => "fchmod, fchmodat, renameat, clone { clone_flags == 0x4111 || clone_flags == 0x3d0f00 },",
        };
        // glibc fork uses clone with CHILD_SETTID, CHILD_CLEARTID and SIGCHLD.
        let legacy = if cfg!(target_arch = "x86_64") {
            "arch_prctl, access, readlink, open, newstat, newlstat, dup2, pipe, poll, epoll_wait, fork, select, getrlimit, time,"
        } else {
            ""
        };
        format!(
            r#"ALLOW {{
            {legacy} {extra} execve, exit, exit_group, clone {{ clone_flags == 0x1200011 }}, wait4,
            read, readv, pread64, write, writev, close, lseek, dup, dup3, pipe2, fcntl, ioctl,
            openat, newfstat, newfstatat, statx, statfs, fstatfs, readlinkat, faccessat,
            getcwd, getdents64, chdir, unlinkat, mkdirat, umask, ftruncate,
            mmap, mprotect, munmap, mremap, madvise, brk, futex, set_tid_address,
            set_robust_list, rseq, getrandom, prctl, prlimit64, getrusage, sysinfo, newuname,
            getpid, getppid, gettid, getuid, geteuid, getgid, getegid, getgroups,
            rt_sigaction, rt_sigprocmask, rt_sigreturn, sigaltstack, setitimer, getitimer,
            clock_gettime, clock_getres, gettimeofday, times, nanosleep, clock_nanosleep,
            sched_getaffinity, sched_yield, epoll_create1, epoll_ctl, epoll_pwait, ppoll, pselect6
        }} DEFAULT ERRNO(1)"#
        )
    }

    fn counter(stats: &str, key: &str) -> Result<u64> {
        for line in stats.lines() {
            if let Some((name, value)) = line.split_once(' ') {
                if name == key {
                    return Ok(value.parse()?);
                }
            }
        }
        Err(format!("missing cgroup counter {key}").into())
    }

    struct Group(PathBuf);

    impl Group {
        fn create(memory_mib: u32) -> Result<Self> {
            let parent = configured_path("CODENEXUS_CGROUP_ROOT")?;
            let base = Path::new("/sys/fs/cgroup");
            if !parent.starts_with(base)
                || parent == base
                || !parent.join("cgroup.controllers").is_file()
            {
                return Err("expected delegated cgroup v2 subtree".into());
            }
            let mut id = [0u8; 16];
            OsRng
                .try_fill_bytes(&mut id)
                .map_err(|_| "native cgroup ID generation failed")?;
            let path = parent.join(format!("cnx-{:032x}", u128::from_be_bytes(id)));
            fs::create_dir(&path)?;
            let group = Self(path);
            let dir = &group.0;
            fs::write(
                dir.join("memory.max"),
                (u64::from(memory_mib) << 20).to_string(),
            )?;
            fs::write(dir.join("memory.swap.max"), "0")?;
            fs::write(dir.join("memory.oom.group"), "1")?;
            fs::write(dir.join("pids.max"), "8")?;
            fs::write(dir.join("cpu.max"), "100000 100000")?;
            fs::write(dir.join("cgroup.kill"), "1")?;
            group.measure()?;
            Ok(group)
        }

        fn attach(&self, cmd: &mut Command) -> Result<i32> {
            let dir = &self.0;
            let cpu = File::open(dir.join("cpu.stat"))?;
            let fd = cpu.as_raw_fd();
            if fd < 3 {
                return Err("native worker requires open standard descriptors".into());
            }
            let mut procs = OpenOptions::new()
                .write(true)
                .open(dir.join("cgroup.procs"))?;
            // SAFETY: only write(2) and fcntl(2) on files owned by the closure.
            // 0 migrates this child. Clear CLOEXEC only in this fork, so concurrent
            // spawns cannot inherit another case's descriptor.
            unsafe {
                cmd.pre_exec(move || {
                    procs.write_all(b"0")?;
                    if libc::fcntl(cpu.as_raw_fd(), libc::F_SETFD, 0) == -1 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            Ok(fd)
        }

        // Account for the complete invocation, including nsjail and Python startup.
        // The supervisor uses a separate pre-fork baseline for CPU enforcement.
        fn measure(&self) -> Result<(u64, u64, bool)> {
            let dir = &self.0;
            let cpu = counter(&fs::read_to_string(dir.join("cpu.stat"))?, "usage_usec")?;
            let peak = fs::read_to_string(dir.join("memory.peak"))?
                .trim()
                .parse()?;
            let oom = counter(&fs::read_to_string(dir.join("memory.events"))?, "oom_kill")?;
            Ok((cpu, peak, oom > 0))
        }

        fn finish(self) -> Result<(u64, u64, bool)> {
            let dir = &self.0;
            fs::write(dir.join("cgroup.kill"), "1")?;
            let start = Instant::now();
            while counter(&fs::read_to_string(dir.join("cgroup.events"))?, "populated")? != 0 {
                if start.elapsed() > Duration::from_secs(1) {
                    return Err("cgroup still populated".into());
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            let (cpu, peak, oom) = self.measure()?;
            if cpu == 0 || peak == 0 {
                return Err("empty native resource measurement".into());
            }
            fs::remove_dir(dir)?;
            Ok((cpu, peak, oom))
        }
    }

    impl Drop for Group {
        fn drop(&mut self) {
            if self.0.exists() {
                let _ = fs::write(self.0.join("cgroup.kill"), "1");
                let _ = fs::remove_dir(&self.0);
            }
        }
    }

    // Only source enters this jail. Reserve stdout for the bounded artifact.
    const GCC_DRIVER: &str = r#"
import os, signal, sys
signal.signal(signal.SIGALRM, lambda *_: os._exit(124))
signal.alarm(int(sys.argv[1]))
standard = sys.argv[2]
c = standard == 'c11'
source = 'submission.c' if c else 'submission.cpp'
with open(source, 'xb') as out:
    out.write(sys.stdin.buffer.read())
args = ['/usr/bin/gcc' if c else '/usr/bin/g++', '-O2', '-std=' + standard,
        '-pipe', '-fmax-errors=20', source, '-o', 'submission']
if c:
    args.append('-lm')
else:
    args.extend(['-ftemplate-depth=128', '-fconstexpr-depth=128', '-fconstexpr-ops-limit=1000000'])
child = os.fork()
if child == 0:
    os.dup2(2, 1)
    try:
        os.execve(args[0], args, {'PATH':'/usr/bin:/bin', 'TMPDIR':'/tmp', 'LC_ALL':'C'})
    except OSError:
        os._exit(125)
status = os.waitstatus_to_exitcode(os.waitpid(child, 0)[1])
if status == 1:
    os._exit(43)
if status != 0:
    os._exit(125)
with open('submission', 'rb') as artifact:
    while chunk := artifact.read(65536):
        sys.stdout.buffer.write(chunk)
"#;

    const JAVA_DRIVER: &str = r#"
import os, signal, subprocess, sys
signal.signal(signal.SIGALRM, lambda *_: os._exit(124))
signal.alarm(int(sys.argv[1]))
os.mkdir('build')
with open('Main.java', 'xb') as out: out.write(sys.stdin.buffer.read())
def run(args):
    p = subprocess.run(args, stdout=subprocess.DEVNULL, stderr=2)
    return p.returncode
status = run(['/usr/bin/javac', '-J-Xmx256m', '-J-XX:+UseSerialGC', '-encoding', 'UTF-8', '-d', 'build', 'Main.java'])
if status: os._exit(43 if status not in (124, 125, 126, 127) else 125)
status = run(['/usr/bin/jar', '--create', '--file', 'submission.jar', '--main-class', 'Main', '-C', 'build', '.'])
if status: os._exit(125)
with open('submission.jar', 'rb') as artifact:
    while chunk := artifact.read(65536): sys.stdout.buffer.write(chunk)
"#;

    const RUST_DRIVER: &str = r#"
import os,signal,subprocess,sys
signal.signal(signal.SIGALRM,lambda *_:os._exit(124)); signal.alarm(int(sys.argv[1]))
open('main.rs','xb').write(sys.stdin.buffer.read())
p=subprocess.run(['/usr/bin/rustc','-O','-C','debuginfo=0','--edition','2021','main.rs','-o','submission'],stdout=subprocess.DEVNULL,stderr=2)
if p.returncode: os._exit(43)
with open('submission','rb') as f: sys.stdout.buffer.write(f.read())
"#;

    const GO_DRIVER: &str = r#"
import os,signal,subprocess,sys
signal.signal(signal.SIGALRM,lambda *_:os._exit(124)); signal.alarm(int(sys.argv[1]))
os.mkdir('src'); open('src/main.go','xb').write(sys.stdin.buffer.read())
open('src/go.mod','w').write('module submission'+chr(10)+'go 1.19'+chr(10))
env=os.environ|{'HOME':'/tmp','GOCACHE':'/tmp/gocache','GOPATH':'/tmp/gopath','GOMAXPROCS':'1','CGO_ENABLED':'0'}
p=subprocess.run(['/usr/local/go/bin/go','build','-p','1','-o','submission','.'],cwd='src',env=env,stdout=subprocess.DEVNULL,stderr=2)
if p.returncode: os._exit(43)
with open('src/submission','rb') as f: sys.stdout.buffer.write(f.read())
"#;

    pub(super) fn compile_java(source: &str) -> NativeCompileResult {
        let timeout = super::super::CompileBudget::configured().compiler;
        let mut cmd = command_for_root(timeout.as_millis() as u32, Stage::JavaCompile, JAVA_ROOT)?;
        cmd.args([
            "--",
            "/usr/bin/python3",
            "-I",
            "-B",
            "-u",
            "-c",
            JAVA_DRIVER,
        ])
        .arg(timeout.as_secs().to_string());
        let group = Group::create(768)?;
        group.attach(&mut cmd)?;
        let result = run_command(
            &mut cmd,
            Some(source.as_bytes().to_vec()),
            super::super::COMPILED_ARTIFACT_LIMIT,
            timeout + Duration::from_secs(3),
        );
        drop(cmd);
        let result = result?;
        let (_, _, oom) = group.finish()?;
        let failure = match result {
            _ if oom => Some(b"Compiler memory limit exceeded".to_vec()),
            CommandResult::Overflow => Some(b"Compiler output limit exceeded".to_vec()),
            CommandResult::Timeout => {
                return Err("native Java compiler infrastructure deadline exceeded".into())
            }
            CommandResult::Exited(status, artifact, stderr) => match status.code() {
                Some(0) if artifact.starts_with(b"PK\x03\x04") => return Ok(Ok(artifact)),
                Some(43) if !stderr.is_empty() => Some(stderr),
                Some(124) => Some(super::super::compilation_timeout(
                    "Java", timeout, "compiler", stderr,
                )),
                _ => return Err(format!("native Java compiler failed ({status})").into()),
            },
        };
        Ok(Err((RunResult::CompilationError, failure.unwrap())))
    }

    pub(super) fn compile(language: Language, source: &str) -> Result<CompileOutcome> {
        use super::super::{CompileBudget, CPP_ARTIFACT_LIMIT};
        let (standard, label) = match language {
            Language::C11 => ("c11", "C11"),
            Language::Cpp => ("c++17", "C++"),
            Language::Cpp20 => ("c++20", "C++20"),
            _ => return Err("unsupported GCC language".into()),
        };
        let timeout = CompileBudget::configured().compiler;
        let mut cmd = command(timeout.as_millis() as u32, Stage::Compile)?;
        cmd.args(["--", "/usr/bin/python3", "-I", "-B", "-u", "-c", GCC_DRIVER])
            .arg(timeout.as_secs().to_string())
            .arg(standard);
        let group = Group::create(512)?;
        group.attach(&mut cmd)?;
        let result = run_command(
            &mut cmd,
            Some(source.as_bytes().to_vec()),
            CPP_ARTIFACT_LIMIT,
            timeout + Duration::from_secs(3),
        );
        drop(cmd);
        let result = result?;
        let (_, _, oom) = group.finish()?;
        let message = match result {
            _ if oom => b"Compiler memory limit exceeded".to_vec(),
            CommandResult::Overflow => b"Compiler output limit exceeded".to_vec(),
            CommandResult::Timeout => {
                return Err("native compiler infrastructure deadline exceeded".into())
            }
            CommandResult::Exited(status, artifact, stderr) => match status.code() {
                Some(0) if artifact.starts_with(b"\x7fELF") => return Ok(Ok(CppProgram(artifact))),
                Some(43) if !stderr.is_empty() => stderr,
                Some(124) => super::super::compilation_timeout(label, timeout, "compiler", stderr),
                _ => return Err(format!("native compiler failed ({status})").into()),
            },
        };
        Ok(Err((RunResult::CompilationError, message)))
    }

    pub(super) fn compile_elf(language: Language, source: &str) -> NativeCompileResult {
        let (stage, label, driver) = match language {
            Language::Rust => (Stage::RustCompile, "Rust", RUST_DRIVER),
            Language::Go => (Stage::GoCompile, "Go", GO_DRIVER),
            _ => return Err("unsupported native ELF compiler".into()),
        };
        let timeout = super::super::CompileBudget::configured().compiler;
        let mut cmd = command(timeout.as_millis() as u32, stage)?;
        cmd.args(["--", "/usr/bin/python3", "-I", "-B", "-u", "-c", driver])
            .arg(timeout.as_secs().to_string());
        let group = Group::create(1024)?;
        group.attach(&mut cmd)?;
        let result = run_command(
            &mut cmd,
            Some(source.as_bytes().to_vec()),
            super::super::COMPILED_ARTIFACT_LIMIT,
            timeout + Duration::from_secs(3),
        );
        drop(cmd);
        let result = result?;
        let (_, _, oom) = group.finish()?;
        match result {
            _ if oom => Ok(Err((
                RunResult::CompilationError,
                b"Compiler memory limit exceeded".to_vec(),
            ))),
            CommandResult::Overflow => Ok(Err((
                RunResult::CompilationError,
                b"Compiler output limit exceeded".to_vec(),
            ))),
            CommandResult::Timeout => {
                Err(format!("native {label} compiler infrastructure deadline exceeded").into())
            }
            CommandResult::Exited(status, artifact, stderr) => match status.code() {
                Some(0) if artifact.starts_with(b"ELF") => Ok(Ok(artifact)),
                Some(43) if !stderr.is_empty() => Ok(Err((RunResult::CompilationError, stderr))),
                Some(124) => Ok(Err((
                    RunResult::CompilationError,
                    super::super::compilation_timeout(label, timeout, "compiler", stderr),
                ))),
                _ => Err(format!("native {label} compiler failed ({status})").into()),
            },
        }
    }

    pub(super) fn execute(
        source: &[u8],
        input: &str,
        limits: ExecutionLimits,
        stdout_limit: usize,
        stage: Stage,
    ) -> Result<CaseOutput> {
        let root = match stage {
            Stage::Python => "CODENEXUS_NATIVE_ROOTFS",
            Stage::Java | Stage::JavaCompile => JAVA_ROOT,
            Stage::Node => NODE_ROOT,
            Stage::PyPy => PYPY_ROOT,
            _ => GCC_ROOT,
        };
        execute_in(source, input, limits, stdout_limit, stage, root)
    }

    pub(super) fn execute_in(
        source: &[u8],
        input: &str,
        limits: ExecutionLimits,
        stdout_limit: usize,
        stage: Stage,
        root: &str,
    ) -> Result<CaseOutput> {
        // The maximum outer deadline is 33.5s within Samples' 35s request window.
        let wall_ms = limits.time_ms() * 3 + 500;
        let mut cmd = command_for_root(wall_ms, stage, root)?;
        let mut stdin = u32::try_from(source.len())?.to_be_bytes().to_vec();
        stdin.extend_from_slice(source);
        stdin.extend_from_slice(input.as_bytes());
        let group = Group::create(limits.memory_mib())?;
        let fd = group.attach(&mut cmd)?.to_string();
        cmd.args([
            "--pass_fd",
            &fd,
            "--",
            "/usr/bin/python3",
            "-I",
            "-B",
            "-u",
            "-c",
            LEARNER_SUPERVISOR,
        ])
        .arg(wall_ms.to_string())
        .arg("native")
        .arg(limits.time_ms().to_string())
        .arg(fd);
        match stage {
            Stage::Elf => {
                cmd.arg("elf");
            }
            Stage::Java => {
                cmd.arg("java");
            }
            Stage::JavaCompile => unreachable!(),
            Stage::Node => {
                cmd.arg("node");
            }
            Stage::PyPy => {
                cmd.arg("pypy");
            }
            _ => {}
        }
        cmd.arg(limits.memory_mib().to_string());
        let result = run_command(
            &mut cmd,
            Some(stdin),
            stdout_limit,
            Duration::from_millis(u64::from(wall_ms) + 3000),
        );
        drop(cmd);
        let result = result?;
        let (cpu, peak, oom) = group.finish()?;
        let mut output = CaseOutput {
            failure: None,
            stdout: Vec::new(),
            stderr: Vec::new(),
            learner_wall_ms: None,
            peak_memory_bytes: Some(peak),
            cpu_time_us: Some(cpu),
        };
        output.failure = match result {
            _ if oom => Some(RunResult::MemoryLimitExceeded),
            CommandResult::Overflow => Some(RunResult::OutputLimitExceeded),
            CommandResult::Timeout => return Err("native worker deadline exceeded".into()),
            CommandResult::Exited(status, stdout, mut stderr) => {
                // The jail has no cgroup filesystem. Reject legacy peak records.
                if !matches!(status.code(), Some(0 | 42 | 43 | 60 | 102 | 124 | 184)) {
                    return Err(format!("native supervisor failed ({status})").into());
                }
                let (code, metrics) = batch_exit(status.code(), &mut stderr);
                output.learner_wall_ms = metrics.learner_wall_ms;
                output.stdout = stdout;
                output.stderr = stderr;
                match code {
                    // The supervisor omits its trailer when stderr fills the cap.
                    Some(0)
                        if output.learner_wall_ms.is_some()
                            || output.stderr.len() >= super::super::OUTPUT_LIMIT - 128 =>
                    {
                        None
                    }
                    Some(42) => Some(RunResult::RuntimeError),
                    Some(43) => Some(RunResult::CompilationError),
                    Some(124) => Some(RunResult::TimeLimitExceeded),
                    _ => return Err(format!("native supervisor failed ({status})").into()),
                }
            }
        };
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::runner::{execute_public_sample, RunResult, Toolchains};
    use std::time::Instant;

    const CPU_REFERENCE: &str = r#"import time
end = time.process_time_ns() + int(input()) * 1_000_000
while time.process_time_ns() < end:
    pass
print('ok')
"#;

    #[test]
    #[ignore = "requires Linux nsjail GCC and CODENEXUS_COMPILE_TIMEOUT_SECS=1"]
    fn native_gcc_timeout() -> Result<()> {
        assert_eq!(
            super::super::CompileBudget::configured().compiler.as_secs(),
            1
        );
        let source: String = (0..10000)
            .map(|i| format!("int f{i}(int x){{return x+{i};}}\n"))
            .collect();
        for (language, label) in [
            (Language::C11, "C11"),
            (Language::Cpp, "C++"),
            (Language::Cpp20, "C++20"),
        ] {
            let Err((RunResult::CompilationError, stderr)) = compile(language, &source)? else {
                panic!("expected compiler timeout")
            };
            assert!(String::from_utf8_lossy(&stderr).starts_with(&format!(
                "{label} compilation timed out (compiler limit: 1s)."
            )));
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a dedicated Linux nsjail GCC node"]
    fn native_gcc_batch() -> Result<()> {
        use crate::runtime::runner::{compile_for_language_output, run_cpp, CompiledProgram};
        let tools = Toolchains::configured()?;
        assert!(tools.is_native());
        for language in [Language::C11, Language::Cpp, Language::Cpp20] {
            let image = tools.image_for(language).unwrap();
            let source = "#include <stdio.h>\nint main(){int x; if(scanf(\"%d\",&x)!=1)return 1; if(x<0)for(;;){} printf(\"%d\\n\",x+1);return 0;}";
            let Ok(CompiledProgram::Cpp(program)) =
                compile_for_language_output(image, language, source)?
            else {
                panic!("GCC compile failed")
            };
            for (input, verdict) in [
                ("2", RunResult::Accepted),
                ("3", RunResult::WrongAnswer),
                ("", RunResult::RuntimeError),
                ("-1", RunResult::TimeLimitExceeded),
            ] {
                let case = run_cpp(
                    image,
                    &program,
                    input,
                    ExecutionLimits::new(250, 64)?,
                    100,
                    None,
                )?;
                assert_eq!(case.verdict("3"), verdict);
                assert!(case.cpu_time_us.is_some_and(|v| v > 0));
                assert!(case.peak_memory_bytes.is_some_and(|v| v > 0));
                assert!(case.learner_wall_ms.is_some());
            }
            let Err((RunResult::CompilationError, stderr)) =
                compile_for_language_output(image, language, "int main( {")?
            else {
                panic!("expected CE")
            };
            assert!(String::from_utf8_lossy(&stderr).contains("submission.c"));
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a dedicated Linux nsjail node"]
    fn native_dual_limits() -> Result<()> {
        let limits = ExecutionLimits::new(125, 64)?;
        let sleep = run_python("import time; time.sleep(.2)", "", limits, 100, None)?;
        assert_eq!(sleep.failure, None);
        assert!(sleep.learner_wall_ms.unwrap() >= 200);
        let wall = run_python("import time; time.sleep(2)", "", limits, 100, None)?;
        assert_eq!(wall.failure, Some(RunResult::TimeLimitExceeded));
        assert!(wall.learner_wall_ms.unwrap() >= 875);
        let cpu = run_python(CPU_REFERENCE, "150", limits, 100, None)?;
        assert_eq!(cpu.failure, Some(RunResult::TimeLimitExceeded));
        assert!(cpu.learner_wall_ms.unwrap() < 875);
        // The direct child waits. Only the grandchild burns CPU.
        let fork = "import os\nif os.fork(): os.wait()\nelse:\n while True: pass";
        let group = run_python(fork, "", limits, 100, None)?;
        assert_eq!(group.failure, Some(RunResult::TimeLimitExceeded));
        assert!(group.learner_wall_ms.unwrap() < 875);
        let fds = "import os\nfor fd in range(3, 1024):\n try: os.fstat(fd)\n except OSError: continue\n raise RuntimeError(fd)";
        assert_eq!(run_python(fds, "", limits, 100, None)?.failure, None);
        Ok(())
    }

    #[test]
    #[ignore = "400 real cases, run alone on an idle dedicated Linux node"]
    fn native_calibration() -> Result<()> {
        use std::sync::atomic::{AtomicUsize, Ordering};

        validate_config()?;
        let limits = ExecutionLimits::new(125, 64)?;
        let mut errors = 0;
        for workers in [1, 8] {
            for target in [100, 150] {
                // One simultaneous batch. Queue delay is local dispatch latency,
                // measured from batch submission until a worker takes the case.
                let next = AtomicUsize::new(0);
                let input = target.to_string();
                let start = Instant::now();
                let run = || -> Result<Vec<_>> {
                    let mut rows = Vec::new();
                    while next.fetch_add(1, Ordering::Relaxed) < 100 {
                        let queued = start.elapsed().as_millis();
                        let output = run_python(CPU_REFERENCE, &input, limits, 100, None)?;
                        let verdict = output.verdict("ok\n");
                        rows.push((
                            queued,
                            verdict,
                            output.cpu_time_us.unwrap(),
                            output.learner_wall_ms.unwrap(),
                        ));
                    }
                    Ok(rows)
                };
                let mut rows = Vec::new();
                std::thread::scope(|scope| -> Result<()> {
                    let handles: Vec<_> = (0..workers).map(|_| scope.spawn(run)).collect();
                    for handle in handles {
                        rows.extend(handle.join().unwrap()?);
                    }
                    Ok(())
                })?;
                let throughput = rows.len() as f64 / start.elapsed().as_secs_f64();
                assert_eq!(rows.len(), 100);
                let accepted = rows
                    .iter()
                    .filter(|row| row.1 == RunResult::Accepted)
                    .count();
                let tle = rows
                    .iter()
                    .filter(|row| row.1 == RunResult::TimeLimitExceeded)
                    .count();
                errors += 100 - if target == 100 { accepted } else { tle };
                rows.sort_by_key(|row| row.0);
                let queue_p95 = rows[94].0;
                rows.sort_by_key(|row| row.2);
                let cpu_p95 = rows[94].2;
                rows.sort_by_key(|row| row.3);
                let wall_p95 = rows[94].3;
                eprintln!("workers={workers} target_ms={target} accepted={accepted} tle={tle} queue_p95_ms={queue_p95} cpu_p95_us={cpu_p95} wall_p95_ms={wall_p95} cases_per_s={throughput:.2}");
            }
        }
        assert_eq!(errors, 0);
        Ok(())
    }

    #[test]
    fn file_io_is_rejected_before_launch() {
        assert!(run_python("", "", ExecutionLimits::default(), 32, Some("task")).is_err());
        assert!(run_gcc(
            &CppProgram(Vec::new()),
            "",
            ExecutionLimits::default(),
            32,
            Some("task")
        )
        .is_err());
    }

    #[test]
    #[ignore = "requires a dedicated Linux nsjail node"]
    fn native_limits_and_accounting() -> Result<()> {
        validate_config()?;
        let limits = ExecutionLimits::new(250, 64)?;
        for (source, expected) in [
            ("x=", RunResult::CompilationError),
            ("1/0", RunResult::RuntimeError),
            ("import time; time.sleep(5)", RunResult::TimeLimitExceeded),
            ("print('x' * 10000)", RunResult::OutputLimitExceeded),
            ("x=bytearray(200000000)", RunResult::MemoryLimitExceeded),
        ] {
            let output = run_python(source, "", limits, 100, None)?;
            assert_eq!(output.failure, Some(expected));
            assert!(output.cpu_time_us.is_some_and(|cpu| cpu > 0));
            assert!(output.peak_memory_bytes.is_some_and(|bytes| bytes > 0));
        }
        let noisy = run_python(
            "import sys; sys.stderr.write('a'*100000); print(123)",
            "",
            limits,
            100,
            None,
        )?;
        assert_eq!(noisy.failure, None);
        assert_eq!(noisy.stdout, b"123\n");
        Ok(())
    }

    #[test]
    #[ignore = "requires a dedicated Linux nsjail node"]
    fn native_parallel_cases() -> Result<()> {
        let limits = ExecutionLimits::new(1500, 64)?;
        let handles = ["one", "two"].map(|input| {
            std::thread::spawn(move || {
                let source = "import time; f=open('private','x'); time.sleep(.1); print(input())";
                let output = run_python(source, input, limits, 100, None)?;
                assert_eq!(output.failure, None);
                assert_eq!(output.stdout, format!("{input}\n").as_bytes());
                assert!(output.cpu_time_us.is_some_and(|cpu| cpu > 0));
                assert!(output.learner_wall_ms.is_some_and(|wall| wall >= 100));
                Ok(()) as Result<()>
            })
        });
        for handle in handles {
            handle.join().unwrap()?;
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires CODENEXUS_JUDGE_BACKEND=nsjail on a dedicated Linux node"]
    fn native_public_sample() -> Result<()> {
        use crate::ide::{
            run_public_sample, AuthorizedProblem, JobReceipt, Language, PublicSample,
        };
        use crate::identity::{hash_password, login, AccountRecord};
        use crate::judging::SubmissionContext;

        let tools = Toolchains::configured()?;
        assert!(tools.is_native());
        let account = AccountRecord {
            id: "student",
            enabled: true,
            role: "student",
            password_hash: &hash_password("example").unwrap(),
        };
        let principal = login(&account, "example").unwrap();
        let problem = AuthorizedProblem::new(
            "addition".into(),
            "r1".into(),
            SubmissionContext::ClassAssignment {
                class_id: "class".into(),
                assignment_id: "assignment".into(),
            },
            [
                Language::Python3,
                Language::C11,
                Language::Cpp,
                Language::Cpp20,
            ],
            [PublicSample::new("one".into(), "1 2\n".into(), "3\n".into()).unwrap()],
        )
        .unwrap();
        let addition = r#"#include <stdio.h>
int main() { int a,b; if(scanf("%d%d",&a,&b)!=2)return 1; printf("%d\n",a+b); return 0; }"#;
        for language in [
            Language::Python3,
            Language::C11,
            Language::Cpp,
            Language::Cpp20,
        ] {
            let Some(image) = tools.image_for(language) else {
                assert!(!gcc_enabled() && language != Language::Python3);
                continue;
            };
            let execute = |source: &str| {
                let job = run_public_sample(
                    &principal,
                    &problem,
                    JobReceipt::new("sample-job".into(), 1000).unwrap(),
                    language,
                    source.into(),
                    "one",
                )
                .unwrap();
                execute_public_sample(image, &job, ExecutionLimits::default())
            };
            let sample = execute(if language == Language::Python3 {
                "print(sum(map(int,input().split())))"
            } else {
                addition
            })?;
            assert_eq!(sample.result, RunResult::Accepted);
            assert_eq!(sample.actual.unwrap().text, "3\n");
            assert!(sample.cpu_time_us.is_some_and(|cpu| cpu > 0));
            if language != Language::Python3 {
                let ce = execute("int main( {")?;
                assert_eq!(ce.result, RunResult::CompilationError);
                assert!(ce.diagnostic.unwrap().text.contains("submission.c"));
                assert!(ce.actual.is_none() && ce.cpu_time_us.is_none());
            }
        }
        Ok(())
    }
}
