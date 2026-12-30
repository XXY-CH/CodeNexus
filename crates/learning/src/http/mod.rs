//! Learning domain HTTP router (shared by standalone `codenexus-learning`
//! and embedded `local` mode inside `codenexus-web`).

mod collections;
mod intelligence;
mod tracks;
mod wrong_book;

use axum::{http::HeaderValue, Router};
use codenexus_core::runtime::service::ServicePool;

use crate::store::LearningStore;

#[derive(Clone)]
pub struct LearningState {
    pub pool: ServicePool<LearningStore>,
    pub origin: HeaderValue,
}

pub fn router<S: Clone + Send + Sync + 'static>(state: LearningState) -> Router<S> {
    wrong_book::router()
        .merge(collections::router())
        .merge(tracks::router())
        .merge(intelligence::router())
        .with_state(state)
}
