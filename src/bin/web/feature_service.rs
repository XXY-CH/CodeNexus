//! A feature shares its route table between embedded and standalone modes.
use std::{env, net::SocketAddr, time::Duration};

use axum::{
    extract::{FromRef, Request, State},
    http::{HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use codenexus_core::{identity::ct_eq, runtime::Result};
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;

use super::{
    api_errors, collaboration, community, homework, intelligence, optional_setting, personal,
    practice_experience, proxy::FeatureProxy, realtime, rosters, setting, socket, teaching,
    teaching_workflow, tracks, validate_secret_token, BrowserService, WebState,
};

#[derive(Clone)]
pub(super) struct FeatureState {
    pub browser: BrowserService,
    pub origin: HeaderValue,
}

impl FromRef<WebState> for FeatureState {
    fn from_ref(web: &WebState) -> Self {
        Self {
            browser: web.browser.clone(),
            origin: web.origin.clone(),
        }
    }
}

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
            Self::Community => "x-codenexus-community-token",
            Self::Learning => "x-codenexus-learning-token",
            Self::Teaching => "x-codenexus-teaching-token",
        }
    }

    pub(super) fn body_limit(self) -> usize {
        match self {
            Self::Community => 64 * 1024,
            Self::Learning => 128 * 1024,
            Self::Teaching => rosters::MAX_JSON,
        }
    }

    fn routes(self) -> Router<FeatureState> {
        match self {
            Self::Community => collaboration::router()
                .merge(community::discussions())
                .merge(realtime::user_events()),
            Self::Learning => practice_experience::learning_routes()
                .merge(personal::learning_routes())
                .merge(tracks::learning_routes())
                .merge(intelligence::learning_routes()),
            Self::Teaching => teaching_workflow::router()
                .merge(teaching::teaching_routes())
                .merge(rosters::teaching_routes())
                .merge(homework::teaching_routes()),
        }
        .layer(middleware::from_fn(api_errors::format_response))
    }

    fn endpoint(self) -> Result<(SocketAddr, HeaderValue)> {
        let default = match self {
            Self::Community => "127.0.0.1:8086",
            Self::Learning => "127.0.0.1:8087",
            Self::Teaching => "127.0.0.1:8088",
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

    pub(super) fn gateway_routes(self, web: &WebState) -> Result<Router<WebState>> {
        let router = self.routes().with_state(FeatureState::from_ref(web));
        // Gateway admission, site policy and API-key checks run before this layer.
        // A failed remote write is never replayed against the embedded handler.
        match self.configured_mode()? {
            "local" => Ok(router),
            "off" => Ok(router.route_layer(middleware::from_fn(unavailable))),
            "remote" => {
                let (addr, token) = self.endpoint()?;
                let proxy = FeatureProxy::new(self, addr, token, web.origin.clone());
                Ok(router.route_layer(middleware::from_fn_with_state(proxy, forward)))
            }
            _ => unreachable!("validated feature mode"),
        }
    }

    pub(super) async fn serve(self, origin: HeaderValue) -> Result<()> {
        let (addr, token) = self.endpoint()?;
        let auth = ServiceAuth {
            header: self.token_header(),
            digest: Sha256::digest(token.as_bytes()).into(),
        };
        let browser = BrowserService::new(
            &env::var(self.key("DATABASE_URL")).or_else(|_| env::var("CODENEXUS_DATABASE_URL"))?,
            setting(&self.key("STORE_WORKERS"), 4, 32)?,
            setting(&self.key("STORE_QUEUE"), 64, 4096)?,
            Duration::ZERO,
        )?;
        let router = self
            .routes()
            .layer(middleware::from_fn_with_state(auth, authorize))
            .route("/healthz", get(|| async { StatusCode::OK }))
            .with_state(FeatureState { browser, origin });
        axum::serve(TcpListener::bind(addr).await?, router)
            .with_graceful_shutdown(codenexus_core::runtime::shutdown_signal())
            .await?;
        Ok(())
    }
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

#[derive(Clone)]
struct ServiceAuth {
    header: &'static str,
    digest: [u8; 32],
}

async fn authorize(State(auth): State<ServiceAuth>, request: Request, next: Next) -> Response {
    let mut values = request.headers().get_all(auth.header).iter();
    let Some(token) = values.next() else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if values.next().is_some() || !ct_eq(&Sha256::digest(token.as_bytes()), &auth.digest) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    next.run(request).await
}
