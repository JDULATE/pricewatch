//! Polite page downloading: `robots.txt`, per-domain pacing, retries and pausing.
//!
//! Domains are processed in parallel; the URLs of one domain are processed in
//! series, separated by at least the configured interval plus a random jitter.

use std::collections::HashMap;
use std::time::Duration;

use reqwest::header::{HeaderMap, RETRY_AFTER};
use tokio::task::JoinSet;
use tokio::time::{sleep, Instant};
use url::Url;

use crate::config::Settings;

const MAX_RETRIES: u32 = 3;
const MAX_CONSECUTIVE_ERRORS: u32 = 5;

#[derive(Debug, Clone)]
pub struct FetchSettings {
    pub min_interval: Duration,
    pub max_requests_per_domain: u32,
    pub user_agent: String,
    pub jitter_max: Duration,
    /// First backoff when a 429/503 has no `Retry-After`; doubles each retry.
    pub retry_base: Duration,
    /// Longest wait accepted from `Retry-After` before giving up on a product.
    pub max_retry_wait: Duration,
    pub timeout: Duration,
}

impl FetchSettings {
    pub fn from_settings(s: &Settings) -> Self {
        Self {
            min_interval: Duration::from_secs(s.min_seconds_per_domain),
            max_requests_per_domain: s.max_requests_per_domain,
            user_agent: s.user_agent.clone(),
            jitter_max: Duration::from_secs(3),
            retry_base: Duration::from_secs(2),
            max_retry_wait: Duration::from_secs(120),
            timeout: Duration::from_secs(20),
        }
    }
}

/// Result for one URL. Reasons are in Spanish because they reach the report.
#[derive(Debug, Clone, PartialEq)]
pub enum FetchOutcome {
    Page(String),
    BlockedByRobots,
    Failed(String),
    Skipped(String),
}

/// Downloads every URL. The result has one outcome per input URL, same order.
pub async fn fetch_all(settings: &FetchSettings, urls: &[Url]) -> Vec<FetchOutcome> {
    let client = match reqwest::Client::builder()
        .user_agent(settings.user_agent.clone())
        .timeout(settings.timeout)
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            let msg = format!("no se pudo crear el cliente HTTP: {}", e.without_url());
            return vec![FetchOutcome::Failed(msg); urls.len()];
        }
    };

    let mut groups: HashMap<String, Vec<(usize, Url)>> = HashMap::new();
    for (i, url) in urls.iter().enumerate() {
        groups
            .entry(url.origin().ascii_serialization())
            .or_default()
            .push((i, url.clone()));
    }

    let mut tasks = JoinSet::new();
    for (origin, batch) in groups {
        let client = client.clone();
        let settings = settings.clone();
        tasks.spawn(async move { fetch_domain(&client, &settings, &origin, batch).await });
    }

    let mut out = vec![FetchOutcome::Failed("error interno de descarga".into()); urls.len()];
    while let Some(joined) = tasks.join_next().await {
        if let Ok(list) = joined {
            for (i, outcome) in list {
                out[i] = outcome;
            }
        }
    }
    out
}

enum Robots {
    Rules(String),
    AllowAll,
    Unavailable(String),
}

enum PageError {
    CapReached,
    Failed(String),
}

struct Domain<'a> {
    client: &'a reqwest::Client,
    settings: &'a FetchSettings,
    interval: Duration,
    requests: u32,
    last_request: Option<Instant>,
}

impl Domain<'_> {
    async fn pace(&self) {
        let Some(last) = self.last_request else {
            return;
        };
        let jitter_ms = self.settings.jitter_max.as_millis() as u64;
        let jitter = if jitter_ms == 0 {
            Duration::ZERO
        } else {
            Duration::from_millis(fastrand::u64(0..=jitter_ms))
        };
        let wait = (self.interval + jitter).saturating_sub(last.elapsed());
        if !wait.is_zero() {
            sleep(wait).await;
        }
    }

    async fn get(&mut self, url: &Url) -> Result<reqwest::Response, reqwest::Error> {
        self.pace().await;
        self.requests += 1;
        let result = self.client.get(url.clone()).send().await;
        self.last_request = Some(Instant::now());
        result
    }

    async fn load_robots(&mut self, origin: &str) -> Robots {
        let Ok(url) = Url::parse(&format!("{origin}/robots.txt")) else {
            return Robots::AllowAll;
        };
        match self.get(&url).await {
            Ok(resp) => {
                let status = resp.status();
                if status.is_success() {
                    match resp.text().await {
                        Ok(body) => Robots::Rules(body),
                        Err(e) => Robots::Unavailable(e.without_url().to_string()),
                    }
                } else if status.is_client_error() {
                    // RFC 9309: a missing robots.txt means everything is allowed.
                    Robots::AllowAll
                } else {
                    Robots::Unavailable(format!("HTTP {status}"))
                }
            }
            Err(e) => Robots::Unavailable(e.without_url().to_string()),
        }
    }

    async fn get_page(&mut self, url: &Url) -> Result<String, PageError> {
        for attempt in 0..=MAX_RETRIES {
            if self.requests >= self.settings.max_requests_per_domain {
                return Err(if attempt == 0 {
                    PageError::CapReached
                } else {
                    PageError::Failed("se alcanzó el límite diario de peticiones del dominio durante los reintentos".into())
                });
            }
            let resp = self
                .get(url)
                .await
                .map_err(|e| PageError::Failed(e.without_url().to_string()))?;
            let status = resp.status();
            if status.is_success() {
                return resp
                    .text()
                    .await
                    .map_err(|e| PageError::Failed(e.without_url().to_string()));
            }
            if matches!(status.as_u16(), 429 | 503) {
                if attempt == MAX_RETRIES {
                    return Err(PageError::Failed(format!(
                        "HTTP {} tras {MAX_RETRIES} reintentos",
                        status.as_u16()
                    )));
                }
                let wait = retry_after(resp.headers())
                    .unwrap_or_else(|| self.settings.retry_base * 2u32.pow(attempt));
                if wait > self.settings.max_retry_wait {
                    return Err(PageError::Failed(format!(
                        "el sitio pidió esperar {} s (Retry-After), demasiado para esta ejecución",
                        wait.as_secs()
                    )));
                }
                sleep(wait).await;
                continue;
            }
            return Err(PageError::Failed(format!("HTTP {}", status.as_u16())));
        }
        Err(PageError::Failed("reintentos agotados".into()))
    }
}

async fn fetch_domain(
    client: &reqwest::Client,
    settings: &FetchSettings,
    origin: &str,
    batch: Vec<(usize, Url)>,
) -> Vec<(usize, FetchOutcome)> {
    let mut domain = Domain {
        client,
        settings,
        interval: settings.min_interval,
        requests: 0,
        last_request: None,
    };
    let token = agent_token(&settings.user_agent);

    let robots = domain.load_robots(origin).await;
    domain.requests = 0; // the daily cap counts product pages only
    if let Robots::Rules(body) = &robots {
        if let Some(delay) = crawl_delay(body, &token) {
            domain.interval = domain.interval.max(delay);
        }
    }

    let mut consecutive_errors = 0;
    let mut out = Vec::with_capacity(batch.len());
    for (i, url) in batch {
        let outcome = if consecutive_errors >= MAX_CONSECUTIVE_ERRORS {
            FetchOutcome::Skipped(format!(
                "dominio en pausa tras {MAX_CONSECUTIVE_ERRORS} errores seguidos"
            ))
        } else {
            match &robots {
                Robots::Unavailable(why) => {
                    FetchOutcome::Failed(format!("no se pudo leer robots.txt: {why}"))
                }
                Robots::Rules(body) if !allowed(body, &token, &url) => {
                    FetchOutcome::BlockedByRobots
                }
                _ => match domain.get_page(&url).await {
                    Ok(html) => {
                        consecutive_errors = 0;
                        FetchOutcome::Page(html)
                    }
                    Err(PageError::CapReached) => FetchOutcome::Skipped(format!(
                        "límite de {} peticiones por dominio alcanzado",
                        settings.max_requests_per_domain
                    )),
                    Err(PageError::Failed(why)) => {
                        consecutive_errors += 1;
                        FetchOutcome::Failed(why)
                    }
                },
            }
        };
        out.push((i, outcome));
    }
    out
}

/// Product token of a User-Agent: `pricewatch/0.1 (+...)` gives `pricewatch`.
fn agent_token(user_agent: &str) -> String {
    user_agent
        .split(['/', ' '])
        .next()
        .unwrap_or("pricewatch")
        .to_string()
}

fn allowed(robots_body: &str, token: &str, url: &Url) -> bool {
    robotstxt::DefaultMatcher::default().one_agent_allowed_by_robots(
        robots_body,
        token,
        url.as_str(),
    )
}

/// `Crawl-delay` for our agent, falling back to the `*` group.
fn crawl_delay(robots_body: &str, token: &str) -> Option<Duration> {
    let mut agents: Vec<String> = Vec::new();
    let mut last_was_agent = false;
    let (mut specific, mut generic) = (None, None);

    for raw in robots_body.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let (key, value) = (key.trim().to_ascii_lowercase(), value.trim());
        match key.as_str() {
            "user-agent" => {
                if !last_was_agent {
                    agents.clear();
                }
                agents.push(value.to_ascii_lowercase());
                last_was_agent = true;
            }
            "crawl-delay" => {
                last_was_agent = false;
                let Ok(secs) = value.parse::<f64>() else {
                    continue;
                };
                if !secs.is_finite() || secs < 0.0 {
                    continue;
                }
                let delay = Duration::from_secs_f64(secs.min(3600.0));
                if agents.iter().any(|a| a == &token.to_ascii_lowercase()) {
                    specific = Some(delay);
                } else if agents.iter().any(|a| a == "*") {
                    generic = Some(delay);
                }
            }
            _ => last_was_agent = false,
        }
    }
    specific.or(generic)
}

/// Seconds form of `Retry-After`. The HTTP-date form is ignored (backoff is used).
fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    let secs = headers
        .get(RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()?;
    Some(Duration::from_secs(secs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    struct Reply {
        status: u16,
        headers: Vec<(&'static str, String)>,
        body: String,
    }

    fn reply(status: u16, body: &str) -> Reply {
        Reply {
            status,
            headers: vec![],
            body: body.into(),
        }
    }

    type Hits = Arc<Mutex<HashMap<String, usize>>>;

    /// Minimal HTTP server: `handler(path, nth_hit_on_that_path) -> Reply`.
    async fn serve(
        handler: impl Fn(&str, usize) -> Reply + Send + Sync + 'static,
    ) -> (String, Hits) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits: Hits = Arc::default();
        let handler = Arc::new(handler);
        let shared_hits = hits.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let handler = handler.clone();
                let hits = shared_hits.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let mut len = 0;
                    loop {
                        let n = sock.read(&mut buf[len..]).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        len += n;
                        if buf[..len].windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                    let req = String::from_utf8_lossy(&buf[..len]).to_string();
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let count = {
                        let mut map = hits.lock().unwrap();
                        let c = map.entry(path.clone()).or_insert(0);
                        *c += 1;
                        *c
                    };
                    let r = handler(&path, count);
                    let mut head = format!(
                        "HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n",
                        r.status,
                        r.body.len()
                    );
                    for (k, v) in r.headers {
                        head.push_str(&format!("{k}: {v}\r\n"));
                    }
                    head.push_str("\r\n");
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(r.body.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        (format!("http://{addr}"), hits)
    }

    fn fast() -> FetchSettings {
        FetchSettings {
            min_interval: Duration::ZERO,
            max_requests_per_domain: 100,
            user_agent: "pricewatch/0.1 (+https://example.com/pricewatch)".into(),
            jitter_max: Duration::ZERO,
            retry_base: Duration::ZERO,
            max_retry_wait: Duration::from_secs(120),
            timeout: Duration::from_secs(5),
        }
    }

    fn urls(base: &str, paths: &[&str]) -> Vec<Url> {
        paths
            .iter()
            .map(|p| Url::parse(&format!("{base}{p}")).unwrap())
            .collect()
    }

    fn hit_count(hits: &Hits, path: &str) -> usize {
        hits.lock().unwrap().get(path).copied().unwrap_or(0)
    }

    #[tokio::test]
    async fn downloads_pages_and_reads_robots_once() {
        let (base, hits) = serve(|path, _| match path {
            "/robots.txt" => reply(404, ""),
            "/a" => reply(200, "A"),
            _ => reply(200, "B"),
        })
        .await;
        let out = fetch_all(&fast(), &urls(&base, &["/a", "/b"])).await;
        assert_eq!(
            out,
            vec![
                FetchOutcome::Page("A".into()),
                FetchOutcome::Page("B".into())
            ]
        );
        assert_eq!(hit_count(&hits, "/robots.txt"), 1);
    }

    #[tokio::test]
    async fn robots_disallow_blocks_without_requesting() {
        let (base, hits) = serve(|path, _| match path {
            "/robots.txt" => reply(200, "User-agent: *\nDisallow: /private\n"),
            _ => reply(200, "ok"),
        })
        .await;
        let out = fetch_all(&fast(), &urls(&base, &["/private/x", "/open"])).await;
        assert_eq!(out[0], FetchOutcome::BlockedByRobots);
        assert_eq!(out[1], FetchOutcome::Page("ok".into()));
        assert_eq!(hit_count(&hits, "/private/x"), 0);
    }

    #[tokio::test]
    async fn robots_server_error_fails_products_instead_of_ignoring_rules() {
        let (base, hits) = serve(|path, _| match path {
            "/robots.txt" => reply(503, ""),
            _ => reply(200, "ok"),
        })
        .await;
        let out = fetch_all(&fast(), &urls(&base, &["/a"])).await;
        assert!(matches!(&out[0], FetchOutcome::Failed(m) if m.contains("robots.txt")));
        assert_eq!(hit_count(&hits, "/a"), 0);
    }

    #[tokio::test]
    async fn retries_503_honoring_retry_after() {
        let (base, hits) = serve(|path, n| match (path, n) {
            ("/robots.txt", _) => reply(404, ""),
            ("/a", 1) => Reply {
                status: 503,
                headers: vec![("Retry-After", "0".into())],
                body: String::new(),
            },
            _ => reply(200, "back"),
        })
        .await;
        let out = fetch_all(&fast(), &urls(&base, &["/a"])).await;
        assert_eq!(out[0], FetchOutcome::Page("back".into()));
        assert_eq!(hit_count(&hits, "/a"), 2);
    }

    #[tokio::test]
    async fn gives_up_after_three_retries() {
        let (base, hits) = serve(|path, _| match path {
            "/robots.txt" => reply(404, ""),
            _ => reply(429, ""),
        })
        .await;
        let out = fetch_all(&fast(), &urls(&base, &["/a"])).await;
        assert!(matches!(&out[0], FetchOutcome::Failed(m) if m.contains("429")));
        assert_eq!(hit_count(&hits, "/a"), 4); // first try + 3 retries
    }

    #[tokio::test]
    async fn very_long_retry_after_is_not_waited_for() {
        let (base, hits) = serve(|path, _| match path {
            "/robots.txt" => reply(404, ""),
            _ => Reply {
                status: 429,
                headers: vec![("Retry-After", "9999".into())],
                body: String::new(),
            },
        })
        .await;
        let out = fetch_all(&fast(), &urls(&base, &["/a"])).await;
        assert!(matches!(&out[0], FetchOutcome::Failed(m) if m.contains("Retry-After")));
        assert_eq!(hit_count(&hits, "/a"), 1);
    }

    #[tokio::test]
    async fn domain_is_paused_after_five_consecutive_errors() {
        let (base, hits) = serve(|path, _| match path {
            "/robots.txt" => reply(404, ""),
            _ => reply(500, ""),
        })
        .await;
        let paths: Vec<String> = (0..7).map(|i| format!("/p{i}")).collect();
        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        let out = fetch_all(&fast(), &urls(&base, &refs)).await;
        assert!(out[..5]
            .iter()
            .all(|o| matches!(o, FetchOutcome::Failed(_))));
        assert!(out[5..]
            .iter()
            .all(|o| matches!(o, FetchOutcome::Skipped(_))));
        assert_eq!(hit_count(&hits, "/p5"), 0);
    }

    #[tokio::test]
    async fn a_success_resets_the_error_streak() {
        let (base, _) = serve(|path, _| match path {
            "/robots.txt" => reply(404, ""),
            "/ok" => reply(200, "ok"),
            _ => reply(500, ""),
        })
        .await;
        let out = fetch_all(
            &fast(),
            &urls(
                &base,
                &[
                    "/e1", "/e2", "/e3", "/e4", "/ok", "/e5", "/e6", "/e7", "/e8",
                ],
            ),
        )
        .await;
        assert!(out.iter().all(|o| !matches!(o, FetchOutcome::Skipped(_))));
    }

    #[tokio::test]
    async fn daily_request_cap_skips_the_rest() {
        let (base, hits) = serve(|path, _| match path {
            "/robots.txt" => reply(404, ""),
            _ => reply(200, "ok"),
        })
        .await;
        let mut s = fast();
        s.max_requests_per_domain = 2;
        let out = fetch_all(&s, &urls(&base, &["/a", "/b", "/c", "/d"])).await;
        assert!(matches!(out[0], FetchOutcome::Page(_)));
        assert!(matches!(out[1], FetchOutcome::Page(_)));
        assert!(matches!(out[2], FetchOutcome::Skipped(_)));
        assert!(matches!(out[3], FetchOutcome::Skipped(_)));
        assert_eq!(hit_count(&hits, "/c"), 0);
    }

    #[tokio::test]
    async fn separate_domains_are_fetched_independently() {
        let (base1, _) = serve(|_, _| reply(200, "one")).await;
        let (base2, _) = serve(|_, _| reply(200, "two")).await;
        let mut all = urls(&base1, &["/x"]);
        all.extend(urls(&base2, &["/y"]));
        let out = fetch_all(&fast(), &all).await;
        assert_eq!(out[0], FetchOutcome::Page("one".into()));
        assert_eq!(out[1], FetchOutcome::Page("two".into()));
    }

    #[tokio::test]
    async fn interval_is_enforced_between_requests() {
        let (base, _) = serve(|path, _| match path {
            "/robots.txt" => reply(404, ""),
            _ => reply(200, "ok"),
        })
        .await;
        let mut s = fast();
        s.min_interval = Duration::from_millis(150);
        let started = Instant::now();
        fetch_all(&s, &urls(&base, &["/a", "/b"])).await;
        // robots -> /a -> /b: two gaps of at least 150 ms
        assert!(started.elapsed() >= Duration::from_millis(300));
    }

    #[test]
    fn crawl_delay_prefers_specific_group() {
        let body =
            "User-agent: *\nCrawl-delay: 5\n\nUser-agent: pricewatch\nCrawl-delay: 12 # slow\n";
        assert_eq!(
            crawl_delay(body, "pricewatch"),
            Some(Duration::from_secs(12))
        );
        assert_eq!(crawl_delay(body, "other"), Some(Duration::from_secs(5)));
        assert_eq!(
            crawl_delay("User-agent: *\nDisallow: /x\n", "pricewatch"),
            None
        );
    }

    #[test]
    fn crawl_delay_applies_to_grouped_user_agents() {
        let body = "User-agent: a\nUser-agent: pricewatch\nCrawl-delay: 7\n";
        assert_eq!(
            crawl_delay(body, "pricewatch"),
            Some(Duration::from_secs(7))
        );
    }

    #[test]
    fn agent_token_is_the_product_name() {
        assert_eq!(agent_token("pricewatch/0.1 (+https://x)"), "pricewatch");
        assert_eq!(agent_token("pricewatch"), "pricewatch");
    }

    #[test]
    fn retry_after_parses_seconds_only() {
        let mut h = HeaderMap::new();
        h.insert(RETRY_AFTER, "30".parse().unwrap());
        assert_eq!(retry_after(&h), Some(Duration::from_secs(30)));
        h.insert(
            RETRY_AFTER,
            "Wed, 21 Oct 2026 07:28:00 GMT".parse().unwrap(),
        );
        assert_eq!(retry_after(&h), None);
    }
}
