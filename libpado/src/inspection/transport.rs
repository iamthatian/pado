//! HTTP transport abstraction, SSRF/privacy URL validation, redaction, and rate-limit handling.

use std::collections::BTreeMap;
use std::net::{IpAddr, ToSocketAddrs};
use url::Url;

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
    RateLimited {
        retry_after_secs: Option<u64>,
        message: String,
    },
    Timeout(String),
    Unavailable(String),
    HttpStatus {
        status: u16,
        message: String,
    },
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

/// Returns `true` if `ip` is a loopback, private, link-local, unspecified, CGNAT,
/// documentation, broadcast, or multicast address that must never be contacted by SSRF-guarded HTTP.
pub fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            let is_cgnat = octets[0] == 100 && (octets[1] & 0b1100_0000) == 64; // 100.64.0.0/10
            let is_doc = (octets[0] == 192 && octets[1] == 0 && octets[2] == 2)
                || (octets[0] == 198 && octets[1] == 51 && octets[2] == 100)
                || (octets[0] == 203 && octets[1] == 0 && octets[2] == 113);
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || is_cgnat
                || is_doc
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_forbidden_ip(IpAddr::V4(v4));
            }
            let segments = v6.segments();
            let is_unique_local = (segments[0] & 0xfe00) == 0xfc00; // fc00::/7
            let is_link_local = (segments[0] & 0xffc0) == 0xfe80; // fe80::/10
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || is_unique_local
                || is_link_local
        }
    }
}

/// Validates that an untrusted URL parses cleanly as HTTP(S) and does not target
/// loopback, link-local, or private local-network services (SSRF protection).
pub fn validate_remote_url(raw: &str) -> Result<(), TransportError> {
    validate_and_parse_url(raw).map(|_| ())
}

fn validate_and_parse_url(raw: &str) -> Result<Url, TransportError> {
    let trimmed = raw.trim();
    let parsed = Url::parse(trimmed).map_err(|e| {
        TransportError::BlockedUrl(format!("invalid URL '{}': {e}", redact_url(trimmed)))
    })?;

    match parsed.scheme() {
        "https" | "http" => {}
        other => {
            return Err(TransportError::BlockedUrl(format!(
                "unsupported scheme '{other}' in '{}'",
                redact_url(trimmed)
            )));
        }
    }

    let Some(host) = parsed.host() else {
        return Err(TransportError::BlockedUrl(format!(
            "missing host in '{}'",
            redact_url(trimmed)
        )));
    };

    match host {
        url::Host::Domain(domain) => {
            let lower = domain.trim_end_matches('.').to_ascii_lowercase();
            if lower.is_empty()
                || lower == "localhost"
                || lower.ends_with(".localhost")
                || lower.ends_with(".local")
                || lower.ends_with(".internal")
                || lower == "metadata.google.internal"
            {
                return Err(TransportError::BlockedUrl(format!(
                    "refusing to connect to local/internal host '{domain}'"
                )));
            }
        }
        url::Host::Ipv4(v4) => {
            if is_forbidden_ip(IpAddr::V4(v4)) {
                return Err(TransportError::BlockedUrl(format!(
                    "refusing to connect to private/loopback IP '{v4}'"
                )));
            }
        }
        url::Host::Ipv6(v6) => {
            if is_forbidden_ip(IpAddr::V6(v6)) {
                return Err(TransportError::BlockedUrl(format!(
                    "refusing to connect to private/loopback IP '{v6}'"
                )));
            }
        }
    }

    Ok(parsed)
}

/// Validates a URL syntactically AND resolves its DNS records to verify that every
/// resolved destination IP is permitted (prevents DNS rebinding / internal-alias SSRF).
pub fn validate_resolved_url(raw: &str) -> Result<Url, TransportError> {
    let parsed = validate_and_parse_url(raw)?;
    let Some(host_str) = parsed.host_str() else {
        return Err(TransportError::BlockedUrl("missing URL host".to_string()));
    };
    let port = parsed.port_or_known_default().unwrap_or(443);

    // Literal IPs were already checked in `validate_and_parse_url`.
    if host_str
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<IpAddr>()
        .is_ok()
    {
        return Ok(parsed);
    }

    let addrs = (host_str, port).to_socket_addrs().map_err(|e| {
        TransportError::Unavailable(format!("DNS resolution failed for '{host_str}': {e}"))
    })?;

    let mut resolved_any = false;
    for addr in addrs {
        resolved_any = true;
        if is_forbidden_ip(addr.ip()) {
            return Err(TransportError::BlockedUrl(format!(
                "host '{host_str}' resolved to forbidden IP '{}'",
                addr.ip()
            )));
        }
    }
    if !resolved_any {
        return Err(TransportError::Unavailable(format!(
            "DNS resolution returned no addresses for '{host_str}'"
        )));
    }
    Ok(parsed)
}

/// Returns `true` if two URLs share the exact same origin (scheme, host, and effective port).
pub fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
}

/// Strips sensitive authentication headers when following cross-origin redirects.
pub fn strip_sensitive_headers(headers: &mut BTreeMap<String, String>) {
    headers.retain(|k, _| {
        let lower = k.to_ascii_lowercase();
        !matches!(
            lower.as_str(),
            "authorization" | "private-token" | "cookie" | "proxy-authorization" | "x-api-key"
        )
    });
}

/// Redacts embedded credentials (`user:pass@`) and sensitive query parameters from a URL.
pub fn redact_url(raw: &str) -> String {
    if let Ok(mut parsed) = Url::parse(raw.trim()) {
        let has_userinfo = !parsed.username().is_empty() || parsed.password().is_some();
        if has_userinfo {
            let _ = parsed.set_username("redacted");
            let _ = parsed.set_password(None);
        }
        if parsed.query().is_some() {
            let pairs: Vec<(String, String)> = parsed
                .query_pairs()
                .map(|(k, v)| {
                    let lk = k.to_ascii_lowercase();
                    if lk.contains("token")
                        || lk.contains("key")
                        || lk.contains("secret")
                        || lk.contains("password")
                        || lk.contains("auth")
                    {
                        (k.into_owned(), "<redacted>".to_string())
                    } else {
                        (k.into_owned(), v.into_owned())
                    }
                })
                .collect();
            let encoded = pairs
                .into_iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("&");
            parsed.set_query(Some(&encoded));
        }
        let mut s = parsed.to_string();
        if has_userinfo {
            s = s.replacen("redacted@", "<redacted>@", 1);
        }
        return s;
    }

    // Fallback for malformed / non-standard URLs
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
const MAX_REDIRECTS: usize = 5;

/// Custom `ureq` resolver that validates every resolved socket address against
/// [`is_forbidden_ip`] at connection time, eliminating the TOCTOU / DNS rebinding
/// window between preflight validation and socket connect.
#[cfg(feature = "network")]
#[derive(Debug)]
struct SsrfGuardedResolver;

#[cfg(feature = "network")]
impl ureq::unversioned::resolver::Resolver for SsrfGuardedResolver {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        _timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        let scheme = uri.scheme_str().unwrap_or("https");
        let Some(authority) = uri.authority() else {
            return Err(ureq::Error::BadUri("missing authority".to_string()));
        };
        let host = authority.host();
        let trimmed_host = host.trim_start_matches('[').trim_end_matches(']');
        let port = authority
            .port_u16()
            .unwrap_or(if scheme.eq_ignore_ascii_case("http") {
                80
            } else {
                443
            });

        // Reject forbidden literal IPs before any lookup.
        if let Ok(ip) = trimmed_host.parse::<IpAddr>() {
            if is_forbidden_ip(ip) {
                return Err(ureq::Error::Other(Box::new(TransportError::BlockedUrl(
                    format!("refusing to connect to forbidden IP '{ip}'"),
                ))));
            }
            let mut result = self.empty();
            result.push(std::net::SocketAddr::new(ip, port));
            return Ok(result);
        }

        let lower = trimmed_host.trim_end_matches('.').to_ascii_lowercase();
        if lower.is_empty()
            || lower == "localhost"
            || lower.ends_with(".localhost")
            || lower.ends_with(".local")
            || lower.ends_with(".internal")
            || lower == "metadata.google.internal"
        {
            return Err(ureq::Error::Other(Box::new(TransportError::BlockedUrl(
                format!("refusing to connect to local/internal host '{trimmed_host}'"),
            ))));
        }

        let addrs: Vec<std::net::SocketAddr> = (trimmed_host, port)
            .to_socket_addrs()
            .map_err(|_| ureq::Error::HostNotFound)?
            .collect();

        if addrs.is_empty() {
            return Err(ureq::Error::HostNotFound);
        }

        // Reject the entire response if ANY returned address is forbidden.
        for addr in &addrs {
            if is_forbidden_ip(addr.ip()) {
                return Err(ureq::Error::Other(Box::new(TransportError::BlockedUrl(
                    format!(
                        "host '{trimmed_host}' resolved to forbidden IP '{}'",
                        addr.ip()
                    ),
                ))));
            }
        }

        let ip_family = config.ip_family();
        let wanted = ip_family.keep_wanted(addrs.into_iter());
        let mut result = self.empty();
        for addr in wanted.take(16) {
            result.push(addr);
        }
        if result.is_empty() {
            Err(ureq::Error::HostNotFound)
        } else {
            Ok(result)
        }
    }
}

#[cfg(feature = "network")]
impl HttpTransport for UreqTransport {
    fn send(&self, req: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let mut current_url = validate_and_parse_url(&req.url)?;
        let mut current_method = req.method;
        let mut current_headers = req.headers.clone();
        let mut current_body = req.body.clone();

        let config = ureq::Agent::config_builder()
            .timeout_connect(Some(std::time::Duration::from_secs(
                self.connect_timeout_secs,
            )))
            .timeout_global(Some(std::time::Duration::from_secs(req.timeout_secs)))
            .http_status_as_error(false)
            .max_redirects(0)
            .user_agent(concat!("pado/", env!("CARGO_PKG_VERSION")))
            .build();
        let agent = ureq::Agent::with_parts(
            config,
            ureq::unversioned::transport::DefaultConnector::default(),
            SsrfGuardedResolver,
        );

        let mut redirects = 0usize;
        let mut attempt = 0;
        loop {
            let url_str = current_url.as_str();
            let res = match current_method {
                HttpMethod::Get => {
                    let mut builder = agent.get(url_str);
                    for (k, v) in &current_headers {
                        builder = builder.header(k, v);
                    }
                    builder.call()
                }
                HttpMethod::Post => {
                    let mut builder = agent.post(url_str);
                    for (k, v) in &current_headers {
                        builder = builder.header(k, v);
                    }
                    let payload = current_body.as_deref().unwrap_or("");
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

                    if matches!(status, 301 | 302 | 303 | 307 | 308) {
                        if redirects >= MAX_REDIRECTS {
                            return Err(TransportError::BlockedUrl(format!(
                                "too many redirects (>{MAX_REDIRECTS}) for {}",
                                redact_url(url_str)
                            )));
                        }
                        let Some(loc) = resp
                            .headers()
                            .get("location")
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_string)
                        else {
                            return Err(TransportError::HttpStatus {
                                status,
                                message: format!(
                                    "redirect missing Location for {}",
                                    redact_url(url_str)
                                ),
                            });
                        };
                        let resolved_next = current_url.join(&loc).map_err(|e| {
                            TransportError::BlockedUrl(format!(
                                "invalid redirect target '{}': {e}",
                                redact_url(&loc)
                            ))
                        })?;
                        let validated_next = validate_and_parse_url(resolved_next.as_str())?;
                        if !same_origin(&current_url, &validated_next) {
                            strip_sensitive_headers(&mut current_headers);
                        }
                        if matches!(status, 301..=303) && current_method == HttpMethod::Post {
                            current_method = HttpMethod::Get;
                            current_body = None;
                        }
                        current_url = validated_next;
                        redirects += 1;
                        attempt = 0;
                        continue;
                    }

                    if status == 401 || status == 403 {
                        // Never retry authentication/authorization errors
                        return Err(TransportError::Unauthorized(format!(
                            "HTTP {status} for {}",
                            redact_url(url_str)
                        )));
                    }
                    if status == 429 {
                        return Err(TransportError::RateLimited {
                            retry_after_secs,
                            message: format!("HTTP 429 for {}", redact_url(url_str)),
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
                            message: format!("server error for {}", redact_url(url_str)),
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
                            message: format!("HTTP {status} for {}", redact_url(url_str)),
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
                    if let ureq::Error::Other(ref inner) = err
                        && let Some(te) = inner.downcast_ref::<TransportError>()
                    {
                        return Err(te.clone());
                    }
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
