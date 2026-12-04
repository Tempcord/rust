use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, RwLock};

use bytes::Bytes;
use http_body_util::{BodyExt, Limited};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use tempcord::Bot;
use tokio::net::TcpListener;

use crate::{Request, Response, Router};

/// Serves a [`Router`] over HTTP/1.1. The plugin runs one; build your own only to serve routes
/// some other way.
pub struct Server {
    router: Router,
    bot: RwLock<Bot>,
    max_body: usize,
}

impl Server {
    pub fn new(router: Router, bot: Bot) -> Self {
        Self { router, bot: RwLock::new(bot), max_body: 1024 * 1024 }
    }

    /// Bodies over this many bytes are answered with `413`. 1 MiB unless changed.
    #[must_use]
    pub fn max_body(mut self, bytes: usize) -> Self {
        self.max_body = bytes;
        self
    }

    /// The bot routes get from now on, such as the connected one once the gateway is ready.
    pub fn set_bot(&self, bot: Bot) {
        *self.bot.write().expect("not poisoned") = bot;
    }

    pub fn router(&self) -> &Router {
        &self.router
    }

    /// Accept connections until the task is dropped.
    ///
    /// # Errors
    ///
    /// When the listener stops accepting.
    pub async fn serve(self: Arc<Self>, listener: TcpListener) -> std::io::Result<()> {
        loop {
            let (stream, _) = listener.accept().await?;
            let server = Arc::clone(&self);
            tokio::spawn(async move {
                let service = service_fn(move |request| {
                    let server = Arc::clone(&server);
                    async move { Ok::<_, Infallible>(server.answer(request).await.into_hyper()) }
                });
                let _ = http1::Builder::new().serve_connection(TokioIo::new(stream), service).await;
            });
        }
    }

    async fn answer(self: Arc<Self>, request: hyper::Request<Incoming>) -> Response {
        let (parts, body) = request.into_parts();
        let body: Bytes = match Limited::new(body, self.max_body).collect().await {
            Ok(collected) => collected.to_bytes(),
            Err(_) => return Response::error(413, "Payload Too Large"),
        };
        let uri = parts.uri.path_and_query().map_or("/", |path| path.as_str());
        let request = Request::builder(parts.method, uri).headers(parts.headers).body(body).build();
        let bot = self.bot.read().expect("not poisoned").clone();

        // On a task of its own, so a route that panics answers 500 like one that fails.
        let server = Arc::clone(&self);
        match tokio::spawn(async move { server.router.handle(&bot, request).await }).await {
            Ok(response) => response,
            Err(_) => {
                tracing::error!(target: "tempcord::http", "A route panicked.");
                Response::error(500, "Internal Server Error")
            }
        }
    }
}

/// `HTTP_HOST` (`127.0.0.1`), `HTTP_PORT` (`8080`), `HTTP_ENABLED` (`true`) and
/// `HTTP_MAX_BODY` in bytes (1 MiB).
///
/// Loopback by default, on purpose: a route that reaches the live bot isn't something to put
/// on the internet by accident. Put a reverse proxy in front, or set the host knowing what's
/// behind it.
#[derive(Debug, Clone)]
pub struct HttpConfig {
    pub host: String,
    pub port: u16,
    pub enabled: bool,
    pub max_body: usize,
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self { host: "127.0.0.1".to_owned(), port: 8080, enabled: true, max_body: 1024 * 1024 }
    }
}

impl HttpConfig {
    pub fn from_env() -> Self {
        let var = |name: &str| std::env::var(name).ok().filter(|value| !value.trim().is_empty());
        let defaults = Self::default();
        Self {
            host: var("HTTP_HOST").unwrap_or(defaults.host),
            port: var("HTTP_PORT").and_then(|port| port.parse().ok()).unwrap_or(defaults.port),
            enabled: var("HTTP_ENABLED").is_none_or(|value| !matches!(value.to_ascii_lowercase().as_str(), "false" | "0" | "no" | "off")),
            max_body: var("HTTP_MAX_BODY").and_then(|bytes| bytes.parse().ok()).unwrap_or(defaults.max_body),
        }
    }

    pub fn address(&self) -> String {
        if self.host.contains(':') { format!("[{}]:{}", self.host, self.port) } else { format!("{}:{}", self.host, self.port) }
    }

    pub(crate) fn socket(&self) -> std::io::Result<SocketAddr> {
        self.address().parse().map_err(|_| std::io::Error::other(format!("`{}` isn't an IP address and port", self.address())))
    }
}

