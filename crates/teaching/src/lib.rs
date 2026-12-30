//! Teaching, Rosters, Homework & Classroom Workflow domain crate (`codenexus-teaching`).
//!
//! Sole writer for the 8 Teaching-owned PostgreSQL tables:
//! `school_rosters`, `homework`, `assignments`, `code_annotations`,
//! `assignment_revisions`, `assignment_extensions`, `grade_appeals`,
//! and `class_tiers`, plus append-only producer to `codenexus_v2_notification_outbox`.

pub mod http;
pub mod migrations;
pub mod store;
pub mod sync;

use std::env;

use axum::http::HeaderValue;
use codenexus_core::runtime::{
    service::{serve_standalone, StandaloneServiceConfig},
    sync::{redis_url_from_env, spawn_domain_sync_thread},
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
    let _sync_guard = if let Some(redis_url) = redis_url_from_env()? {
        let db_url = env::var("CODENEXUS_TEACHING_DATABASE_URL")
            .or_else(|_| env::var("CODENEXUS_DATABASE_URL"))?;
        let consumer = format!("teaching-{}", std::process::id());
        Some(spawn_domain_sync_thread(
            "teaching",
            db_url,
            redis_url,
            move |client, bus, reclaim| {
                sync::teaching_sync_step(client, bus, &consumer, 128, reclaim)
            },
        )?)
    } else {
        None
    };
    serve_standalone::<TeachingStore, _>(SERVICE_CONFIG, origin, |pool, origin| {
        http::router(http::TeachingState { pool, origin })
    })
    .await
}
