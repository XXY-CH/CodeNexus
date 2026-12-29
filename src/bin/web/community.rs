use std::{
    collections::HashMap,
    sync::{LazyLock, RwLock},
    time::{Duration, Instant},
};

use axum::{
    extract::{
        rejection::PathRejection, DefaultBodyLimit, FromRequest, Path, Query, Request, State,
    },
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::{delete, get},
    Json, Router,
};
use codenexus_core::runtime::store::CommunityError;
use serde::Deserialize;
use serde_json::json;

use super::{
    api_errors::ErrorCode,
    browser,
    feature_service::FeatureState,
    teaching::{valid_escapes, valid_id, MAX_ID_BYTES},
    WebState,
};

const FEED_CACHE_TTL: Duration = Duration::from_secs(2);
const FEED_CACHE_MAX: usize = 64;
const PROFILE_CACHE_TTL: Duration = Duration::from_secs(5);
const PROFILE_CACHE_MAX: usize = 128;
const ANN_CACHE_TTL: Duration = Duration::from_secs(5);

static RECENT_FEED_CACHE: LazyLock<RwLock<HashMap<String, (Instant, serde_json::Value)>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));
static USER_PROFILE_CACHE: LazyLock<RwLock<HashMap<String, (Instant, serde_json::Value)>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));
static ANNOUNCEMENTS_CACHE: LazyLock<RwLock<Option<(Instant, serde_json::Value)>>> =
    LazyLock::new(|| RwLock::new(None));

pub(super) fn invalidate_announcements_cache() {
    if let Ok(mut guard) = ANNOUNCEMENTS_CACHE.write() {
        *guard = None;
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecentQuery {
    problem_id: Option<String>,
    limit: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DiscussionQuery {
    limit: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateDiscussionInput {
    #[serde(default = "default_kind")]
    kind: String,
    title: String,
    body: String,
}

fn default_kind() -> String {
    "discussion".to_owned()
}

pub(super) fn router() -> Router<WebState> {
    Router::new()
        .route("/v2/announcements", get(active_announcements))
        .route("/v2/me/activity", get(my_activity))
        .route("/v2/users/{user_id}/profile", get(public_user_profile))
        .route("/v2/submissions/recent", get(recent_submissions))
        .layer(DefaultBodyLimit::max(32 * 1024))
        .route_layer(middleware::from_fn(browser::no_store))
}

pub(super) fn discussions() -> Router<FeatureState> {
    Router::new()
        .route(
            "/v2/problems/{problem_id}/discussions",
            get(list_discussions).post(create_discussion),
        )
        .route(
            "/v2/problems/{problem_id}/discussions/{post_id}",
            delete(delete_discussion),
        )
        .layer(DefaultBodyLimit::max(32 * 1024))
        .route_layer(middleware::from_fn(browser::no_store))
}

fn community_error_response(error: &CommunityError) -> Response {
    let (status, code) = match error {
        CommunityError::NotFound => (StatusCode::NOT_FOUND, None),
        CommunityError::Forbidden => (StatusCode::FORBIDDEN, None),
        CommunityError::InvalidInput => (StatusCode::BAD_REQUEST, None),
        CommunityError::SolveRequiredForEditorial => (
            StatusCode::FORBIDDEN,
            Some(ErrorCode("editorial_requires_solve")),
        ),
    };
    let mut resp = status.into_response();
    if let Some(c) = code {
        resp.extensions_mut().insert(c);
    }
    resp
}

async fn recent_submissions(
    State(state): State<WebState>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let uri = request.uri();
    if !valid_escapes(uri.path()) || uri.query().is_some_and(|q| !valid_escapes(q)) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Query(query) =
        Query::<RecentQuery>::try_from_uri(uri).map_err(|_| StatusCode::BAD_REQUEST)?;
    let limit = query.limit.unwrap_or(30).clamp(1, 100);
    if let Some(pid) = &query.problem_id {
        if !valid_id(pid, 256) {
            return Err(StatusCode::BAD_REQUEST);
        }
    }
    let cache_key = format!("{}:{}", query.problem_id.as_deref().unwrap_or(""), limit);
    if let Ok(guard) = RECENT_FEED_CACHE.read() {
        if let Some((at, payload)) = guard.get(&cache_key) {
            if at.elapsed() < FEED_CACHE_TTL {
                return Ok(Json(payload.clone()).into_response());
            }
        }
    }
    let pid = query.problem_id.clone();
    let payload = state
        .browser
        .dispatch(move |store| {
            let entries = store.recent_public_submissions(pid.as_deref(), limit)?;
            Ok(json!({ "entries": entries }))
        })
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if let Ok(mut guard) = RECENT_FEED_CACHE.write() {
        if guard.len() >= FEED_CACHE_MAX && !guard.contains_key(&cache_key) {
            let now = Instant::now();
            guard.retain(|_, (at, _)| now.duration_since(*at) < FEED_CACHE_TTL);
            if guard.len() >= FEED_CACHE_MAX {
                if let Some(oldest) = guard
                    .iter()
                    .min_by_key(|(_, (at, _))| *at)
                    .map(|(k, _)| k.clone())
                {
                    guard.remove(&oldest);
                }
            }
        }
        guard.insert(cache_key, (Instant::now(), payload.clone()));
    }
    Ok(Json(payload).into_response())
}

async fn list_discussions(
    State(state): State<FeatureState>,
    path: std::result::Result<Path<String>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let uri = request.uri();
    if !valid_escapes(uri.path()) || uri.query().is_some_and(|q| !valid_escapes(q)) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(problem_id) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    if !valid_id(&problem_id, MAX_ID_BYTES) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Query(query) =
        Query::<DiscussionQuery>::try_from_uri(uri).map_err(|_| StatusCode::BAD_REQUEST)?;
    let limit = query.limit.unwrap_or(50).clamp(1, 100);
    state
        .browser
        .dispatch(
            move |store| match store.list_discussions(&problem_id, limit) {
                Ok(posts) => Ok(Json(json!({ "posts": posts })).into_response()),
                Err(err) => match err.downcast_ref::<CommunityError>() {
                    Some(ce) => Ok(community_error_response(ce)),
                    None => Err(err),
                },
            },
        )
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
}

async fn create_discussion(
    State(state): State<FeatureState>,
    path: std::result::Result<Path<String>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let uri = request.uri();
    if !valid_escapes(uri.path()) || uri.query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(problem_id) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    if !valid_id(&problem_id, MAX_ID_BYTES) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let input = tokio::time::timeout(
        Duration::from_secs(5),
        Json::<CreateDiscussionInput>::from_request(request, &state),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map(|j| j.0)
    .map_err(|e| match e.status() {
        StatusCode::UNPROCESSABLE_ENTITY => StatusCode::BAD_REQUEST,
        s => s,
    })?;
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            match store.create_discussion(
                actor,
                &problem_id,
                &input.kind,
                &input.title,
                &input.body,
            ) {
                Ok(post) => Ok((StatusCode::CREATED, Json(post)).into_response()),
                Err(err) => match err.downcast_ref::<CommunityError>() {
                    Some(ce) => Ok(community_error_response(ce)),
                    None => Err(err),
                },
            }
        })
        .await
}

async fn delete_discussion(
    State(state): State<FeatureState>,
    path: std::result::Result<Path<(String, i64)>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    if !valid_escapes(request.uri().path()) || request.uri().query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path((problem_id, post_id)) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    if !valid_id(&problem_id, MAX_ID_BYTES) || post_id <= 0 {
        return Err(StatusCode::BAD_REQUEST);
    }
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            match store.delete_discussion(actor, &problem_id, post_id) {
                Ok(()) => Ok(StatusCode::NO_CONTENT.into_response()),
                Err(err) => match err.downcast_ref::<CommunityError>() {
                    Some(ce) => Ok(community_error_response(ce)),
                    None => Err(err),
                },
            }
        })
        .await
}

async fn active_announcements(
    State(state): State<WebState>,
) -> std::result::Result<Response, StatusCode> {
    if let Ok(guard) = ANNOUNCEMENTS_CACHE.read() {
        if let Some((at, payload)) = guard.as_ref() {
            if at.elapsed() < ANN_CACHE_TTL {
                return Ok(Json(payload.clone()).into_response());
            }
        }
    }
    let payload = state
        .browser
        .dispatch(|store| {
            let items = store.list_active_announcements()?;
            Ok(json!({ "announcements": items }))
        })
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if let Ok(mut guard) = ANNOUNCEMENTS_CACHE.write() {
        *guard = Some((Instant::now(), payload.clone()));
    }
    Ok(Json(payload).into_response())
}

async fn my_activity(
    State(state): State<WebState>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let days = store.user_activity_heatmap(actor.id(), 182)?;
            Ok(Json(json!({ "days": days })).into_response())
        })
        .await
}

async fn public_user_profile(
    State(state): State<WebState>,
    path: std::result::Result<Path<String>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    if !valid_escapes(request.uri().path()) || request.uri().query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(user_id) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    if !valid_id(&user_id, 256) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let cache_key = user_id.to_owned();
    if let Ok(guard) = USER_PROFILE_CACHE.read() {
        if let Some((at, payload)) = guard.get(&cache_key) {
            if at.elapsed() < PROFILE_CACHE_TTL {
                return Ok(Json(payload.clone()).into_response());
            }
        }
    }
    let uid = user_id.clone();
    let profile = state
        .browser
        .dispatch(move |store| store.public_user_profile(&uid))
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let Some(profile) = profile else {
        return Err(StatusCode::NOT_FOUND);
    };
    let payload = serde_json::to_value(profile).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if let Ok(mut guard) = USER_PROFILE_CACHE.write() {
        if guard.len() >= PROFILE_CACHE_MAX && !guard.contains_key(&cache_key) {
            let now = Instant::now();
            guard.retain(|_, (at, _)| now.duration_since(*at) < PROFILE_CACHE_TTL);
            if guard.len() >= PROFILE_CACHE_MAX {
                if let Some(oldest) = guard
                    .iter()
                    .min_by_key(|(_, (at, _))| *at)
                    .map(|(k, _)| k.clone())
                {
                    guard.remove(&oldest);
                }
            }
        }
        guard.insert(cache_key, (Instant::now(), payload.clone()));
    }
    Ok(Json(payload).into_response())
}
