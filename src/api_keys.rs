//! Scoped AI / Automation API Keys (Personal Access Tokens) and route scope policy.
//!
//! API keys carry an explicit `cn_ak_` prefix followed by 43 URL-safe base64 characters
//! (256 bits of OS entropy). They never elevate beyond the owning account's `Role` or
//! database operator grants, and they cannot create or revoke other API keys.

use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::identity::Role;

pub const API_KEY_PREFIX: &str = "cn_ak_";
pub const SESSION_TOKEN_LEN: usize = 43;
pub const API_KEY_TOTAL_LEN: usize = API_KEY_PREFIX.len() + SESSION_TOKEN_LEN;

const B64URL_CHAR: [bool; 256] = {
    let mut table = [false; 256];
    let mut b = b'A';
    while b <= b'Z' {
        table[b as usize] = true;
        b += 1;
    }
    let mut b = b'a';
    while b <= b'z' {
        table[b as usize] = true;
        b += 1;
    }
    let mut b = b'0';
    while b <= b'9' {
        table[b as usize] = true;
        b += 1;
    }
    table[b'-' as usize] = true;
    table[b'_' as usize] = true;
    table
};

const B64URL_LAST_CHAR: [bool; 256] = {
    let mut table = [false; 256];
    let valid = b"AEIMQUYcgkosw048";
    let mut i = 0;
    while i < valid.len() {
        table[valid[i] as usize] = true;
        i += 1;
    }
    table
};

#[inline]
pub fn is_valid_session_token(token: &str) -> bool {
    let bytes = token.as_bytes();
    if bytes.len() != SESSION_TOKEN_LEN || !B64URL_LAST_CHAR[bytes[42] as usize] {
        return false;
    }
    bytes[..42].iter().all(|&b| B64URL_CHAR[b as usize])
}

#[inline]
pub fn is_valid_api_key(token: &str) -> bool {
    token
        .strip_prefix(API_KEY_PREFIX)
        .is_some_and(is_valid_session_token)
}

#[inline]
pub fn is_valid_bearer_token(token: &str) -> bool {
    is_valid_session_token(token) || is_valid_api_key(token)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
pub enum ApiScope {
    #[serde(rename = "read")]
    Read,
    #[serde(rename = "practice:write")]
    PracticeWrite,
    #[serde(rename = "problems:draft")]
    ProblemsDraft,
    #[serde(rename = "problems:publish")]
    ProblemsPublish,
    #[serde(rename = "contests:manage")]
    ContestsManage,
    #[serde(rename = "teaching:manage")]
    TeachingManage,
    #[serde(rename = "ai:invoke")]
    AiInvoke,
    #[serde(rename = "ops:manage")]
    OpsManage,
}

impl ApiScope {
    pub const ALL: &'static [ApiScope] = &[
        Self::Read,
        Self::PracticeWrite,
        Self::ProblemsDraft,
        Self::ProblemsPublish,
        Self::ContestsManage,
        Self::TeachingManage,
        Self::AiInvoke,
        Self::OpsManage,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::PracticeWrite => "practice:write",
            Self::ProblemsDraft => "problems:draft",
            Self::ProblemsPublish => "problems:publish",
            Self::ContestsManage => "contests:manage",
            Self::TeachingManage => "teaching:manage",
            Self::AiInvoke => "ai:invoke",
            Self::OpsManage => "ops:manage",
        }
    }

    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::Read => "只读查询（题库、榜单、班级、比赛、提交记录）",
            Self::PracticeWrite => "练习与个人操作（提交代码、试跑、收藏、题单、昵称）",
            Self::ProblemsDraft => "题目草稿与查重（创建/编辑草稿、测试点、参考解、相似度）",
            Self::ProblemsPublish => "题目发布与上下架（发布版本、切换公开/私有状态）",
            Self::ContestsManage => "竞赛管理（创建比赛、解榜触发 Elo 结算）",
            Self::TeachingManage => "教学与学籍管理（发布作业、Homework、分班与升学）",
            Self::AiInvoke => "调用内置 AI（课堂教学分析、AI 出题、学生引导提示）",
            Self::OpsManage => "高危运维重判与勘误（仍须账号已获站级/校级运维授权）",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "read" => Some(Self::Read),
            "practice:write" => Some(Self::PracticeWrite),
            "problems:draft" => Some(Self::ProblemsDraft),
            "problems:publish" => Some(Self::ProblemsPublish),
            "contests:manage" => Some(Self::ContestsManage),
            "teaching:manage" => Some(Self::TeachingManage),
            "ai:invoke" => Some(Self::AiInvoke),
            "ops:manage" => Some(Self::OpsManage),
            _ => None,
        }
    }

    pub const fn allowed_for(self, role: Role) -> bool {
        match role {
            Role::Teacher => true,
            Role::Student => matches!(self, Self::Read | Self::PracticeWrite | Self::AiInvoke),
        }
    }
}

impl fmt::Display for ApiScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ScopeDescriptor {
    pub scope: ApiScope,
    pub label: &'static str,
}

pub fn available_scopes_for_role(role: Role) -> Vec<ScopeDescriptor> {
    ApiScope::ALL
        .iter()
        .copied()
        .filter(|s| s.allowed_for(role))
        .map(|scope| ScopeDescriptor {
            scope,
            label: scope.label_zh(),
        })
        .collect()
}

pub fn normalize_scopes(role: Role, requested: &[ApiScope]) -> Result<BTreeSet<ApiScope>, String> {
    if requested.is_empty() {
        return Err("at least one scope is required".into());
    }
    let mut set = BTreeSet::new();
    for &scope in requested {
        if !scope.allowed_for(role) {
            return Err(format!(
                "scope '{}' is not permitted for this role",
                scope.as_str()
            ));
        }
        set.insert(scope);
    }
    Ok(set)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApiRoutePolicy {
    /// Route does not require an authenticated scope (e.g., `/healthz`, static assets, login).
    Public,
    /// Route strictly requires an interactive login session (API keys are rejected to prevent escalation).
    SessionOnly,
    /// Route requires the specified scope when authenticated via an API key.
    Require(ApiScope),
}

/// Deterministic mapping from HTTP `(method, path)` to the required `ApiScope`.
///
/// Any unknown `/v2/*` write method defaults conservatively to `SessionOnly` so newly
/// added endpoints can never accidentally bypass scope checks.
pub fn required_scope_for_route(method: &str, path: &str) -> ApiRoutePolicy {
    if !path.starts_with("/v2/") {
        return ApiRoutePolicy::Public;
    }

    // Credential / browser session routes are never operated with an API key.
    if matches!(
        path,
        "/v2/sessions"
            | "/v2/students"
            | "/v2/browser/session"
            | "/v2/browser/students"
            | "/v2/me/password"
    ) {
        return ApiRoutePolicy::SessionOnly;
    }
    if path == "/v2/browser/bootstrap" {
        return ApiRoutePolicy::Require(ApiScope::Read);
    }

    // API key management: reading keys/audit uses `read`; creating/revoking requires an interactive session.
    if path == "/v2/me/api-keys" || path.starts_with("/v2/me/api-keys/") {
        return if method == "GET" {
            ApiRoutePolicy::Require(ApiScope::Read)
        } else {
            ApiRoutePolicy::SessionOnly
        };
    }

    // Built-in AI routes
    if path == "/v2/ai/status" && method == "GET" {
        return ApiRoutePolicy::Require(ApiScope::Read);
    }
    if matches!(path, "/v2/ai/hint" | "/v2/teacher/ai/problem-draft") && method == "POST" {
        return ApiRoutePolicy::Require(ApiScope::AiInvoke);
    }
    // High-privilege ops routes: account mutation (role/disable/password reset) is SessionOnly
    // so a leaked ops API key cannot hijack or escalate user accounts.
    if path.starts_with("/v2/ops/accounts/") {
        return if method == "GET" {
            ApiRoutePolicy::Require(ApiScope::OpsManage)
        } else {
            ApiRoutePolicy::SessionOnly
        };
    }
    if path.starts_with("/v2/ops/") {
        return ApiRoutePolicy::Require(ApiScope::OpsManage);
    }

    // Teacher problem authoring, media upload, similarity & pairwise plagiarism
    if path == "/v2/teacher/media" && method == "POST" {
        return ApiRoutePolicy::Require(ApiScope::ProblemsDraft);
    }
    if path.starts_with("/v2/media/") && method == "GET" {
        return ApiRoutePolicy::Require(ApiScope::Read);
    }
    if path == "/v2/events/stream" && method == "GET" {
        return ApiRoutePolicy::Require(ApiScope::Read);
    }
    if path == "/v2/tracks" || path.starts_with("/v2/tracks/") {
        return if method == "GET" {
            ApiRoutePolicy::Require(ApiScope::Read)
        } else {
            ApiRoutePolicy::Require(ApiScope::TeachingManage)
        };
    }
    if path == "/v2/teacher/plagiarism/scan" && method == "POST" {
        return ApiRoutePolicy::Require(ApiScope::TeachingManage);
    }
    if path.starts_with("/v2/teacher/problems") {
        if method == "GET" {
            return ApiRoutePolicy::Require(ApiScope::Read);
        }
        if path == "/v2/teacher/problems/similarity"
            || path == "/v2/teacher/problems/allocate-id"
            || path.ends_with("/draft")
            || path.ends_with("/draft/judge")
            || path.ends_with("/testdata.zip")
            || path.ends_with("/reference-solutions")
            || path.ends_with("/variants")
        {
            return ApiRoutePolicy::Require(ApiScope::ProblemsDraft);
        }
        if path.ends_with("/publish") || path.ends_with("/publication") {
            return ApiRoutePolicy::Require(ApiScope::ProblemsPublish);
        }
        return ApiRoutePolicy::SessionOnly;
    }

    // School rosters
    if path.starts_with("/v2/schools/") {
        return if method == "GET" {
            ApiRoutePolicy::Require(ApiScope::Read)
        } else {
            ApiRoutePolicy::Require(ApiScope::TeachingManage)
        };
    }

    // Contests
    if path == "/v2/contests" || path.starts_with("/v2/contests/") {
        if method == "GET" {
            return ApiRoutePolicy::Require(ApiScope::Read);
        }
        if path == "/v2/contests"
            || path.ends_with("/confirm")
            || path.ends_with("/unfreeze")
            || path.ends_with("/rejudge")
            || path.ends_with("/review-kit")
            || path.ends_with("/reply")
            || (path.contains("/appeals/") && path.ends_with("/resolve"))
        {
            return ApiRoutePolicy::Require(ApiScope::ContestsManage);
        }
        if path.ends_with("/register")
            || path.ends_with("/submissions")
            || path.ends_with("/clarifications")
            || path.ends_with("/virtual/start")
            || path.ends_with("/teams")
            || path.ends_with("/teams/join")
            || path.ends_with("/teams/leave")
            || path.ends_with("/hacks")
            || path.ends_with("/appeals")
        {
            return ApiRoutePolicy::Require(ApiScope::PracticeWrite);
        }
        return ApiRoutePolicy::SessionOnly;
    }

    // Problem discussions & editorials
    if path.starts_with("/v2/problems/") && path.contains("/discussions") {
        return if method == "GET" {
            ApiRoutePolicy::Require(ApiScope::Read)
        } else {
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        };
    }

    // Classroom assignments, homework & Phase A teaching workflow (A1-A5)
    if let Some(class_path) = path.strip_prefix("/v2/classes/") {
        let mut segments = class_path.split('/');
        let route = (
            segments.next(),
            segments.next(),
            segments.next(),
            segments.next(),
            segments.next(),
        );
        return match (method, route) {
            ("GET", _) => ApiRoutePolicy::Require(ApiScope::Read),
            ("POST", (Some(_), Some("assignments"), Some(_), Some("analysis"), None)) => {
                ApiRoutePolicy::Require(ApiScope::AiInvoke)
            }
            (
                "POST",
                (Some(_), Some("assignments"), Some(_), Some("submissions" | "appeals"), None),
            ) => ApiRoutePolicy::Require(ApiScope::PracticeWrite),
            _ => ApiRoutePolicy::Require(ApiScope::TeachingManage),
        };
    }

    // Phase C moderation & scoped announcements (C2, C5)
    if path.starts_with("/v2/moderation/") {
        return ApiRoutePolicy::Require(ApiScope::TeachingManage);
    }
    if path == "/v2/scoped-announcements" || path.starts_with("/v2/scoped-announcements/") {
        return if method == "GET" {
            ApiRoutePolicy::Require(ApiScope::Read)
        } else {
            ApiRoutePolicy::Require(ApiScope::TeachingManage)
        };
    }

    // Personal practice, sample runs, favorites, lists, ranking preferences, wrong book, drafts, templates, and Phase C personal collaboration
    if matches!(
        path,
        "/v2/practice/submissions"
            | "/v2/sample-runs"
            | "/v2/me/ranking-preferences"
            | "/v2/me/drafts"
            | "/v2/me/notifications/read"
            | "/v2/me/messages"
            | "/v2/reports"
            | "/v2/groups"
            | "/v2/groups/join"
    ) || path.starts_with("/v2/me/favorites")
        || path.starts_with("/v2/me/problem-lists")
        || path.starts_with("/v2/me/wrong-book")
        || path.starts_with("/v2/me/templates")
        || path.starts_with("/v2/me/messages/")
        || path.starts_with("/v2/me/following")
        || path.starts_with("/v2/groups/")
    {
        return if method == "GET" {
            ApiRoutePolicy::Require(ApiScope::Read)
        } else {
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        };
    }

    // Remaining read endpoints (`/v2/problems`, `/v2/rankings/*`, `/v2/me/*`, `/v2/submissions/*`, `/v2/judge/languages`, `/v2/sample-runs/{id}`)
    if method == "GET" || method == "HEAD" {
        return ApiRoutePolicy::Require(ApiScope::Read);
    }

    ApiRoutePolicy::SessionOnly
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_session_and_api_key_formats() {
        let valid_43 = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA0";
        assert!(is_valid_session_token(valid_43));
        assert!(!is_valid_api_key(valid_43));

        let valid_ak = format!("{API_KEY_PREFIX}{valid_43}");
        assert!(is_valid_api_key(&valid_ak));
        assert!(is_valid_bearer_token(&valid_ak));
        assert!(is_valid_bearer_token(valid_43));

        assert!(!is_valid_api_key("cn_ak_short"));
        assert!(!is_valid_api_key(&format!(
            "{API_KEY_PREFIX}AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA!"
        )));
    }

    #[test]
    fn student_cannot_request_teacher_or_ops_scopes() {
        assert!(normalize_scopes(Role::Student, &[ApiScope::Read, ApiScope::AiInvoke]).is_ok());
        assert!(normalize_scopes(Role::Student, &[ApiScope::ProblemsDraft]).is_err());
        assert!(normalize_scopes(Role::Student, &[ApiScope::OpsManage]).is_err());
        assert!(normalize_scopes(
            Role::Teacher,
            &[ApiScope::ProblemsDraft, ApiScope::OpsManage]
        )
        .is_ok());
        assert!(normalize_scopes(Role::Teacher, &[]).is_err());
    }

    #[test]
    fn route_policy_enforces_least_privilege_and_blocks_key_escalation() {
        for id in ["submissions", "appeals", "analysis"] {
            assert_eq!(
                required_scope_for_route("PUT", &format!("/v2/classes/c/homework/{id}")),
                ApiRoutePolicy::Require(ApiScope::TeachingManage)
            );
        }
        for (path, scope) in [
            (
                "/v2/contests/c/invitations/student/confirm",
                ApiScope::ContestsManage,
            ),
            (
                "/v2/classes/c/assignments/a/submissions",
                ApiScope::PracticeWrite,
            ),
            (
                "/v2/classes/c/assignments/a/appeals",
                ApiScope::PracticeWrite,
            ),
        ] {
            assert_eq!(
                required_scope_for_route("POST", path),
                ApiRoutePolicy::Require(scope)
            );
        }
        assert_eq!(
            required_scope_for_route("GET", "/v2/me/api-keys"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/me/api-keys"),
            ApiRoutePolicy::SessionOnly
        );
        assert_eq!(
            required_scope_for_route("DELETE", "/v2/me/api-keys/ak-123"),
            ApiRoutePolicy::SessionOnly
        );
        assert_eq!(
            required_scope_for_route("PUT", "/v2/teacher/problems/a-plus-b/draft"),
            ApiRoutePolicy::Require(ApiScope::ProblemsDraft)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/teacher/problems/allocate-id"),
            ApiRoutePolicy::Require(ApiScope::ProblemsDraft)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/teacher/problems/a-plus-b/publish"),
            ApiRoutePolicy::Require(ApiScope::ProblemsPublish)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/contests/c1/unfreeze"),
            ApiRoutePolicy::Require(ApiScope::ContestsManage)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/contests/c1/rejudge"),
            ApiRoutePolicy::Require(ApiScope::ContestsManage)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/contests/c1/scoreboard/replay"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/contests/c1/teams"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/contests/c1/teams/join"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/contests/c1/teams/leave"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/contests/c1/hacks/targets"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/contests/c1/hacks"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/contests/c1/appeals"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/contests/c1/appeals/1/resolve"),
            ApiRoutePolicy::Require(ApiScope::ContestsManage)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/classes/c1/assignments/a1/error-clusters"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/classes/c1/assignments/a1/review-kit"),
            ApiRoutePolicy::Require(ApiScope::TeachingManage)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/contests/c1/problems/p1/error-clusters"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/contests/c1/problems/p1/review-kit"),
            ApiRoutePolicy::Require(ApiScope::ContestsManage)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/me/recommendations"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/problems/P1001/variants"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/teacher/problems/P1001/variants"),
            ApiRoutePolicy::Require(ApiScope::ProblemsDraft)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/users/alice/growth-portfolio"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/ops/submissions/s1/rejudge"),
            ApiRoutePolicy::Require(ApiScope::OpsManage)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/teacher/ai/problem-draft"),
            ApiRoutePolicy::Require(ApiScope::AiInvoke)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/ai/hint"),
            ApiRoutePolicy::Require(ApiScope::AiInvoke)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/classes/c1/assignments/a1/analysis"),
            ApiRoutePolicy::Require(ApiScope::AiInvoke)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/practice/submissions"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/rankings/contests"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        // K1–K6 route policies
        assert_eq!(
            required_scope_for_route("POST", "/v2/me/password"),
            ApiRoutePolicy::SessionOnly
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/me/activity"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/users/alice/profile"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/announcements"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/contests/c1/scoreboard.csv"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/contests/c1/virtual"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/contests/c1/virtual/start"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/teacher/plagiarism/scan"),
            ApiRoutePolicy::Require(ApiScope::TeachingManage)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/submissions/sub-1/stream"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/classes/c1/assignments/a1/workflow"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route(
                "POST",
                "/v2/classes/c1/assignments/a1/submissions/s1/annotations"
            ),
            ApiRoutePolicy::Require(ApiScope::TeachingManage)
        );
        assert_eq!(
            required_scope_for_route(
                "POST",
                "/v2/classes/c1/assignments/a1/learners/u1/revision-request"
            ),
            ApiRoutePolicy::Require(ApiScope::TeachingManage)
        );
        assert_eq!(
            required_scope_for_route("PUT", "/v2/classes/c1/assignments/a1/learners/u1/extension"),
            ApiRoutePolicy::Require(ApiScope::TeachingManage)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/classes/c1/assignments/a1/appeals"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/classes/c1/assignments/a1/appeals/1/resolve"),
            ApiRoutePolicy::Require(ApiScope::TeachingManage)
        );
        assert_eq!(
            required_scope_for_route("PUT", "/v2/classes/c1/tiers"),
            ApiRoutePolicy::Require(ApiScope::TeachingManage)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/me/wrong-book"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("PUT", "/v2/me/wrong-book/P1001"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("DELETE", "/v2/me/wrong-book/P1001"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/me/drafts"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("PUT", "/v2/me/drafts"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("DELETE", "/v2/me/drafts"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/me/templates"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/me/templates"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("PUT", "/v2/me/templates/1"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("DELETE", "/v2/me/templates/1"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/me/mastery"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/me/notifications"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/me/notifications/read"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/me/messages"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/scoped-announcements"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/scoped-announcements"),
            ApiRoutePolicy::Require(ApiScope::TeachingManage)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/groups"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("PUT", "/v2/me/following/alice"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/me/feed"),
            ApiRoutePolicy::Require(ApiScope::Read)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/reports"),
            ApiRoutePolicy::Require(ApiScope::PracticeWrite)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/moderation/reports"),
            ApiRoutePolicy::Require(ApiScope::TeachingManage)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/moderation/reports/1/resolve"),
            ApiRoutePolicy::Require(ApiScope::TeachingManage)
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/ops/accounts"),
            ApiRoutePolicy::Require(ApiScope::OpsManage)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/ops/accounts/alice"),
            ApiRoutePolicy::SessionOnly
        );
        assert_eq!(
            required_scope_for_route("GET", "/v2/ops/announcements"),
            ApiRoutePolicy::Require(ApiScope::OpsManage)
        );
        assert_eq!(
            required_scope_for_route("POST", "/v2/ops/announcements"),
            ApiRoutePolicy::Require(ApiScope::OpsManage)
        );
        assert_eq!(
            required_scope_for_route("DELETE", "/v2/ops/announcements/1"),
            ApiRoutePolicy::Require(ApiScope::OpsManage)
        );
    }
}
