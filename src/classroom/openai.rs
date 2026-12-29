use super::{Insight, InsightInput, InsightProvider, ProviderError};
use crate::ai::{AiBackend, AiChatClient, AiOperation};
use serde::Deserialize;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

pub(crate) const MAX_RESPONSE_BYTES: u64 = 64 * 1024;
pub(crate) const SYSTEM_PROMPT: &str = "You are analyzing aggregate classroom practice data. Return only a JSON object with an insights array of one to five objects. Each object has observation, teaching_action, and evidence_ids (one to five listed tag evidence IDs). Keep text concise and concrete. problem_count counts assigned problems including unattempted problems. learner_count counts observed learners and learner_problem_count counts distinct observed learner and problem pairs. passed_learner_problem_count counts those pairs with at least one passing attempt. attempt_count includes retries. A problem can have multiple tags. Distinguish assignment distribution from observed activity; do not infer ability, causality, or cohort coverage from these counts.";

#[derive(Debug)]
pub struct OpenAiProvider(Box<dyn AiBackend>);

fn is_forbidden_ipv4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_documentation()
        || octets[0] == 0
        // Shared Address Space / CGNAT (100.64.0.0/10)
        || (octets[0] == 100 && (octets[1] & 0xc0) == 64)
        // Benchmarking (198.18.0.0/15)
        || (octets[0] == 198 && (octets[1] & 0xfe) == 18)
        // Reserved (240.0.0.0/4)
        || octets[0] >= 240
}

fn is_forbidden_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_forbidden_ipv4(v4);
    }
    let segments = ip.segments();
    // Deprecated IPv4-compatible addresses (::/96) and NAT64 well-known prefix (64:ff9b::/96)
    if (segments[0..6] == [0; 6] && ip != Ipv6Addr::LOCALHOST && !ip.is_unspecified())
        || segments[0..6] == [0x0064, 0xff9b, 0, 0, 0, 0]
    {
        let v4 = Ipv4Addr::new(
            (segments[6] >> 8) as u8,
            segments[6] as u8,
            (segments[7] >> 8) as u8,
            segments[7] as u8,
        );
        return is_forbidden_ipv4(v4);
    }
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        // Unique Local Addresses (fc00::/7)
        || (segments[0] & 0xfe00) == 0xfc00
        // Link-Local (fe80::/10) and deprecated Site-Local (fec0::/10)
        || (segments[0] & 0xffc0) == 0xfe80
        || (segments[0] & 0xffc0) == 0xfec0
        // Documentation (2001:db8::/32), Teredo (2001::/32), 6to4 (2002::/16), RFC 8215 NAT64 (64:ff9b:1::/48)
        || (segments[0] == 0x2001 && (segments[1] == 0x0db8 || segments[1] == 0x0000))
        || segments[0] == 0x2002
        || (segments[0] == 0x0064 && segments[1] == 0xff9b && segments[2] == 0x0001)
}

pub(crate) fn is_forbidden_remote_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_ipv4(v4),
        IpAddr::V6(v6) => is_forbidden_ipv6(v6),
    }
}

impl OpenAiProvider {
    pub fn new(
        endpoint: &str,
        model: &str,
        api_key: Option<&str>,
        timeout: Duration,
    ) -> Result<Self, ProviderError> {
        if api_key == Some("") {
            return Err(ProviderError::InvalidConfiguration);
        }
        Ok(Self(Box::new(AiChatClient::new(
            endpoint, model, api_key, timeout,
        )?)))
    }

    pub fn from_backend(client: Box<dyn AiBackend>) -> Self {
        Self(client)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InsightsResponse {
    insights: Vec<Insight>,
}

impl InsightProvider for OpenAiProvider {
    fn insights(&self, input: &InsightInput) -> Result<Vec<Insight>, ProviderError> {
        let payload = serde_json::to_value(input).map_err(|_| ProviderError::InvalidResponse)?;
        let raw = self.0.complete(AiOperation::Analysis, payload)?;
        let content: InsightsResponse =
            serde_json::from_str(&raw).map_err(|_| ProviderError::InvalidResponse)?;
        super::validate_insights(input, &content.insights)?;
        Ok(content.insights)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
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

    #[test]
    fn rejects_ssrf_metadata_private_and_insecure_endpoints() {
        for blocked in [
            "http://api.openai.com/v1/chat/completions",
            "https://169.254.169.254/latest/meta-data",
            "https://10.0.0.1/v1/chat/completions",
            "https://172.16.0.5/v1/chat/completions",
            "https://192.168.1.10/v1/chat/completions",
            "https://100.64.0.1/v1/chat/completions",
            "https://0.0.0.0/v1/chat/completions",
            "https://[fe80::1]/v1/chat/completions",
            "https://[fc00::1]/v1/chat/completions",
            "https://[::ffff:169.254.169.254]/latest/meta-data",
            "https://[::ffff:127.0.0.1]/v1/chat/completions",
            "https://metadata.google.internal/computeMetadata/v1/",
            "https://service.internal/v1/chat/completions",
            "https://printer.local/v1/chat/completions",
            "https://user:pass@api.example.com/v1/chat/completions",
            "https://api.example.com/v1/chat/completions?key=leak",
        ] {
            assert!(
                OpenAiProvider::new(blocked, "model", Some("secret"), Duration::from_secs(3))
                    .is_err(),
                "endpoint should be rejected: {blocked}"
            );
        }
        assert!(OpenAiProvider::new(
            "https://api.example.com/v1/chat/completions",
            "model",
            Some("super-secret-api-key"),
            Duration::from_secs(3),
        )
        .is_ok());
        assert!(OpenAiProvider::new(
            "http://127.0.0.1:18080/v1/chat/completions",
            "model",
            Some("local-key"),
            Duration::from_secs(3),
        )
        .is_ok());
        assert!(OpenAiProvider::new(
            "https://api.example.com/v1/chat/completions",
            "model",
            Some("bad\r\nkey"),
            Duration::from_secs(3),
        )
        .is_err());
    }

    #[test]
    fn debug_representation_redacts_api_key() {
        let provider = OpenAiProvider::new(
            "https://api.example.com/v1/chat/completions",
            "model",
            Some("sk-live-do-not-leak-12345"),
            Duration::from_secs(3),
        )
        .unwrap();
        let debug = format!("{provider:?}");
        assert!(!debug.contains("sk-live-do-not-leak-12345"));
        assert!(debug.contains("[REDACTED]"));
    }

    #[test]
    fn forbidden_remote_ip_classifier_covers_special_ranges() {
        assert!(is_forbidden_remote_ip("169.254.169.254".parse().unwrap()));
        assert!(is_forbidden_remote_ip("127.0.0.1".parse().unwrap()));
        assert!(is_forbidden_remote_ip("10.1.2.3".parse().unwrap()));
        assert!(is_forbidden_remote_ip("100.127.255.254".parse().unwrap()));
        assert!(is_forbidden_remote_ip("::ffff:10.0.0.1".parse().unwrap()));
        assert!(is_forbidden_remote_ip(
            "64:ff9b::169.254.169.254".parse().unwrap()
        ));
        assert!(is_forbidden_remote_ip("fd12:3456::1".parse().unwrap()));
        assert!(is_forbidden_remote_ip("fe80::1".parse().unwrap()));
        assert!(!is_forbidden_remote_ip("8.8.8.8".parse().unwrap()));
        assert!(!is_forbidden_remote_ip(
            "2606:4700:4700::1111".parse().unwrap()
        ));
    }
}
