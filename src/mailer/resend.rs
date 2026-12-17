//! Resend through its REST API (no SDK).

use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use serde_json::json;

use super::Mailer;

const DEFAULT_BASE_URL: &str = "https://api.resend.com";

pub struct ResendMailer {
    client: reqwest::Client,
    api_key: String,
    from: String,
    base_url: String,
}

impl std::fmt::Debug for ResendMailer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResendMailer")
            .field("api_key", &"<redacted>")
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

impl ResendMailer {
    pub fn new(api_key: String, from: String) -> Self {
        Self::with_base_url(api_key, from, DEFAULT_BASE_URL.into())
    }

    fn with_base_url(api_key: String, from: String, base_url: String) -> Self {
        Self {
            client: reqwest::Client::new(),
            api_key,
            from,
            base_url,
        }
    }
}

#[async_trait]
impl Mailer for ResendMailer {
    async fn send(&self, to: &str, subject: &str, html: &str, text: &str) -> Result<()> {
        let resp = self
            .client
            .post(format!("{}/emails", self.base_url))
            .bearer_auth(&self.api_key)
            .json(&json!({
                "from": self.from,
                "to": [to],
                "subject": subject,
                "html": html,
                "text": text,
            }))
            .send()
            .await
            .map_err(|e| e.without_url())
            .context("no se pudo contactar a Resend")?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            bail!("Resend respondió HTTP {}: {}", status.as_u16(), body.trim());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// One-shot HTTP server: records the raw request, answers `status` with `body`.
    async fn serve_once(status: u16, body: &'static str) -> (String, Arc<Mutex<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let captured = Arc::new(Mutex::new(String::new()));
        let sink = captured.clone();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = sock.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&data).to_string();
                if let Some(pos) = text.find("\r\n\r\n") {
                    let len = text[..pos]
                        .lines()
                        .find_map(|l| {
                            l.to_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if data.len() >= pos + 4 + len {
                        break;
                    }
                }
            }
            *sink.lock().unwrap() = String::from_utf8_lossy(&data).to_string();
            let resp = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        });
        (base, captured)
    }

    #[tokio::test]
    async fn sends_authenticated_json_to_the_emails_endpoint() {
        let (base, captured) = serve_once(200, r#"{"id":"abc"}"#).await;
        let m = ResendMailer::with_base_url("re_test_key".into(), "from@example.com".into(), base);
        m.send("to@example.com", "Asunto", "<b>hi</b>", "hi")
            .await
            .unwrap();

        let raw = captured.lock().unwrap().clone();
        assert!(raw.starts_with("POST /emails "), "{raw}");
        assert!(raw
            .to_lowercase()
            .contains("authorization: bearer re_test_key"));
        let body: serde_json::Value =
            serde_json::from_str(raw.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(body["from"], "from@example.com");
        assert_eq!(body["to"][0], "to@example.com");
        assert_eq!(body["subject"], "Asunto");
        assert_eq!(body["html"], "<b>hi</b>");
        assert_eq!(body["text"], "hi");
    }

    #[tokio::test]
    async fn api_errors_include_status_but_not_the_key() {
        let (base, _) = serve_once(422, r#"{"message":"invalid from"}"#).await;
        let m = ResendMailer::with_base_url("re_secret_key".into(), "bad".into(), base);
        let e = m.send("to@example.com", "s", "h", "t").await.unwrap_err();
        let msg = format!("{e:#}");
        assert!(msg.contains("422") && msg.contains("invalid from"), "{msg}");
        assert!(!msg.contains("re_secret_key"));
    }

    #[tokio::test]
    async fn unreachable_server_is_a_clear_error() {
        let m = ResendMailer::with_base_url(
            "re_secret_key".into(),
            "f@example.com".into(),
            "http://127.0.0.1:1".into(),
        );
        let e = m.send("to@example.com", "s", "h", "t").await.unwrap_err();
        let msg = format!("{e:#}");
        assert!(msg.contains("Resend"));
        assert!(!msg.contains("re_secret_key"));
    }

    #[test]
    fn debug_output_redacts_the_key() {
        let m = ResendMailer::new("re_secret_key".into(), "f@example.com".into());
        let dbg = format!("{m:?}");
        assert!(!dbg.contains("re_secret_key"));
        assert!(dbg.contains("redacted"));
    }
}
