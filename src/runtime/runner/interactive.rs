//! The two sandboxes are attached separately. Pipes carry only bytes
//! written after both supervisors acknowledge their private startup envelope.
use std::io::{self, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Instant;

use super::*;
use crate::runtime::store::JudgeFault;
use crate::runtime::RuntimeError;

type Fault = (JudgeFault, RuntimeError);
type Outcome = std::result::Result<RunResult, Fault>;
const DRIVER: &str = include_str!("interactive/driver.py");
const INTERACTOR: JudgeFault = JudgeFault::InteractorInfrastructure;
const EXECUTION: JudgeFault = JudgeFault::ExecutionInfrastructure;

enum Sandbox {
    Native(native::Group),
    Docker(String, DockerSlotGuard<'static>),
}

struct Guest {
    child: Child,
    sandbox: Option<Sandbox>,
    overflow: Arc<AtomicBool>,
    stderr: Option<thread::JoinHandle<io::Result<Vec<u8>>>>,
    stderr_bytes: Vec<u8>,
    exit_code: Option<i32>,
}

impl Guest {
    fn docker(command: Command, name: String) -> io::Result<Self> {
        let slot = acquire_docker_slot();
        CONTAINERS_SPAWNED.fetch_add(1, Ordering::Relaxed);
        Self::launch(command, Sandbox::Docker(name, slot))
    }

    fn launch(mut command: Command, sandbox: Sandbox) -> io::Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let overflow = Arc::new(AtomicBool::new(false));
        let stderr = read_bounded(
            child.stderr.take().unwrap(),
            OUTPUT_LIMIT,
            Arc::clone(&overflow),
            None,
        );
        Ok(Self {
            child,
            sandbox: Some(sandbox),
            overflow,
            stderr: Some(stderr),
            stderr_bytes: Vec::new(),
            exit_code: None,
        })
    }

    fn status(
        &mut self,
        side: JudgeFault,
        metrics: &mut CaseMetrics,
    ) -> std::result::Result<Option<i32>, Fault> {
        if self.exit_code.is_some() {
            return Ok(self.exit_code);
        }
        let Some(status) = self.child.try_wait().map_err(|e| (side, e.into()))? else {
            return Ok(None);
        };
        if let Some(reader) = self.stderr.take() {
            self.stderr_bytes = reader
                .join()
                .map_err(|_| (side, "interactive stderr reader failed".into()))?
                .map_err(|e| (side, e.into()))?;
        }
        let mut code = status.code().unwrap_or(-1);
        if matches!(self.sandbox, Some(Sandbox::Native(_))) {
            let Some(Sandbox::Native(group)) = self.sandbox.take() else {
                unreachable!()
            };
            let (cpu, peak, oom) = group.finish().map_err(|e| (side, e))?;
            if side == EXECUTION {
                metrics.cpu_time_us = Some(cpu);
                metrics.peak_memory_bytes = Some(peak);
                let (exit, measured) = batch_exit(status.code(), &mut self.stderr_bytes);
                metrics.learner_wall_ms = measured.learner_wall_ms;
                metrics.judged_cpu_time_us = measured.cpu_time_us;
                code = if oom { 44 } else { exit.unwrap_or(-1) };
            } else if oom {
                return Err((side, "interactor memory limit exceeded".into()));
            }
        }
        self.exit_code = Some(code);
        Ok(self.exit_code)
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        if let Ok(Some(status)) = self.child.try_wait() {
            if matches!(
                status.code(),
                Some(0 | 42 | 43 | 44 | 45 | 46 | 47 | 90 | 124 | 132 | 134 | 137 | 214)
            ) {
                return;
            }
        } else {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        if let Some(Sandbox::Docker(name, _slot)) = &self.sandbox {
            let _ = force_remove_container(name);
        }
    }
}

/// Initialize the destination guest, strip the source guest's ready marker,
/// wait for the other relay, then forward up to 64 KiB in this direction.
fn relay(
    mut source: ChildStdout,
    mut destination: ChildStdin,
    envelope: Vec<u8>,
    overflow: Arc<AtomicBool>,
    ready: mpsc::Sender<()>,
    start: mpsc::Receiver<()>,
) -> thread::JoinHandle<io::Result<()>> {
    thread::spawn(move || {
        destination.write_all(&envelope)?;
        let mut marker = [0];
        source.read_exact(&mut marker)?;
        if marker != *b"R" {
            return Err(io::Error::other("invalid interactive ready marker"));
        }
        if ready.send(()).is_err() || start.recv().is_err() {
            return Ok(());
        }
        destination.write_all(b"G")?;
        let mut remaining = OUTPUT_LIMIT;
        let mut pipe_open = true;
        let mut buf = [0; 4096];
        loop {
            let n = source.read(&mut buf)?;
            if n == 0 {
                return Ok(());
            }
            if n > remaining {
                overflow.store(true, Ordering::Release);
                return Ok(());
            }
            remaining -= n;
            if pipe_open {
                // The destination may exit after giving its decision. Keep
                // draining the source so it can exit or hit its output limit.
                match destination.write_all(&buf[..n]) {
                    Err(e) if e.kind() == io::ErrorKind::BrokenPipe => {
                        pipe_open = false;
                    }
                    result => result?,
                }
            }
        }
    })
}

fn learner_failure(code: i32) -> Outcome {
    match code {
        42 | 137 => Ok(RunResult::RuntimeError),
        43 => Ok(RunResult::CompilationError),
        44 => Ok(RunResult::MemoryLimitExceeded),
        124 => Ok(RunResult::TimeLimitExceeded),
        _ => Err((EXECUTION, "interactive learner container failed".into())),
    }
}

pub fn judge_interactive_case(
    image: &str,
    program: LearnerProgram<'_>,
    case: &TestCase,
    limits: ExecutionLimits,
    interactor_image: &str,
    interactor: &str,
) -> Outcome {
    judge_interactive_case_measured(
        image,
        program,
        case,
        limits,
        interactor_image,
        interactor,
        &mut CaseMetrics::default(),
    )
}

pub fn judge_interactive_case_measured(
    image: &str,
    program: LearnerProgram<'_>,
    case: &TestCase,
    limits: ExecutionLimits,
    interactor_image: &str,
    interactor: &str,
    metrics: &mut CaseMetrics,
) -> Outcome {
    *metrics = CaseMetrics::default();
    // Guest supervisors provide a hard stop even if the worker vanishes. The
    // interactor separately bills only dialogue waits to the learner's budget.
    let (mut learner, mut judge, learner_input) = if interactor_image == toolchains::NSJAIL_PYTHON {
        use native::{Payload, Stage};
        let (stage, source) = match program {
            LearnerProgram::Python(source) => (Stage::Python, Payload::Source(source.as_bytes())),
            LearnerProgram::Cpp(program) => (Stage::Elf, Payload::Compiled(&program.0)),
            LearnerProgram::Java(program) => (Stage::Java, Payload::Compiled(&program.0)),
            LearnerProgram::Rust(program) => (Stage::Binary, Payload::Compiled(&program.0)),
            LearnerProgram::Go(program) => (Stage::Binary, Payload::Compiled(&program.0)),
            LearnerProgram::NodeJs(source) => (Stage::Node, Payload::Source(source.as_bytes())),
            LearnerProgram::PyPy3(source) => (Stage::PyPy, Payload::Source(source.as_bytes())),
        };
        let (cmd, group, input) = native::learner_command(stage, source, limits, true, None)
            .map_err(|e| (EXECUTION, e))?;
        let learner =
            Guest::launch(cmd, Sandbox::Native(group)).map_err(|e| (EXECUTION, e.into()))?;
        let (cmd, group) =
            native::judge_command(DRIVER, limits.time_ms + 12000).map_err(|e| (INTERACTOR, e))?;
        let judge =
            Guest::launch(cmd, Sandbox::Native(group)).map_err(|e| (INTERACTOR, e.into()))?;
        (learner, judge, input)
    } else {
        let hard_limits = ExecutionLimits {
            time_ms: limits.time_ms + 12_000,
            ..limits
        };
        fn reference(artifact: &Artifact) -> std::result::Result<&[u8], Fault> {
            artifact.reference().map_err(|e| (EXECUTION, e))
        }
        let (cmd, name, learner_input) = match program {
            LearnerProgram::Python(source) => {
                python_command(image, source, hard_limits, true, 0, None)
            }
            LearnerProgram::Cpp(binary) => cpp_command(image, binary, hard_limits, true, 0, None),
            LearnerProgram::Java(jar) => {
                java_command(image, reference(&jar.0)?, hard_limits, true, 0, None)
            }
            LearnerProgram::Rust(binary) => {
                elf_command(image, reference(&binary.0)?, hard_limits, true, 0, None)
            }
            LearnerProgram::Go(binary) => {
                elf_command(image, reference(&binary.0)?, hard_limits, true, 0, None)
            }
            LearnerProgram::NodeJs(source) => {
                nodejs_command(image, source, hard_limits, true, 0, None)
            }
            LearnerProgram::PyPy3(source) => {
                pypy_command(image, source, hard_limits, true, 0, None)
            }
        }
        .map_err(|e| (EXECUTION, e))?;
        validate_docker_image(interactor_image).map_err(|e| (INTERACTOR, e))?;
        let learner = Guest::docker(cmd, name).map_err(|e| (EXECUTION, e.into()))?;
        let (mut cmd, name) = docker_container(&[
            "--memory=128m",
            "--memory-swap=128m",
            RUN_FSIZE_LIMIT,
            "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=16m",
            "--entrypoint=/usr/local/bin/python3",
        ])
        .map_err(|e| (INTERACTOR, e))?;
        cmd.args(["--", interactor_image, "-I", "-B", "-u", "-c", DRIVER]);
        let judge = Guest::docker(cmd, name).map_err(|e| (INTERACTOR, e.into()))?;
        (learner, judge, learner_input)
    };
    let mut judge_input =
        serde_json::to_vec(&(interactor, &case.input, &case.expected, limits.time_ms))
            .map_err(|e| (INTERACTOR, e.into()))?;
    judge_input.push(b'\n');
    let (ready, barrier) = mpsc::channel();
    let (start_learner, learner_gate) = mpsc::channel();
    let (start_judge, judge_gate) = mpsc::channel();
    let from_learner = relay(
        learner.child.stdout.take().unwrap(),
        judge.child.stdin.take().unwrap(),
        judge_input,
        Arc::clone(&learner.overflow),
        ready.clone(),
        judge_gate,
    );
    let from_judge = relay(
        judge.child.stdout.take().unwrap(),
        learner.child.stdin.take().unwrap(),
        learner_input,
        Arc::clone(&judge.overflow),
        ready,
        learner_gate,
    );
    let mut ready_count = 0;
    let mut started = None;
    let mut deadline = Instant::now() + DOCKER_TIMEOUT;
    let mut finish_deadline = None;
    loop {
        let (learner_status, has_peak) = learner_exit(learner.status(EXECUTION, metrics)?);
        metrics.elapsed_ms = started.map(elapsed_ms);
        if has_peak && metrics.peak_memory_bytes.is_none() {
            metrics.peak_memory_bytes = take_peak(&mut learner.stderr_bytes);
        }
        let judge_status = judge.status(INTERACTOR, metrics)?;
        if learner.overflow.load(Ordering::Acquire) {
            return Ok(RunResult::OutputLimitExceeded);
        }
        if judge.overflow.load(Ordering::Acquire) {
            return Err((INTERACTOR, "interactor output limit exceeded".into()));
        }
        // A broken interactor closes the pipe. Its fault takes precedence over
        // the resulting EOF in the learner, regardless of which wait completes first.
        if judge_status == Some(46) {
            return Err((INTERACTOR, "interactor failed".into()));
        }
        if let Some(code) = learner_status.filter(|c| *c != 0) {
            return learner_failure(code);
        }
        match judge_status {
            Some(45) => return Ok(RunResult::TimeLimitExceeded),
            Some(47) => return Ok(RunResult::OutputLimitExceeded),
            Some(0 | 44) => {
                if learner_status == Some(0) {
                    // Both children have exited, so the pipes are closed.
                    from_learner
                        .join()
                        .map_err(|_| (EXECUTION, "relay failed".into()))?
                        .map_err(|e| (EXECUTION, e.into()))?;
                    from_judge
                        .join()
                        .map_err(|_| (INTERACTOR, "relay failed".into()))?
                        .map_err(|e| (INTERACTOR, e.into()))?;
                    if learner.overflow.load(Ordering::Acquire) {
                        return Ok(RunResult::OutputLimitExceeded);
                    }
                    if judge.overflow.load(Ordering::Acquire) {
                        return Err((INTERACTOR, "interactor output limit exceeded".into()));
                    }
                    return Ok(if judge_status == Some(0) {
                        RunResult::Accepted
                    } else {
                        RunResult::WrongAnswer
                    });
                }
                if Instant::now()
                    >= *finish_deadline.get_or_insert_with(|| Instant::now() + limits.duration())
                {
                    return Ok(if judge_status == Some(44) {
                        RunResult::WrongAnswer
                    } else {
                        RunResult::TimeLimitExceeded
                    });
                }
            }
            Some(_) => {
                return Err((
                    INTERACTOR,
                    "interactor failed or exceeded its time limit".into(),
                ))
            }
            None => {}
        }
        if ready_count < 2 {
            ready_count += barrier.try_iter().count();
            if ready_count == 2 {
                started = Some(Instant::now());
                let _ = start_learner.send(());
                let _ = start_judge.send(());
                deadline = Instant::now() + limits.duration() + Duration::from_secs(5);
            }
        }
        if Instant::now() >= deadline {
            return Err((
                INTERACTOR,
                "interactive session exceeded worker deadline".into(),
            ));
        }
        thread::sleep(Duration::from_millis(2));
    }
}
