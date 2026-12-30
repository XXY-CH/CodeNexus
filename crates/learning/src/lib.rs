//! Learning & Growth domain crate (`codenexus-learning`).
//!
//! Sole writer for the 5 Learning-owned PostgreSQL tables:
//! `wrong_book`, `personal_lists`, `saved_problems`,
//! `training_tracks`, and `track_stages`.

pub mod http;
pub mod store;

use axum::http::HeaderValue;
use codenexus_core::runtime::{
    service::{serve_standalone, StandaloneServiceConfig},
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
    serve_standalone::<LearningStore, _>(SERVICE_CONFIG, origin, |pool, origin| {
        http::router(http::LearningState { pool, origin })
    })
    .await
}
