use std::io;
use std::process::Command;
use std::time::{Duration, Instant};

use super::*;

pub(super) const RUST_COMPILE: &str = r#"
cat > /tmp/submission.rs || exit 125
timeout -s KILL "$1" rustc -O -C debuginfo=0 --edition 2021 /tmp/submission.rs -o /tmp/submission >&2
status=$?
case "$status" in
    0) cat /tmp/submission || exit 125 ;;
    124|137) exit 124 ;;
    125|126|127) exit 125 ;;
    *) exit 43 ;;
esac
"#;

pub(super) const GO_COMPILE: &str = r#"
mkdir -p /tmp/src /tmp/gocache /tmp/gopath || exit 125
cat > /tmp/src/main.go || exit 125
printf 'module submission\ngo 1.21\n' > /tmp/src/go.mod || exit 125
cd /tmp/src && HOME=/tmp GOCACHE=/tmp/gocache GOPATH=/tmp/gopath GOMAXPROCS=1 CGO_ENABLED=0 timeout -s KILL "$1" go build -p 1 -o /tmp/submission . >&2
status=$?
case "$status" in
    0) cat /tmp/submission || exit 125 ;;
    124|137) exit 124 ;;
    125|126|127) exit 125 ;;
    *) exit 43 ;;
esac
"#;

pub(super) const JAVA_COMPILE: &str = r#"
mkdir -p /tmp/jbuild || exit 125
cat > /tmp/jbuild/Main.java || exit 125
timeout -s KILL "$1" javac -J-Xmx256m -J-XX:+UseSerialGC -J-XX:ActiveProcessorCount=1 -J-XX:CICompilerCount=2 -encoding UTF-8 -d /tmp/jbuild /tmp/jbuild/Main.java >&2
status=$?
case "$status" in
    0) (cd /tmp/jbuild && jar -J-Xmx128m -J-XX:+UseSerialGC -J-XX:ActiveProcessorCount=1 cf /tmp/submission.jar *.class) && cat /tmp/submission.jar || exit 125 ;;
    124|137) exit 124 ;;
    125|126|127) exit 125 ;;
    *) exit 43 ;;
esac
"#;

// Keep judge-controlled exit codes separate from compiler and program exits.
// Compiler resource caps defend against template/constexpr recursion and diagnostic bombs.
pub(super) const CPP_COMPILE: &str = r#"
test -x /usr/local/bin/g++ || exit 125
cat > submission.cpp || exit 125
timeout --signal=KILL "$1" /usr/local/bin/g++ -O2 -std=c++17 -pipe -ftemplate-depth=128 -fconstexpr-depth=128 -fconstexpr-ops-limit=1000000 -fmax-errors=20 submission.cpp -o submission >&2
status=$?
case "$status" in
    0) cat submission || exit 125 ;;
    124|137) exit 124 ;;
    125|126|127) exit 125 ;;
    *) exit 43 ;;
esac
"#;

pub(super) const CPP20_COMPILE: &str = r#"
test -x /usr/local/bin/g++ || exit 125
cat > submission.cpp || exit 125
timeout --signal=KILL "$1" /usr/local/bin/g++ -O2 -std=c++20 -pipe -ftemplate-depth=128 -fconstexpr-depth=128 -fconstexpr-ops-limit=1000000 -fmax-errors=20 submission.cpp -o submission >&2
status=$?
case "$status" in
    0) cat submission || exit 125 ;;
    124|137) exit 124 ;;
    125|126|127) exit 125 ;;
    *) exit 43 ;;
esac
"#;

pub(super) const C11_COMPILE: &str = r#"
test -x /usr/local/bin/gcc || exit 125
cat > submission.c || exit 125
timeout --signal=KILL "$1" /usr/local/bin/gcc -O2 -std=c11 -pipe -fmax-errors=20 submission.c -o submission -lm >&2
status=$?
case "$status" in
    0) cat submission || exit 125 ;;
    124|137) exit 124 ;;
    125|126|127) exit 125 ;;
    *) exit 43 ;;
esac
"#;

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

pub(super) type CompileOutcome = std::result::Result<CppProgram, (RunResult, Vec<u8>)>;

pub(super) fn compile_cpp_output(image: &str, source: &str) -> Result<CompileOutcome> {
    compile_gcc_script(image, source, crate::ide::Language::Cpp)
}

pub(super) fn compile_gcc_script(
    image: &str,
    source: &str,
    language: crate::ide::Language,
) -> Result<CompileOutcome> {
    use crate::ide::Language;
    if image == toolchains::NSJAIL_GCC {
        return native::compile(language, source);
    }
    let (script, label) = match language {
        Language::C11 => (C11_COMPILE, "C11"),
        Language::Cpp => (CPP_COMPILE, "C++"),
        Language::Cpp20 => (CPP20_COMPILE, "C++20"),
        _ => return Err("unsupported GCC language".into()),
    };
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
    compile_shell_artifact(&mut run, &name, source, CPP_ARTIFACT_LIMIT, label)
        .map(|result| result.map(|bytes| CppProgram(Artifact::Reference(bytes))))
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
    if matches!(image, toolchains::NSJAIL_FULL | toolchains::NSJAIL_GCC) {
        return native::cached_compile(image, language, source);
    }
    match language {
        Language::Python3 | Language::NodeJs | Language::PyPy3 => {
            Err("interpreted language does not use ahead-of-time compilation".into())
        }
        Language::Cpp | Language::C11 | Language::Cpp20 => {
            Ok(compile_gcc_script(image, source, language)?.map(CompiledProgram::Cpp))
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
            compile_shell_artifact(&mut run, &name, source, COMPILED_ARTIFACT_LIMIT, "Rust").map(
                |res| {
                    res.map(|bytes| CompiledProgram::Rust(RustProgram(Artifact::Reference(bytes))))
                },
            )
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
            compile_shell_artifact(&mut run, &name, source, COMPILED_ARTIFACT_LIMIT, "Go").map(
                |res| res.map(|bytes| CompiledProgram::Go(GoProgram(Artifact::Reference(bytes)))),
            )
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
            compile_shell_artifact(&mut run, &name, source, CPP_ARTIFACT_LIMIT, "Java").map(|res| {
                res.map(|bytes| CompiledProgram::Java(JavaProgram(Artifact::Reference(bytes))))
            })
        }
    }
}

pub(super) type CompiledArtifactResult = std::result::Result<Vec<u8>, (RunResult, Vec<u8>)>;

pub(super) fn compile_shell_artifact(
    run: &mut Command,
    name: &str,
    source: &str,
    limit: usize,
    label: &str,
) -> Result<CompiledArtifactResult> {
    let budget = CompileBudget::configured();
    // sh -c SCRIPT takes $0 before the timeout in $1.
    run.arg("compile")
        .arg(budget.compiler.as_secs().to_string());
    let deadline = Instant::now() + COMPILE_WINDOW;
    let _slot = global_docker_pool().acquire_with_timeout(COMPILE_WINDOW - budget.container)?;
    let result = run_container_attempts(
        run,
        name,
        source.as_bytes().to_vec(),
        limit,
        budget.container,
        Some(deadline),
    )?;
    compile_result(result, label, budget)
}

pub(super) fn compilation_timeout(
    label: &str,
    limit: Duration,
    stage: &str,
    stderr: Vec<u8>,
) -> Vec<u8> {
    let mut message = format!(
        "{label} compilation timed out ({stage} limit: {}s).",
        limit.as_secs()
    )
    .into_bytes();
    if !stderr.is_empty() {
        message.push(b'\n');
        message.extend(stderr);
    }
    message
}

pub(super) fn compile_result(
    result: CommandResult,
    label: &str,
    budget: CompileBudget,
) -> Result<CompiledArtifactResult> {
    match result {
        CommandResult::Exited(status, artifact, stderr) => match status.code() {
            Some(0) if !artifact.is_empty() => Ok(Ok(artifact)),
            Some(43) if stderr.iter().all(u8::is_ascii_whitespace) => Ok(Err((
                RunResult::CompilationError,
                format!("{label} compilation failed without compiler diagnostics.").into_bytes(),
            ))),
            Some(43) => Ok(Err((RunResult::CompilationError, stderr))),
            Some(124) => Ok(Err((
                RunResult::CompilationError,
                compilation_timeout(label, budget.compiler, "compiler", stderr),
            ))),
            _ => Err(
                io::Error::other(format!("Docker could not compile the {label} submission")).into(),
            ),
        },
        CommandResult::Overflow => Ok(Err((
            RunResult::CompilationError,
            b"Compiler output limit exceeded".to_vec(),
        ))),
        CommandResult::Timeout => Ok(Err((
            RunResult::CompilationError,
            compilation_timeout(label, budget.container, "container", Vec::new()),
        ))),
    }
}
