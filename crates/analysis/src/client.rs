use crate::protocol as analysis;
use axum::http::StatusCode;
use reqwest::{Client, Url};
use std::{env, time::Duration};
use tokio::sync::SemaphorePermit;

const UNAVAILABLE: StatusCode = StatusCode::SERVICE_UNAVAILABLE;
const MAX_RESPONSE: usize = 1024 * 1024;

pub enum Backend {
    Local,
    Remote {
        client: Client,
        url: Url,
        token: String,
        budget: Duration,
    },
}

impl Backend {
    pub fn configured(setting: Result<String, env::VarError>) -> Result<Self, StatusCode> {
        let mode = match setting {
            Err(env::VarError::NotPresent) => None,
            value => Some(value.map_err(|_| UNAVAILABLE)?),
        };
        match mode.as_deref() {
            None | Some("local") => Ok(Self::Local),
            Some("off") => Err(UNAVAILABLE),
            Some("remote") => {
                let base = env::var("CODENEXUS_ANALYSIS_URL").map_err(|_| UNAVAILABLE)?;
                let url = Url::parse(&base).map_err(|_| UNAVAILABLE)?;
                if !matches!(url.scheme(), "http" | "https")
                    || !url.username().is_empty()
                    || url.password().is_some()
                    || url.path() != "/"
                    || url.query().is_some()
                    || url.fragment().is_some()
                {
                    return Err(UNAVAILABLE);
                }
                Self::remote(
                    url,
                    analysis::token().map_err(|_| UNAVAILABLE)?,
                    analysis::timeout().map_err(|_| UNAVAILABLE)?,
                )
            }
            _ => Err(UNAVAILABLE),
        }
    }

    pub fn remote(url: Url, token: String, budget: Duration) -> Result<Self, StatusCode> {
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(budget)
            .build()
            .map_err(|_| UNAVAILABLE)?;
        Ok(Self::Remote {
            client,
            url,
            token,
            budget,
        })
    }

    pub async fn run<J: analysis::Job>(
        &self,
        input: J,
        permit: SemaphorePermit<'static>,
    ) -> Result<J::Output, StatusCode> {
        match self {
            Self::Local => tokio::task::spawn_blocking(move || {
                let _permit = permit;
                input.compute(None).ok_or(UNAVAILABLE)
            })
            .await
            .map_err(|_| UNAVAILABLE)?,
            Self::Remote {
                client,
                url,
                token,
                budget,
            } => {
                let _permit = permit;
                tokio::time::timeout(*budget, remote(input, client, url, token))
                    .await
                    .map_err(|_| UNAVAILABLE)?
            }
        }
    }
}

async fn remote<J: analysis::Job>(
    input: J,
    client: &Client,
    url: &Url,
    token: &str,
) -> Result<J::Output, StatusCode> {
    if !input.valid() {
        return Err(UNAVAILABLE);
    }
    let body = serde_json::to_vec(&input).map_err(|_| UNAVAILABLE)?;
    if body.len() > J::BODY_LIMIT {
        return Err(UNAVAILABLE);
    }
    let mut endpoint = url.clone();
    endpoint.set_path(J::PATH);
    let mut response = client
        .post(endpoint)
        .bearer_auth(token)
        .header("Content-Type", "application/json")
        .body(body)
        .send()
        .await
        .map_err(|_| UNAVAILABLE)?;
    if response.status() != StatusCode::OK {
        return Err(UNAVAILABLE);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| UNAVAILABLE)? {
        if chunk.len() > MAX_RESPONSE - bytes.len() {
            return Err(UNAVAILABLE);
        }
        bytes.extend_from_slice(&chunk);
    }
    let report = serde_json::from_slice(&bytes).map_err(|_| UNAVAILABLE)?;
    input
        .matches_report(&report)
        .then_some(report)
        .ok_or(UNAVAILABLE)
}
