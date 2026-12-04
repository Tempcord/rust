//! An HTTP server that runs inside the bot, with routes declared like commands.
//!
//! ```ignore
//! use tempcord_http::{Response, route};
//!
//! #[route(get, "/health")]
//! async fn health(bot: &Bot) -> Response {
//!     Response::json(&json!({ "connected": bot.serenity().is_some() }))
//! }
//! ```
//!
//! Adding the crate is the whole setup: its plugin is found like a command, and listens as the
//! bot starts.

mod request;
mod response;
mod router;
mod secret;
mod server;

use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use tempcord::{Bot, Plugin};

pub use hyper::Method;
pub use tempcord_http_path::{Path, decode};
pub use request::{Request, RequestBuilder};
pub use response::{Cookie, IntoResponse, Response, SameSite};
pub use router::{Middleware, Next, RouteDef, RouteFn, RouteRegistration, Router};
pub use secret::Secret;
pub use server::{HttpConfig, Server};
pub use tempcord_http_macros::route;

/// Serves every discovered route, from before the gateway opens; routes get the connected bot,
/// with its cache, once it's ready. Found on its own; configured by [`HttpConfig`].
#[derive(Default)]
pub struct HttpPlugin {
    server: OnceLock<Arc<Server>>,
}

#[async_trait]
impl Plugin for HttpPlugin {
    async fn boot(&self, bot: &Bot) -> tempcord::Result {
        let config = HttpConfig::from_env();
        let router = Router::discover()?;
        if !config.enabled || router.routes().is_empty() {
            return Ok(());
        }

        // A port already taken is logged, not fatal: a bot that won't connect because a
        // stale process holds 8080 is a bad trade.
        let listener = match tokio::net::TcpListener::bind(config.socket()?).await {
            Ok(listener) => listener,
            Err(error) => {
                tracing::error!(target: "tempcord::http", "Could not listen on {}: {error}", config.address());
                return Ok(());
            }
        };

        let count = router.routes().len();
        let server = Arc::new(Server::new(router, bot.clone()).max_body(config.max_body));
        let _ = self.server.set(Arc::clone(&server));
        tokio::spawn(async move {
            if let Err(error) = server.serve(listener).await {
                tracing::error!(target: "tempcord::http", "HTTP stopped: {error}");
            }
        });
        tracing::info!(target: "tempcord::http", "HTTP listening on {} with {count} route(s).", config.address());
        Ok(())
    }

    async fn connected(&self, bot: &Bot) -> tempcord::Result {
        if let Some(server) = self.server.get() {
            server.set_bot(bot.clone());
        }
        Ok(())
    }

    fn list(&self) -> Vec<String> {
        let Ok(router) = Router::discover() else {
            return Vec::new();
        };
        router
            .routes()
            .iter()
            .map(|route| {
                let methods: Vec<String> = route.methods.iter().map(ToString::to_string).collect();
                format!("{} {}  {}", methods.join("|"), route.path.pattern(), route.source)
            })
            .collect()
    }
}

tempcord::plugin!(HttpPlugin::default());

#[doc(hidden)]
pub mod __private {
    pub use inventory;
}
