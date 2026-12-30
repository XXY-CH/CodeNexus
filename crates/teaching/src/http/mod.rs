//! Teaching domain HTTP router (shared by standalone `codenexus-teaching`
//! and embedded `local` mode inside `codenexus-web`).

mod assignments;
mod homework;
mod rosters;
mod workflow;

use axum::{http::HeaderValue, Router};
use codenexus_core::runtime::service::ServicePool;

use crate::store::TeachingStore;

pub const MAX_ROSTER_JSON: usize = rosters::MAX_JSON;

#[derive(Clone)]
pub struct TeachingState {
    pub pool: ServicePool<TeachingStore>,
    pub origin: HeaderValue,
}

pub fn router<S: Clone + Send + Sync + 'static>(state: TeachingState) -> Router<S> {
    workflow::router()
        .merge(assignments::router())
        .merge(rosters::router())
        .merge(homework::router())
        .with_state(state)
}
