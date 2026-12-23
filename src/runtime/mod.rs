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

/// Resolves on `SIGINT` (Ctrl-C) or Unix `SIGTERM` for graceful service shutdown.
pub async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        } else {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => { tracing::info!("received SIGINT, initiating graceful shutdown"); }
        _ = terminate => { tracing::info!("received SIGTERM, initiating graceful shutdown"); }
    }
}
