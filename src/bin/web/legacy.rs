use super::{browser, WebState};
use axum::{
    extract::{Query, Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyQuery {
    instance: String,
    before: Option<i64>,
    limit: Option<u16>,
}

pub(super) fn router() -> Router<WebState> {
    Router::new().route("/v2/me/legacy-submissions", get(history))
}

async fn history(
    State(state): State<WebState>,
    Query(query): Query<LegacyQuery>,
    request: Request,
) -> Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?;
    let limit = query.limit.unwrap_or(25);
    if query.instance.is_empty()
        || query.instance.len() > 80
        || query.instance.chars().any(char::is_control)
        || query.before.is_some_and(|id| id <= 0)
        || !(1..=100).contains(&limit)
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    state
        .browser
        .dispatch_authenticated(token, move |store, actor| {
            Ok(
                Json(store.legacy_history_page(actor, &query.instance, query.before, limit)?)
                    .into_response(),
            )
        })
        .await
}
