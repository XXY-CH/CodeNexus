use super::{
    docker_container, elapsed_ms, output_matches, run_container, run_cpp, run_elf, run_java,
    run_nodejs, run_pypy, run_python, validate_docker_image, CaseMetrics, CommandResult,
    CppProgram, ExecutionLimits, GoProgram, JavaProgram, Result, RunResult, RustProgram, TestCase,
    BATCH_STDOUT_LIMIT, DOCKER_TIMEOUT, OUTPUT_LIMIT, RUN_FSIZE_LIMIT,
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
    NodeJs(&'a str),
    PyPy3(&'a str),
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
    run_program_capture_io(image, program, input, limits, None)
}

pub fn run_program_capture_io(
    image: &str,
    program: LearnerProgram<'_>,
    input: &str,
    limits: ExecutionLimits,
    io_filename: Option<&str>,
) -> std::result::Result<CapturedRun, (JudgeFault, RuntimeError)> {
    let output = match program {
        LearnerProgram::Python(source) => run_python(
            image,
            source,
            input,
            limits,
            BATCH_STDOUT_LIMIT,
            io_filename,
        ),
        LearnerProgram::Cpp(program) => run_cpp(
            image,
            program,
            input,
            limits,
            BATCH_STDOUT_LIMIT,
            io_filename,
        ),
        LearnerProgram::Java(program) => run_java(
            image,
            &program.0,
            input,
            limits,
            BATCH_STDOUT_LIMIT,
            io_filename,
        ),
        LearnerProgram::Rust(program) => run_elf(
            image,
            &program.0,
            input,
            limits,
            BATCH_STDOUT_LIMIT,
            io_filename,
        ),
        LearnerProgram::Go(program) => run_elf(
            image,
            &program.0,
            input,
            limits,
            BATCH_STDOUT_LIMIT,
            io_filename,
        ),
        LearnerProgram::NodeJs(source) => run_nodejs(
            image,
            source,
            input,
            limits,
            BATCH_STDOUT_LIMIT,
            io_filename,
        ),
        LearnerProgram::PyPy3(source) => run_pypy(
            image,
            source,
            input,
            limits,
            BATCH_STDOUT_LIMIT,
            io_filename,
        ),
    }
    .map_err(|error| (JudgeFault::ExecutionInfrastructure, error))?;
    Ok(CapturedRun {
        failure: output.failure,
        stdout: output.stdout,
    })
}

/// Extract a single test case's submitted answer for `answer_only` problems.
/// - Single-case problems use the entire submission verbatim.
/// - Multi-case problems accept JSON arrays/objects (`["ans1", ...]` or `{"1": "ans1"}`)
///   or NOI-style delimited blocks (`=== CASE 1 ===\n...\n=== CASE 2 ===`).
pub fn extract_answer_for_case(
    source: &str,
    case_index: usize,
    case_count: usize,
) -> Option<String> {
    if case_count <= 1 {
        return Some(source.to_owned());
    }
    let trimmed = source.trim();
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if let Some(arr) = val.as_array() {
            return arr.get(case_index).map(|v| match v {
                serde_json::Value::String(s) => s.clone(),
                other => other.to_string(),
            });
        }
        if let Some(obj) = val.as_object() {
            let num_key = (case_index + 1).to_string();
            let named_key = format!("case{}", case_index + 1);
            if let Some(v) = obj.get(&num_key).or_else(|| obj.get(&named_key)) {
                return Some(match v {
                    serde_json::Value::String(s) => s.clone(),
                    other => other.to_string(),
                });
            }
            return None;
        }
    }
    let target = case_index + 1;
    let mut current: Option<usize> = None;
    let mut lines: Vec<&str> = Vec::new();
    let mut found = false;
    for line in source.lines() {
        let t = line.trim();
        let stripped = t.trim_matches(|c| c == '=' || c == '-').trim();
        let lower = stripped.to_ascii_lowercase();
        if let Some(rest) = lower
            .strip_prefix("case")
            .or_else(|| lower.strip_prefix("test"))
            .or_else(|| lower.strip_prefix('#'))
        {
            if let Ok(num) = rest.trim().trim_start_matches('#').parse::<usize>() {
                if (t.starts_with("===") && t.ends_with("==="))
                    || (t.starts_with("---") && t.ends_with("---"))
                {
                    current = Some(num);
                    if num == target {
                        found = true;
                        lines.clear();
                    }
                    continue;
                }
            }
        }
        if current == Some(target) {
            lines.push(line);
        }
    }
    if found {
        Some(lines.join("\n"))
    } else {
        None
    }
}

/// Evaluate an `answer_only` submission case directly without running a learner container.
pub fn judge_answer_only_case(
    submitted_answer: Option<&str>,
    case: &TestCase,
    checker: Option<(&str, &str)>,
) -> std::result::Result<RunResult, (JudgeFault, RuntimeError)> {
    let Some(answer) = submitted_answer else {
        return Ok(RunResult::WrongAnswer);
    };
    match checker {
        None => Ok(if output_matches(answer.as_bytes(), &case.expected) {
            RunResult::Accepted
        } else {
            RunResult::WrongAnswer
        }),
        Some((image, source)) => check_output(image, source, case, answer.as_bytes())
            .map_err(|error| (JudgeFault::CheckerInfrastructure, error)),
    }
}

/// The case answer and checker source enter only the second, fresh container.
pub fn judge_case(
    image: &str,
    program: LearnerProgram<'_>,
    case: &TestCase,
    limits: ExecutionLimits,
    checker: Option<(&str, &str)>,
) -> std::result::Result<RunResult, (JudgeFault, RuntimeError)> {
    judge_case_measured_io(
        image,
        program,
        case,
        limits,
        checker,
        None,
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
    judge_case_measured_io(image, program, case, limits, checker, None, metrics)
}

pub fn judge_case_measured_io(
    image: &str,
    program: LearnerProgram<'_>,
    case: &TestCase,
    limits: ExecutionLimits,
    checker: Option<(&str, &str)>,
    io_filename: Option<&str>,
    metrics: &mut CaseMetrics,
) -> std::result::Result<RunResult, (JudgeFault, RuntimeError)> {
    *metrics = CaseMetrics::default();
    let stdout_limit = if checker.is_some() {
        OUTPUT_LIMIT
    } else {
        BATCH_STDOUT_LIMIT
    };
    let started = Instant::now();
    let output = match program {
        LearnerProgram::Python(source) => run_python(
            image,
            source,
            &case.input,
            limits,
            stdout_limit,
            io_filename,
        ),
        LearnerProgram::Cpp(program) => run_cpp(
            image,
            program,
            &case.input,
            limits,
            stdout_limit,
            io_filename,
        ),
        LearnerProgram::Java(program) => run_java(
            image,
            &program.0,
            &case.input,
            limits,
            stdout_limit,
            io_filename,
        ),
        LearnerProgram::Rust(program) => run_elf(
            image,
            &program.0,
            &case.input,
            limits,
            stdout_limit,
            io_filename,
        ),
        LearnerProgram::Go(program) => run_elf(
            image,
            &program.0,
            &case.input,
            limits,
            stdout_limit,
            io_filename,
        ),
        LearnerProgram::NodeJs(source) => run_nodejs(
            image,
            source,
            &case.input,
            limits,
            stdout_limit,
            io_filename,
        ),
        LearnerProgram::PyPy3(source) => run_pypy(
            image,
            source,
            &case.input,
            limits,
            stdout_limit,
            io_filename,
        ),
    }
    .map_err(|error| (JudgeFault::ExecutionInfrastructure, error))?;
    if output.failure != Some(RunResult::CompilationError) {
        metrics.elapsed_ms = Some(elapsed_ms(started));
        metrics.learner_wall_ms = output.learner_wall_ms;
        metrics.cpu_time_us = output.cpu_time_us;
        metrics.judged_cpu_time_us = output.judged_cpu_time_us;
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
    let actual_b64 = STANDARD.encode(actual);
    let payload = serde_json::to_vec(&(checker, &case.input, &case.expected, &actual_b64))?;
    let result = if image == super::toolchains::NSJAIL_PYTHON {
        super::native::check(CHECKER, payload)?
    } else {
        validate_docker_image(image)?;
        let (mut command, name) = docker_container(&[
            "--memory=128m",
            "--memory-swap=128m",
            RUN_FSIZE_LIMIT,
            "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=16m",
            "--entrypoint=/usr/local/bin/python3",
        ])?;
        command.args(["--", image, "-I", "-B", "-c", CHECKER]);
        run_container(&mut command, &name, payload, 4096, DOCKER_TIMEOUT)?
    };
    match result {
        CommandResult::Exited(code, stdout, _) if code.success() && stdout == b"AC" => {
            Ok(RunResult::Accepted)
        }
        CommandResult::Exited(code, stdout, _) if code.success() && stdout == b"WA" => {
            Ok(RunResult::WrongAnswer)
        }
        _ => Err("special judge failed or exceeded its limits".into()),
    }
}
