//! Community domain HTTP router (shared by standalone `codenexus-community`
//! and embedded `local` mode inside `codenexus-web`).

mod collaboration;
mod discussions;
mod events_sse;
mod ops_announcements;

use axum::{http::HeaderValue, Router};
use codenexus_core::runtime::service::ServicePool;

use crate::store::CommunityStore;

#[derive(Clone)]
pub struct CommunityState {
    pub pool: ServicePool<CommunityStore>,
    pub origin: HeaderValue,
}

pub fn router<S: Clone + Send + Sync + 'static>(state: CommunityState) -> Router<S> {
    collaboration::router()
        .merge(discussions::router())
        .merge(ops_announcements::router())
        .merge(events_sse::router())
        .with_state(state)
}
