use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::{Value, json};
use tempcord::serenity::all::{Cache, Http};
use tempcord::{Bot, Inject, Plugin, TempcordBuilder, TempcordConfig};
use tempcord_http::{
    Cookie, HttpPlugin, Method, Middleware, Next, Request, Response, Router, Secret, Server, route,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[route(get, "/health")]
async fn health() -> Value {
    json!({ "ok": true })
}

#[route(get, "/guilds/{guild}/members/{member}")]
async fn member(member: String, request: &Request, guild: u64) -> Value {
    json!({ "guild": guild, "member": member, "path": request.path() })
}

#[route(get, "/guilds/mine")]
async fn mine() -> &'static str {
    "mine"
}

#[route(get, "/guilds/{guild}")]
async fn guild(guild: u64) -> String {
    format!("guild {guild}")
}

#[route([get, post], "/both")]
async fn both(request: &Request) -> String {
    request.method().to_string()
}

#[route(get, "/silent")]
async fn silent() {}

#[route(get, "/boom")]
async fn boom() -> tempcord::Result<Response> {
    tempcord::bail!("the secret database password is hunter2")
}

#[route(get, "/panic")]
async fn panics() -> Response {
    panic!("boom")
}

#[route(post, "/echo")]
async fn echo(request: &Request) -> Response {
    match request.json::<Value>() {
        Some(body) => Response::json(&json!({ "got": body, "since": request.query("since") })).status(201),
        None => Response::bad_request("Expected JSON"),
    }
}

struct VerifySignature(&'static str);

#[tempcord::async_trait]
impl Middleware for VerifySignature {
    async fn handle(&self, request: Request, next: Next<'_>) -> tempcord::Result<Response> {
        let signature = request.header("x-signature").unwrap_or_default();
        if !Secret::signed(request.body(), signature, self.0) {
            return Ok(Response::unauthorized());
        }
        next.run(request).await
    }
}

static WEBHOOKS: AtomicU32 = AtomicU32::new(0);

#[route(post, "/webhook", middleware = [VerifySignature("s3cret")])]
async fn webhook() {
    WEBHOOKS.fetch_add(1, Ordering::SeqCst);
}

struct Trail(&'static str);

#[tempcord::async_trait]
impl Middleware for Trail {
    async fn handle(&self, request: Request, next: Next<'_>) -> tempcord::Result<Response> {
        let response = next.run(request).await?;
        let trail = response.header_value("x-trail").unwrap_or_default().to_owned();
        Ok(response.header("X-Trail", format!("{trail}{}", self.0)))
    }
}

#[route(get, "/trail", middleware = [Trail("outer"), Trail("inner,")])]
async fn trail() -> &'static str {
    "ok"
}

pub struct Hits {
    count: AtomicU32,
}

#[route(get, "/login")]
async fn login(request: &Request, hits: Inject<Hits>) -> Response {
    hits.count.fetch_add(1, Ordering::SeqCst);
    let token = request.bearer_token().unwrap_or_default();
    if !Secret::matches("letmein", token) {
        return Response::unauthorized();
    }
    Response::no_content().cookie(&Cookie::new("session", "a b").secure(true))
}

fn bot() -> Bot {
    let tempcord = TempcordBuilder::new(TempcordConfig::default())
        .service(Hits { count: AtomicU32::new(0) })
        .build()
        .expect("valid declarations");
    Bot::new(Arc::new(Http::new("")), Arc::new(Cache::new()), Arc::new(tempcord))
}

async fn send(request: impl Into<Request>) -> Response {
    Router::discover().unwrap().handle(&bot(), request.into()).await
}

#[tokio::test]
async fn a_route_answers_its_own_path() {
    let response = send(Request::builder(Method::GET, "/health")).await;
    assert_eq!(response.status_code(), 200);
    assert_eq!(response.json_body(), json!({ "ok": true }));
    assert_eq!(response.header_value("content-type"), Some("application/json; charset=utf-8"));
}

#[tokio::test]
async fn segments_reach_the_handler_by_name_and_type() {
    let response = send(Request::builder(Method::GET, "/guilds/7/members/vlad/")).await;
    assert_eq!(response.json_body(), json!({ "guild": 7, "member": "vlad", "path": "/guilds/7/members/vlad/" }));

    // A segment that doesn't parse is nothing here, and a segment never swallows a slash.
    assert_eq!(send(Request::builder(Method::GET, "/guilds/abc")).await.status_code(), 404);
    assert_eq!(send(Request::builder(Method::GET, "/guilds/7/x")).await.status_code(), 404);
}

#[tokio::test]
async fn a_literal_path_wins_over_a_segment() {
    assert_eq!(send(Request::builder(Method::GET, "/guilds/mine")).await.body_bytes(), b"mine");
    assert_eq!(send(Request::builder(Method::GET, "/guilds/5")).await.body_bytes(), b"guild 5");
}

#[tokio::test]
async fn the_wrong_method_is_405_not_404() {
    assert_eq!(send(Request::builder(Method::POST, "/both")).await.body_bytes(), b"POST");

    let response = send(Request::builder(Method::DELETE, "/health")).await;
    assert_eq!(response.status_code(), 405);
    assert_eq!(response.header_value("allow"), Some("GET"));
    assert_eq!(send(Request::builder(Method::GET, "/nothing")).await.status_code(), 404);
}

#[tokio::test]
async fn nothing_to_say_is_204_and_a_failure_is_a_bare_500() {
    assert_eq!(send(Request::builder(Method::GET, "/silent")).await.status_code(), 204);

    let response = send(Request::builder(Method::GET, "/boom")).await;
    assert_eq!(response.status_code(), 500);
    assert!(!String::from_utf8_lossy(response.body_bytes()).contains("hunter2"));
}

#[tokio::test]
async fn bodies_and_queries_are_read_from_the_request() {
    let response = send(Request::builder(Method::POST, "/echo?since=a%20b").json(&json!({ "x": 1 }))).await;
    assert_eq!(response.status_code(), 201);
    assert_eq!(response.json_body(), json!({ "got": { "x": 1 }, "since": "a b" }));

    let response = send(Request::builder(Method::POST, "/echo").body("not json")).await;
    assert_eq!(response.status_code(), 400);
}

#[tokio::test]
async fn middleware_may_refuse_before_the_route_runs() {
    let body = r#"{"event":"push"}"#;
    let refused = send(Request::builder(Method::POST, "/webhook").header("x-signature", "sha256=00").body(body)).await;
    assert_eq!(refused.status_code(), 401);
    assert_eq!(WEBHOOKS.load(Ordering::SeqCst), 0);

    let signature = format!("sha256={}", Secret::sign(body.as_bytes(), "s3cret"));
    let accepted = send(Request::builder(Method::POST, "/webhook").header("x-signature", &signature).body(body)).await;
    assert_eq!(accepted.status_code(), 204);
    assert_eq!(WEBHOOKS.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn the_first_middleware_is_outermost() {
    let response = send(Request::builder(Method::GET, "/trail")).await;
    assert_eq!(response.header_value("x-trail"), Some("inner,outer"));
}

#[tokio::test]
async fn services_tokens_and_cookies() {
    let refused = send(Request::builder(Method::GET, "/login").header("authorization", "Bearer nope")).await;
    assert_eq!(refused.status_code(), 401);

    let response = send(Request::builder(Method::GET, "/login").header("authorization", "Bearer letmein")).await;
    assert_eq!(response.header_value("set-cookie"), Some("session=a%20b; Path=/; Secure; HttpOnly; SameSite=Lax"));

    let request = Request::builder(Method::GET, "/").header("cookie", "a=1; session=x%3Dy").build();
    assert_eq!(request.cookie("session").as_deref(), Some("x=y"));
}

#[test]
fn secrets_compare_whole() {
    assert!(Secret::matches("abc", "abc"));
    assert!(!Secret::matches("abc", "abd"));
    assert!(!Secret::matches("", ""));
    assert!(!Secret::signed(b"body", "", "key"));
}

#[test]
fn the_plugin_lists_its_routes() {
    let lines = HttpPlugin::default().list();
    assert!(lines.contains(&"GET /health  routes::health".to_owned()), "{lines:?}");
    assert!(lines.contains(&"GET|POST /both  routes::both".to_owned()), "{lines:?}");
}

async fn raw(address: std::net::SocketAddr, request: &str) -> String {
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    response
}

#[tokio::test]
async fn over_a_real_socket() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = Arc::new(Server::new(Router::discover().unwrap(), bot()).max_body(16));
    tokio::spawn(server.serve(listener));

    let ok = raw(address, "GET /health HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await;
    assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
    assert!(ok.ends_with(r#"{"ok":true}"#), "{ok}");

    let panicked = raw(address, "GET /panic HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await;
    assert!(panicked.starts_with("HTTP/1.1 500"), "{panicked}");

    let big = format!("POST /echo HTTP/1.1\r\nHost: x\r\nContent-Length: 40\r\nConnection: close\r\n\r\n{}", "x".repeat(40));
    assert!(raw(address, &big).await.starts_with("HTTP/1.1 413"));

    // Still serving after all that.
    assert!(raw(address, "GET /silent HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await.starts_with("HTTP/1.1 204"));
}
