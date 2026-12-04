use super::{Insight, InsightInput, InsightProvider, ProviderError};
use reqwest::blocking::Client;
use reqwest::header::{HeaderValue, AUTHORIZATION};
use reqwest::{redirect, Url};
use serde::Deserialize;
use serde_json::json;
use std::io::Read;
use std::time::Duration;

const MAX_RESPONSE_BYTES: u64 = 64 * 1024;
const SYSTEM_PROMPT: &str = "You are analyzing aggregate classroom practice data. Return only a JSON object with an insights array of one to five objects. Each object has observation, teaching_action, and evidence_ids (one to five listed tag evidence IDs). Keep text concise and concrete. problem_count counts assigned problems including unattempted problems. learner_count counts observed learners and learner_problem_count counts distinct observed learner and problem pairs. passed_learner_problem_count counts those pairs with at least one passing attempt. attempt_count includes retries. A problem can have multiple tags. Distinguish assignment distribution from observed activity; do not infer ability, causality, or cohort coverage from these counts.";

pub struct OpenAiProvider {
    client: Client,
    endpoint: Url,
    model: String,
    authorization: Option<HeaderValue>,
}

impl OpenAiProvider {
    /// Accepts the full Chat Completions URL. Credentials are only sent to this
    /// endpoint over HTTPS, or to HTTP loopback for local providers.
    pub fn new(
        endpoint: &str,
        model: &str,
        api_key: Option<&str>,
        timeout: Duration,
    ) -> Result<Self, ProviderError> {
        let endpoint = Url::parse(endpoint).map_err(|_| ProviderError::InvalidConfiguration)?;
        let local = matches!(
            endpoint.host_str(),
            Some("localhost" | "127.0.0.1" | "[::1]")
        );
        if !(endpoint.scheme() == "https" || (endpoint.scheme() == "http" && local))
            || endpoint.host_str().is_none()
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
            || model.trim().is_empty()
            || timeout.is_zero()
        {
            return Err(ProviderError::InvalidConfiguration);
        }
        let authorization = api_key
            .map(|key| {
                if key.trim().is_empty() {
                    return Err(ProviderError::InvalidConfiguration);
                }
                let mut value = HeaderValue::from_str(&format!("Bearer {key}"))
                    .map_err(|_| ProviderError::InvalidConfiguration)?;
                value.set_sensitive(true);
                Ok(value)
            })
            .transpose()?;
        let client = Client::builder()
            .timeout(timeout)
            .redirect(redirect::Policy::none())
            .no_proxy()
            .build()
            .map_err(|_| ProviderError::InvalidConfiguration)?;
        Ok(Self {
            client,
            endpoint,
            model: model.to_owned(),
            authorization,
        })
    }
}

#[derive(Deserialize)]
struct ChatResponse {
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    finish_reason: Option<String>,
    message: Message,
}

#[derive(Deserialize)]
struct Message {
    content: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InsightsResponse {
    insights: Vec<Insight>,
}

impl InsightProvider for OpenAiProvider {
    fn insights(&self, input: &InsightInput) -> Result<Vec<Insight>, ProviderError> {
        let aggregate = serde_json::to_string(input).map_err(|_| ProviderError::InvalidResponse)?;
        let mut request = self.client.post(self.endpoint.clone()).json(&json!({
            "model": self.model,
            "messages": [
                { "role": "system", "content": SYSTEM_PROMPT },
                { "role": "user", "content": aggregate },
            ],
            "max_tokens": 1500,
            "response_format": { "type": "json_object" },
        }));
        if let Some(authorization) = &self.authorization {
            request = request.header(AUTHORIZATION, authorization.clone());
        }
        let response = request.send().map_err(|error| {
            if error.is_timeout() {
                ProviderError::Timeout
            } else {
                ProviderError::Transport
            }
        })?;
        if !response.status().is_success() {
            return Err(ProviderError::HttpStatus(response.status().as_u16()));
        }
        let mut bytes = Vec::new();
        response
            .take(MAX_RESPONSE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| {
                let timeout = error.kind() == std::io::ErrorKind::TimedOut
                    || error
                        .get_ref()
                        .and_then(|inner| inner.downcast_ref::<reqwest::Error>())
                        .is_some_and(reqwest::Error::is_timeout);
                if timeout {
                    ProviderError::Timeout
                } else {
                    ProviderError::Transport
                }
            })?;
        if bytes.len() as u64 > MAX_RESPONSE_BYTES {
            return Err(ProviderError::InvalidResponse);
        }
        let response: ChatResponse =
            serde_json::from_slice(&bytes).map_err(|_| ProviderError::InvalidResponse)?;
        let choice = response
            .choices
            .first()
            .ok_or(ProviderError::InvalidResponse)?;
        if choice
            .finish_reason
            .as_deref()
            .is_some_and(|reason| reason != "stop")
        {
            return Err(ProviderError::InvalidResponse);
        }
        let content: InsightsResponse = serde_json::from_str(&choice.message.content)
            .map_err(|_| ProviderError::InvalidResponse)?;
        super::validate_insights(input, &content.insights)?;
        Ok(content.insights)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    fn serve(response: String) -> ProviderError {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut length = 0;
            let mut authorized = false;
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                let line = line.to_ascii_lowercase();
                if let Some(value) = line.strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                } else if line.trim() == "authorization: bearer fixture-key" {
                    authorized = true;
                }
                if line == "\r\n" {
                    break;
                }
            }
            assert!(authorized);
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            stream.write_all(response.as_bytes()).unwrap();
        });
        let provider = OpenAiProvider::new(
            &format!("http://{address}/v1/chat/completions"),
            "fixture",
            Some("fixture-key"),
            Duration::from_secs(3),
        )
        .unwrap();
        let input = InsightInput {
            enrollment: None,
            counts: Default::default(),
            tags: vec![],
        };
        let result = provider.insights(&input);
        server.join().unwrap();
        result.unwrap_err()
    }

    #[test]
    fn rejects_oversized_response_without_waiting_for_the_missing_bytes() {
        let body = " ".repeat(MAX_RESPONSE_BYTES as usize + 1);
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len() + 1
        );
        assert_eq!(serve(response), ProviderError::InvalidResponse);
    }

    #[test]
    fn reports_redirect_without_connecting_to_the_redirect_destination() {
        let target = TcpListener::bind("127.0.0.1:0").unwrap();
        let target_address = target.local_addr().unwrap();
        let response = format!(
            "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{target_address}/capture\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        assert_eq!(serve(response), ProviderError::HttpStatus(307));
        target.set_nonblocking(true).unwrap();
        assert_eq!(
            target.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}
