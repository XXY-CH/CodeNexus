use super::{
    compile_cpp_output, run_cpp, run_python, CaseOutput, ExecutionLimits, Result, RunResult,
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
}

/// Blocking worker entry point. The caller supplies its configured image for the
/// job's language and the authorized revision's limits. No submission is scored.
/// Infrastructure errors go to the caller's logs rather than the learner response.
pub fn execute_public_sample(
    image: &str,
    job: &PublicSampleJob,
    limits: ExecutionLimits,
) -> Result<SampleExecution> {
    let sample = job.sample();
    let output = match job.language() {
        Language::Python3 => run_python(image, job.source(), sample.input(), limits, OUTPUT_LIMIT)?,
        Language::Cpp => match compile_cpp_output(image, job.source())? {
            Ok(program) => run_cpp(image, &program, sample.input(), limits, OUTPUT_LIMIT)?,
            Err((result, stderr)) => CaseOutput {
                peak_memory_bytes: None,
                failure: Some(result),
                stdout: Vec::new(),
                stderr,
            },
        },
    };
    let result = output.verdict(sample.expected());
    let actual = String::from_utf8_lossy(&output.stdout);
    let first_different_line = if result == RunResult::WrongAnswer {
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
    })
}
