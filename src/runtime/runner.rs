use std::time::Duration;

use super::{Result, RunResult, TestCase};
use crate::ide::Language;

mod artifact;
use artifact::Artifact;
mod compile;
use compile::*;
pub use compile::{compile_cpp, compile_cpp_with_diagnostic, compile_for_language_with_diagnostic};
mod docker;
use docker::*;
pub use docker::{
    evaluate, evaluate_cpp_case, evaluate_cpp_case_with_limits, evaluate_with_limits,
    validate_cpp_image, validate_docker_image,
};
pub mod native;
mod pool;
use pool::*;
pub use pool::{
    container_pool_stats, reap_stale_containers, spawn_container_reaper, ContainerPoolStats,
};
mod supervisor;
use supervisor::*;
mod toolchains;
pub use toolchains::Toolchains;
mod checker;
pub use checker::{
    extract_answer_for_case, judge_answer_only_case, judge_case, judge_case_measured,
    judge_case_measured_io, run_program_capture, run_program_capture_io, CapturedRun,
    LearnerProgram,
};
mod diagnostics;
pub use diagnostics::{compilation_diagnostic, CompilationDiagnostic};
mod interactive;
pub use interactive::{judge_interactive_case, judge_interactive_case_measured};
mod sample;
pub(crate) use sample::{execute_judged_sample, SampleJudge};
pub use sample::{execute_public_sample, SampleExecution, TextPreview};

/// Persisted with the judge package. New calibrations must use a new version
/// so that rejudging a published revision remains reproducible.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimePolicy {
    #[default]
    Uniform,
    LanguageV1,
}

impl TimePolicy {
    fn is_uniform(&self) -> bool {
        *self == Self::Uniform
    }
}

/// Limits on one execution of learner code. Compiler resources are independent.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct ExecutionLimits {
    #[serde(skip_serializing_if = "TimePolicy::is_uniform")]
    time_policy: TimePolicy,
    time_ms: u32,
    memory_mib: u32,
}

impl ExecutionLimits {
    pub fn new(time_ms: u32, memory_mib: u32) -> Result<Self> {
        if !(50..=10000).contains(&time_ms) || !(16..=512).contains(&memory_mib) {
            return Err("execution limits require 50..10000 ms and 16..512 MiB".into());
        }
        Ok(Self {
            time_policy: TimePolicy::Uniform,
            time_ms,
            memory_mib,
        })
    }

    pub fn with_time_policy(self, time_policy: TimePolicy) -> Self {
        Self {
            time_policy,
            ..self
        }
    }

    pub(crate) fn time_policy_name(self) -> &'static str {
        match self.time_policy {
            TimePolicy::Uniform => "uniform",
            TimePolicy::LanguageV1 => "language_v1",
        }
    }

    /// Resolve once, before computing the CPU, wall and dialogue budgets. Keep
    /// the 10s upper bound required by the sample gateway and worker leases.
    pub fn for_language(self, language: Language) -> Self {
        if self.time_policy == TimePolicy::Uniform {
            return self;
        }
        // Half-unit multipliers and startup allowances measured by
        // scripts/calibrate_languages.py. See docs/native-judge.md.
        let (halves, startup_ms) = match language {
            Language::C11 | Language::Cpp | Language::Cpp20 | Language::Rust | Language::Go => {
                (2, 0)
            }
            Language::Java => (6, 15),
            Language::NodeJs => (3, 40),
            Language::PyPy3 => (8, 10),
            Language::Python3 => (14, 5),
        };
        Self {
            time_ms: ((self.time_ms * halves).div_ceil(2) + startup_ms).min(10_000),
            time_policy: TimePolicy::Uniform,
            ..self
        }
    }

    pub(crate) fn language_times(self) -> Option<std::collections::BTreeMap<&'static str, u32>> {
        if self.time_policy == TimePolicy::Uniform {
            return None;
        }
        let languages = [
            Language::Cpp,
            Language::Cpp20,
            Language::C11,
            Language::Rust,
            Language::Go,
            Language::Java,
            Language::NodeJs,
            Language::PyPy3,
            Language::Python3,
        ];
        Some(
            languages
                .into_iter()
                .map(|lang| (lang.as_str(), self.for_language(lang).time_ms))
                .collect(),
        )
    }

    pub fn time_ms(self) -> u32 {
        self.time_ms
    }
    pub fn memory_mib(self) -> u32 {
        self.memory_mib
    }
    fn duration(self) -> Duration {
        Duration::from_millis(u64::from(self.time_ms))
    }
}

impl Default for ExecutionLimits {
    fn default() -> Self {
        Self {
            time_policy: TimePolicy::Uniform,
            time_ms: 2000,
            memory_mib: 128,
        }
    }
}

const OUTPUT_LIMIT: usize = 64 * 1024;
const BATCH_STDOUT_LIMIT: usize = super::store::MAX_CASE_BYTES;
const CPP_ARTIFACT_LIMIT: usize = 8 * 1024 * 1024;
const COMPILED_ARTIFACT_LIMIT: usize = 20 * 1024 * 1024;
const DOCKER_TIMEOUT: Duration = Duration::from_secs(15);
const DOCKER_RM_TIMEOUT: Duration = Duration::from_secs(10);
pub const JUDGE_LEASE_SECONDS: i32 = 60;
// Reserve two Docker removal attempts, their backoff and the final lease write.
const COMPILE_WINDOW: Duration =
    Duration::from_secs(JUDGE_LEASE_SECONDS as u64 - 2 * DOCKER_RM_TIMEOUT.as_secs() - 5);

#[derive(Clone, Copy)]
struct CompileBudget {
    compiler: Duration,
    container: Duration,
}

impl CompileBudget {
    fn new(seconds: u64, overhead: Duration) -> Self {
        let compiler = Duration::from_secs(seconds.clamp(1, COMPILE_WINDOW.as_secs() - 5));
        let container = (compiler + overhead).min(COMPILE_WINDOW);
        Self {
            compiler,
            container,
        }
    }

    fn configured() -> Self {
        let seconds = std::env::var("CODENEXUS_COMPILE_TIMEOUT_SECS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(15);
        Self::new(seconds, docker_overhead_timeout())
    }
}

const CONTAINER_LABEL_MANAGED: &str = "codenexus.managed=judge";
const CONTAINER_NAME_PREFIX: &str = "codenexus-judge-";
const RUN_FSIZE_LIMIT: &str = "--ulimit=fsize=33554432:33554432";
const COMPILE_FSIZE_LIMIT: &str = "--ulimit=fsize=33554432:33554432";

#[derive(Default)]
pub struct CaseMetrics {
    /// Worker elapsed time including container startup.
    pub elapsed_ms: Option<u32>,
    /// Supervisor wall time from fork to observed exit or timeout, including waits.
    pub learner_wall_ms: Option<u32>,
    /// Whole sandbox cgroup including supervisor, when measured.
    pub cpu_time_us: Option<u64>,
    /// CPU delta used for the verdict, excluding native jail setup.
    pub judged_cpu_time_us: Option<u64>,
    pub peak_memory_bytes: Option<u64>,
}

struct CaseOutput {
    cpu_time_us: Option<u64>,
    judged_cpu_time_us: Option<u64>,
    learner_wall_ms: Option<u32>,
    failure: Option<RunResult>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    peak_memory_bytes: Option<u64>,
}

impl CaseOutput {
    fn verdict(&self, expected: &str) -> RunResult {
        self.failure.unwrap_or_else(|| {
            if output_matches(&self.stdout, expected) {
                RunResult::Accepted
            } else {
                RunResult::WrongAnswer
            }
        })
    }
}

#[derive(Clone)]
pub struct CppProgram(Artifact);
#[derive(Clone)]
pub struct JavaProgram(Artifact);
#[derive(Clone)]
pub struct RustProgram(Artifact);
#[derive(Clone)]
pub struct GoProgram(Artifact);

#[derive(Clone)]
pub enum CompiledProgram {
    Cpp(CppProgram),
    Java(JavaProgram),
    Rust(RustProgram),
    Go(GoProgram),
}

impl CompiledProgram {
    pub fn as_learner(&self) -> LearnerProgram<'_> {
        match self {
            Self::Cpp(p) => LearnerProgram::Cpp(p),
            Self::Java(p) => LearnerProgram::Java(p),
            Self::Rust(p) => LearnerProgram::Rust(p),
            Self::Go(p) => LearnerProgram::Go(p),
        }
    }
}

fn output_matches(actual: &[u8], expected: &str) -> bool {
    fn normalize(s: &str) -> Vec<&str> {
        let mut lines: Vec<&str> = s
            .lines()
            .map(|line| line.trim_end_matches([' ', '\t']))
            .collect();
        while lines.last().is_some_and(|line| line.is_empty()) {
            lines.pop();
        }
        lines
    }
    let Ok(actual) = std::str::from_utf8(actual) else {
        return false;
    };
    normalize(actual) == normalize(expected)
}

#[cfg(test)]
mod tests;
