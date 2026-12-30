use std::{collections::HashMap, time::Duration};

use axum::{
    extract::{
        rejection::PathRejection, DefaultBodyLimit, FromRequest, Path, Query, Request, State,
    },
    http::{Method, StatusCode},
    middleware,
    response::{IntoResponse, Response},
    routing::{on, MethodFilter, MethodRouter},
    Json, Router,
};
use codenexus_core::{
    ide::{Language, MAX_SOURCE_BYTES},
    identity::{Principal, Role},
    judging::SubmissionContext,
    roster::{ClassLabel, Grade, RosterScope},
    runtime::{
        store::{
            ClarificationError, ContestAdvancedError, ContestDefinition, ContestEligibility,
            ContestError, ContestFormat, ContestInfo, ContestOptions, ContestProblem,
            ContestRosterAudience, ContestSubmissionReceipt, Store,
        },
        Result,
    },
};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::json;

use super::{
    browser,
    teaching::{language_disabled, valid_escapes, valid_id, MAX_ID_BYTES},
    WebState,
};

type HttpResult<T> = std::result::Result<T, StatusCode>;

#[derive(Clone, Copy)]
enum Resource {
    Directory,
    Contest,
    Rules,
    Register,
    Invitations,
    Confirm,
    Problems,
    Problem,
    Submit,
    Scoreboard,
    ScoreboardReplay,
    Unfreeze,
    Clarifications,
    ClarificationReply,
    ScoreboardCsv,
    VirtualGet,
    VirtualStart,
    Teams,
    TeamJoin,
    TeamLeave,
    Rejudge,
    Hacks,
    HackTargets,
    Appeals,
    AppealResolve,
}

pub(super) fn router() -> Router<WebState> {
    use MethodFilter as M;
    use Resource::*;
    const CONTEST: &str = "/v2/contests/{contest_id}";
    Router::new()
        .route("/v2/contests", route(M::GET.or(M::POST), Directory))
        .route(CONTEST, route(M::GET, Contest))
        .route(&format!("{CONTEST}/rules"), route(M::GET, Rules))
        .route(&format!("{CONTEST}/register"), route(M::POST, Register))
        .route(
            &format!("{CONTEST}/invitations"),
            route(M::GET, Invitations),
        )
        .route(
            &format!("{CONTEST}/invitations/{{learner_id}}/confirm"),
            route(M::POST, Confirm),
        )
        .route(&format!("{CONTEST}/problems"), route(M::GET, Problems))
        .route(
            &format!("{CONTEST}/problems/{{problem_id}}"),
            route(M::GET, Problem),
        )
        .route(
            &format!("{CONTEST}/problems/{{problem_id}}/submissions"),
            route(M::POST, Submit),
        )
        .route(&format!("{CONTEST}/scoreboard"), route(M::GET, Scoreboard))
        .route(
            &format!("{CONTEST}/scoreboard/replay"),
            route(M::GET, ScoreboardReplay),
        )
        .route(
            &format!("{CONTEST}/scoreboard.csv"),
            route(M::GET, ScoreboardCsv),
        )
        .route(&format!("{CONTEST}/virtual"), route(M::GET, VirtualGet))
        .route(
            &format!("{CONTEST}/virtual/start"),
            route(M::POST, VirtualStart),
        )
        .route(&format!("{CONTEST}/unfreeze"), route(M::POST, Unfreeze))
        .route(&format!("{CONTEST}/rejudge"), route(M::POST, Rejudge))
        .route(
            &format!("{CONTEST}/teams"),
            route(M::GET.or(M::POST), Teams),
        )
        .route(&format!("{CONTEST}/teams/join"), route(M::POST, TeamJoin))
        .route(&format!("{CONTEST}/teams/leave"), route(M::POST, TeamLeave))
        .route(
            &format!("{CONTEST}/hacks"),
            route(M::GET.or(M::POST), Hacks),
        )
        .route(
            &format!("{CONTEST}/hacks/targets"),
            route(M::GET, HackTargets),
        )
        .route(
            &format!("{CONTEST}/appeals"),
            route(M::GET.or(M::POST), Appeals),
        )
        .route(
            &format!("{CONTEST}/appeals/{{appeal_id}}/resolve"),
            route(M::POST, AppealResolve),
        )
        .route(
            &format!("{CONTEST}/clarifications"),
            route(M::GET.or(M::POST), Clarifications),
        )
        .route(
            &format!("{CONTEST}/clarifications/{{clarification_id}}/reply"),
            route(M::POST, ClarificationReply),
        )
        .route_layer(middleware::from_fn(browser::no_store))
        .layer(DefaultBodyLimit::max(MAX_SOURCE_BYTES * 6 + 32768))
}

fn route(methods: MethodFilter, resource: Resource) -> MethodRouter<WebState> {
    on(
        methods,
        move |State(state): State<WebState>,
              path: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
              request: Request| async move {
            serve(state, resource, path, request).await.into_response()
        },
    )
}

async fn serve(
    state: WebState,
    resource: Resource,
    path: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
    request: Request,
) -> HttpResult<Response> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let uri = request.uri();
    let invalid = StatusCode::BAD_REQUEST;
    if !valid_escapes(uri.path()) || uri.query().is_some_and(|query| !valid_escapes(query)) {
        return Err(invalid);
    }
    let Path(mut path) = path.map_err(|_| invalid)?;
    let action = match resource {
        Resource::Directory if request.method() != Method::POST => {
            let Query(page) = Query::<DirectoryQuery>::try_from_uri(uri).map_err(|_| invalid)?;
            let limit = page.limit.unwrap_or(20);
            if !(1..=100).contains(&limit)
                || page
                    .after
                    .as_deref()
                    .is_some_and(|after| !valid_id(after, MAX_ID_BYTES))
            {
                return Err(invalid);
            }
            Action::List(page.after, limit)
        }
        Resource::HackTargets => {
            let contest = path
                .remove("contest_id")
                .filter(|id| valid_id(id, MAX_ID_BYTES))
                .ok_or(invalid)?;
            let Query(q) = Query::<HackTargetsQuery>::try_from_uri(uri).map_err(|_| invalid)?;
            if q.problem_id
                .as_deref()
                .is_some_and(|pid| !valid_id(pid, MAX_ID_BYTES))
            {
                return Err(invalid);
            }
            Action::Contest(contest, ContestAction::HackTargets(q.problem_id))
        }
        _ if uri.query().is_some() => return Err(invalid),
        Resource::Directory => Action::Publish(body::<PublishInput>(&state, request).await?),
        _ => {
            let mut take = |key| {
                path.remove(key)
                    .filter(|id| valid_id(id, MAX_ID_BYTES))
                    .ok_or(invalid)
            };
            let contest = take("contest_id")?;
            let action = match resource {
                Resource::Contest => ContestAction::Info,
                Resource::Rules => ContestAction::Rules,
                Resource::Register => ContestAction::Register,
                Resource::Invitations => ContestAction::Invitations,
                Resource::Confirm => ContestAction::Confirm(take("learner_id")?),
                Resource::Problems => ContestAction::Problems,
                Resource::Problem => ContestAction::Problem(take("problem_id")?),
                Resource::Submit => {
                    let problem = take("problem_id")?;
                    let mut keys = request.headers().get_all("idempotency-key").iter();
                    let key = keys
                        .next()
                        .and_then(|value| value.to_str().ok())
                        .filter(|value| {
                            keys.next().is_none()
                                && (1..=128).contains(&value.len())
                                && value
                                    .bytes()
                                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
                        })
                        .ok_or(invalid)?
                        .to_owned();
                    let input = body::<SubmissionInput>(&state, request).await?;
                    if input.source.len() > MAX_SOURCE_BYTES {
                        return Err(StatusCode::PAYLOAD_TOO_LARGE);
                    }
                    if input.source.trim().is_empty() || !valid_id(&input.revision, MAX_ID_BYTES) {
                        return Err(invalid);
                    }
                    ContestAction::Submit(problem, key, input)
                }
                Resource::Scoreboard => ContestAction::Scoreboard,
                Resource::ScoreboardReplay => ContestAction::ScoreboardReplay,
                Resource::ScoreboardCsv => ContestAction::ScoreboardCsv,
                Resource::VirtualGet => ContestAction::VirtualGet,
                Resource::VirtualStart => ContestAction::VirtualStart,
                Resource::Unfreeze => ContestAction::Unfreeze,
                Resource::Rejudge => {
                    let input = optional_body::<RejudgeContestInput>(&state, request).await?;
                    ContestAction::Rejudge(input)
                }
                Resource::Teams => {
                    if request.method() == Method::GET {
                        ContestAction::ListTeams
                    } else {
                        let input = body::<CreateTeamInput>(&state, request).await?;
                        ContestAction::CreateTeam(input)
                    }
                }
                Resource::TeamJoin => {
                    let input = body::<JoinTeamInput>(&state, request).await?;
                    ContestAction::JoinTeam(input)
                }
                Resource::TeamLeave => ContestAction::LeaveTeam,
                Resource::Hacks => {
                    if request.method() == Method::GET {
                        ContestAction::ListHacks
                    } else {
                        let input = body::<CreateHackInput>(&state, request).await?;
                        ContestAction::CreateHack(input)
                    }
                }
                Resource::Appeals => {
                    if request.method() == Method::GET {
                        ContestAction::ListAppeals
                    } else {
                        let input = body::<CreateAppealInput>(&state, request).await?;
                        ContestAction::CreateAppeal(input)
                    }
                }
                Resource::AppealResolve => {
                    let aid: i64 = take("appeal_id")?.parse().map_err(|_| invalid)?;
                    if aid <= 0 {
                        return Err(invalid);
                    }
                    let input = body::<ResolveAppealInput>(&state, request).await?;
                    ContestAction::ResolveAppeal(aid, input)
                }
                Resource::Clarifications => {
                    if request.method() == Method::GET {
                        ContestAction::ListClarifications
                    } else {
                        let input = body::<CreateClarificationInput>(&state, request).await?;
                        ContestAction::CreateClarification(input)
                    }
                }
                Resource::ClarificationReply => {
                    let cid: i64 = take("clarification_id")?.parse().map_err(|_| invalid)?;
                    if cid <= 0 {
                        return Err(invalid);
                    }
                    let input = body::<ReplyClarificationInput>(&state, request).await?;
                    ContestAction::ReplyClarification(cid, input)
                }
                Resource::Directory | Resource::HackTargets => unreachable!(),
            };
            Action::Contest(contest, action)
        }
    };
    if let Action::Contest(ref contest_id, ContestAction::Scoreboard) = action {
        if state.cache.is_enabled() {
            let cid = contest_id.clone();
            let cache_key = state
                .browser
                .dispatch_authenticated(&token, move |store, actor| {
                    store.contest_scoreboard_cache_key(actor, &cid)
                })
                .await?;
            let Some(redis_key) = cache_key else {
                return Ok(StatusCode::NOT_FOUND.into_response());
            };
            if let Some(cached) = state.cache.get_json::<serde_json::Value>(&redis_key).await {
                return Ok(Json(cached).into_response());
            }
            let cid = contest_id.clone();
            let board = state
                .browser
                .dispatch_authenticated(&token, move |store, actor| {
                    store.contest_scoreboard(actor, &cid)
                })
                .await?;
            let Some(board) = board else {
                return Ok(StatusCode::NOT_FOUND.into_response());
            };
            let value =
                serde_json::to_value(&board).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            state
                .cache
                .set_json(&redis_key, &value, Duration::from_secs(3))
                .await;
            return Ok(Json(value).into_response());
        }
    }
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| action.run(store, actor))
        .await
}

async fn body<T: DeserializeOwned>(state: &WebState, request: Request) -> HttpResult<T> {
    tokio::time::timeout(
        Duration::from_secs(10),
        Json::<T>::from_request(request, state),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map(|Json(value)| value)
    .map_err(|error| match error.status() {
        StatusCode::UNPROCESSABLE_ENTITY => StatusCode::BAD_REQUEST,
        status => status,
    })
}

async fn optional_body<T: DeserializeOwned + Default>(
    state: &WebState,
    request: Request,
) -> HttpResult<T> {
    let bytes = tokio::time::timeout(
        Duration::from_secs(10),
        axum::body::Bytes::from_request(request, state),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map_err(|error| error.status())?;
    if bytes.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(T::default());
    }
    serde_json::from_slice(&bytes).map_err(|_| StatusCode::BAD_REQUEST)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HackTargetsQuery {
    problem_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateTeamInput {
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JoinTeamInput {
    invite_code: String,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RejudgeContestInput {
    #[serde(default)]
    problem_id: Option<String>,
    #[serde(default)]
    submission_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateHackInput {
    target_submission_id: String,
    hack_input: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateAppealInput {
    submission_id: String,
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResolveAppealInput {
    decision: String,
    ruling_note: String,
    #[serde(default)]
    trigger_rejudge: bool,
}

fn default_team_size_max() -> u8 {
    1
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateClarificationInput {
    #[serde(default)]
    problem_id: Option<String>,
    question: String,
    #[serde(default)]
    is_announcement: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplyClarificationInput {
    answer: String,
    #[serde(default = "default_public_reply")]
    is_public: bool,
}

fn default_public_reply() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DirectoryQuery {
    after: Option<String>,
    limit: Option<u16>,
}

fn default_auto_unfreeze() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PublishInput {
    contest_id: String,
    title: Option<String>,
    starts_at: i64,
    ends_at: i64,
    freeze_at: Option<i64>,
    #[serde(default)]
    format: FormatInput,
    #[serde(default)]
    registration_opens_at: i64,
    registration_closes_at: Option<i64>,
    #[serde(default)]
    spectator_scoreboard: bool,
    #[serde(default = "default_team_size_max")]
    team_size_max: u8,
    #[serde(default)]
    allow_hacks: bool,
    #[serde(default = "default_auto_unfreeze")]
    auto_unfreeze: bool,
    problems: Vec<ProblemInput>,
    #[serde(default)]
    eligibility: EligibilityInput,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "UPPERCASE")]
enum FormatInput {
    #[default]
    Acm,
    Ioi,
    Oi,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProblemInput {
    problem_id: String,
    revision: String,
}

#[derive(Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum EligibilityInput {
    #[default]
    Open,
    Restricted {
        roster: Option<RosterInput>,
        #[serde(default)]
        invited_students: Vec<String>,
    },
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum RosterInput {
    School {
        school_id: String,
        academic_year: u32,
    },
    Grade {
        school_id: String,
        academic_year: u32,
        grade: u8,
    },
    Class {
        school_id: String,
        academic_year: u32,
        grade: u8,
        class_label: String,
    },
}

enum Audience {
    School(String, u32),
    Grade(RosterScope),
    Class(RosterScope, ClassLabel),
}

impl TryFrom<RosterInput> for Audience {
    type Error = ContestError;

    fn try_from(input: RosterInput) -> std::result::Result<Self, Self::Error> {
        let invalid = ContestError::Invalid("invalid contest roster");
        let (school_id, academic_year, grade, class) = match input {
            RosterInput::School {
                school_id,
                academic_year,
            } => (school_id, academic_year, None, None),
            RosterInput::Grade {
                school_id,
                academic_year,
                grade,
            } => (school_id, academic_year, Some(grade), None),
            RosterInput::Class {
                school_id,
                academic_year,
                grade,
                class_label,
            } => (school_id, academic_year, Some(grade), Some(class_label)),
        };
        if !valid_id(&school_id, MAX_ID_BYTES) || academic_year == 0 {
            return Err(invalid);
        }
        let Some(grade) = grade else {
            return Ok(Self::School(school_id, academic_year));
        };
        let scope = RosterScope {
            school_id,
            academic_year,
            grade: Grade::try_from(grade)
                .map_err(|_| ContestError::Invalid("invalid contest roster grade"))?,
        };
        Ok(match class {
            Some(label) => Self::Class(scope, label.parse().map_err(|_| invalid)?),
            None => Self::Grade(scope),
        })
    }
}

impl Audience {
    fn borrow(&self) -> ContestRosterAudience<'_> {
        match self {
            Self::School(school_id, academic_year) => ContestRosterAudience::School {
                school_id,
                academic_year: *academic_year,
            },
            Self::Grade(scope) => ContestRosterAudience::Grade(scope),
            Self::Class(scope, label) => ContestRosterAudience::Class(scope, *label),
        }
    }
}

impl PublishInput {
    fn publish(self, store: &mut Store, actor: &Principal) -> Result<Option<ContestInfo>> {
        if !valid_id(&self.contest_id, MAX_ID_BYTES)
            || self
                .title
                .as_deref()
                .is_some_and(|title| !valid_id(title, 256))
            || self.problems.iter().any(|problem| {
                !valid_id(&problem.problem_id, MAX_ID_BYTES)
                    || !valid_id(&problem.revision, MAX_ID_BYTES)
            })
        {
            return Err(ContestError::Invalid("invalid contest publication").into());
        }
        let problems: Vec<_> = self
            .problems
            .iter()
            .map(|problem| ContestProblem {
                problem_id: &problem.problem_id,
                revision: &problem.revision,
            })
            .collect();
        let (eligible, audience, invited) = match self.eligibility {
            EligibilityInput::Open => (false, None, Vec::new()),
            EligibilityInput::Restricted {
                roster,
                invited_students,
            } => {
                if invited_students
                    .iter()
                    .any(|id| !valid_id(id, MAX_ID_BYTES))
                {
                    return Err(ContestError::Invalid("invalid contest invitation").into());
                }
                (
                    true,
                    roster.map(Audience::try_from).transpose()?,
                    invited_students,
                )
            }
        };
        let invited: Vec<_> = invited.iter().map(String::as_str).collect();
        let eligibility = if eligible {
            ContestEligibility::Restricted {
                roster: audience.as_ref().map(Audience::borrow),
                invited_students: &invited,
            }
        } else {
            ContestEligibility::Open
        };
        store.publish_contest_with_eligibility(
            actor,
            ContestDefinition {
                contest_id: &self.contest_id,
                starts_at: self.starts_at,
                ends_at: self.ends_at,
                freeze_at: self.freeze_at,
                problems: &problems,
            },
            ContestOptions {
                title: self.title.as_deref(),
                format: match self.format {
                    FormatInput::Acm => ContestFormat::Acm,
                    FormatInput::Ioi => ContestFormat::Ioi,
                    FormatInput::Oi => ContestFormat::Oi,
                },
                registration_opens_at: self.registration_opens_at,
                registration_closes_at: self.registration_closes_at,
                spectator_scoreboard: self.spectator_scoreboard,
                team_size_max: self.team_size_max,
                allow_hacks: self.allow_hacks,
                auto_unfreeze: self.auto_unfreeze,
            },
            eligibility,
        )?;
        store.contest_info(actor, &self.contest_id)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SubmissionInput {
    revision: String,
    language: String,
    source: String,
}

enum Action {
    List(Option<String>, u16),
    Publish(PublishInput),
    Contest(String, ContestAction),
}

enum ContestAction {
    Info,
    Rules,
    Register,
    Invitations,
    Confirm(String),
    Problems,
    Problem(String),
    Submit(String, String, SubmissionInput),
    Scoreboard,
    ScoreboardReplay,
    ScoreboardCsv,
    VirtualGet,
    VirtualStart,
    Unfreeze,
    Rejudge(RejudgeContestInput),
    ListTeams,
    CreateTeam(CreateTeamInput),
    JoinTeam(JoinTeamInput),
    LeaveTeam,
    ListHacks,
    HackTargets(Option<String>),
    CreateHack(CreateHackInput),
    ListAppeals,
    CreateAppeal(CreateAppealInput),
    ResolveAppeal(i64, ResolveAppealInput),
    ListClarifications,
    CreateClarification(CreateClarificationInput),
    ReplyClarification(i64, ReplyClarificationInput),
}

impl Action {
    fn run(self, store: &mut Store, actor: &Principal) -> Result<Response> {
        let result = match self {
            Self::List(after, limit) => {
                Ok(Json(store.contests(actor, after.as_deref(), limit)?).into_response())
            }
            Self::Publish(input) if actor.role() == Role::Teacher => {
                input.publish(store, actor).map(found)
            }
            Self::Publish(_) => Ok(StatusCode::FORBIDDEN.into_response()),
            Self::Contest(contest, action) => action.run(store, actor, &contest),
        };
        match result {
            Err(error) => {
                if let Some(ae) = error.downcast_ref::<ContestAdvancedError>() {
                    let (status, code) = match ae {
                        ContestAdvancedError::Forbidden => (StatusCode::FORBIDDEN, "forbidden"),
                        ContestAdvancedError::NotFound => (StatusCode::NOT_FOUND, "not_found"),
                        ContestAdvancedError::InvalidInput(c) => (StatusCode::BAD_REQUEST, *c),
                        ContestAdvancedError::Conflict(c) => (StatusCode::CONFLICT, *c),
                    };
                    let mut resp = status.into_response();
                    resp.extensions_mut()
                        .insert(super::api_errors::ErrorCode(code));
                    return Ok(resp);
                }
                if let Some(ce) = error.downcast_ref::<ClarificationError>() {
                    let status = match ce {
                        ClarificationError::NotFound => StatusCode::NOT_FOUND,
                        ClarificationError::Forbidden => StatusCode::FORBIDDEN,
                        ClarificationError::InvalidInput => StatusCode::BAD_REQUEST,
                    };
                    return Ok(status.into_response());
                }
                if let Some(ve) =
                    error.downcast_ref::<codenexus_core::runtime::store::VirtualContestError>()
                {
                    use codenexus_core::runtime::store::VirtualContestError;
                    let status = match ve {
                        VirtualContestError::NotFound => StatusCode::NOT_FOUND,
                        VirtualContestError::Forbidden => StatusCode::FORBIDDEN,
                        VirtualContestError::ContestNotEnded => StatusCode::CONFLICT,
                    };
                    return Ok(status.into_response());
                }
                let status = match error.downcast_ref::<ContestError>() {
                    Some(ContestError::Invalid(_)) => StatusCode::BAD_REQUEST,
                    Some(ContestError::AccessDenied(_)) => StatusCode::NOT_FOUND,
                    Some(ContestError::Conflict(_)) => StatusCode::CONFLICT,
                    None => return Err(error),
                };
                Ok(status.into_response())
            }
            result => result,
        }
    }
}

impl ContestAction {
    fn run(self, store: &mut Store, actor: &Principal, contest: &str) -> Result<Response> {
        match &self {
            Self::Invitations | Self::Confirm(_) | Self::Unfreeze => {
                if actor.role() != Role::Teacher {
                    return Ok(StatusCode::FORBIDDEN.into_response());
                }
                if !store
                    .contest_info(actor, contest)?
                    .is_some_and(|info| info.organizer)
                {
                    return Ok(StatusCode::NOT_FOUND.into_response());
                }
            }
            Self::Register | Self::Submit(_, _, _) if actor.role() != Role::Student => {
                return Ok(StatusCode::FORBIDDEN.into_response());
            }
            _ => {}
        }
        Ok(match self {
            Self::Info => found(store.contest_info(actor, contest)?),
            Self::Rules => found(store.contest_info(actor, contest)?.map(|info| info.rules)),
            Self::Register => match store.contest_info(actor, contest)? {
                Some(_) => {
                    store.register_contest(actor, contest)?;
                    StatusCode::NO_CONTENT.into_response()
                }
                _ => StatusCode::NOT_FOUND.into_response(),
            },
            Self::Invitations => {
                Json(json!({ "invitations": store.pending_contest_invitations(actor, contest)? }))
                    .into_response()
            }
            Self::Confirm(learner) => {
                store.confirm_contest_invitation(actor, contest, &learner)?;
                StatusCode::NO_CONTENT.into_response()
            }
            Self::Problems => {
                let problems = store.contest_problems(actor, contest)?;
                if problems.is_empty() {
                    StatusCode::NOT_FOUND.into_response()
                } else {
                    Json(json!({ "problems": problems })).into_response()
                }
            }
            Self::Problem(problem) => found(store.scoped_problem(
                actor,
                &SubmissionContext::Contest {
                    contest_id: contest.to_owned(),
                },
                &problem,
            )?),
            Self::Submit(problem, key, input) => {
                submit(store, actor, contest, &problem, &key, input)?
            }
            Self::Scoreboard => found(store.contest_scoreboard(actor, contest)?),
            Self::ScoreboardReplay => {
                Json(store.contest_scoreboard_replay(actor, contest)?).into_response()
            }
            Self::ScoreboardCsv => {
                let Some(sb) = store.contest_scoreboard(actor, contest)? else {
                    return Ok(StatusCode::NOT_FOUND.into_response());
                };
                if sb.hidden {
                    let mut resp = StatusCode::CONFLICT.into_response();
                    resp.extensions_mut()
                        .insert(super::api_errors::ErrorCode("oi_results_hidden"));
                    return Ok(resp);
                }
                let probs = store.contest_problems(actor, contest)?;
                let is_ioi = sb
                    .rows
                    .first()
                    .is_some_and(|r| r.total_basis_points.is_some());
                let csv_cell = |raw: &str| -> String {
                    let safe = if raw.starts_with(['=', '+', '-', '@', '\t', '\r']) {
                        format!("'{raw}")
                    } else {
                        raw.to_owned()
                    };
                    if safe.contains([',', '"', '\n', '\r']) {
                        format!("\"{}\"", safe.replace('"', "\"\""))
                    } else {
                        safe
                    }
                };
                let mut out = String::from("\u{FEFF}Rank,Entrant,");
                out.push_str(if is_ioi {
                    "Score,BasisPoints"
                } else {
                    "Solved,Penalty"
                });
                for (i, p) in probs.iter().enumerate() {
                    let letter = char::from(b'A' + (i as u8 % 26));
                    out.push(',');
                    out.push_str(&csv_cell(&format!("{letter} ({})", p.problem_id)));
                }
                out.push('\n');
                for row in &sb.rows {
                    out.push_str(&row.rank.to_string());
                    out.push(',');
                    out.push_str(&csv_cell(
                        row.team_name.as_deref().unwrap_or(&row.learner_id),
                    ));
                    out.push(',');
                    if is_ioi {
                        let bp = row.total_basis_points.unwrap_or(0);
                        out.push_str(&format!("{:.2},{bp}", bp as f64 / 100.0));
                    } else {
                        out.push_str(&format!("{},{}", row.solved, row.penalty_minutes));
                    }
                    for p in &probs {
                        out.push(',');
                        if is_ioi {
                            let val = row
                                .problem_basis_points
                                .as_ref()
                                .and_then(|m| m.get(&p.problem_id))
                                .map(|bp| format!("{:.2}", f64::from(*bp) / 100.0))
                                .unwrap_or_default();
                            out.push_str(&val);
                        } else {
                            let val = row
                                .problem_results
                                .as_ref()
                                .and_then(|m| m.get(&p.problem_id))
                                .map(|st| {
                                    if st.solved {
                                        let tries = if st.wrong_attempts > 0 {
                                            format!("+{}", st.wrong_attempts)
                                        } else {
                                            "+".to_owned()
                                        };
                                        let fb = if st.first_blood { " [FB]" } else { "" };
                                        format!("{tries} ({}m){fb}", st.solve_minutes.unwrap_or(0))
                                    } else {
                                        format!("-{}", st.wrong_attempts)
                                    }
                                })
                                .unwrap_or_default();
                            out.push_str(&csv_cell(&val));
                        }
                    }
                    out.push('\n');
                }
                (
                    [
                        (axum::http::header::CONTENT_TYPE, "text/csv; charset=utf-8"),
                        (
                            axum::http::header::CONTENT_DISPOSITION,
                            "attachment; filename=\"contest-scoreboard.csv\"",
                        ),
                    ],
                    out,
                )
                    .into_response()
            }
            Self::VirtualGet => {
                let session = store.get_virtual_contest(actor, contest)?;
                Json(json!({ "session": session })).into_response()
            }
            Self::VirtualStart => {
                let session = store.start_virtual_contest(actor, contest)?;
                (StatusCode::CREATED, Json(json!({ "session": session }))).into_response()
            }
            Self::Unfreeze => {
                store.unfreeze_contest(actor, contest)?;
                StatusCode::NO_CONTENT.into_response()
            }
            Self::Rejudge(input) => {
                let res = store.rejudge_contest_submissions(
                    actor,
                    contest,
                    input.problem_id.as_deref(),
                    input.submission_id.as_deref(),
                )?;
                Json(res).into_response()
            }
            Self::ListTeams => Json(store.list_contest_teams(actor, contest)?).into_response(),
            Self::CreateTeam(input) => {
                let team = store.create_contest_team(actor, contest, &input.name)?;
                (StatusCode::CREATED, Json(team)).into_response()
            }
            Self::JoinTeam(input) => {
                let team = store.join_contest_team(actor, contest, &input.invite_code)?;
                Json(team).into_response()
            }
            Self::LeaveTeam => {
                store.leave_contest_team(actor, contest)?;
                StatusCode::NO_CONTENT.into_response()
            }
            Self::ListHacks => {
                let hacks = store.list_contest_hacks(actor, contest)?;
                Json(json!({ "hacks": hacks })).into_response()
            }
            Self::HackTargets(problem_filter) => {
                let targets =
                    store.list_hackable_targets(actor, contest, problem_filter.as_deref())?;
                Json(json!({ "targets": targets })).into_response()
            }
            Self::CreateHack(input) => {
                let hack = store.submit_contest_hack(
                    actor,
                    contest,
                    &input.target_submission_id,
                    &input.hack_input,
                )?;
                (StatusCode::ACCEPTED, Json(hack)).into_response()
            }
            Self::ListAppeals => {
                let appeals = store.list_contest_appeals(actor, contest)?;
                Json(json!({ "appeals": appeals })).into_response()
            }
            Self::CreateAppeal(input) => {
                let appeal = store.create_contest_appeal(
                    actor,
                    contest,
                    &input.submission_id,
                    &input.reason,
                )?;
                (StatusCode::CREATED, Json(appeal)).into_response()
            }
            Self::ResolveAppeal(aid, input) => {
                let appeal = store.resolve_contest_appeal(
                    actor,
                    contest,
                    aid,
                    &input.decision,
                    &input.ruling_note,
                    input.trigger_rejudge,
                )?;
                Json(appeal).into_response()
            }
            Self::ListClarifications => {
                let items = store.list_contest_clarifications(actor, contest)?;
                Json(json!({ "clarifications": items })).into_response()
            }
            Self::CreateClarification(input) => {
                let item = store.create_contest_clarification(
                    actor,
                    contest,
                    input.problem_id.as_deref(),
                    &input.question,
                    input.is_announcement,
                )?;
                (StatusCode::CREATED, Json(item)).into_response()
            }
            Self::ReplyClarification(cid, input) => {
                let item = store.reply_contest_clarification(
                    actor,
                    contest,
                    cid,
                    &input.answer,
                    input.is_public,
                )?;
                Json(item).into_response()
            }
        })
    }
}

fn submit(
    store: &mut Store,
    actor: &Principal,
    contest: &str,
    problem: &str,
    key: &str,
    input: SubmissionInput,
) -> Result<Response> {
    let Some(language) = Language::from_id(input.language.as_str()) else {
        return Ok(language_disabled());
    };
    Ok(
        match store.submit_contest(
            actor,
            contest,
            problem,
            &input.revision,
            key,
            language,
            &input.source,
        )? {
            ContestSubmissionReceipt::Queued {
                id,
                received_at_us,
                official,
            } => (
                StatusCode::ACCEPTED,
                Json(json!({
                    "submission_id": id,
                    "received_at_us": received_at_us,
                    "official": official,
                })),
            )
                .into_response(),
            ContestSubmissionReceipt::NotFound => StatusCode::NOT_FOUND.into_response(),
            ContestSubmissionReceipt::Conflict => StatusCode::CONFLICT.into_response(),
            ContestSubmissionReceipt::Invalid => StatusCode::BAD_REQUEST.into_response(),
            ContestSubmissionReceipt::LanguageDisabled => language_disabled(),
        },
    )
}

fn found<T: serde::Serialize>(result: Option<T>) -> Response {
    match result {
        Some(value) => Json(value).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}
