use super::{
    docker_container, elapsed_ms, run_container, run_cpp, run_elf, run_java, run_python,
    validate_docker_image, CaseMetrics, CommandResult, CppProgram, ExecutionLimits, GoProgram,
    JavaProgram, Result, RunResult, RustProgram, TestCase, BATCH_STDOUT_LIMIT, DOCKER_TIMEOUT,
    OUTPUT_LIMIT, RUN_FSIZE_LIMIT,
};
use crate::runtime::store::JudgeFault;
use crate::runtime::RuntimeError;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::time::Instant;

pub enum LearnerProgram<'a> {
    Python(&'a str),
    Cpp(&'a CppProgram),
    Java(&'a JavaProgram),
    Rust(&'a RustProgram),
    Go(&'a GoProgram),
}

pub struct CapturedRun {
    pub failure: Option<RunResult>,
    pub stdout: Vec<u8>,
}

/// Run a program against custom input and capture its raw stdout or execution failure.
/// Used by contest hack validation to generate expected output from an official reference solution.
pub fn run_program_capture(
    image: &str,
    program: LearnerProgram<'_>,
    input: &str,
    limits: ExecutionLimits,
) -> std::result::Result<CapturedRun, (JudgeFault, RuntimeError)> {
    let output = match program {
        LearnerProgram::Python(source) => {
            run_python(image, source, input, limits, BATCH_STDOUT_LIMIT)
        }
        LearnerProgram::Cpp(program) => run_cpp(image, program, input, limits, BATCH_STDOUT_LIMIT),
        LearnerProgram::Java(program) => {
            run_java(image, &program.0, input, limits, BATCH_STDOUT_LIMIT)
        }
        LearnerProgram::Rust(program) => {
            run_elf(image, &program.0, input, limits, BATCH_STDOUT_LIMIT)
        }
        LearnerProgram::Go(program) => {
            run_elf(image, &program.0, input, limits, BATCH_STDOUT_LIMIT)
        }
    }
    .map_err(|error| (JudgeFault::ExecutionInfrastructure, error))?;
    Ok(CapturedRun {
        failure: output.failure,
        stdout: output.stdout,
    })
}

/// The case answer and checker source enter only the second, fresh container.
pub fn judge_case(
    image: &str,
    program: LearnerProgram<'_>,
    case: &TestCase,
    limits: ExecutionLimits,
    checker: Option<(&str, &str)>,
) -> std::result::Result<RunResult, (JudgeFault, RuntimeError)> {
    judge_case_measured(
        image,
        program,
        case,
        limits,
        checker,
        &mut CaseMetrics::default(),
    )
}

pub fn judge_case_measured(
    image: &str,
    program: LearnerProgram<'_>,
    case: &TestCase,
    limits: ExecutionLimits,
    checker: Option<(&str, &str)>,
    metrics: &mut CaseMetrics,
) -> std::result::Result<RunResult, (JudgeFault, RuntimeError)> {
    let stdout_limit = if checker.is_some() {
        OUTPUT_LIMIT
    } else {
        BATCH_STDOUT_LIMIT
    };
    let started = Instant::now();
    let output = match program {
        LearnerProgram::Python(source) => {
            run_python(image, source, &case.input, limits, stdout_limit)
        }
        LearnerProgram::Cpp(program) => run_cpp(image, program, &case.input, limits, stdout_limit),
        LearnerProgram::Java(program) => {
            run_java(image, &program.0, &case.input, limits, stdout_limit)
        }
        LearnerProgram::Rust(program) => {
            run_elf(image, &program.0, &case.input, limits, stdout_limit)
        }
        LearnerProgram::Go(program) => {
            run_elf(image, &program.0, &case.input, limits, stdout_limit)
        }
    }
    .map_err(|error| (JudgeFault::ExecutionInfrastructure, error))?;
    if output.failure != Some(RunResult::CompilationError) {
        metrics.elapsed_ms = Some(elapsed_ms(started));
        metrics.peak_memory_bytes = output.peak_memory_bytes;
    }
    if let Some(failure) = output.failure {
        return Ok(failure);
    }
    match checker {
        None => Ok(output.verdict(&case.expected)),
        Some((image, source)) => check_output(image, source, case, &output.stdout)
            .map_err(|error| (JudgeFault::CheckerInfrastructure, error)),
    }
}

// The protocol travels over stdin. Docker's argv contains no case or checker data.
const CHECKER: &str = r#"
import base64, contextlib, json, os, signal, sys
signal.signal(signal.SIGALRM, lambda *_: os._exit(125))
signal.alarm(2)
try:
    source, problem_input, expected, actual_b64 = json.load(sys.stdin)
    actual = base64.b64decode(actual_b64, validate=True)
    namespace = {'__name__': 'checker'}
    with open(os.devnull, 'w') as sink, contextlib.redirect_stdout(sink), contextlib.redirect_stderr(sink):
        exec(compile(source, 'checker.py', 'exec'), namespace)
        decision = namespace['check'](problem_input, expected, actual)
    if type(decision) is not bool:
        os._exit(125)
    os.write(1, b'AC' if decision else b'WA')
    os._exit(0)
except BaseException:
    os._exit(125)
"#;

pub(super) fn check_output(
    image: &str,
    checker: &str,
    case: &TestCase,
    actual: &[u8],
) -> Result<RunResult> {
    validate_docker_image(image)?;
    let actual_b64 = STANDARD.encode(actual);
    let payload = serde_json::to_vec(&(checker, &case.input, &case.expected, &actual_b64))?;
    let (mut command, name) = docker_container(&[
        "--memory=128m",
        "--memory-swap=128m",
        RUN_FSIZE_LIMIT,
        "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=16m",
        "--entrypoint=/usr/local/bin/python3",
    ])?;
    command.args(["--", image, "-I", "-B", "-c", CHECKER]);
    match run_container(&mut command, &name, payload, 4096, DOCKER_TIMEOUT)? {
        CommandResult::Exited(code, stdout, _) if code.success() && stdout == b"AC" => {
            Ok(RunResult::Accepted)
        }
        CommandResult::Exited(code, stdout, _) if code.success() && stdout == b"WA" => {
            Ok(RunResult::WrongAnswer)
        }
        _ => Err("special judge failed or exceeded its limits".into()),
    }
}
