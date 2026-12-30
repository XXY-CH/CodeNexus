use std::{
    collections::HashMap,
    sync::{LazyLock, RwLock},
    time::{Duration, Instant},
};

use axum::{
    extract::{rejection::PathRejection, DefaultBodyLimit, Path, Query, Request, State},
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use codenexus_messaging::SharedCache;
use serde::Deserialize;
use serde_json::json;

use super::{
    browser,
    teaching::{valid_escapes, valid_id},
    WebState,
};

const FEED_CACHE_TTL: Duration = Duration::from_secs(2);
const FEED_CACHE_MAX: usize = 64;
const PROFILE_CACHE_TTL: Duration = Duration::from_secs(5);
const PROFILE_CACHE_MAX: usize = 128;
const ANN_CACHE_TTL: Duration = Duration::from_secs(5);
const REDIS_ANN_CACHE_KEY: &str = "codenexus:cache:announcements";

static RECENT_FEED_CACHE: LazyLock<RwLock<HashMap<String, (Instant, serde_json::Value)>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));
static USER_PROFILE_CACHE: LazyLock<RwLock<HashMap<String, (Instant, serde_json::Value)>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));
static ANNOUNCEMENTS_CACHE: LazyLock<RwLock<Option<(Instant, serde_json::Value)>>> =
    LazyLock::new(|| RwLock::new(None));

pub(super) async fn invalidate_announcements_cache(cache: &SharedCache) {
    if let Ok(mut guard) = ANNOUNCEMENTS_CACHE.write() {
        *guard = None;
    }
    cache.delete(REDIS_ANN_CACHE_KEY).await;
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecentQuery {
    problem_id: Option<String>,
    limit: Option<i64>,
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
    let redis_key = format!("codenexus:cache:recent:{cache_key}");
    if state.cache.is_enabled() {
        if let Some(payload) = state.cache.get_json::<serde_json::Value>(&redis_key).await {
            return Ok(Json(payload).into_response());
        }
    } else if let Ok(guard) = RECENT_FEED_CACHE.read() {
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
    if state.cache.is_enabled() {
        state
            .cache
            .set_json(&redis_key, &payload, FEED_CACHE_TTL)
            .await;
    } else if let Ok(mut guard) = RECENT_FEED_CACHE.write() {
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

async fn active_announcements(
    State(state): State<WebState>,
) -> std::result::Result<Response, StatusCode> {
    if state.cache.is_enabled() {
        if let Some(payload) = state
            .cache
            .get_json::<serde_json::Value>(REDIS_ANN_CACHE_KEY)
            .await
        {
            return Ok(Json(payload).into_response());
        }
    } else if let Ok(guard) = ANNOUNCEMENTS_CACHE.read() {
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
    if state.cache.is_enabled() {
        state
            .cache
            .set_json(REDIS_ANN_CACHE_KEY, &payload, ANN_CACHE_TTL)
            .await;
    } else if let Ok(mut guard) = ANNOUNCEMENTS_CACHE.write() {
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
    let redis_key = format!("codenexus:cache:profile:{cache_key}");
    if state.cache.is_enabled() {
        if let Some(payload) = state.cache.get_json::<serde_json::Value>(&redis_key).await {
            return Ok(Json(payload).into_response());
        }
    } else if let Ok(guard) = USER_PROFILE_CACHE.read() {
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
    if state.cache.is_enabled() {
        state
            .cache
            .set_json(&redis_key, &payload, PROFILE_CACHE_TTL)
            .await;
    } else if let Ok(mut guard) = USER_PROFILE_CACHE.write() {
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
