use std::time::Duration;

use axum::{
    extract::{DefaultBodyLimit, FromRequest, Query, Request, State},
    http::{Method, StatusCode},
    middleware,
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde::Deserialize;

use super::{browser, teaching, WebState};

type HttpResult<T> = Result<T, StatusCode>;

pub(super) fn router() -> Router<WebState> {
    Router::new()
        .route("/v2/rankings/practice", get(practice_rankings))
        .route("/v2/rankings/contests", get(contest_rankings))
        .route("/v2/me/contest-ratings", get(personal_contest_rating))
        .route(
            "/v2/me/ranking-preferences",
            get(preferences).put(preferences),
        )
        .route_layer(middleware::from_fn(browser::no_store))
        .layer(DefaultBodyLimit::max(4096))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    offset: Option<i64>,
    limit: Option<u16>,
}

async fn practice_rankings(
    State(state): State<WebState>,
    request: Request,
) -> HttpResult<impl IntoResponse> {
    let uri = request.uri();
    if uri
        .query()
        .is_some_and(|raw| !teaching::valid_escapes(raw))
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Query(page) = Query::<Page>::try_from_uri(uri).map_err(|_| StatusCode::BAD_REQUEST)?;
    let offset = page.offset.unwrap_or(0);
    let limit = page.limit.unwrap_or(20);
    if !(0..=i64::MAX - 100).contains(&offset) || !(1..=100).contains(&limit) {
        return Err(StatusCode::BAD_REQUEST);
    }
    state
        .browser
        .dispatch(move |store| store.practice_rankings(offset, limit))
        .await
        .map(Json)
}

async fn contest_rankings(
    State(state): State<WebState>,
    request: Request,
) -> HttpResult<impl IntoResponse> {
    let uri = request.uri();
    if uri
        .query()
        .is_some_and(|raw| !teaching::valid_escapes(raw))
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Query(page) = Query::<Page>::try_from_uri(uri).map_err(|_| StatusCode::BAD_REQUEST)?;
    let offset = page.offset.unwrap_or(0);
    let limit = page.limit.unwrap_or(20);
    if !(0..=i64::MAX - 100).contains(&offset) || !(1..=100).contains(&limit) {
        return Err(StatusCode::BAD_REQUEST);
    }
    state
        .browser
        .dispatch(move |store| store.contest_rankings(offset, limit))
        .await
        .map(Json)
}

async fn personal_contest_rating(
    State(state): State<WebState>,
    request: Request,
) -> HttpResult<Response> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    if request.uri().query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    state
        .browser
        .dispatch_authenticated(&token, |store, viewer| {
            store.personal_contest_rating(viewer)
        })
        .await
        .map(|rating| Json(rating).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreferencesInput {
    #[serde(deserialize_with = "Option::deserialize")]
    display_name: Option<String>,
}

async fn preferences(State(state): State<WebState>, request: Request) -> HttpResult<Response> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    if request.uri().query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    if request.method() != Method::PUT {
        return state
            .browser
            .dispatch_authenticated(&token, |store, viewer| store.ranking_preferences(viewer))
            .await
            .map(|preferences| Json(preferences).into_response());
    }

    let Json(input) = tokio::time::timeout(
        Duration::from_secs(5),
        Json::<PreferencesInput>::from_request(request, &state),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map_err(|error| match error.status() {
        StatusCode::UNPROCESSABLE_ENTITY => StatusCode::BAD_REQUEST,
        status => status,
    })?;
    state
        .browser
        .dispatch_authenticated(&token, move |store, viewer| {
            Ok(
                match store.set_ranking_display_name(viewer, input.display_name.as_deref())? {
                    Some(preferences) => Json(preferences).into_response(),
                    None => StatusCode::BAD_REQUEST.into_response(),
                },
            )
        })
        .await
}
