use std::time::Instant;

use super::{
    checker::check_output, compile_for_language_output, judge_interactive_case_measured,
    output_matches, run_cpp, run_elf, run_java, run_nodejs, run_pypy, run_python, CaseMetrics,
    CaseOutput, CompiledProgram, ExecutionLimits, LearnerProgram, Result, RunResult, TestCase,
    OUTPUT_LIMIT,
};
use crate::ide::{Language, PublicSampleJob, MAX_PREVIEW_BYTES};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
pub struct TextPreview {
    pub text: String,
    pub truncated: bool,
}

impl TextPreview {
    pub(super) fn new(text: &str) -> Self {
        let mut end = text.len().min(MAX_PREVIEW_BYTES);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        Self {
            text: text[..end].to_owned(),
            truncated: end < text.len(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SampleExecution {
    pub job_id: String,
    pub sample_id: String,
    pub result: RunResult,
    pub input: TextPreview,
    pub expected: TextPreview,
    pub actual: Option<TextPreview>,
    /// A one-based line number computed before display truncation.
    pub first_different_line: Option<usize>,
    pub diagnostic: Option<TextPreview>,
    #[serde(default)]
    pub judge_mode: SampleJudgeMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub learner_wall_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_time_us: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judged_cpu_time_us: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_memory_bytes: Option<u64>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SampleJudgeMode {
    #[default]
    Text,
    Checker,
    Interactive,
    Custom,
    AnswerOnly,
}

pub(crate) enum SampleJudge<'a> {
    Text,
    Custom,
    AnswerOnly {
        checker: Option<(&'a str, &'a str)>,
    },
    Checker {
        python_image: &'a str,
        source: &'a str,
    },
    Interactive {
        python_image: &'a str,
        source: &'a str,
    },
}

/// Blocking worker entry point. The caller supplies its configured image for the
/// job's language and the authorized revision's limits. No submission is scored.
/// Infrastructure errors go to the caller's logs rather than the learner response.
pub fn execute_public_sample(
    image: &str,
    job: &PublicSampleJob,
    limits: ExecutionLimits,
) -> Result<SampleExecution> {
    execute_judged_sample(image, job, limits, SampleJudge::Text, None)
}

pub(crate) fn execute_judged_sample(
    image: &str,
    job: &PublicSampleJob,
    limits: ExecutionLimits,
    judge: SampleJudge<'_>,
    io_filename: Option<&str>,
) -> Result<SampleExecution> {
    let limits = limits.for_language(job.language());
    let sample = job.sample();
    let case = TestCase {
        input: sample.input().to_owned(),
        expected: sample.expected().to_owned(),
    };
    if let SampleJudge::AnswerOnly { checker } = judge {
        let actual_text = job.source();
        let result = match checker {
            None => {
                if output_matches(actual_text.as_bytes(), sample.expected()) {
                    RunResult::Accepted
                } else {
                    RunResult::WrongAnswer
                }
            }
            Some((python_image, checker_source)) => {
                check_output(python_image, checker_source, &case, actual_text.as_bytes())?
            }
        };
        let first_different_line = if checker.is_none() && result == RunResult::WrongAnswer {
            crate::feedback::compare_sample_output(job, actual_text).first_different_line
        } else {
            None
        };
        return Ok(SampleExecution {
            job_id: job.id().to_owned(),
            sample_id: sample.id().to_owned(),
            result,
            input: TextPreview::new(sample.input()),
            expected: TextPreview::new(sample.expected()),
            actual: Some(TextPreview::new(actual_text)),
            first_different_line,
            diagnostic: None,
            judge_mode: SampleJudgeMode::AnswerOnly,
            elapsed_ms: Some(0),
            learner_wall_ms: None,
            cpu_time_us: None,
            judged_cpu_time_us: None,
            peak_memory_bytes: None,
        });
    }
    if let SampleJudge::Interactive {
        python_image,
        source,
    } = judge
    {
        let compiled = match job.language() {
            Language::Python3 | Language::NodeJs | Language::PyPy3 => None,
            lang => match compile_for_language_output(image, lang, job.source())? {
                Ok(program) => Some(program),
                Err((result, stderr)) => {
                    return Ok(interactive_feedback(
                        job,
                        result,
                        (!stderr.is_empty())
                            .then(|| TextPreview::new(&String::from_utf8_lossy(&stderr))),
                        CaseMetrics::default(),
                    ))
                }
            },
        };
        let program = match (&compiled, job.language()) {
            (Some(c), _) => c.as_learner(),
            (None, Language::NodeJs) => LearnerProgram::NodeJs(job.source()),
            (None, Language::PyPy3) => LearnerProgram::PyPy3(job.source()),
            (None, _) => LearnerProgram::Python(job.source()),
        };
        let mut metrics = CaseMetrics::default();
        let result = judge_interactive_case_measured(
            image,
            program,
            &case,
            limits,
            python_image,
            source,
            &mut metrics,
        )
        .map_err(|(_, error)| error)?;
        return Ok(interactive_feedback(job, result, None, metrics));
    }
    let (output, elapsed_ms) = match job.language() {
        Language::Python3 => {
            let start = Instant::now();
            let output = run_python(
                image,
                job.source(),
                sample.input(),
                limits,
                OUTPUT_LIMIT,
                io_filename,
            )?;
            let elapsed_ms = u32::try_from(start.elapsed().as_millis()).unwrap_or(u32::MAX);
            (output, Some(elapsed_ms))
        }
        Language::NodeJs => {
            let start = Instant::now();
            let output = run_nodejs(
                image,
                job.source(),
                sample.input(),
                limits,
                OUTPUT_LIMIT,
                io_filename,
            )?;
            let elapsed_ms = u32::try_from(start.elapsed().as_millis()).unwrap_or(u32::MAX);
            (output, Some(elapsed_ms))
        }
        Language::PyPy3 => {
            let start = Instant::now();
            let output = run_pypy(
                image,
                job.source(),
                sample.input(),
                limits,
                OUTPUT_LIMIT,
                io_filename,
            )?;
            let elapsed_ms = u32::try_from(start.elapsed().as_millis()).unwrap_or(u32::MAX);
            (output, Some(elapsed_ms))
        }
        lang => match compile_for_language_output(image, lang, job.source())? {
            Ok(program) => {
                let start = Instant::now();
                let output = match &program {
                    CompiledProgram::Cpp(p) => {
                        run_cpp(image, p, sample.input(), limits, OUTPUT_LIMIT, io_filename)?
                    }
                    CompiledProgram::Java(p) => run_java(
                        image,
                        &p.0,
                        sample.input(),
                        limits,
                        OUTPUT_LIMIT,
                        io_filename,
                    )?,
                    CompiledProgram::Rust(p) => run_elf(
                        image,
                        &p.0,
                        sample.input(),
                        limits,
                        OUTPUT_LIMIT,
                        io_filename,
                    )?,
                    CompiledProgram::Go(p) => run_elf(
                        image,
                        &p.0,
                        sample.input(),
                        limits,
                        OUTPUT_LIMIT,
                        io_filename,
                    )?,
                };
                let elapsed_ms = u32::try_from(start.elapsed().as_millis()).unwrap_or(u32::MAX);
                (output, Some(elapsed_ms))
            }
            Err((result, stderr)) => (
                CaseOutput {
                    learner_wall_ms: None,
                    cpu_time_us: None,
                    judged_cpu_time_us: None,
                    peak_memory_bytes: None,
                    failure: Some(result),
                    stdout: Vec::new(),
                    stderr,
                },
                None,
            ),
        },
    };
    let (result, judge_mode) = match judge {
        SampleJudge::Custom => (
            output.failure.unwrap_or(RunResult::Accepted),
            SampleJudgeMode::Custom,
        ),
        SampleJudge::Checker {
            python_image,
            source,
        } => (
            match output.failure {
                Some(failure) => failure,
                None => check_output(python_image, source, &case, &output.stdout)?,
            },
            SampleJudgeMode::Checker,
        ),
        _ => (output.verdict(sample.expected()), SampleJudgeMode::Text),
    };
    let actual = String::from_utf8_lossy(&output.stdout);
    let first_different_line =
        if matches!(judge_mode, SampleJudgeMode::Text) && result == RunResult::WrongAnswer {
            // An invalid byte and a literal replacement character are distinct even
            // when they have the same browser preview.
            let bad_utf8 = std::str::from_utf8(&output.stdout).err().map(|error| {
                1 + output.stdout[..error.valid_up_to()]
                    .iter()
                    .filter(|b| **b == b'\n')
                    .count()
            });
            crate::feedback::compare_sample_output(job, &actual)
                .first_different_line
                .into_iter()
                .chain(bad_utf8)
                .min()
        } else {
            None
        };
    Ok(SampleExecution {
        job_id: job.id().to_owned(),
        sample_id: sample.id().to_owned(),
        result,
        input: TextPreview::new(sample.input()),
        expected: TextPreview::new(sample.expected()),
        actual: (output.failure.is_none() || !output.stdout.is_empty())
            .then(|| TextPreview::new(&actual)),
        first_different_line,
        diagnostic: (!output.stderr.is_empty()
            && matches!(
                result,
                RunResult::CompilationError | RunResult::RuntimeError
            ))
        .then(|| TextPreview::new(&String::from_utf8_lossy(&output.stderr))),
        judge_mode,
        elapsed_ms,
        learner_wall_ms: output.learner_wall_ms,
        cpu_time_us: output.cpu_time_us,
        judged_cpu_time_us: output.judged_cpu_time_us,
        peak_memory_bytes: output.peak_memory_bytes,
    })
}

fn interactive_feedback(
    job: &PublicSampleJob,
    result: RunResult,
    diagnostic: Option<TextPreview>,
    metrics: CaseMetrics,
) -> SampleExecution {
    SampleExecution {
        job_id: job.id().to_owned(),
        sample_id: job.sample().id().to_owned(),
        result,
        input: TextPreview::new(job.sample().input()),
        expected: TextPreview::new(job.sample().expected()),
        actual: None,
        first_different_line: None,
        diagnostic,
        judge_mode: SampleJudgeMode::Interactive,
        elapsed_ms: metrics.elapsed_ms,
        learner_wall_ms: metrics.learner_wall_ms,
        cpu_time_us: metrics.cpu_time_us,
        judged_cpu_time_us: metrics.judged_cpu_time_us,
        peak_memory_bytes: metrics.peak_memory_bytes,
    }
}
