# Tempcord HTTP

An HTTP server that runs **inside** the bot, next to the gateway, so a route reaches what the
bot knows: the live connection, the cache, the services. `/health` can say what the gateway is
actually doing; a webhook from outside can post to a channel the moment it arrives.

A port of [tempcord/http](https://github.com/Tempcord/http).

## Setup

Add `tempcord-http` to the bot's dependencies. That's all: the plugin is found like a command
and listens as the bot starts, before the gateway opens. Routes get the bot's REST API at once
and its cache once the gateway is ready. Nothing listens when there are no routes.

## A route

```rust
use tempcord::prelude::*;
use tempcord_http::{Response, route};

#[route(get, "/guilds/{guild}/members/{member}")]
async fn member(bot: &Bot, guild: u64, member: String) -> Response {
    …
}
```

Parameters, in any order:

- one named after each `{segment}`: a `String`, or anything that parses from text. A value that
  doesn't parse answers `404`. A segment never spans a slash.
- `&Request`, `&Bot` or `Bot`, and services as `Inject<T>`.

Several methods: `#[route([get, head], "/health")]`. A literal path wins over one with a
segment, so `/guilds/mine` works next to `/guilds/{guild}`. A trailing slash makes no
difference.

Checked when the bot is compiled: a path that doesn't start with `/`, a segment that isn't a
whole part of the path (`/file.{ext}`), one named twice, a parameter named after no segment, an
unknown method, a function that isn't `async`. Two routes answering the same request stop the
bot at start.

## Answers

```rust
Response::json(&value)                 // or return a serde_json::Value
Response::text("pong")                 // or return a String
Response::no_content()                 // or return ()
Response::not_found()
Response::bad_request("Expected JSON")
Response::unauthorized()
Response::forbidden()
Response::error(409, "Taken")          // {"error": "Taken"}
response.status(201).header("X-Trace", id).cookie(&cookie)
```

A route that returns an error, or panics, is logged and answers `500` with nothing more: an
error message isn't something to hand to whoever is on the other end. A path served under
another method answers `405` with `Allow`, not `404`. A body over `HTTP_MAX_BODY` answers `413`.

## Reading a request

```rust
request.method();          // &Method
request.path();
request.parameter("guild");
request.query("since");    // decoded
request.header("X-Signature");
request.body();            // the raw bytes
request.text();
request.json::<T>();       // None when it isn't what T expects
request.cookie("session");
request.bearer_token();    // from "Authorization: Bearer …"
```

## Middleware

```rust
struct VerifySignature { secret: String }

#[async_trait]
impl Middleware for VerifySignature {
    async fn handle(&self, request: Request, next: Next<'_>) -> tempcord::Result<Response> {
        let signature = request.header("X-Hub-Signature-256").unwrap_or_default();
        if !Secret::signed(request.body(), signature, &self.secret) {
            return Ok(Response::unauthorized());
        }
        next.run(request).await
    }
}
```

The first listed is outermost. Answering without calling `next` stops there: neither the route
nor any middleware behind it runs.

## Deciding who is asking

`Secret::matches(expected, given)` compares in constant time, and an empty `expected` matches
nothing. `Secret::signed(body, signature, secret)` checks a hex HMAC-SHA256 (with or without
`sha256=`) over the **raw** body. `Secret::sign` makes one.

Cookies: `Cookie::new("session", id).secure(true).max_age(…)`, `Cookie::forget("session")`.
`HttpOnly`, `SameSite=Lax` and `Path=/` by default; `Secure` is yours to turn on, because behind
a plain-HTTP proxy the browser would never send it back.

There are no sessions. A route's state lives in services or in the request, never in globals.

## Configuration

| Variable | Default |
| --- | --- |
| `HTTP_HOST` | `127.0.0.1` |
| `HTTP_PORT` | `8080` |
| `HTTP_ENABLED` | `true` |
| `HTTP_MAX_BODY` | `1048576` bytes |

**Loopback by default, on purpose.** A route that reaches the live bot isn't something to put on
the internet by accident: put a reverse proxy in front, or set the host knowing what's behind
it. A port already taken is logged rather than stopping the bot.

## Tests

```rust
let response = Router::discover()?.handle(&bot, Request::builder(Method::GET, "/health").build()).await;
assert_eq!(response.json_body()["connected"], false);
```

`cargo run -- list` shows every route.

## Not ported

Routes on methods of a type; keep related routes as functions in one module.
