use std::time::{Duration, Instant};

use reqwest::header::{ACCEPT, AUTHORIZATION, HeaderMap, HeaderValue, LINK, RETRY_AFTER};
use reqwest::{RequestBuilder, Response, StatusCode};
use secrecy::zeroize::Zeroizing;
use secrecy::{ExposeSecret, SecretString};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{GithubError, TokenSource};

/// The API this client talks to, and the website whose links revu opens.
/// They belong to the same GitHub instance and must change together: links
/// to any other host are refused, so a new API host (e.g. GitHub Enterprise
/// Server) with the old web host would make every pull request "untrusted".
const API_URL: &str = "https://api.github.com";
pub const WEB_HOST: &str = "github.com";
/// Largest response body we read. Generous for diffs and file lists, but a
/// broken proxy or server can't make us buffer without bound.
const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;
/// Error bodies only feed a one-line message.
const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;
/// Most pages any list fetch follows (GitHub caps PR files at 3000 = 30 pages).
pub const MAX_PAGES: usize = 30;

/// Authenticated GitHub API client. Cheap to clone (shares the connection pool).
#[derive(Debug, Clone)]
pub struct GithubClient {
    http: reqwest::Client,
    base_url: String,
}

impl GithubClient {
    /// Resolve a token from `source` and build a client for api.github.com.
    pub async fn connect(source: &dyn TokenSource) -> Result<Self, GithubError> {
        let token = source
            .token()
            .await
            .ok_or_else(|| GithubError::NoCredentials(source.describe()))?;
        Self::with_token(&token, API_URL)
    }

    /// `base_url` must be https: the token is never sent in clear text.
    pub fn with_token(
        token: &SecretString,
        base_url: impl Into<String>,
    ) -> Result<Self, GithubError> {
        let base_url = base_url.into().trim_end_matches('/').to_owned();
        if !base_url.starts_with("https://") || base_url.len() == "https://".len() {
            return Err(GithubError::InsecureUrl(base_url));
        }
        Self::build(token, base_url, false)
    }

    /// A client for a fake GitHub that a test runs on this machine, such
    /// as a `wiremock` server: plain http, to `127.0.0.1` or `localhost`
    /// with a port, and nowhere else, never through a proxy. Only with
    /// the `test-server` feature, which only tests turn on (as a
    /// dev-dependency feature, it never reaches the `revu` binary; CI
    /// checks that).
    #[cfg(feature = "test-server")]
    pub fn for_test_server(
        token: &SecretString,
        base_url: impl Into<String>,
    ) -> Result<Self, GithubError> {
        let base_url = base_url.into().trim_end_matches('/').to_owned();
        let local = reqwest::Url::parse(&base_url).is_ok_and(|url| {
            url.scheme() == "http"
                && matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
                && url.port().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.path() == "/"
                && url.query().is_none()
                && url.fragment().is_none()
        });
        if !local {
            return Err(GithubError::ForeignUrl(base_url));
        }
        Self::build(token, base_url, true)
    }

    /// `local`: the test server on this machine (plain http, no proxy);
    /// otherwise GitHub (https only, the system's proxy if set).
    fn build(token: &SecretString, base_url: String, local: bool) -> Result<Self, GithubError> {
        // The only place the token is exposed: straight into a header that is
        // itself marked sensitive (redacted from Debug output).
        let bearer = Zeroizing::new(format!("Bearer {}", token.expose_secret()));
        let mut auth = HeaderValue::from_str(&bearer).map_err(|_| GithubError::InvalidToken)?;
        auth.set_sensitive(true);

        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, auth);
        headers.insert(
            ACCEPT,
            HeaderValue::from_static("application/vnd.github+json"),
        );
        headers.insert(
            "X-GitHub-Api-Version",
            HeaderValue::from_static("2022-11-28"),
        );

        let mut http = reqwest::Client::builder()
            .user_agent(concat!("revu/", env!("CARGO_PKG_VERSION")))
            .default_headers(headers)
            .timeout(Duration::from_secs(30))
            // Also covers redirects: never follow one to plain http.
            .https_only(!local);
        if local {
            // reqwest uses $HTTP_PROXY for plain http, and makes no exception
            // for 127.0.0.1: the requests, token and all, would go to the
            // proxy instead of the test server on this machine.
            http = http.no_proxy();
        }
        let http = http.build()?;
        Ok(Self { http, base_url })
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, GithubError> {
        let started = Instant::now();
        let response = self.send(self.http.get(self.url(path)?)).await?;
        let decoded = decode(response).await;
        timed("GET", path, started);
        decoded
    }

    /// GET up to `max_pages` pages of 100 from a list endpoint, following
    /// `Link: rel="next"`, and hand each page to `on_page` as it arrives, so
    /// a long list is never held in memory twice. Callers choose the limit,
    /// so a long list can't keep the client fetching; at most [`MAX_PAGES`]
    /// either way. Returns whether the list is complete: `false` when the
    /// limit was reached and GitHub has more.
    pub async fn get_pages<T, F>(
        &self,
        path: &str,
        max_pages: usize,
        mut on_page: F,
    ) -> Result<bool, GithubError>
    where
        T: DeserializeOwned,
        F: FnMut(Vec<T>) + Send,
    {
        let separator = if path.contains('?') { '&' } else { '?' };
        let mut next = Some(self.url(&format!("{path}{separator}per_page=100"))?);
        for _ in 0..max_pages.min(MAX_PAGES) {
            let Some(url) = next.take() else { break };
            let started = Instant::now();
            let response = self.send(self.http.get(url)).await?;
            next = next_page(response.headers())
                .map(|link| self.url(&link))
                .transpose()?;
            let page = decode::<Vec<T>>(response).await?;
            timed("GET", path, started);
            on_page(page);
        }
        let complete = next.is_none();
        if !complete {
            tracing::info!(path, "stopped paginating at the page limit");
        }
        Ok(complete)
    }

    pub async fn post<B, T>(&self, path: &str, body: &B) -> Result<T, GithubError>
    where
        B: Serialize + ?Sized,
        T: DeserializeOwned,
    {
        let started = Instant::now();
        let response = self
            .send(self.http.post(self.url(path)?).json(body))
            .await?;
        let decoded = decode(response).await;
        timed("POST", path, started);
        decoded
    }

    pub async fn put<B, T>(&self, path: &str, body: &B) -> Result<T, GithubError>
    where
        B: Serialize + ?Sized,
        T: DeserializeOwned,
    {
        let started = Instant::now();
        let response = self.send(self.http.put(self.url(path)?).json(body)).await?;
        let decoded = decode(response).await;
        timed("PUT", path, started);
        decoded
    }

    pub async fn patch<B, T>(&self, path: &str, body: &B) -> Result<T, GithubError>
    where
        B: Serialize + ?Sized,
        T: DeserializeOwned,
    {
        let started = Instant::now();
        let response = self
            .send(self.http.patch(self.url(path)?).json(body))
            .await?;
        let decoded = decode(response).await;
        timed("PATCH", path, started);
        decoded
    }

    /// Run a GraphQL query. Partial results are returned with the errors
    /// that came with them (e.g. an organization that requires SSO
    /// authorization); a response without data is an error.
    pub async fn graphql<T: DeserializeOwned>(
        &self,
        query: &str,
        variables: serde_json::Value,
    ) -> Result<GraphQlResponse<T>, GithubError> {
        let started = Instant::now();
        let body = serde_json::json!({ "query": query, "variables": variables });
        let response = self
            .send(self.http.post(self.url("/graphql")?).json(&body))
            .await?;
        // GitHub reports GraphQL rate limits with HTTP 200, so the headers
        // must be read before the body.
        let signals = RateLimitSignals::from_headers(response.headers());
        let envelope: Envelope<T> = decode(response).await?;
        timed("GraphQL", operation(query), started);
        interpret_graphql(envelope, signals)
    }

    /// Resolve `path` against the base URL. The client carries the token, so
    /// absolute URLs (e.g. pagination links) must point under the base URL.
    fn url(&self, path: &str) -> Result<String, GithubError> {
        if path.starts_with('/') {
            return Ok(format!("{}{path}", self.base_url));
        }
        let under_base = path
            .strip_prefix(&self.base_url)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?']));
        if under_base {
            Ok(path.to_owned())
        } else {
            Err(GithubError::ForeignUrl(path.to_owned()))
        }
    }

    async fn send(&self, request: RequestBuilder) -> Result<Response, GithubError> {
        let response = request.send().await?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let signals = RateLimitSignals::from_headers(response.headers());
        let url = response.url().path().to_owned();
        let body = read_body(response, MAX_ERROR_BODY_BYTES)
            .await
            .unwrap_or_default();
        let message = error_message(&String::from_utf8_lossy(&body));
        tracing::warn!(%status, %url, %message, "GitHub request failed");
        Err(classify_failure(status, signals, url, message))
    }
}

/// Log how long a request took, response read and decoded, at debug level
/// (`REVU_LOG=debug`): where the time goes when revu feels slow. `what` is a
/// path or a GraphQL field name, never a query's variables or the token.
fn timed(kind: &str, what: &str, started: Instant) {
    tracing::debug!(
        kind,
        what,
        ms = started.elapsed().as_millis(),
        "GitHub request took"
    );
}

/// The first field a GraphQL query asks for, to tell queries apart in the
/// log: `search`, `viewer`, `repository`, or an alias such as `p0`.
fn operation(query: &str) -> &str {
    let after = query
        .split_once('{')
        .map_or("", |(_, rest)| rest)
        .trim_start();
    let end = after
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(after.len());
    &after[..end]
}

/// GraphQL data, plus the messages of any errors GitHub returned with it.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphQlResponse<T> {
    pub data: T,
    pub errors: Vec<String>,
}

/// Response headers that GitHub uses to signal rate limiting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct RateLimitSignals {
    /// `x-ratelimit-remaining: 0`: the primary limit is used up.
    exhausted: bool,
    /// `retry-after` is present: a secondary limit was hit.
    retry_after: bool,
}

impl RateLimitSignals {
    fn from_headers(headers: &HeaderMap) -> Self {
        Self {
            exhausted: headers
                .get("x-ratelimit-remaining")
                .is_some_and(|v| v.as_bytes() == b"0"),
            retry_after: headers.contains_key(RETRY_AFTER),
        }
    }

    fn any(self) -> bool {
        self.exhausted || self.retry_after
    }
}

fn mentions_rate_limit(message: &str) -> bool {
    message.to_ascii_lowercase().contains("rate limit")
}

/// Map a failed REST response to an error. Per GitHub's docs, both primary
/// and secondary rate limits can come back as 403 or 429.
fn classify_failure(
    status: StatusCode,
    signals: RateLimitSignals,
    url: String,
    message: String,
) -> GithubError {
    match status {
        StatusCode::UNAUTHORIZED => GithubError::Unauthorized,
        StatusCode::TOO_MANY_REQUESTS => GithubError::RateLimited,
        StatusCode::FORBIDDEN if signals.any() || mentions_rate_limit(&message) => {
            GithubError::RateLimited
        }
        StatusCode::NOT_FOUND => GithubError::NotFound(url),
        StatusCode::FORBIDDEN | StatusCode::UNPROCESSABLE_ENTITY => GithubError::Rejected(message),
        other => GithubError::Http {
            status: other.as_u16(),
            message,
        },
    }
}

#[derive(Debug, serde::Deserialize)]
struct Envelope<T> {
    data: Option<T>,
    #[serde(default)]
    errors: Vec<GraphQlError>,
}

#[derive(Debug, serde::Deserialize)]
struct GraphQlError {
    message: String,
    /// Undocumented, but GitHub sends e.g. `"RATE_LIMITED"` or `"FORBIDDEN"`.
    #[serde(rename = "type")]
    kind: Option<String>,
}

/// Turn a GraphQL envelope into a result. Per GitHub's docs, an exceeded
/// primary limit is HTTP 200 with an error and `x-ratelimit-remaining: 0`,
/// and a secondary limit may also be HTTP 200 with an error.
fn interpret_graphql<T>(
    envelope: Envelope<T>,
    signals: RateLimitSignals,
) -> Result<GraphQlResponse<T>, GithubError> {
    let rate_limited = envelope
        .errors
        .iter()
        .any(|e| e.kind.as_deref() == Some("RATE_LIMITED") || mentions_rate_limit(&e.message))
        || (!envelope.errors.is_empty() && signals.any());
    if rate_limited {
        return Err(GithubError::RateLimited);
    }
    let errors: Vec<String> = envelope.errors.into_iter().map(|e| e.message).collect();
    if !errors.is_empty() {
        tracing::warn!(errors = %errors.join("; "), "GraphQL returned errors");
    }
    match envelope.data {
        Some(data) => Ok(GraphQlResponse { data, errors }),
        None => Err(GithubError::GraphQl(errors.join("; "))),
    }
}

async fn decode<T: DeserializeOwned>(response: Response) -> Result<T, GithubError> {
    let bytes = read_body(response, MAX_BODY_BYTES).await?;
    serde_json::from_slice(&bytes).map_err(|e| GithubError::Decode(e.to_string()))
}

/// Read the body, failing as soon as it grows past `limit` bytes.
async fn read_body(mut response: Response, limit: usize) -> Result<Vec<u8>, GithubError> {
    let too_large = || GithubError::Decode(format!("response body larger than {limit} bytes"));
    if response
        .content_length()
        .is_some_and(|len| len > limit as u64)
    {
        return Err(too_large());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if body.len() + chunk.len() > limit {
            return Err(too_large());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Extract a readable message from a GitHub error body:
/// `{"message": "...", "errors": ["..." | {"message": "..."}]}`.
fn error_message(body: &str) -> String {
    const MAX_CHARS: usize = 300;
    let Ok(json) = serde_json::from_str::<serde_json::Value>(body) else {
        return body.chars().take(MAX_CHARS).collect();
    };
    let mut parts: Vec<String> = json["message"]
        .as_str()
        .map(str::to_owned)
        .into_iter()
        .collect();
    if let Some(errors) = json["errors"].as_array() {
        parts.extend(errors.iter().filter_map(|e| {
            e.as_str()
                .or_else(|| e["message"].as_str())
                .map(str::to_owned)
        }));
    }
    parts.join(": ").chars().take(MAX_CHARS).collect()
}

fn next_page(headers: &HeaderMap) -> Option<String> {
    parse_next_link(headers.get(LINK)?.to_str().ok()?)
}

fn parse_next_link(link: &str) -> Option<String> {
    link.split(',').find_map(|part| {
        let (url, rel) = part.split_once(';')?;
        rel.contains("rel=\"next\"").then(|| {
            url.trim()
                .trim_start_matches('<')
                .trim_end_matches('>')
                .to_owned()
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(token: &str) -> SecretString {
        SecretString::from(token)
    }

    fn response(body: Vec<u8>) -> Response {
        Response::from(http::Response::new(body))
    }

    #[tokio::test]
    async fn bodies_over_the_limit_are_refused() {
        assert_eq!(
            read_body(response(vec![b'x'; 10]), 10).await.unwrap().len(),
            10
        );
        assert!(matches!(
            read_body(response(vec![b'x'; 11]), 10).await,
            Err(GithubError::Decode(message)) if message.contains("larger than 10 bytes")
        ));
    }

    #[test]
    fn queries_are_named_by_their_first_field() {
        assert_eq!(
            operation("query($q: String!) {\n  search(query: $q) { x }\n}"),
            "search"
        );
        assert_eq!(operation("query { viewer { login } }"), "viewer");
        assert_eq!(
            operation("query($o0: String!) { p0: repository(owner: $o0) { id } }"),
            "p0"
        );
        assert_eq!(operation("not a query"), "");
    }

    #[test]
    fn error_messages_are_capped() {
        let body = serde_json::json!({ "message": "x".repeat(10_000) }).to_string();
        assert_eq!(error_message(&body).len(), 300);
    }

    #[test]
    fn debug_output_never_contains_the_token() {
        let token = secret("ghp_s3cr3tvalue");
        let client = GithubClient::with_token(&token, API_URL).unwrap();
        let printed = format!("{token:?} {client:?}");
        assert!(!printed.contains("s3cr3t"), "{printed}");
    }

    #[test]
    fn base_url_must_be_https() {
        for insecure in [
            "http://api.github.com",
            "api.github.com",
            "ftp://x",
            "https://",
        ] {
            assert!(
                matches!(
                    GithubClient::with_token(&secret("t"), insecure),
                    Err(GithubError::InsecureUrl(_))
                ),
                "{insecure:?} should be refused"
            );
        }
        assert!(GithubClient::with_token(&secret("t"), "https://ghe.example/api/v3").is_ok());
    }

    #[cfg(feature = "test-server")]
    #[test]
    fn a_test_server_must_be_plain_http_on_this_machine() {
        for local in [
            "http://127.0.0.1:8080",
            "http://127.0.0.1:8080/",
            "http://localhost:1",
        ] {
            assert!(
                GithubClient::for_test_server(&secret("t"), local).is_ok(),
                "{local:?} should be accepted"
            );
        }
        for elsewhere in [
            "https://127.0.0.1:8080",
            "http://127.0.0.1",
            "http://127.0.0.2:8080",
            "http://[::1]:8080",
            "http://127.0.0.1.evil.example:8080",
            "http://localhost.evil.example:8080",
            "http://evil.example:8080",
            "http://user@127.0.0.1:8080",
            "http://127.0.0.1:8080@evil.example:8080",
            "http://127.0.0.1:8080/api",
            "http://127.0.0.1:8080/?x=1",
            "https://api.github.com",
            "127.0.0.1:8080",
            "",
        ] {
            assert!(
                matches!(
                    GithubClient::for_test_server(&secret("t"), elsewhere),
                    Err(GithubError::ForeignUrl(_))
                ),
                "{elsewhere:?} should be refused"
            );
        }
    }

    #[test]
    fn tokens_that_cannot_be_a_header_are_rejected() {
        assert!(matches!(
            GithubClient::with_token(&secret("abc\ndef"), API_URL),
            Err(GithubError::InvalidToken)
        ));
    }

    #[test]
    fn only_urls_under_the_base_url_get_the_token() {
        let client = GithubClient::with_token(&secret("t"), "https://api.github.com/").unwrap();
        let ok = |p: &str| client.url(p).unwrap();
        assert_eq!(ok("/user"), "https://api.github.com/user");
        assert_eq!(
            ok("https://api.github.com/x?page=2"),
            "https://api.github.com/x?page=2"
        );
        for foreign in [
            "https://evil.example/x",
            "http://api.github.com/x",
            "https://api.github.com.evil.example/x",
            "https://api.github.comx/y",
            "user",
            "",
        ] {
            assert!(
                matches!(client.url(foreign), Err(GithubError::ForeignUrl(_))),
                "{foreign:?} should be refused"
            );
        }
    }

    #[test]
    fn finds_next_link() {
        let header = r#"<https://api.github.com/x?page=2>; rel="next", <https://api.github.com/x?page=5>; rel="last""#;
        assert_eq!(
            parse_next_link(header).as_deref(),
            Some("https://api.github.com/x?page=2")
        );
        assert_eq!(parse_next_link(r#"<https://a/x?page=1>; rel="prev""#), None);
    }

    fn envelope(json: serde_json::Value) -> Envelope<serde_json::Value> {
        serde_json::from_value(json).unwrap()
    }

    const EXHAUSTED: RateLimitSignals = RateLimitSignals {
        exhausted: true,
        retry_after: false,
    };

    #[test]
    fn graphql_rate_limits_with_http_200_are_detected() {
        let typed = envelope(serde_json::json!({
            "data": null,
            "errors": [{ "type": "RATE_LIMITED", "message": "API rate limit already exceeded for user ID 1." }]
        }));
        assert!(matches!(
            interpret_graphql(typed, RateLimitSignals::default()),
            Err(GithubError::RateLimited)
        ));

        let by_header =
            envelope(serde_json::json!({ "data": null, "errors": [{ "message": "something" }] }));
        assert!(matches!(
            interpret_graphql(by_header, EXHAUSTED),
            Err(GithubError::RateLimited)
        ));

        let secondary = envelope(serde_json::json!({
            "errors": [{ "message": "You have exceeded a secondary rate limit. Please wait a few minutes." }]
        }));
        assert!(matches!(
            interpret_graphql(secondary, RateLimitSignals::default()),
            Err(GithubError::RateLimited)
        ));
    }

    #[test]
    fn graphql_data_and_other_errors() {
        let ok = envelope(serde_json::json!({ "data": { "x": 1 } }));
        let response = interpret_graphql(ok, EXHAUSTED).unwrap();
        assert_eq!(
            (response.data["x"].as_i64(), response.errors.len()),
            (Some(1), 0)
        );

        let partial = envelope(serde_json::json!({
            "data": { "x": 1 },
            "errors": [{ "type": "FORBIDDEN", "message": "Resource protected by organization SAML enforcement." }]
        }));
        let response = interpret_graphql(partial, RateLimitSignals::default()).unwrap();
        assert_eq!(
            response.errors,
            ["Resource protected by organization SAML enforcement."]
        );

        let failed =
            envelope(serde_json::json!({ "data": null, "errors": [{ "message": "bad query" }] }));
        assert!(matches!(
            interpret_graphql(failed, RateLimitSignals::default()),
            Err(GithubError::GraphQl(m)) if m == "bad query"
        ));
    }

    #[test]
    fn rest_rate_limits_are_detected() {
        let classify = |status, signals, message: &str| {
            classify_failure(status, signals, "/x".into(), message.into())
        };
        let retry = RateLimitSignals {
            exhausted: false,
            retry_after: true,
        };
        let none = RateLimitSignals::default();
        assert!(matches!(
            classify(StatusCode::TOO_MANY_REQUESTS, none, ""),
            GithubError::RateLimited
        ));
        assert!(matches!(
            classify(StatusCode::FORBIDDEN, EXHAUSTED, ""),
            GithubError::RateLimited
        ));
        assert!(matches!(
            classify(StatusCode::FORBIDDEN, retry, ""),
            GithubError::RateLimited
        ));
        assert!(matches!(
            classify(
                StatusCode::FORBIDDEN,
                none,
                "You have exceeded a secondary rate limit"
            ),
            GithubError::RateLimited
        ));
        assert!(matches!(
            classify(
                StatusCode::FORBIDDEN,
                none,
                "Resource not accessible by integration"
            ),
            GithubError::Rejected(_)
        ));
        assert!(matches!(
            classify(StatusCode::UNAUTHORIZED, none, ""),
            GithubError::Unauthorized
        ));
    }

    #[test]
    fn extracts_error_messages() {
        let body = r#"{"message":"Unprocessable Entity","errors":["Can not approve your own pull request"]}"#;
        assert_eq!(
            error_message(body),
            "Unprocessable Entity: Can not approve your own pull request"
        );
        let body = r#"{"message":"Validation Failed","errors":[{"message":"line must be part of the diff"}]}"#;
        assert_eq!(
            error_message(body),
            "Validation Failed: line must be part of the diff"
        );
    }
}
