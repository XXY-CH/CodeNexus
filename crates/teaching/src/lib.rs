//! Teaching, Rosters, Homework & Classroom Workflow domain crate (`codenexus-teaching`).
//!
//! Sole writer for the 8 Teaching-owned PostgreSQL tables:
//! `school_rosters`, `homework`, `assignments`, `code_annotations`,
//! `assignment_revisions`, `assignment_extensions`, `grade_appeals`,
//! and `class_tiers`, plus append-only producer to `codenexus_v2_notification_outbox`.

pub mod http;
pub mod store;

use axum::http::HeaderValue;
use codenexus_core::runtime::{
    service::{serve_standalone, StandaloneServiceConfig},
    Result,
};
pub use store::{
    normalize_target_tiers, AssignmentExtensionRecord, AssignmentRevisionRecord,
    AssignmentWorkflowSummary, BatchWorkflowAction, BatchWorkflowReport, CodeAnnotation,
    GradeAppealRecord, LearnerTierEntry, TeachingStore, TeachingWorkflowError, VALID_TIERS,
};

pub const SERVICE_CONFIG: StandaloneServiceConfig = StandaloneServiceConfig {
    service_name: "teaching-service",
    env_prefix: "TEACHING",
    default_addr: "127.0.0.1:8088",
    token_header: "x-codenexus-teaching-token",
};

pub async fn serve(origin: HeaderValue) -> Result<()> {
    serve_standalone::<TeachingStore, _>(SERVICE_CONFIG, origin, |pool, origin| {
        http::router(http::TeachingState { pool, origin })
    })
    .await
}
