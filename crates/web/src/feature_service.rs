//! Domain service routing between embedded (`local`), proxied (`remote`),
//! and disabled (`off`) modes.
//!
//! Community, Learning, and Teaching are independent Rust domain crates
//! (`codenexus-community`, `codenexus-learning`, `codenexus-teaching`) with
//! their own standalone binaries and single-writer PostgreSQL roles.

use std::{env, net::SocketAddr, time::Duration};

use axum::{
    extract::{Request, State},
    http::{HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    Router,
};
use codenexus_community::{
    http::{router as community_router, CommunityState},
    store::CommunityStore,
};
use codenexus_contracts::PRINCIPAL_HEADER;
use codenexus_core::runtime::{
    service::{encode_principal_header, ServicePool},
    Result,
};
use codenexus_learning::{
    http::{router as learning_router, LearningState},
    store::LearningStore,
};
use codenexus_teaching::{
    http::{router as teaching_router, TeachingState, MAX_ROSTER_JSON},
    store::TeachingStore,
};

use super::{
    api_errors, community, optional_setting, proxy::FeatureProxy, setting, socket,
    validate_secret_token, WebState,
};

#[derive(Clone, Copy)]
pub(super) enum Feature {
    Community,
    Learning,
    Teaching,
}

impl Feature {
    fn key(self, suffix: &str) -> String {
        let name = match self {
            Self::Community => "COMMUNITY",
            Self::Learning => "LEARNING",
            Self::Teaching => "TEACHING",
        };
        format!("CODENEXUS_{name}_{suffix}")
    }

    pub(super) fn token_header(self) -> &'static str {
        match self {
            Self::Community => codenexus_community::SERVICE_CONFIG.token_header,
            Self::Learning => codenexus_learning::SERVICE_CONFIG.token_header,
            Self::Teaching => codenexus_teaching::SERVICE_CONFIG.token_header,
        }
    }

    pub(super) fn body_limit(self) -> usize {
        match self {
            Self::Community => 64 * 1024,
            Self::Learning => 128 * 1024,
            Self::Teaching => MAX_ROSTER_JSON,
        }
    }

    fn endpoint(self) -> Result<(SocketAddr, HeaderValue)> {
        let default = match self {
            Self::Community => codenexus_community::SERVICE_CONFIG.default_addr,
            Self::Learning => codenexus_learning::SERVICE_CONFIG.default_addr,
            Self::Teaching => codenexus_teaching::SERVICE_CONFIG.default_addr,
        };
        let address_key = self.key("ADDR");
        let addr = socket(&address_key, default)?;
        if !addr.ip().is_loopback() || addr.port() == 0 {
            return Err(format!("{address_key} must be a loopback socket address").into());
        }
        let token_key = self.key("TOKEN");
        let token = env::var(&token_key)?;
        validate_secret_token(&token_key, &token)?;
        let mut token = HeaderValue::from_str(&token)?;
        token.set_sensitive(true);
        Ok((addr, token))
    }

    pub(super) fn configured_mode(self) -> Result<&'static str> {
        let mode = self.key("MODE");
        match optional_setting(&mode)?.as_deref() {
            None | Some("local") => Ok("local"),
            Some("off") => Ok("off"),
            Some("remote") => Ok("remote"),
            _ => Err(format!("{mode} must be local, remote or off").into()),
        }
    }

    fn build_router(
        self,
        local_db_url: Option<&str>,
        origin: HeaderValue,
    ) -> Result<Router<WebState>> {
        let router = match self {
            Self::Community => {
                let pool = match local_db_url {
                    Some(url) => ServicePool::<CommunityStore>::new(
                        "community-local",
                        url,
                        setting(&self.key("STORE_WORKERS"), 2, 32)?,
                        setting(&self.key("STORE_QUEUE"), 64, 4096)?,
                        Duration::ZERO,
                    )?,
                    None => ServicePool::disconnected(),
                };
                community_router::<WebState>(CommunityState { pool, origin })
            }
            Self::Learning => {
                let pool = match local_db_url {
                    Some(url) => ServicePool::<LearningStore>::new(
                        "learning-local",
                        url,
                        setting(&self.key("STORE_WORKERS"), 2, 32)?,
                        setting(&self.key("STORE_QUEUE"), 64, 4096)?,
                        Duration::ZERO,
                    )?,
                    None => ServicePool::disconnected(),
                };
                learning_router::<WebState>(LearningState { pool, origin })
            }
            Self::Teaching => {
                let pool = match local_db_url {
                    Some(url) => ServicePool::<TeachingStore>::new(
                        "teaching-local",
                        url,
                        setting(&self.key("STORE_WORKERS"), 2, 32)?,
                        setting(&self.key("STORE_QUEUE"), 64, 4096)?,
                        Duration::ZERO,
                    )?,
                    None => ServicePool::disconnected(),
                };
                teaching_router::<WebState>(TeachingState { pool, origin })
            }
        };
        Ok(router.layer(middleware::from_fn(api_errors::format_response)))
    }

    pub(super) fn gateway_routes(
        self,
        web: &WebState,
        core_db_url: &str,
    ) -> Result<Router<WebState>> {
        let mode = self.configured_mode()?;
        let local_url = if mode == "local" {
            Some(env::var(self.key("DATABASE_URL")).unwrap_or_else(|_| core_db_url.to_owned()))
        } else {
            None
        };
        let router = self.build_router(local_url.as_deref(), web.origin.clone())?;
        // Gateway admission, site policy and API-key checks run before this layer.
        // A failed remote write is never replayed against the embedded handler.
        let router = match mode {
            "local" => router.route_layer(middleware::from_fn_with_state(
                web.clone(),
                attach_gateway_principal,
            )),
            "off" => router.route_layer(middleware::from_fn(unavailable)),
            "remote" => {
                let (addr, token) = self.endpoint()?;
                let proxy =
                    FeatureProxy::new(self, addr, token, web.origin.clone(), web.browser.clone());
                router.route_layer(middleware::from_fn_with_state(proxy, forward))
            }
            _ => unreachable!("validated feature mode"),
        };
        if matches!(self, Self::Community) {
            Ok(router.route_layer(middleware::from_fn_with_state(
                web.clone(),
                invalidate_announcements_on_write,
            )))
        } else {
            Ok(router)
        }
    }

    pub(super) async fn serve(self, origin: HeaderValue) -> Result<()> {
        match self {
            Self::Community => codenexus_community::serve(origin).await,
            Self::Learning => codenexus_learning::serve(origin).await,
            Self::Teaching => codenexus_teaching::serve(origin).await,
        }
    }
}

async fn attach_gateway_principal(
    State(state): State<WebState>,
    mut request: Request,
    next: Next,
) -> Response {
    request.headers_mut().remove(PRINCIPAL_HEADER);
    if let Ok(token) =
        super::browser::authenticated_token(request.headers(), &state.origin, request.method())
    {
        let token = token.to_owned();
        if let Ok(Some(principal)) = state.browser.resolve_principal(&token).await {
            if let Some(encoded) = encode_principal_header(&principal) {
                request.headers_mut().insert(PRINCIPAL_HEADER, encoded);
            }
        }
    }
    next.run(request).await
}

async fn invalidate_announcements_on_write(
    State(state): State<WebState>,
    request: Request,
    next: Next,
) -> Response {
    let should_invalidate = matches!(*request.method(), Method::POST | Method::DELETE)
        && (request.uri().path().starts_with("/v2/ops/announcements")
            || request.uri().path().starts_with("/v2/scoped-announcements"));
    let response = next.run(request).await;
    if should_invalidate && response.status().is_success() {
        community::invalidate_announcements_cache(&state.cache).await;
    }
    response
}

async fn unavailable(_: Request, _: Next) -> Response {
    api_errors::formatted(StatusCode::SERVICE_UNAVAILABLE.into_response())
}

async fn forward(State(proxy): State<FeatureProxy>, request: Request, _: Next) -> Response {
    proxy
        .forward(request)
        .await
        .unwrap_or_else(|status| api_errors::formatted(status.into_response()))
}
