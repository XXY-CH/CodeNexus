use std::io::{self, Read, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use super::*;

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

pub(super) fn io_env_flag(io_filename: Option<&str>) -> Result<Option<String>> {
    match io_filename {
        None => Ok(None),
        Some(name) => {
            crate::runtime::validate_io_config(crate::runtime::IoMode::File, Some(name))?;
            Ok(Some(format!("CODENEXUS_IO_FILENAME={name}")))
        }
    }
}

pub(super) fn run_python(
    image: &str,
    source: &str,
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
    io_filename: Option<&str>,
) -> Result<CaseOutput> {
    if image == toolchains::NSJAIL_PYTHON {
        return native::run_python(source, input, limits, stdout_limit, io_filename);
    }
    let (mut run, name, mut stdin) =
        python_command(image, source, limits, false, input.len(), io_filename)?;
    stdin.extend_from_slice(input.as_bytes());
    run_learner(&mut run, &name, stdin, limits, stdout_limit)
}

pub(super) fn python_command(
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
    let tmpfs = if io_env.is_some() {
        "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=64m"
    } else {
        "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=16m"
    };
    let mut flags: Vec<&str> = vec![
        &mem_arg,
        &swap_arg,
        RUN_FSIZE_LIMIT,
        tmpfs,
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

pub(super) fn run_pypy(
    image: &str,
    source: &str,
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
    io_filename: Option<&str>,
) -> Result<CaseOutput> {
    if image == toolchains::NSJAIL_FULL {
        return native::run_extended(
            native::Stage::PyPy,
            native::Payload::Source(source.as_bytes()),
            input,
            limits,
            stdout_limit,
            io_filename,
        );
    }
    let (mut run, name, mut stdin) =
        pypy_command(image, source, limits, false, input.len(), io_filename)?;
    stdin.extend_from_slice(input.as_bytes());
    run_learner(&mut run, &name, stdin, limits, stdout_limit)
}

pub(super) fn pypy_command(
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
    let tmpfs = if io_env.is_some() {
        "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=64m"
    } else {
        "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=32m"
    };
    let mut flags: Vec<&str> = vec![
        &mem_arg,
        &swap_arg,
        RUN_FSIZE_LIMIT,
        tmpfs,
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

pub(super) fn run_nodejs(
    image: &str,
    source: &str,
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
    io_filename: Option<&str>,
) -> Result<CaseOutput> {
    if image == toolchains::NSJAIL_FULL {
        return native::run_extended(
            native::Stage::Node,
            native::Payload::Source(source.as_bytes()),
            input,
            limits,
            stdout_limit,
            io_filename,
        );
    }
    let (mut run, name, mut stdin) =
        nodejs_command(image, source, limits, false, input.len(), io_filename)?;
    stdin.extend_from_slice(input.as_bytes());
    run_learner(&mut run, &name, stdin, limits, stdout_limit)
}

pub(super) fn nodejs_command(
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
    let tmpfs = if io_env.is_some() {
        "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=64m"
    } else {
        "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=32m"
    };
    let mut flags: Vec<&str> = vec![
        &mem_arg,
        &swap_arg,
        "--pids-limit=64",
        "--ulimit=nofile=128:128",
        RUN_FSIZE_LIMIT,
        tmpfs,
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
        &limits.time_ms.to_string(),
        NODE_SUPERVISOR,
    ]);
    let mut stdin = Vec::with_capacity(source.len() + extra_stdin_bytes);
    stdin.extend_from_slice(source.as_bytes());
    Ok((run, name, stdin))
}

pub(super) fn run_learner(
    run: &mut Command,
    name: &str,
    stdin: Vec<u8>,
    limits: ExecutionLimits,
    stdout_limit: usize,
) -> Result<CaseOutput> {
    let wall_budget = Duration::from_millis(u64::from(limits.time_ms()) * 3 + 500);
    match run_container(run, name, stdin, stdout_limit, DOCKER_TIMEOUT + wall_budget)? {
        CommandResult::Exited(status, stdout, mut stderr) => {
            let (code, metrics) = batch_exit(status.code(), &mut stderr);
            let failure = match code {
                Some(0) => None,
                Some(42 | 137) => Some(RunResult::RuntimeError),
                Some(43) => Some(RunResult::CompilationError),
                Some(44) => Some(RunResult::MemoryLimitExceeded),
                Some(124) => Some(RunResult::TimeLimitExceeded),
                _ => return Err(io::Error::other("Docker could not run the submission").into()),
            };
            Ok(CaseOutput {
                cpu_time_us: metrics.cpu_time_us,
                judged_cpu_time_us: None,
                failure,
                stdout,
                learner_wall_ms: metrics.learner_wall_ms,
                peak_memory_bytes: metrics.peak_memory_bytes,
                stderr,
            })
        }
        CommandResult::Overflow => Ok(CaseOutput {
            cpu_time_us: None,
            judged_cpu_time_us: None,
            learner_wall_ms: None,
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

pub(super) fn validate_pinned_digest(image: &str) -> Result<()> {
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

pub fn evaluate_cpp_case(image: &str, program: &CppProgram, case: &TestCase) -> Result<RunResult> {
    evaluate_cpp_case_with_limits(image, program, case, ExecutionLimits::default())
}

pub fn evaluate_cpp_case_with_limits(
    image: &str,
    program: &CppProgram,
    case: &TestCase,
    limits: ExecutionLimits,
) -> Result<RunResult> {
    Ok(run_cpp(
        image,
        program,
        &case.input,
        limits,
        BATCH_STDOUT_LIMIT,
        None,
    )?
    .verdict(&case.expected))
}

pub(super) fn run_cpp(
    image: &str,
    program: &CppProgram,
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
    io_filename: Option<&str>,
) -> Result<CaseOutput> {
    if image == toolchains::NSJAIL_GCC {
        return native::run_gcc(program, input, limits, stdout_limit, io_filename);
    }
    let (mut run, name, mut stdin) =
        cpp_command(image, program, limits, false, input.len(), io_filename)?;
    stdin.extend_from_slice(input.as_bytes());
    run_learner(&mut run, &name, stdin, limits, stdout_limit)
}

pub(super) fn cpp_command(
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
    let tmpfs = if io_env.is_some() {
        "--tmpfs=/tmp:rw,exec,nosuid,nodev,size=64m"
    } else {
        "--tmpfs=/tmp:rw,exec,nosuid,nodev,size=16m"
    };
    let mut flags: Vec<&str> = vec![
        &mem_arg,
        &swap_arg,
        RUN_FSIZE_LIMIT,
        tmpfs,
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
        &program.0.reference()?.len().to_string(),
        &format!("{}.{:03}s", limits.time_ms / 1000, limits.time_ms % 1000),
        if interactive { "interactive" } else { "batch" },
        LEARNER_SUPERVISOR,
        &limits.time_ms.to_string(),
    ]);
    let mut stdin = Vec::with_capacity(program.0.reference()?.len() + extra_stdin_bytes);
    stdin.extend_from_slice(program.0.reference()?);
    Ok((run, name, stdin))
}

pub(super) fn elf_command(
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
    let io_env = io_env_flag(if interactive { None } else { io_filename })?;
    let tmpfs_mib = if io_env.is_some() {
        artifact_mib.saturating_add(64)
    } else {
        artifact_mib.saturating_add(16).max(32)
    };
    let mem_arg = format!("--memory={container_mib}m");
    let swap_arg = format!("--memory-swap={container_mib}m");
    let tmpfs_arg = format!("--tmpfs=/tmp:rw,exec,nosuid,nodev,size={tmpfs_mib}m");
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

pub(super) fn java_command(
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
    let tmpfs = if io_env.is_some() {
        "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=64m"
    } else {
        "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=32m"
    };
    let mut flags: Vec<&str> = vec![
        &mem_arg,
        &swap_arg,
        "--pids-limit=64",
        "--ulimit=nofile=256:256",
        RUN_FSIZE_LIMIT,
        tmpfs,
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
        &limits.time_ms.to_string(),
    ]);
    let mut stdin = Vec::with_capacity(jar.len() + extra_stdin_bytes);
    stdin.extend_from_slice(jar);
    Ok((run, name, stdin))
}

pub(super) fn run_elf(
    image: &str,
    binary: &Artifact,
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
    io_filename: Option<&str>,
) -> Result<CaseOutput> {
    if image == toolchains::NSJAIL_FULL {
        return native::run_extended(
            native::Stage::Binary,
            native::Payload::Compiled(binary),
            input,
            limits,
            stdout_limit,
            io_filename,
        );
    }
    let (mut run, name, mut stdin) = elf_command(
        image,
        binary.reference()?,
        limits,
        false,
        input.len(),
        io_filename,
    )?;
    stdin.extend_from_slice(input.as_bytes());
    run_learner(&mut run, &name, stdin, limits, stdout_limit)
}

pub(super) fn run_java(
    image: &str,
    jar: &Artifact,
    input: &str,
    limits: ExecutionLimits,
    stdout_limit: usize,
    io_filename: Option<&str>,
) -> Result<CaseOutput> {
    if image == toolchains::NSJAIL_FULL {
        return native::run_extended(
            native::Stage::Java,
            native::Payload::Compiled(jar),
            input,
            limits,
            stdout_limit,
            io_filename,
        );
    }
    let (mut run, name, mut stdin) = java_command(
        image,
        jar.reference()?,
        limits,
        false,
        input.len(),
        io_filename,
    )?;
    stdin.extend_from_slice(input.as_bytes());
    run_learner(&mut run, &name, stdin, limits, stdout_limit)
}

pub(super) fn docker_base_args(name: &str, resources: &[&str]) -> Vec<String> {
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

pub(super) fn docker_container(resources: &[&str]) -> Result<(Command, String)> {
    let name = generate_container_name()?;
    let mut run = Command::new("docker");
    run.args(docker_base_args(&name, resources));
    Ok((run, name))
}

pub(super) fn clone_command_with_new_name(
    template: &Command,
    old_name: &str,
    new_name: &str,
) -> Command {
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

pub(super) fn is_normal_learner_exit(code: Option<i32>) -> bool {
    batch_supervisor_status(code).is_some()
        || matches!(learner_exit(code).0, Some(0 | 42 | 43 | 44 | 124 | 137))
}

pub(super) fn is_transient_docker_error(result: &io::Result<CommandResult>) -> bool {
    match result {
        Err(_) => true,
        Ok(CommandResult::Exited(status, stdout, _)) => {
            matches!(status.code(), Some(125..=127)) && stdout.is_empty()
        }
        _ => false,
    }
}

pub(super) fn run_container(
    run: &mut Command,
    name: &str,
    stdin: Vec<u8>,
    stdout_limit: usize,
    timeout: Duration,
) -> io::Result<CommandResult> {
    let _slot = acquire_docker_slot();
    run_container_attempts(
        run,
        name,
        stdin,
        stdout_limit,
        timeout.max(docker_overhead_timeout()),
        None,
    )
}

pub(super) fn run_container_attempts(
    run: &mut Command,
    name: &str,
    stdin: Vec<u8>,
    stdout_limit: usize,
    effective_timeout: Duration,
    deadline: Option<Instant>,
) -> io::Result<CommandResult> {
    let max_attempts = 3usize;
    let mut current_name = name.to_owned();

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
            let backoff = Duration::from_millis(60 * (attempt as u64 + 1).pow(2));
            if deadline.is_some_and(|end| Instant::now() + backoff + effective_timeout > end) {
                return result;
            }
            CONTAINERS_RETRIED.fetch_add(1, Ordering::Relaxed);
            thread::sleep(backoff);
            if let Ok(next_name) = generate_container_name() {
                current_name = next_name;
                continue;
            }
        }
        return result;
    }
    Err(io::Error::other(
        "Docker container execution exhausted retries",
    ))
}

pub(super) enum CommandResult {
    Exited(ExitStatus, Vec<u8>, Vec<u8>),
    Timeout,
    Overflow,
}

pub(super) fn run_command(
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
    let (wake, ready) = std::sync::mpsc::channel();
    let stdout = read_bounded(
        child.stdout.take().unwrap(),
        stdout_limit,
        Arc::clone(&stdout_overflow),
        Some(wake),
    );
    // Cap stderr independently while preserving the trailing bytes (e.g. CODENEXUS_PEAK_BYTES=)
    // so noisy learner stderr never falsely triggers stdout OutputLimitExceeded.
    let stderr = read_stderr_capped(child.stderr.take().unwrap(), OUTPUT_LIMIT);
    let deadline = Instant::now() + timeout;
    // The writer normally closes stdout at exit. Wake immediately on EOF or
    // overflow, and only poll if stdout closes while the process is still alive.
    let _ = ready.recv_timeout(timeout);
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

pub(super) fn read_stderr_capped(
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

pub(super) fn read_bounded(
    pipe: impl Read + Send + 'static,
    limit: usize,
    overflow: Arc<AtomicBool>,
    wake: Option<std::sync::mpsc::Sender<()>>,
) -> thread::JoinHandle<io::Result<Vec<u8>>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        pipe.take((limit + 1) as u64).read_to_end(&mut bytes)?;
        if bytes.len() > limit {
            overflow.store(true, Ordering::Release);
        }
        if let Some(wake) = wake {
            let _ = wake.send(());
        }
        Ok(bytes)
    })
}
