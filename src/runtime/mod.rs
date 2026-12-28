//! Persistent Python practice and classroom judging for a trusted application and worker.
pub mod poll;
pub mod runner;
pub mod store;
mod subtasks;
pub mod testdata_zip;
pub use subtasks::Subtask;

use serde::{Deserialize, Serialize};

pub type RuntimeError = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, RuntimeError>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IoMode {
    #[default]
    Stdio,
    File,
}

impl IoMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stdio => "stdio",
            Self::File => "file",
        }
    }

    pub fn from_db(value: &str) -> Self {
        match value {
            "file" => Self::File,
            _ => Self::Stdio,
        }
    }
}

pub fn validate_io_config(io_mode: IoMode, io_filename: Option<&str>) -> Result<Option<String>> {
    match io_mode {
        IoMode::Stdio => {
            if io_filename.is_some_and(|s| !s.trim().is_empty()) {
                return Err("io_filename is only allowed when io_mode is 'file'".into());
            }
            Ok(None)
        }
        IoMode::File => {
            let name = io_filename
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("io_filename is required when io_mode is 'file'")?;
            if name.len() > 48
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                return Err(
                    "io_filename must be 1..48 ASCII alphanumeric, underscore, or hyphen characters"
                        .into(),
                );
            }
            Ok(Some(name.to_owned()))
        }
    }
}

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
