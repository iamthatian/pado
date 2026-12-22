//! HTTP transport abstraction, SSRF/privacy URL validation, redaction, and rate-limit handling.

use std::collections::BTreeMap;
use std::net::IpAddr;

/// HTTP method supported by remote intelligence providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpMethod {
    Get,
    Post,
}

/// Outbound HTTP request sent through [`HttpTransport`].
#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub method: HttpMethod,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub body: Option<String>,
    pub timeout_secs: u64,
}

impl HttpRequest {
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            method: HttpMethod::Get,
            url: url.into(),
            headers: BTreeMap::new(),
            body: None,
            timeout_secs: 10,
        }
    }

    pub fn post_json(url: impl Into<String>, body: String) -> Self {
        let mut headers = BTreeMap::new();
        headers.insert("Content-Type".to_string(), "application/json".to_string());
        Self {
            method: HttpMethod::Post,
            url: url.into(),
            headers,
            body: Some(body),
            timeout_secs: 10,
        }
    }

    pub fn with_header(mut self, k: impl Into<String>, v: impl Into<String>) -> Self {
        self.headers.insert(k.into(), v.into());
        self
    }

    pub fn with_timeout(mut self, secs: u64) -> Self {
        self.timeout_secs = secs;
        self
    }
}

/// HTTP response returned by [`HttpTransport`].
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
    pub etag: Option<String>,
    pub retry_after_secs: Option<u64>,
}

/// Structured transport errors so callers never conflate rate-limiting or auth failures
/// with missing packages or clean security reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    BlockedUrl(String),
    Unauthorized(String),
    RateLimited { retry_after_secs: Option<u64>, message: String },
    Timeout(String),
    Unavailable(String),
    HttpStatus { status: u16, message: String },
}

impl std::fmt::Display for TransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TransportError::BlockedUrl(msg) => write!(f, "blocked URL: {msg}"),
            TransportError::Unauthorized(msg) => write!(f, "unauthorized: {msg}"),
            TransportError::RateLimited { message, .. } => write!(f, "rate limited: {message}"),
            TransportError::Timeout(msg) => write!(f, "timeout: {msg}"),
            TransportError::Unavailable(msg) => write!(f, "unavailable: {msg}"),
            TransportError::HttpStatus { status, message } => {
                write!(f, "HTTP {status}: {message}")
            }
        }
    }
}

impl std::error::Error for TransportError {}

/// Abstract HTTP transport so providers are cleanly testable without live network access.
pub trait HttpTransport: Send + Sync {
    fn send(&self, req: &HttpRequest) -> Result<HttpResponse, TransportError>;
}

/// Offline/no-op transport that guarantees zero network requests are ever made.
pub struct NoopTransport;

impl HttpTransport for NoopTransport {
    fn send(&self, _req: &HttpRequest) -> Result<HttpResponse, TransportError> {
        Err(TransportError::Unavailable(
            "network access disabled (offline/local mode)".to_string(),
        ))
    }
}

/// Validates that an untrusted URL uses HTTPS (or HTTP) and does not target
/// loopback, link-local, or private local-network services (SSRF protection).
pub fn validate_remote_url(raw: &str) -> Result<(), TransportError> {
    let trimmed = raw.trim();
    let rest = if let Some(r) = trimmed.strip_prefix("https://") {
        r
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        r
    } else {
        return Err(TransportError::BlockedUrl(format!(
            "unsupported scheme in '{}'",
            redact_url(trimmed)
        )));
    };

    let authority = rest.split('/').next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = if host_port.starts_with('[') {
        host_port
            .trim_start_matches('[')
            .split(']')
            .next()
            .unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };

    let lower = host.to_ascii_lowercase();
    if lower.is_empty()
        || lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower == "metadata.google.internal"
    {
        return Err(TransportError::BlockedUrl(format!(
            "refusing to connect to local/internal host '{host}'"
        )));
    }

    if let Ok(ip) = host.parse::<IpAddr>() {
        let is_forbidden = match ip {
            IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
            }
            IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
        };
        if is_forbidden {
            return Err(TransportError::BlockedUrl(format!(
                "refusing to connect to private/loopback IP '{ip}'"
            )));
        }
    }

    Ok(())
}

/// Redacts embedded credentials (`user:pass@`) and sensitive query parameters from a URL.
pub fn redact_url(raw: &str) -> String {
    let mut out = raw.to_string();
    if let Some(scheme_end) = out.find("://") {
        let after_scheme = scheme_end + 3;
        let path_start = out[after_scheme..]
            .find('/')
            .map(|i| after_scheme + i)
            .unwrap_or(out.len());
        if let Some(at_rel) = out[after_scheme..path_start].rfind('@') {
            let at_pos = after_scheme + at_rel;
            out.replace_range(after_scheme..=at_pos, "<redacted>@");
        }
    }
    if let Some(q_idx) = out.find('?') {
        let (base, query) = out.split_at(q_idx + 1);
        let redacted_params: Vec<String> = query
            .split('&')
            .map(|pair| {
                if let Some((k, _)) = pair.split_once('=') {
                    let lk = k.to_ascii_lowercase();
                    if lk.contains("token")
                        || lk.contains("key")
                        || lk.contains("secret")
                        || lk.contains("password")
                        || lk.contains("auth")
                    {
                        return format!("{k}=<redacted>");
                    }
                }
                pair.to_string()
            })
            .collect();
        return format!("{base}{}", redacted_params.join("&"));
    }
    out
}

/// Synchronous `ureq`-based HTTP transport with SSRF checks, timeouts, and bounded retries.
#[cfg(feature = "network")]
pub struct UreqTransport {
    pub max_retries: u32,
    pub connect_timeout_secs: u64,
}

#[cfg(feature = "network")]
impl Default for UreqTransport {
    fn default() -> Self {
        Self {
            max_retries: 2,
            connect_timeout_secs: 3,
        }
    }
}

#[cfg(feature = "network")]
impl HttpTransport for UreqTransport {
    fn send(&self, req: &HttpRequest) -> Result<HttpResponse, TransportError> {
        validate_remote_url(&req.url)?;

        let config = ureq::Agent::config_builder()
            .timeout_connect(Some(std::time::Duration::from_secs(
                self.connect_timeout_secs,
            )))
            .timeout_global(Some(std::time::Duration::from_secs(req.timeout_secs)))
            .http_status_as_error(false)
            .user_agent(concat!("pado/", env!("CARGO_PKG_VERSION")))
            .build();
        let agent: ureq::Agent = config.into();

        let mut attempt = 0;
        loop {
            let res = match req.method {
                HttpMethod::Get => {
                    let mut builder = agent.get(&req.url);
                    for (k, v) in &req.headers {
                        builder = builder.header(k, v);
                    }
                    builder.call()
                }
                HttpMethod::Post => {
                    let mut builder = agent.post(&req.url);
                    for (k, v) in &req.headers {
                        builder = builder.header(k, v);
                    }
                    let payload = req.body.as_deref().unwrap_or("");
                    builder.send(payload)
                }
            };

            match res {
                Ok(mut resp) => {
                    let status = resp.status().as_u16();
                    let etag = resp
                        .headers()
                        .get("etag")
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    let retry_after_secs = resp
                        .headers()
                        .get("retry-after")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| s.trim().parse::<u64>().ok());

                    if status == 401 || status == 403 {
                        // Never retry authentication/authorization errors
                        return Err(TransportError::Unauthorized(format!(
                            "HTTP {status} for {}",
                            redact_url(&req.url)
                        )));
                    }
                    if status == 429 {
                        return Err(TransportError::RateLimited {
                            retry_after_secs,
                            message: format!("HTTP 429 for {}", redact_url(&req.url)),
                        });
                    }
                    if status >= 500 && attempt < self.max_retries {
                        attempt += 1;
                        std::thread::sleep(std::time::Duration::from_millis(200 * attempt as u64));
                        continue;
                    }
                    if status >= 500 {
                        return Err(TransportError::HttpStatus {
                            status,
                            message: format!("server error for {}", redact_url(&req.url)),
                        });
                    }
                    if status == 304 {
                        return Ok(HttpResponse {
                            status: 304,
                            body: String::new(),
                            etag,
                            retry_after_secs,
                        });
                    }

                    let body = resp
                        .body_mut()
                        .read_to_string()
                        .map_err(|e| TransportError::Unavailable(e.to_string()))?;

                    if status >= 400 {
                        return Err(TransportError::HttpStatus {
                            status,
                            message: format!("HTTP {status} for {}", redact_url(&req.url)),
                        });
                    }

                    return Ok(HttpResponse {
                        status,
                        body,
                        etag,
                        retry_after_secs,
                    });
                }
                Err(err) => {
                    let msg = err.to_string();
                    let is_timeout = msg.to_ascii_lowercase().contains("timeout");
                    if attempt < self.max_retries {
                        attempt += 1;
                        std::thread::sleep(std::time::Duration::from_millis(200 * attempt as u64));
                        continue;
                    }
                    if is_timeout {
                        return Err(TransportError::Timeout(msg));
                    }
                    return Err(TransportError::Unavailable(msg));
                }
            }
        }
    }
}
