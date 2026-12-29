//! Phase C (C1–C5) Axum endpoints: unified notifications & direct messages,
//! scoped class/grade announcements, study groups, user follows & activity feed,
//! and discussion moderation reports.

use std::collections::HashMap;

use axum::{
    extract::{rejection::PathRejection, DefaultBodyLimit, Path, Request, State},
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::{on, MethodFilter, MethodRouter},
    Json, Router,
};
use codenexus_core::{
    identity::Principal,
    runtime::{
        store::{CollaborationError, Store},
        Result,
    },
};
use serde::Deserialize;
use serde_json::json;

use super::{
    api_errors::ErrorCode,
    browser,
    feature_service::FeatureState,
    teaching::{found, parse_body, valid_escapes, valid_id, MAX_ID_BYTES},
};

#[derive(Clone, Copy)]
enum Resource {
    NotificationsList,
    NotificationsRead,
    MessagesList,
    MessagesSend,
    MessagesRead,
    ScopedAnnouncementsList,
    ScopedAnnouncementsCreate,
    ScopedAnnouncementsDelete,
    GroupsList,
    GroupsCreate,
    GroupsJoin,
    GroupDetail,
    GroupListsCreate,
    GroupListsDelete,
    GroupLeave,
    FollowStatus,
    FollowingList,
    FollowPut,
    FollowDelete,
    FollowingFeed,
    ReportCreate,
    ModerationReportsList,
    ModerationReportResolve,
}

pub(super) fn router() -> Router<FeatureState> {
    use MethodFilter as M;
    use Resource::*;
    Router::new()
        .route("/v2/me/notifications", route(M::GET, NotificationsList))
        .route(
            "/v2/me/notifications/read",
            route(M::POST, NotificationsRead),
        )
        .route(
            "/v2/me/messages",
            route(M::GET, MessagesList).merge(route(M::POST, MessagesSend)),
        )
        .route("/v2/me/messages/{peer}/read", route(M::POST, MessagesRead))
        .route(
            "/v2/scoped-announcements",
            route(M::GET, ScopedAnnouncementsList).merge(route(M::POST, ScopedAnnouncementsCreate)),
        )
        .route(
            "/v2/scoped-announcements/{id}",
            route(M::DELETE, ScopedAnnouncementsDelete),
        )
        .route(
            "/v2/groups",
            route(M::GET, GroupsList).merge(route(M::POST, GroupsCreate)),
        )
        .route("/v2/groups/join", route(M::POST, GroupsJoin))
        .route("/v2/groups/{group_id}", route(M::GET, GroupDetail))
        .route(
            "/v2/groups/{group_id}/lists",
            route(M::POST, GroupListsCreate),
        )
        .route(
            "/v2/groups/{group_id}/lists/{list_id}",
            route(M::DELETE, GroupListsDelete),
        )
        .route(
            "/v2/groups/{group_id}/members/me",
            route(M::DELETE, GroupLeave),
        )
        .route("/v2/users/{id}/follow-status", route(M::GET, FollowStatus))
        .route("/v2/me/following", route(M::GET, FollowingList))
        .route(
            "/v2/me/following/{id}",
            route(M::PUT, FollowPut).merge(route(M::DELETE, FollowDelete)),
        )
        .route("/v2/me/feed", route(M::GET, FollowingFeed))
        .route("/v2/reports", route(M::POST, ReportCreate))
        .route(
            "/v2/moderation/reports",
            route(M::GET, ModerationReportsList),
        )
        .route(
            "/v2/moderation/reports/{id}/resolve",
            route(M::POST, ModerationReportResolve),
        )
        .route_layer(middleware::from_fn(browser::no_store))
        .layer(DefaultBodyLimit::max(64 * 1024))
}

fn route(method: MethodFilter, resource: Resource) -> MethodRouter<FeatureState> {
    on(
        method,
        move |State(state): State<FeatureState>, params, request| async move {
            match serve(state, resource, params, request).await {
                Ok(response) => response,
                Err(status) => status.into_response(),
            }
        },
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NotificationsReadInput {
    #[serde(default)]
    ids: Option<Vec<i64>>,
    #[serde(default)]
    all: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DirectMessageInput {
    recipient_id: String,
    body: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScopedAnnouncementInput {
    scope_kind: String,
    #[serde(default)]
    scope_id: String,
    title: String,
    body: String,
    #[serde(default = "default_severity")]
    severity: String,
}

fn default_severity() -> String {
    "info".to_owned()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupCreateInput {
    name: String,
    #[serde(default)]
    description: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupJoinInput {
    invite_code: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupListCreateInput {
    title: String,
    problem_ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReportCreateInput {
    target_kind: String,
    target_id: i64,
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReportResolveInput {
    action: String,
    #[serde(default)]
    note: String,
}

enum Action {
    NotificationsList {
        unread_only: bool,
        limit: i64,
    },
    NotificationsRead {
        input: NotificationsReadInput,
    },
    MessagesList {
        peer: Option<String>,
        limit: i64,
    },
    MessagesSend {
        input: DirectMessageInput,
    },
    MessagesRead {
        peer: String,
    },
    ScopedAnnouncementsList {
        include_site: bool,
    },
    ScopedAnnouncementsCreate {
        input: ScopedAnnouncementInput,
    },
    ScopedAnnouncementsDelete {
        id: i64,
    },
    GroupsList,
    GroupsCreate {
        input: GroupCreateInput,
    },
    GroupsJoin {
        input: GroupJoinInput,
    },
    GroupDetail {
        group_id: String,
    },
    GroupListsCreate {
        group_id: String,
        input: GroupListCreateInput,
    },
    GroupListsDelete {
        group_id: String,
        list_id: i64,
    },
    GroupLeave {
        group_id: String,
    },
    FollowingList,
    FollowPut {
        target_id: String,
    },
    FollowDelete {
        target_id: String,
    },
    FollowingFeed {
        limit: i64,
    },
    ReportCreate {
        input: ReportCreateInput,
    },
    ModerationReportsList {
        status: Option<String>,
    },
    ModerationReportResolve {
        id: i64,
        input: ReportResolveInput,
    },
}

fn parse_query_map(
    query: Option<&str>,
) -> std::result::Result<HashMap<String, String>, StatusCode> {
    let mut map = HashMap::new();
    let Some(raw) = query else {
        return Ok(map);
    };
    if raw.len() > 4096 {
        return Err(StatusCode::BAD_REQUEST);
    }
    for (k, v) in url::form_urlencoded::parse(raw.as_bytes()) {
        if map.insert(k.into_owned(), v.into_owned()).is_some() {
            return Err(StatusCode::BAD_REQUEST);
        }
    }
    Ok(map)
}

fn map_collab_result<T: IntoResponse>(result: Result<T>) -> Result<Response> {
    match result {
        Ok(value) => Ok(value.into_response()),
        Err(error) => {
            if let Some(ce) = error.downcast_ref::<CollaborationError>() {
                let mut resp = match ce {
                    CollaborationError::Forbidden => StatusCode::FORBIDDEN.into_response(),
                    CollaborationError::NotFound => StatusCode::NOT_FOUND.into_response(),
                    CollaborationError::RateLimited => {
                        StatusCode::TOO_MANY_REQUESTS.into_response()
                    }
                    CollaborationError::InvalidInput(code) => {
                        let mut r = StatusCode::BAD_REQUEST.into_response();
                        r.extensions_mut().insert(ErrorCode(code));
                        r
                    }
                    CollaborationError::Conflict(code) => {
                        let mut r = StatusCode::CONFLICT.into_response();
                        r.extensions_mut().insert(ErrorCode(code));
                        r
                    }
                };
                if matches!(ce, CollaborationError::Forbidden) {
                    resp.extensions_mut().insert(ErrorCode("forbidden"));
                }
                return Ok(resp);
            }
            Err(error)
        }
    }
}

async fn serve(
    state: FeatureState,
    resource: Resource,
    params: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    if !valid_escapes(request.uri().path()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let query_raw = request.uri().query().map(str::to_owned);
    let Path(mut params) = params.map_err(|_| StatusCode::BAD_REQUEST)?;
    let mut take = |field: &str, max: usize| {
        params
            .remove(field)
            .filter(|value| valid_id(value, max))
            .ok_or(StatusCode::BAD_REQUEST)
    };

    if matches!(resource, Resource::FollowStatus) {
        if query_raw.is_some() {
            return Err(StatusCode::BAD_REQUEST);
        }
        let target_id = take("id", 256)?;
        let token =
            browser::authenticated_token(request.headers(), &state.origin, request.method())
                .ok()
                .map(str::to_owned);
        if let Some(tok) = token {
            return state
                .browser
                .dispatch_authenticated(&tok, move |store, actor| {
                    Ok(found(store.follow_status(Some(actor), &target_id)?))
                })
                .await;
        }
        return state
            .browser
            .dispatch(move |store| Ok(found(store.follow_status(None, &target_id)?)))
            .await;
    }

    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();

    use Resource::*;
    let action = match resource {
        NotificationsList => {
            let mut q = parse_query_map(query_raw.as_deref())?;
            let unread_only = q
                .remove("unread_only")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false);
            let limit = q
                .remove("limit")
                .map(|v| v.parse::<i64>().map_err(|_| StatusCode::BAD_REQUEST))
                .transpose()?
                .unwrap_or(50);
            if !q.is_empty() {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::NotificationsList { unread_only, limit }
        }
        NotificationsRead => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            let Json(input) = parse_body::<NotificationsReadInput>(&state, request).await?;
            Action::NotificationsRead { input }
        }
        MessagesList => {
            let mut q = parse_query_map(query_raw.as_deref())?;
            let peer = q.remove("peer").filter(|v| !v.is_empty());
            let limit = q
                .remove("limit")
                .map(|v| v.parse::<i64>().map_err(|_| StatusCode::BAD_REQUEST))
                .transpose()?
                .unwrap_or(50);
            if !q.is_empty() {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::MessagesList { peer, limit }
        }
        MessagesSend => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            let Json(input) = parse_body::<DirectMessageInput>(&state, request).await?;
            Action::MessagesSend { input }
        }
        MessagesRead => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::MessagesRead {
                peer: take("peer", 256)?,
            }
        }
        ScopedAnnouncementsList => {
            let mut q = parse_query_map(query_raw.as_deref())?;
            let include_site = q
                .remove("include_site")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false);
            if !q.is_empty() {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::ScopedAnnouncementsList { include_site }
        }
        ScopedAnnouncementsCreate => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            let Json(input) = parse_body::<ScopedAnnouncementInput>(&state, request).await?;
            Action::ScopedAnnouncementsCreate { input }
        }
        ScopedAnnouncementsDelete => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            let id = take("id", 32)?
                .parse::<i64>()
                .map_err(|_| StatusCode::BAD_REQUEST)?;
            Action::ScopedAnnouncementsDelete { id }
        }
        GroupsList => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::GroupsList
        }
        GroupsCreate => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            let Json(input) = parse_body::<GroupCreateInput>(&state, request).await?;
            Action::GroupsCreate { input }
        }
        GroupsJoin => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            let Json(input) = parse_body::<GroupJoinInput>(&state, request).await?;
            Action::GroupsJoin { input }
        }
        GroupDetail => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::GroupDetail {
                group_id: take("group_id", 64)?,
            }
        }
        GroupListsCreate => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            let group_id = take("group_id", 64)?;
            let Json(input) = parse_body::<GroupListCreateInput>(&state, request).await?;
            Action::GroupListsCreate { group_id, input }
        }
        GroupListsDelete => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            let group_id = take("group_id", 64)?;
            let list_id = take("list_id", 32)?
                .parse::<i64>()
                .map_err(|_| StatusCode::BAD_REQUEST)?;
            Action::GroupListsDelete { group_id, list_id }
        }
        GroupLeave => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::GroupLeave {
                group_id: take("group_id", 64)?,
            }
        }
        FollowingList => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::FollowingList
        }
        FollowPut => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::FollowPut {
                target_id: take("id", MAX_ID_BYTES)?,
            }
        }
        FollowDelete => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::FollowDelete {
                target_id: take("id", MAX_ID_BYTES)?,
            }
        }
        FollowingFeed => {
            let mut q = parse_query_map(query_raw.as_deref())?;
            let limit = q
                .remove("limit")
                .map(|v| v.parse::<i64>().map_err(|_| StatusCode::BAD_REQUEST))
                .transpose()?
                .unwrap_or(40);
            if !q.is_empty() {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::FollowingFeed { limit }
        }
        ReportCreate => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            let Json(input) = parse_body::<ReportCreateInput>(&state, request).await?;
            Action::ReportCreate { input }
        }
        ModerationReportsList => {
            let mut q = parse_query_map(query_raw.as_deref())?;
            let status = q.remove("status").filter(|v| !v.is_empty());
            if !q.is_empty() {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::ModerationReportsList { status }
        }
        ModerationReportResolve => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            let id = take("id", 32)?
                .parse::<i64>()
                .map_err(|_| StatusCode::BAD_REQUEST)?;
            let Json(input) = parse_body::<ReportResolveInput>(&state, request).await?;
            Action::ModerationReportResolve { id, input }
        }
        FollowStatus => unreachable!(),
    };

    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| action.run(store, actor))
        .await
}

impl Action {
    fn run(self, store: &mut Store, actor: &Principal) -> Result<Response> {
        match self {
            Self::NotificationsList { unread_only, limit } => map_collab_result(
                store
                    .list_notifications(actor, unread_only, limit)
                    .map(Json),
            ),
            Self::NotificationsRead { input } => map_collab_result(
                store
                    .mark_notifications_read(actor, input.ids.as_deref(), input.all)
                    .map(|unread_count| Json(json!({ "unread_count": unread_count }))),
            ),
            Self::MessagesList { peer, limit } => map_collab_result(
                store
                    .list_direct_messages(actor, peer.as_deref(), limit)
                    .map(Json),
            ),
            Self::MessagesSend { input } => map_collab_result(
                store
                    .send_direct_message(actor, &input.recipient_id, &input.body)
                    .map(|msg| (StatusCode::CREATED, Json(msg))),
            ),
            Self::MessagesRead { peer } => map_collab_result(
                store
                    .mark_direct_messages_read(actor, &peer)
                    .map(|()| StatusCode::NO_CONTENT),
            ),
            Self::ScopedAnnouncementsList { include_site } => map_collab_result(
                store
                    .list_scoped_announcements(actor, include_site)
                    .map(|announcements| Json(json!({ "announcements": announcements }))),
            ),
            Self::ScopedAnnouncementsCreate { input } => map_collab_result(
                store
                    .create_scoped_announcement(
                        actor,
                        &input.scope_kind,
                        &input.scope_id,
                        &input.title,
                        &input.body,
                        &input.severity,
                    )
                    .map(|ann| {
                        if ann.scope_kind == "site" {
                            super::community::invalidate_announcements_cache();
                        }
                        (StatusCode::CREATED, Json(ann))
                    }),
            ),
            Self::ScopedAnnouncementsDelete { id } => {
                map_collab_result(store.deactivate_scoped_announcement(actor, id).map(|ok| {
                    if ok {
                        super::community::invalidate_announcements_cache();
                        StatusCode::NO_CONTENT
                    } else {
                        StatusCode::NOT_FOUND
                    }
                }))
            }
            Self::GroupsList => map_collab_result(
                store
                    .list_my_groups(actor)
                    .map(|groups| Json(json!({ "groups": groups }))),
            ),
            Self::GroupsCreate { input } => map_collab_result(
                store
                    .create_study_group(actor, &input.name, &input.description)
                    .map(|g| (StatusCode::CREATED, Json(g))),
            ),
            Self::GroupsJoin { input } => {
                map_collab_result(store.join_study_group(actor, &input.invite_code).map(Json))
            }
            Self::GroupDetail { group_id } => {
                Ok(found(store.study_group_detail(actor, &group_id)?))
            }
            Self::GroupListsCreate { group_id, input } => map_collab_result(
                store
                    .create_study_group_list(actor, &group_id, &input.title, &input.problem_ids)
                    .map(|list| (StatusCode::CREATED, Json(list))),
            ),
            Self::GroupListsDelete { group_id, list_id } => map_collab_result(
                store
                    .delete_study_group_list(actor, &group_id, list_id)
                    .map(|ok| {
                        if ok {
                            StatusCode::NO_CONTENT
                        } else {
                            StatusCode::NOT_FOUND
                        }
                    }),
            ),
            Self::GroupLeave { group_id } => {
                map_collab_result(store.leave_study_group(actor, &group_id).map(|ok| {
                    if ok {
                        StatusCode::NO_CONTENT
                    } else {
                        StatusCode::NOT_FOUND
                    }
                }))
            }
            Self::FollowingList => map_collab_result(
                store
                    .list_following(actor)
                    .map(|following| Json(json!({ "following": following }))),
            ),
            Self::FollowPut { target_id } => {
                map_collab_result(store.follow_user(actor, &target_id).map(Json))
            }
            Self::FollowDelete { target_id } => {
                map_collab_result(store.unfollow_user(actor, &target_id).map(Json))
            }
            Self::FollowingFeed { limit } => map_collab_result(
                store
                    .following_feed(actor, limit)
                    .map(|items| Json(json!({ "items": items }))),
            ),
            Self::ReportCreate { input } => map_collab_result(
                store
                    .create_content_report(
                        actor,
                        &input.target_kind,
                        input.target_id,
                        &input.reason,
                    )
                    .map(|r| (StatusCode::CREATED, Json(r))),
            ),
            Self::ModerationReportsList { status } => map_collab_result(
                store
                    .list_content_reports(actor, status.as_deref())
                    .map(|reports| Json(json!({ "reports": reports }))),
            ),
            Self::ModerationReportResolve { id, input } => map_collab_result(
                store
                    .resolve_content_report(actor, id, &input.action, &input.note)
                    .map(Json),
            ),
        }
    }
}
