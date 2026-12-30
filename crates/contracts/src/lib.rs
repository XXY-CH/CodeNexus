//! Wire types and single-writer table ownership contracts shared across services.
pub mod ownership;
use serde::{Deserialize, Serialize};

pub const MAX_SOURCE_BYTES: usize = 64 * 1024;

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

/// A committed judge attempt. Student data and source code stay in the core.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmissionJudgedV1 {
    pub submission_id: String,
    pub attempt: i64,
    pub revision: String,
    pub verdict: RunResult,
    pub score_basis_points: Option<u16>,
}

impl SubmissionJudgedV1 {
    pub const EVENT_TYPE: &'static str = "submission.judged.v1";
}

/// The completed attempt cleared by a rejudge, including pre-outbox judgments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmissionJudgmentRevokedV1 {
    pub submission_id: String,
    pub attempt: i64,
}

impl SubmissionJudgmentRevokedV1 {
    pub const EVENT_TYPE: &'static str = "submission.judgment_revoked.v1";
}

/// Canonical Redis Streams keys for cross-domain asynchronous event transport.
pub mod streams {
    pub const JUDGE: &str = "codenexus:events:judge";
    pub const NOTIFICATIONS: &str = "codenexus:events:notifications";
    pub const CORE: &str = "codenexus:events:core";
    pub const TEACHING: &str = "codenexus:events:teaching";
    pub const COMMUNITY: &str = "codenexus:events:community";

    pub const ALL: &[&str] = &[JUDGE, NOTIFICATIONS, CORE, TEACHING, COMMUNITY];
}

/// Canonical Redis Streams consumer group names per logical database domain.
pub mod consumer_groups {
    pub const CORE: &str = "cg-core";
    pub const COMMUNITY: &str = "cg-community";
    pub const LEARNING: &str = "cg-learning";
    pub const TEACHING: &str = "cg-teaching";
}

/// Gateway-verified authenticated principal header propagated to internal
/// domain services alongside the constant-time-verified internal service token.
pub const PRINCIPAL_HEADER: &str = "x-codenexus-principal";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustedPrincipalHeader {
    pub id: String,
    pub role: String,
}

impl TrustedPrincipalHeader {
    pub fn encode(&self) -> Option<String> {
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
        let json = serde_json::to_vec(self).ok()?;
        Some(URL_SAFE_NO_PAD.encode(json))
    }

    pub fn decode(raw: &str) -> Option<Self> {
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
        if raw.is_empty() || raw.len() > 2048 {
            return None;
        }
        let bytes = URL_SAFE_NO_PAD.decode(raw).ok()?;
        let parsed: Self = serde_json::from_slice(&bytes).ok()?;
        if parsed.id.is_empty()
            || parsed.id.len() > 256
            || parsed.id.contains('\0')
            || !matches!(parsed.role.as_str(), "student" | "teacher")
        {
            return None;
        }
        Some(parsed)
    }
}

/// Sanitized row-level CDC event emitted by a domain's transactional outbox.
/// Sensitive columns (password hashes, session tokens, hidden test cases, source code)
/// are stripped by the emitting trigger before entering any outbox or stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RowChangedV1 {
    pub source_domain: String,
    pub table: String,
    pub op: String,
    #[serde(default)]
    pub row: Option<serde_json::Value>,
    #[serde(default)]
    pub old: Option<serde_json::Value>,
}

impl RowChangedV1 {
    pub const EVENT_TYPE: &'static str = "domain.row_changed.v1";
}

/// Cross-domain notification handoff delivered into `codenexus_community`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationRequestedV1 {
    pub id: i64,
    pub recipient_id: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub link_hash: String,
    pub created_at: i64,
}

impl NotificationRequestedV1 {
    pub const EVENT_TYPE: &'static str = "notification.requested.v1";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trusted_principal_header_round_trips_and_validates() {
        let header = TrustedPrincipalHeader {
            id: "alice".to_owned(),
            role: "student".to_owned(),
        };
        let encoded = header.encode().expect("encode");
        assert_eq!(TrustedPrincipalHeader::decode(&encoded), Some(header));
        assert_eq!(TrustedPrincipalHeader::decode(""), None);
        assert_eq!(TrustedPrincipalHeader::decode("not-base64!!!"), None);
        let bad_role = TrustedPrincipalHeader {
            id: "alice".to_owned(),
            role: "superuser".to_owned(),
        }
        .encode()
        .unwrap();
        assert_eq!(TrustedPrincipalHeader::decode(&bad_role), None);
    }
}
