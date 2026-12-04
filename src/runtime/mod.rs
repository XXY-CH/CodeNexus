//! Persistent Python practice and classroom judging for a trusted application and worker.
pub mod poll;
pub mod runner;
pub mod store;
mod subtasks;
pub use subtasks::Subtask;

use serde::{Deserialize, Serialize};

pub type RuntimeError = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, RuntimeError>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestCase {
    pub input: String,
    pub expected: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunResult {
    Accepted,
    WrongAnswer,
    TimeLimitExceeded,
    MemoryLimitExceeded,
    RuntimeError,
    CompilationError,
    OutputLimitExceeded,
    SystemError,
}
