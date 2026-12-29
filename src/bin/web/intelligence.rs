//! Phase E (E1–E5) Axum endpoints:
//! - E2: Assignment & Contest Error Clustering
//! - E1: Automatic Review-Kit Lesson Materials (deterministic + optional AI polish)
//! - E3: Knowledge-Gap Next Problem Recommendations
//! - E4: Same-Topic Variant Training (catalog matching + optional AI draft generation)
//! - E5: Student Long-Term Growth Portfolio (privacy-scoped full vs public)

use std::{
    collections::HashMap,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{
    extract::{
        rejection::PathRejection, DefaultBodyLimit, FromRequest, Path, Query, Request, State,
    },
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use codenexus_core::{
    ai::{
        generate_variant, polish_review_kit, AiOperation, ProblemDraftRequest, ReviewKitPolishInput,
    },
    api_keys::ApiScope,
    ide::PublicSample,
    identity::Role,
    progression::Difficulty,
    runtime::{
        runner::ExecutionLimits,
        store::{
            catalog::problem_similarity::{RevisionKey, SavedReference},
            compute_error_clusters, render_deterministic_review_kit_markdown, IntelligenceError,
            ProblemPrefix, PublicProblem, ReviewKitResponse,
        },
        TestCase,
    },
    similarity::Language as SimLanguage,
};
use serde::Deserialize;
use serde_json::json;
use tokio::{sync::Semaphore, time::timeout};

use super::{
    ai::{AiCallError, AiProviderConfig, AiQuota},
    api_errors::ErrorCode,
    browser,
    feature_service::FeatureState,
    teaching::{valid_escapes, valid_id, MAX_ID_BYTES},
    WebState,
};

const MAX_BODY_BYTES: usize = 32 * 1024;
const AI_POLISH_TIMEOUT: Duration = AiOperation::Polish.timeout();
const AI_VARIANT_TIMEOUT: Duration = AiOperation::Variants.timeout();
static REVIEW_KIT_AI_JOBS: Semaphore = Semaphore::const_new(2);
static VARIANT_AI_JOBS: Semaphore = Semaphore::const_new(2);

pub(super) fn router() -> Router<WebState> {
    Router::new()
        .route(
            "/v2/classes/{class}/assignments/{assignment}/error-clusters",
            get(assignment_error_clusters),
        )
        .route(
            "/v2/classes/{class}/assignments/{assignment}/review-kit",
            post(assignment_review_kit),
        )
        .route(
            "/v2/contests/{contest_id}/problems/{problem_id}/error-clusters",
            get(contest_error_clusters),
        )
        .route(
            "/v2/contests/{contest_id}/problems/{problem_id}/review-kit",
            post(contest_review_kit),
        )
        .route("/v2/problems/{problem_id}/variants", get(problem_variants))
        .route(
            "/v2/teacher/problems/{problem_id}/variants",
            post(teacher_problem_variants),
        )
        .route_layer(middleware::from_fn(browser::no_store))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
}

pub(super) fn learning_routes() -> Router<FeatureState> {
    Router::new()
        .route("/v2/me/recommendations", get(my_recommendations))
        .route(
            "/v2/users/{user_id}/growth-portfolio",
            get(user_growth_portfolio),
        )
        .route_layer(middleware::from_fn(browser::no_store))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
}

fn insufficient_scope_response() -> Response {
    let mut resp = StatusCode::FORBIDDEN.into_response();
    resp.extensions_mut()
        .insert(ErrorCode("insufficient_scope"));
    resp
}

fn intelligence_err_response(err: &IntelligenceError) -> Response {
    let (status, code) = match err {
        IntelligenceError::Forbidden => (StatusCode::FORBIDDEN, "forbidden"),
        IntelligenceError::NotFound => (StatusCode::NOT_FOUND, "not_found"),
        IntelligenceError::InvalidInput(c) => (StatusCode::BAD_REQUEST, *c),
    };
    let mut resp = status.into_response();
    resp.extensions_mut().insert(ErrorCode(code));
    resp
}

async fn optional_json_body<T: serde::de::DeserializeOwned + Default>(
    state: &WebState,
    request: Request,
) -> std::result::Result<T, StatusCode> {
    let bytes = timeout(
        Duration::from_secs(5),
        axum::body::Bytes::from_request(request, state),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map_err(|e| e.status())?;
    if bytes.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(T::default());
    }
    serde_json::from_slice(&bytes).map_err(|_| StatusCode::BAD_REQUEST)
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ReviewKitInput {
    #[serde(default)]
    use_ai: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LimitQuery {
    limit: Option<usize>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct TeacherVariantsInput {
    #[serde(default)]
    count: Option<usize>,
    #[serde(default)]
    target_difficulty: Option<Difficulty>,
    #[serde(default)]
    generate_ai_draft: bool,
    #[serde(default = "default_save_as_draft")]
    save_as_draft: bool,
    #[serde(default)]
    extra_requirements: Option<String>,
}

fn default_save_as_draft() -> bool {
    true
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(0))
        .unwrap_or(0)
}

// ── E2: Assignment & Contest Error Clustering ───────────────────────────────

async fn assignment_error_clusters(
    State(state): State<WebState>,
    path: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let uri = request.uri();
    if !valid_escapes(uri.path()) || uri.query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(mut params) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    let class_id = params
        .remove("class")
        .filter(|id| valid_id(id, MAX_ID_BYTES))
        .ok_or(StatusCode::BAD_REQUEST)?;
    let assignment_id = params
        .remove("assignment")
        .filter(|id| valid_id(id, MAX_ID_BYTES))
        .ok_or(StatusCode::BAD_REQUEST)?;

    let loaded = state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            match store.load_assignment_error_snapshot(actor, &class_id, &assignment_id) {
                Ok(set) => Ok(Ok(set)),
                Err(err) => {
                    if let Some(ie) = err.downcast_ref::<IntelligenceError>() {
                        Ok(Err(intelligence_err_response(ie)))
                    } else {
                        Err(err)
                    }
                }
            }
        })
        .await?;
    let snapshot_set = match loaded {
        Ok(set) => set,
        Err(resp) => return Ok(resp),
    };
    let report = tokio::task::spawn_blocking(move || compute_error_clusters(&snapshot_set))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(report).into_response())
}

async fn contest_error_clusters(
    State(state): State<WebState>,
    path: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let uri = request.uri();
    if !valid_escapes(uri.path()) || uri.query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(mut params) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    let contest_id = params
        .remove("contest_id")
        .filter(|id| valid_id(id, MAX_ID_BYTES))
        .ok_or(StatusCode::BAD_REQUEST)?;
    let problem_id = params
        .remove("problem_id")
        .filter(|id| valid_id(id, MAX_ID_BYTES))
        .ok_or(StatusCode::BAD_REQUEST)?;

    let loaded = state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            match store.load_contest_error_snapshot(actor, &contest_id, &problem_id) {
                Ok(set) => Ok(Ok(set)),
                Err(err) => {
                    if let Some(ie) = err.downcast_ref::<IntelligenceError>() {
                        Ok(Err(intelligence_err_response(ie)))
                    } else {
                        Err(err)
                    }
                }
            }
        })
        .await?;
    let snapshot_set = match loaded {
        Ok(set) => set,
        Err(resp) => return Ok(resp),
    };
    let report = tokio::task::spawn_blocking(move || compute_error_clusters(&snapshot_set))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(report).into_response())
}

// ── E1: Auto Review-Kit Lesson Material ─────────────────────────────────────

async fn build_review_kit_response(
    state: &WebState,
    teacher_id: &str,
    snapshot_set: codenexus_core::runtime::store::ErrorClusterSnapshotSet,
    follow_up_variants: Vec<codenexus_core::runtime::store::ProblemVariantItem>,
    use_ai: bool,
) -> std::result::Result<Response, StatusCode> {
    let report = tokio::task::spawn_blocking({
        let snap = snapshot_set.clone();
        move || compute_error_clusters(&snap)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let mut ai_polish = None;
    let mut ai_model = None;
    if use_ai {
        if let AiProviderConfig::Configured(cfg) = &state.ai {
            if let Ok(permit) = REVIEW_KIT_AI_JOBS.try_acquire() {
                let cfg = cfg.clone();
                let model_name = cfg.model.clone();
                let polish_input = ReviewKitPolishInput {
                    problem_id: report.problem_id.clone(),
                    problem_title: report.problem_title.clone(),
                    tags: snapshot_set.problem_tags.clone(),
                    pass_rate_pct: f64::from(report.summary.pass_rate_bp) / 100.0,
                    cluster_summaries: report
                        .clusters
                        .iter()
                        .take(5)
                        .map(|c| {
                            format!(
                                "{}: {}人 ({:.1}%) - {}",
                                c.label,
                                c.student_count,
                                f64::from(c.student_ratio_bp) / 100.0,
                                c.diagnosis_hint
                            )
                        })
                        .collect(),
                };
                let quota = AiQuota::new(state, teacher_id);
                let mut job = tokio::task::spawn_blocking(move || {
                    let _permit = permit;
                    let client = quota.client(&cfg, AI_POLISH_TIMEOUT)?;
                    polish_review_kit(client.as_ref(), &polish_input).map_err(AiCallError::Provider)
                });
                if let Ok(Ok(Ok(polished))) = timeout(AI_POLISH_TIMEOUT, &mut job).await {
                    ai_polish = Some(polished);
                    ai_model = Some(model_name);
                } else {
                    job.abort();
                }
            }
        }
    }

    let markdown = render_deterministic_review_kit_markdown(
        &snapshot_set,
        &report,
        &follow_up_variants,
        ai_polish.as_ref(),
    );
    let resp = ReviewKitResponse {
        scope_kind: report.scope_kind,
        scope_label: report.scope_label,
        problem_id: report.problem_id,
        problem_title: report.problem_title,
        generated_at: now_unix_secs(),
        ai_enhanced: ai_polish.is_some(),
        ai_model,
        summary: report.summary,
        clusters: report.clusters,
        follow_up_variants,
        markdown,
    };
    Ok(Json(resp).into_response())
}

async fn assignment_review_kit(
    State(state): State<WebState>,
    path: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let uri = request.uri();
    if !valid_escapes(uri.path()) || uri.query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(mut params) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    let class_id = params
        .remove("class")
        .filter(|id| valid_id(id, MAX_ID_BYTES))
        .ok_or(StatusCode::BAD_REQUEST)?;
    let assignment_id = params
        .remove("assignment")
        .filter(|id| valid_id(id, MAX_ID_BYTES))
        .ok_or(StatusCode::BAD_REQUEST)?;
    let input = optional_json_body::<ReviewKitInput>(&state, request).await?;
    let use_ai = input.use_ai;

    let loaded = state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            if use_ai && !actor.allows(ApiScope::AiInvoke) {
                return Ok(Err(insufficient_scope_response()));
            }
            match store.load_assignment_error_snapshot(actor, &class_id, &assignment_id) {
                Ok(set) => {
                    let variants = store
                        .find_problem_variants(actor, &set.problem_id, 4)
                        .map(|v| v.variants)
                        .unwrap_or_default();
                    Ok(Ok((actor.id().to_owned(), set, variants)))
                }
                Err(err) => {
                    if let Some(ie) = err.downcast_ref::<IntelligenceError>() {
                        Ok(Err(intelligence_err_response(ie)))
                    } else {
                        Err(err)
                    }
                }
            }
        })
        .await?;
    let (teacher_id, set, variants) = match loaded {
        Ok(tuple) => tuple,
        Err(resp) => return Ok(resp),
    };
    build_review_kit_response(&state, &teacher_id, set, variants, input.use_ai).await
}

async fn contest_review_kit(
    State(state): State<WebState>,
    path: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let uri = request.uri();
    if !valid_escapes(uri.path()) || uri.query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(mut params) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    let contest_id = params
        .remove("contest_id")
        .filter(|id| valid_id(id, MAX_ID_BYTES))
        .ok_or(StatusCode::BAD_REQUEST)?;
    let problem_id = params
        .remove("problem_id")
        .filter(|id| valid_id(id, MAX_ID_BYTES))
        .ok_or(StatusCode::BAD_REQUEST)?;
    let input = optional_json_body::<ReviewKitInput>(&state, request).await?;
    let use_ai = input.use_ai;

    let loaded = state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            if use_ai && !actor.allows(ApiScope::AiInvoke) {
                return Ok(Err(insufficient_scope_response()));
            }
            match store.load_contest_error_snapshot(actor, &contest_id, &problem_id) {
                Ok(set) => {
                    let variants = store
                        .find_problem_variants(actor, &set.problem_id, 4)
                        .map(|v| v.variants)
                        .unwrap_or_default();
                    Ok(Ok((actor.id().to_owned(), set, variants)))
                }
                Err(err) => {
                    if let Some(ie) = err.downcast_ref::<IntelligenceError>() {
                        Ok(Err(intelligence_err_response(ie)))
                    } else {
                        Err(err)
                    }
                }
            }
        })
        .await?;
    let (teacher_id, set, variants) = match loaded {
        Ok(tuple) => tuple,
        Err(resp) => return Ok(resp),
    };
    build_review_kit_response(&state, &teacher_id, set, variants, input.use_ai).await
}

// ── E3: Knowledge-Gap Next Problem Recommendations ──────────────────────────

async fn my_recommendations(
    State(state): State<FeatureState>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let uri = request.uri();
    if !valid_escapes(uri.path()) || uri.query().is_some_and(|q| !valid_escapes(q)) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Query(query) =
        Query::<LimitQuery>::try_from_uri(uri).map_err(|_| StatusCode::BAD_REQUEST)?;
    let limit = query.limit.unwrap_or(5);
    if !(1..=20).contains(&limit) {
        return Err(StatusCode::BAD_REQUEST);
    }
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let res = store.recommend_next_problems(actor, limit)?;
            Ok(Json(res).into_response())
        })
        .await
}

// ── E4: Same-Topic Variant Training (Public + Teacher Generator) ────────────

async fn problem_variants(
    State(state): State<WebState>,
    path: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let uri = request.uri();
    if !valid_escapes(uri.path()) || uri.query().is_some_and(|q| !valid_escapes(q)) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(mut params) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    let problem_id = params
        .remove("problem_id")
        .filter(|id| valid_id(id, MAX_ID_BYTES))
        .ok_or(StatusCode::BAD_REQUEST)?;
    let Query(query) =
        Query::<LimitQuery>::try_from_uri(uri).map_err(|_| StatusCode::BAD_REQUEST)?;
    let limit = query.limit.unwrap_or(5);
    if !(1..=12).contains(&limit) {
        return Err(StatusCode::BAD_REQUEST);
    }
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            match store.find_problem_variants(actor, &problem_id, limit) {
                Ok(res) => Ok(Json(res).into_response()),
                Err(err) => {
                    if let Some(ie) = err.downcast_ref::<IntelligenceError>() {
                        Ok(intelligence_err_response(ie))
                    } else {
                        Err(err)
                    }
                }
            }
        })
        .await
}

async fn teacher_problem_variants(
    State(state): State<WebState>,
    path: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let uri = request.uri();
    if !valid_escapes(uri.path()) || uri.query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(mut params) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    let problem_id = params
        .remove("problem_id")
        .filter(|id| valid_id(id, MAX_ID_BYTES))
        .ok_or(StatusCode::BAD_REQUEST)?;
    let input = optional_json_body::<TeacherVariantsInput>(&state, request).await?;
    let count = input.count.unwrap_or(1).clamp(1, 3);
    if input
        .extra_requirements
        .as_deref()
        .is_some_and(|s| s.chars().count() > 500 || s.contains('\0'))
    {
        return Err(StatusCode::BAD_REQUEST);
    }

    let want_ai = input.generate_ai_draft;
    let loaded = state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            if actor.role() != Role::Teacher {
                return Ok(Err(intelligence_err_response(
                    &IntelligenceError::Forbidden,
                )));
            }
            if want_ai && !actor.allows(ApiScope::AiInvoke) {
                return Ok(Err(insufficient_scope_response()));
            }
            let src = match store.load_source_problem_context(actor, &problem_id) {
                Ok(s) => s,
                Err(err) => {
                    if let Some(ie) = err.downcast_ref::<IntelligenceError>() {
                        return Ok(Err(intelligence_err_response(ie)));
                    }
                    return Err(err);
                }
            };
            let catalog = store.find_problem_variants(actor, &problem_id, 6)?;
            Ok(Ok((actor.id().to_owned(), src, catalog)))
        })
        .await?;
    let (teacher_id, src, catalog) = match loaded {
        Ok(tuple) => tuple,
        Err(resp) => return Ok(resp),
    };

    let mut ai_status = if input.generate_ai_draft {
        "disabled"
    } else {
        "skipped"
    };
    let mut ai_model: Option<String> = None;
    let mut generated_drafts: Vec<serde_json::Value> = Vec::new();

    if input.generate_ai_draft {
        match &state.ai {
            AiProviderConfig::Disabled => {
                ai_status = "disabled";
            }
            AiProviderConfig::Invalid => {
                ai_status = "invalid_configuration";
            }
            AiProviderConfig::Configured(cfg) => {
                if let Ok(permit) = VARIANT_AI_JOBS.try_acquire() {
                    ai_model = Some(cfg.model.clone());
                    let target_diff = input.target_difficulty.unwrap_or(src.difficulty);
                    let mut any_ok = false;
                    for idx in 0..count {
                        let cfg = cfg.clone();
                        let draft_req = ProblemDraftRequest {
                            topic: format!(
                                "基于原题「{}」（知识点：{}）设计第 {} 道同知识点变式训练题，保持核心算法思想但变换背景与边界约束",
                                src.title,
                                if src.tags.is_empty() {
                                    "基础算法".to_owned()
                                } else {
                                    src.tags.join("、")
                                },
                                idx + 1
                            ),
                            difficulty: Some(target_diff),
                            sample_count: Some(2),
                            hidden_case_count: Some(4),
                            extra_requirements: Some(format!(
                                "原题简述：{}。{}",
                                src.statement.chars().take(280).collect::<String>(),
                                input.extra_requirements.as_deref().unwrap_or("")
                            )),
                        };
                        let quota = AiQuota::new(&state, &teacher_id);
                        let mut job = tokio::task::spawn_blocking(move || {
                            let client = quota.client(&cfg, AI_VARIANT_TIMEOUT)?;
                            generate_variant(client.as_ref(), &draft_req)
                                .map_err(AiCallError::Provider)
                        });
                        let result = timeout(AI_VARIANT_TIMEOUT, &mut job).await;
                        if let Ok(Ok(Err(AiCallError::Quota(status)))) = result {
                            if !any_ok {
                                return Err(status);
                            }
                            // Return drafts already generated (and possibly saved).
                            break;
                        }
                        if let Ok(Ok(Ok(mut draft))) = result {
                            any_ok = true;
                            let save_as_draft = input.save_as_draft;
                            let tok_clone = token.clone();
                            let saved_result = if save_as_draft {
                                let d_clone = draft.clone();
                                state
                                    .browser
                                    .dispatch_authenticated(&tok_clone, move |store, actor| {
                                        let prefix =
                                            ProblemPrefix::for_difficulty(d_clone.difficulty);
                                        let ids = store.allocate_problem_ids(prefix, 1)?;
                                        let new_pid = ids
                                            .into_iter()
                                            .next()
                                            .unwrap_or_else(|| d_clone.suggested_id.clone());
                                        let samples: Vec<PublicSample> = d_clone
                                            .samples
                                            .iter()
                                            .map(|s| {
                                                PublicSample::new(
                                                    s.id.clone(),
                                                    s.input.clone(),
                                                    s.expected.clone(),
                                                )
                                            })
                                            .collect::<std::result::Result<Vec<_>, _>>()?;
                                        let cases: Vec<TestCase> = d_clone
                                            .hidden_cases
                                            .iter()
                                            .map(|c| TestCase {
                                                input: c.input.clone(),
                                                expected: c.expected.clone(),
                                            })
                                            .collect();
                                        let limits = ExecutionLimits::new(
                                            d_clone.limits.time_ms.clamp(50, 10_000),
                                            d_clone.limits.memory_mib.clamp(16, 512),
                                        )?;
                                        let tag_refs: Vec<&str> =
                                            d_clone.tags.iter().map(String::as_str).collect();
                                        store.save_problem_draft_with_limits(
                                            actor,
                                            PublicProblem {
                                                problem_id: &new_pid,
                                                revision: "v1",
                                                title: &d_clone.title,
                                                statement: &d_clone.statement,
                                                difficulty: d_clone.difficulty,
                                                tags: &tag_refs,
                                                samples: &samples,
                                            },
                                            &cases,
                                            limits,
                                        )?;
                                        if let Some(ref ref_src) = d_clone.reference_solution {
                                            let sim_lang = match d_clone
                                                .solution_language
                                                .as_deref()
                                            {
                                                Some("cpp") => Some(SimLanguage::Cpp),
                                                Some("python3") | None => Some(SimLanguage::Python),
                                                _ => None,
                                            };
                                            if let Some(lang) = sim_lang {
                                                let _ = store.replace_problem_references(
                                                    actor,
                                                    &RevisionKey {
                                                        problem_id: new_pid.clone(),
                                                        revision: "v1".to_owned(),
                                                    },
                                                    &[SavedReference {
                                                        language: lang,
                                                        source: ref_src.clone(),
                                                    }],
                                                );
                                            }
                                        }
                                        Ok(new_pid)
                                    })
                                    .await
                                    .ok()
                            } else {
                                None
                            };
                            let (assigned_id, saved_to_drafts) = match saved_result {
                                Some(pid) => {
                                    draft.suggested_id = pid.clone();
                                    (pid, true)
                                }
                                None => (draft.suggested_id.clone(), false),
                            };
                            generated_drafts.push(json!({
                                "problem_id": assigned_id,
                                "revision": "v1",
                                "saved_to_drafts": saved_to_drafts,
                                "draft": draft,
                            }));
                        } else {
                            job.abort();
                        }
                    }
                    drop(permit);
                    ai_status = if any_ok { "ok" } else { "failed" };
                } else {
                    ai_status = "busy";
                }
            }
        }
    }

    Ok(Json(json!({
        "source_problem_id": catalog.source_problem_id,
        "source_title": catalog.source_title,
        "source_difficulty": catalog.source_difficulty,
        "source_tags": catalog.source_tags,
        "catalog_variants": catalog.variants,
        "ai_status": ai_status,
        "ai_model": ai_model,
        "generated_drafts": generated_drafts,
    }))
    .into_response())
}

// ── E5: Student Long-Term Growth Portfolio ──────────────────────────────────

async fn user_growth_portfolio(
    State(state): State<FeatureState>,
    path: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let uri = request.uri();
    if !valid_escapes(uri.path()) || uri.query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(mut params) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    let user_id = params
        .remove("user_id")
        .filter(|id| valid_id(id, MAX_ID_BYTES))
        .ok_or(StatusCode::BAD_REQUEST)?;

    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            match store.user_growth_portfolio(actor, &user_id) {
                Ok(portfolio) => Ok(Json(portfolio).into_response()),
                Err(err) => {
                    if let Some(ie) = err.downcast_ref::<IntelligenceError>() {
                        Ok(intelligence_err_response(ie))
                    } else {
                        Err(err)
                    }
                }
            }
        })
        .await
}
