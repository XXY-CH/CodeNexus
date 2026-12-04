use super::{
    docker_container, run_container, run_cpp, run_python, CommandResult, CppProgram,
    ExecutionLimits, Result, RunResult, TestCase, DOCKER_TIMEOUT,
};
use crate::runtime::store::JudgeFault;
use crate::runtime::RuntimeError;

pub enum LearnerProgram<'a> {
    Python(&'a str),
    Cpp(&'a CppProgram),
}

/// The case answer and checker source enter only the second, fresh container.
pub fn judge_case(
    image: &str,
    program: LearnerProgram<'_>,
    case: &TestCase,
    limits: ExecutionLimits,
    checker: Option<(&str, &str)>,
) -> std::result::Result<RunResult, (JudgeFault, RuntimeError)> {
    let output = match program {
        LearnerProgram::Python(source) => run_python(image, source, &case.input, limits),
        LearnerProgram::Cpp(program) => run_cpp(image, program, &case.input, limits),
    }
    .map_err(|error| (JudgeFault::ExecutionInfrastructure, error))?;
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
import contextlib, json, os, signal, sys
signal.signal(signal.SIGALRM, lambda *_: os._exit(125))
signal.alarm(2)
try:
    source, problem_input, expected, actual = json.load(sys.stdin)
    namespace = {'__name__': 'checker'}
    with open(os.devnull, 'w') as sink, contextlib.redirect_stdout(sink), contextlib.redirect_stderr(sink):
        exec(compile(source, 'checker.py', 'exec'), namespace)
        decision = namespace['check'](problem_input, expected, bytes(actual))
    if type(decision) is not bool:
        os._exit(125)
    os.write(1, b'AC' if decision else b'WA')
    os._exit(0)
except BaseException:
    os._exit(125)
"#;

fn check_output(image: &str, checker: &str, case: &TestCase, actual: &[u8]) -> Result<RunResult> {
    let payload = serde_json::to_vec(&(checker, &case.input, &case.expected, actual))?;
    let (mut command, name) = docker_container(&[
        "--memory=128m",
        "--memory-swap=128m",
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
