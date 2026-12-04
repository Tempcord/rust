use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use hyper::Method;
use tempcord::Bot;
use tempcord::definition::BoxFuture;

use crate::{Path, Request, Response};

/// What a `#[route]` function becomes.
pub type RouteFn = fn(Bot, Request) -> BoxFuture<tempcord::Result<Response>>;

/// A route: the methods and path it answers, the middleware around it, and its handler.
pub struct RouteDef {
    pub methods: Vec<Method>,
    pub path: Path,
    pub middleware: Vec<Arc<dyn Middleware>>,
    pub run: RouteFn,
    /// Where it's declared, as `module::function`.
    pub source: &'static str,
}

#[doc(hidden)]
pub struct RouteRegistration(pub fn() -> RouteDef);

inventory::collect!(RouteRegistration);

/// A check that runs before a route and may answer instead of it.
///
/// ```ignore
/// pub struct VerifySignature;
///
/// #[async_trait]
/// impl Middleware for VerifySignature {
///     async fn handle(&self, request: Request, next: Next<'_>) -> tempcord::Result<Response> {
///         let signature = request.header("X-Hub-Signature-256").unwrap_or_default();
///         if !Secret::signed(request.body(), signature, &self.secret) {
///             return Ok(Response::unauthorized());
///         }
///         next.run(request).await
///     }
/// }
/// ```
///
/// The first listed is outermost. Answering without calling `next` stops there: neither the
/// route nor the middleware behind runs.
#[async_trait]
pub trait Middleware: Send + Sync + 'static {
    async fn handle(&self, request: Request, next: Next<'_>) -> tempcord::Result<Response>;
}

/// The rest of the chain: the middleware after this one, then the route.
pub struct Next<'a> {
    chain: &'a [Arc<dyn Middleware>],
    run: RouteFn,
    bot: &'a Bot,
}

impl Next<'_> {
    /// # Errors
    ///
    /// Whatever the route or a later middleware returns.
    pub async fn run(self, request: Request) -> tempcord::Result<Response> {
        match self.chain.split_first() {
            Some((middleware, rest)) => {
                middleware.handle(request, Next { chain: rest, run: self.run, bot: self.bot }).await
            }
            None => (self.run)(self.bot.clone(), request).await,
        }
    }
}

/// Every route, matched literal paths first.
#[derive(Default)]
pub struct Router {
    routes: Vec<RouteDef>,
}

impl Router {
    /// Every route linked into the binary.
    ///
    /// # Errors
    ///
    /// When two routes answer the same method and path.
    pub fn discover() -> tempcord::Result<Self> {
        Self::new(inventory::iter::<RouteRegistration>.into_iter().map(|registration| (registration.0)()).collect())
    }

    /// # Errors
    ///
    /// When two routes answer the same method and path.
    pub fn new(mut routes: Vec<RouteDef>) -> tempcord::Result<Self> {
        let mut seen: BTreeMap<(String, String), &'static str> = BTreeMap::new();
        let mut clashes = Vec::new();
        for route in &routes {
            let shape: String = route.path.pattern().split('/').map(|part| if part.starts_with('{') { "{}" } else { part }).collect::<Vec<_>>().join("/");
            for method in &route.methods {
                if let Some(first) = seen.insert((method.to_string(), shape.trim_end_matches('/').to_owned()), route.source) {
                    clashes.push(format!("{method} {} in {first} and {}", route.path.pattern(), route.source));
                }
            }
        }
        if !clashes.is_empty() {
            tempcord::bail!("Two routes answer the same request: {}", clashes.join("; "));
        }

        routes.sort_by(|a, b| a.path.specificity().cmp(&b.path.specificity()).then(a.path.pattern().cmp(b.path.pattern())));
        Ok(Self { routes })
    }

    pub fn routes(&self) -> &[RouteDef] {
        &self.routes
    }

    /// Answer a request. A path served under other methods answers `405` rather than `404`:
    /// "you asked wrongly" isn't "there's nothing here". A route that fails is logged and
    /// answers `500` with nothing more; an error message isn't something to hand to whoever
    /// is on the other end.
    pub async fn handle(&self, bot: &Bot, request: Request) -> Response {
        let mut allowed: Vec<&Method> = Vec::new();

        for route in &self.routes {
            let Some(parameters) = route.path.matches(request.path()) else {
                continue;
            };
            if !route.methods.contains(request.method()) {
                allowed.extend(&route.methods);
                continue;
            }

            let request = request.with_parameters(parameters);
            let next = Next { chain: &route.middleware, run: route.run, bot };
            return match next.run(request).await {
                Ok(response) => response,
                Err(error) => {
                    tracing::error!(target: "tempcord::http", "{} {} failed: {error:#}", route.methods[0], route.path.pattern());
                    Response::error(500, "Internal Server Error")
                }
            };
        }

        if allowed.is_empty() {
            Response::not_found()
        } else {
            let allow: Vec<String> = allowed.iter().map(ToString::to_string).collect();
            Response::error(405, "Method Not Allowed").header("Allow", allow.join(", "))
        }
    }
}
