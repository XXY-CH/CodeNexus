use super::{
    compile_for_language_output, docker_container, run_container, validate_docker_image,
    CommandResult, Result, RunResult, TextPreview, DOCKER_TIMEOUT, OUTPUT_LIMIT, RUN_FSIZE_LIMIT,
};
use crate::ide::Language;

/// Constructed only from a compile that received source alone.
pub struct CompilationDiagnostic(TextPreview);

impl CompilationDiagnostic {
    pub fn preview(&self) -> &TextPreview {
        &self.0
    }
}

pub(super) fn from_stderr(stderr: &[u8]) -> Option<CompilationDiagnostic> {
    if stderr.is_empty() {
        return None;
    }
    Some(CompilationDiagnostic(TextPreview::new(
        &String::from_utf8_lossy(stderr),
    )))
}

/// Source-only compilation for an owner-visible message. No case input, expected
/// output, checker source, or runtime output enters this path.
pub fn compilation_diagnostic(
    image: &str,
    language: Language,
    source: &str,
) -> Result<Option<CompilationDiagnostic>> {
    let stderr = match language {
        Language::Cpp
        | Language::C11
        | Language::Cpp20
        | Language::Java
        | Language::Rust
        | Language::Go => match compile_for_language_output(image, language, source)? {
            Err((RunResult::CompilationError, stderr)) => stderr,
            _ => return Ok(None),
        },
        Language::NodeJs => return Ok(None),
        Language::Python3 | Language::PyPy3 => {
            validate_docker_image(image)?;
            let (mut run, name) = docker_container(&[
                "--memory=128m",
                "--memory-swap=128m",
                RUN_FSIZE_LIMIT,
                "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=16m",
                "--entrypoint=/usr/local/bin/python3",
            ])?;
            const SYNTAX_CHECK: &str = "import sys\ntry: compile(sys.stdin.buffer.read().decode('utf-8'), 'submission.py', 'exec')\nexcept SyntaxError as e:\n print(f'submission.py:{e.lineno}:{e.offset}: SyntaxError: {e.msg}', file=sys.stderr); sys.exit(43)";
            run.args(["--", image, "-I", "-B", "-u", "-c", SYNTAX_CHECK]);
            match run_container(
                &mut run,
                &name,
                source.as_bytes().to_vec(),
                OUTPUT_LIMIT,
                DOCKER_TIMEOUT,
            )? {
                CommandResult::Exited(status, _, stderr) if status.code() == Some(43) => stderr,
                CommandResult::Exited(status, _, _) if status.success() => return Ok(None),
                _ => return Err("unable to obtain Python compiler diagnostics".into()),
            }
        }
    };
    Ok(from_stderr(&stderr))
}
