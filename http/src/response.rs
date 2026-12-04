use std::time::Duration;

use bytes::Bytes;
use hyper::StatusCode;
use serde::Serialize;
use serde_json::json;

/// What a route answers.
#[derive(Debug, Clone)]
#[must_use]
pub struct Response {
    status: StatusCode,
    headers: Vec<(String, String)>,
    body: Bytes,
}

impl Response {
    pub fn new(status: u16) -> Self {
        Self {
            status: StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            headers: Vec::new(),
            body: Bytes::new(),
        }
    }

    /// # Panics
    ///
    /// When `body` can't be written as JSON, such as a map with non-string keys.
    pub fn json(body: &impl Serialize) -> Self {
        Self::new(200)
            .header("Content-Type", "application/json; charset=utf-8")
            .body(serde_json::to_vec(body).expect("serializable as JSON"))
    }

    pub fn text(body: impl Into<String>) -> Self {
        Self::new(200).header("Content-Type", "text/plain; charset=utf-8").body(body.into())
    }

    pub fn no_content() -> Self {
        Self::new(204)
    }

    pub fn not_found() -> Self {
        Self::error(404, "Not Found")
    }

    pub fn bad_request(message: &str) -> Self {
        Self::error(400, message)
    }

    pub fn unauthorized() -> Self {
        Self::error(401, "Unauthorized")
    }

    pub fn forbidden() -> Self {
        Self::error(403, "Forbidden")
    }

    /// `{"error": message}` with the status.
    pub fn error(status: u16, message: &str) -> Self {
        Self::json(&json!({ "error": message })).status(status)
    }

    pub fn status(mut self, status: u16) -> Self {
        self.status = StatusCode::from_u16(status).unwrap_or(self.status);
        self
    }

    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        let name = name.into();
        self.headers.retain(|(existing, _)| !existing.eq_ignore_ascii_case(&name) || name.eq_ignore_ascii_case("set-cookie"));
        self.headers.push((name, value.into()));
        self
    }

    pub fn body(mut self, body: impl Into<Bytes>) -> Self {
        self.body = body.into();
        self
    }

    pub fn cookie(mut self, cookie: &Cookie) -> Self {
        self.headers.push(("Set-Cookie".to_owned(), cookie.header()));
        self
    }

    pub fn status_code(&self) -> u16 {
        self.status.as_u16()
    }

    pub fn header_value(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }

    pub fn headers(&self) -> &[(String, String)] {
        &self.headers
    }

    pub fn body_bytes(&self) -> &[u8] {
        &self.body
    }

    /// The body read as JSON, for tests.
    pub fn json_body(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or(serde_json::Value::Null)
    }

    pub(crate) fn into_hyper(self) -> hyper::Response<http_body_util::Full<Bytes>> {
        let mut response = hyper::Response::new(http_body_util::Full::new(self.body));
        *response.status_mut() = self.status;
        for (name, value) in self.headers {
            if let (Ok(name), Ok(value)) = (
                hyper::header::HeaderName::try_from(name),
                hyper::header::HeaderValue::try_from(value),
            ) {
                response.headers_mut().append(name, value);
            }
        }
        response
    }
}

/// What a route function may return.
pub trait IntoResponse {
    /// # Errors
    ///
    /// The handler's own error, answered with `500`.
    fn into_response(self) -> tempcord::Result<Response>;
}

impl IntoResponse for Response {
    fn into_response(self) -> tempcord::Result<Response> {
        Ok(self)
    }
}

/// Nothing to say: `204`.
impl IntoResponse for () {
    fn into_response(self) -> tempcord::Result<Response> {
        Ok(Response::no_content())
    }
}

impl IntoResponse for String {
    fn into_response(self) -> tempcord::Result<Response> {
        Ok(Response::text(self))
    }
}

impl IntoResponse for &'static str {
    fn into_response(self) -> tempcord::Result<Response> {
        Ok(Response::text(self))
    }
}

impl IntoResponse for serde_json::Value {
    fn into_response(self) -> tempcord::Result<Response> {
        Ok(Response::json(&self))
    }
}

impl<T: IntoResponse> IntoResponse for tempcord::Result<T> {
    fn into_response(self) -> tempcord::Result<Response> {
        self?.into_response()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SameSite {
    Strict,
    Lax,
    None,
}

/// A cookie to set. `HttpOnly`, `SameSite=Lax` and `Path=/` unless changed. `Secure` is
/// yours to turn on: behind a plain-HTTP proxy the browser would never send it back, which
/// looks like a login loop.
#[derive(Debug, Clone)]
pub struct Cookie {
    name: String,
    value: String,
    max_age: Option<Duration>,
    path: String,
    domain: Option<String>,
    secure: bool,
    http_only: bool,
    same_site: SameSite,
}

impl Cookie {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            max_age: None,
            path: "/".to_owned(),
            domain: None,
            secure: false,
            http_only: true,
            same_site: SameSite::Lax,
        }
    }

    /// A cookie that tells the browser to drop `name`.
    pub fn forget(name: impl Into<String>) -> Self {
        Self::new(name, "").max_age(Duration::ZERO)
    }

    #[must_use]
    pub fn max_age(mut self, age: Duration) -> Self {
        self.max_age = Some(age);
        self
    }

    #[must_use]
    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.path = path.into();
        self
    }

    #[must_use]
    pub fn domain(mut self, domain: impl Into<String>) -> Self {
        self.domain = Some(domain.into());
        self
    }

    #[must_use]
    pub fn secure(mut self, secure: bool) -> Self {
        self.secure = secure;
        self
    }

    #[must_use]
    pub fn http_only(mut self, http_only: bool) -> Self {
        self.http_only = http_only;
        self
    }

    #[must_use]
    pub fn same_site(mut self, same_site: SameSite) -> Self {
        self.same_site = same_site;
        self
    }

    /// The `Set-Cookie` value.
    pub fn header(&self) -> String {
        let value: String = self
            .value
            .bytes()
            .map(|byte| match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (byte as char).to_string(),
                _ => format!("%{byte:02X}"),
            })
            .collect();
        let mut parts = vec![format!("{}={value}", self.name)];
        if let Some(age) = self.max_age {
            parts.push(format!("Max-Age={}", age.as_secs()));
        }
        parts.push(format!("Path={}", self.path));
        if let Some(domain) = &self.domain {
            parts.push(format!("Domain={domain}"));
        }
        if self.secure {
            parts.push("Secure".to_owned());
        }
        if self.http_only {
            parts.push("HttpOnly".to_owned());
        }
        parts.push(format!("SameSite={:?}", self.same_site));
        parts.join("; ")
    }
}
