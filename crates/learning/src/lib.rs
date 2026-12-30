//! Learning & Growth domain crate (`codenexus-learning`).
//!
//! Sole writer for the 5 Learning-owned PostgreSQL tables:
//! `wrong_book`, `personal_lists`, `saved_problems`,
//! `training_tracks`, and `track_stages`.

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
    ClassroomGrowthSummary, GrowthPortfolio, LanguageUsageItem, LearningStore,
    MasteryPortfolioSummary, MasteryReport, MonthlyGrowthPoint, PersonalList, PersonalListsPage,
    PortfolioMetrics, PortfolioProfile, ProblemRecommendation, ProblemShelf,
    RecommendationsResponse, TagMasteryItem, TrackProblemItem, TrackStageDetail, TrackStageInput,
    TrainingTrackDetail, TrainingTrackInput, TrainingTrackSummary, WrongBookEntry,
    WrongBookSummary,
};

pub const SERVICE_CONFIG: StandaloneServiceConfig = StandaloneServiceConfig {
    service_name: "learning-service",
    env_prefix: "LEARNING",
    default_addr: "127.0.0.1:8087",
    token_header: "x-codenexus-learning-token",
};

pub async fn serve(origin: HeaderValue) -> Result<()> {
    let _sync_guard = if let Some(redis_url) = redis_url_from_env()? {
        let db_url = env::var("CODENEXUS_LEARNING_DATABASE_URL")
            .or_else(|_| env::var("CODENEXUS_DATABASE_URL"))?;
        let consumer = format!("learning-{}", std::process::id());
        Some(spawn_domain_sync_thread(
            "learning",
            db_url,
            redis_url,
            move |client, bus, reclaim| {
                sync::learning_sync_step(client, bus, &consumer, 128, reclaim)
            },
        )?)
    } else {
        None
    };
    serve_standalone::<LearningStore, _>(SERVICE_CONFIG, origin, |pool, origin| {
        http::router(http::LearningState { pool, origin })
    })
    .await
}
