use std::collections::HashMap;
use std::sync::Arc;

use bytes::Bytes;
use hyper::header::{AUTHORIZATION, COOKIE};
use hyper::{HeaderMap, Method};
use serde::de::DeserializeOwned;

use crate::decode;

/// A request a route is answering. Cheap to clone.
#[derive(Clone)]
pub struct Request(Arc<Inner>);

struct Inner {
    method: Method,
    path: String,
    query: String,
    headers: HeaderMap,
    body: Bytes,
    parameters: HashMap<String, String>,
}

impl Request {
    /// A request built by hand, for tests: `Request::builder(Method::GET, "/health?full=1")`.
    pub fn builder(method: Method, uri: &str) -> RequestBuilder {
        let (path, query) = uri.split_once('?').unwrap_or((uri, ""));
        RequestBuilder {
            method,
            path: path.to_owned(),
            query: query.to_owned(),
            headers: HeaderMap::new(),
            body: Bytes::new(),
        }
    }

    pub(crate) fn with_parameters(&self, parameters: HashMap<String, String>) -> Self {
        let inner = &self.0;
        Self(Arc::new(Inner {
            method: inner.method.clone(),
            path: inner.path.clone(),
            query: inner.query.clone(),
            headers: inner.headers.clone(),
            body: inner.body.clone(),
            parameters,
        }))
    }

    pub fn method(&self) -> &Method {
        &self.0.method
    }

    pub fn path(&self) -> &str {
        &self.0.path
    }

    /// A named segment of the route's path.
    pub fn parameter(&self, name: &str) -> Option<&str> {
        self.0.parameters.get(name).map(String::as_str)
    }

    /// A query string value, decoded.
    pub fn query(&self, name: &str) -> Option<String> {
        self.0.query.split('&').find_map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(&key.replace('+', " ")) == name).then(|| decode(&value.replace('+', " ")))
        })
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.0.headers.get(name)?.to_str().ok()
    }

    pub fn headers(&self) -> &HeaderMap {
        &self.0.headers
    }

    /// The raw body. Verify signatures over this, not over re-encoded JSON.
    pub fn body(&self) -> &[u8] {
        &self.0.body
    }

    /// The body as text, or `None` when it isn't UTF-8.
    pub fn text(&self) -> Option<&str> {
        std::str::from_utf8(&self.0.body).ok()
    }

    /// The body decoded from JSON, or `None` when it isn't what `T` expects. A body that isn't
    /// what was asked for is an ordinary thing to get from the internet; answer it with
    /// [`Response::bad_request`](crate::Response::bad_request).
    pub fn json<T: DeserializeOwned>(&self) -> Option<T> {
        serde_json::from_slice(&self.0.body).ok()
    }

    pub fn cookie(&self, name: &str) -> Option<String> {
        self.0.headers.get_all(COOKIE).iter().filter_map(|value| value.to_str().ok()).find_map(|header| {
            header.split(';').find_map(|pair| {
                let (key, value) = pair.trim().split_once('=')?;
                (key == name).then(|| decode(value))
            })
        })
    }

    /// The token from `Authorization: Bearer …`.
    pub fn bearer_token(&self) -> Option<&str> {
        let value = self.0.headers.get(AUTHORIZATION)?.to_str().ok()?;
        let (scheme, token) = value.split_once(' ')?;
        scheme.eq_ignore_ascii_case("bearer").then(|| token.trim()).filter(|token| !token.is_empty())
    }
}

#[must_use]
pub struct RequestBuilder {
    method: Method,
    path: String,
    query: String,
    headers: HeaderMap,
    body: Bytes,
}

impl RequestBuilder {
    /// # Panics
    ///
    /// When the name or value isn't a valid header.
    pub fn header(mut self, name: &'static str, value: &str) -> Self {
        self.headers.append(name, value.parse().expect("a valid header value"));
        self
    }

    pub fn body(mut self, body: impl Into<Bytes>) -> Self {
        self.body = body.into();
        self
    }

    pub fn json(self, value: &serde_json::Value) -> Self {
        self.header("content-type", "application/json").body(value.to_string())
    }

    pub fn build(self) -> Request {
        Request(Arc::new(Inner {
            method: self.method,
            path: self.path,
            query: self.query,
            headers: self.headers,
            body: self.body,
            parameters: HashMap::new(),
        }))
    }

    pub(crate) fn headers(mut self, headers: HeaderMap) -> Self {
        self.headers = headers;
        self
    }
}

impl From<RequestBuilder> for Request {
    fn from(builder: RequestBuilder) -> Self {
        builder.build()
    }
}
