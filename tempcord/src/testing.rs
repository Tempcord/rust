//! Test a bot's commands and components without Discord.
//!
//! [`FakeDiscord`] answers the REST calls a handler makes and records them, so a test can
//! dispatch an interaction it built and assert on the reply:
//!
//! ```ignore
//! let discord = FakeDiscord::start().await;
//! let bot = discord.bot(tempcord);
//!
//! tempcord.dispatch(&bot, testing::slash("ping", json!([]))).await?;
//!
//! assert_eq!(discord.replies()[0]["data"]["content"], "Ping, world!");
//! ```
//!
//! Every request is answered `204 No Content` unless the test registers an answer for it with
//! [`FakeDiscord::respond`], which is how a handler that reads from Discord (the guild's roles,
//! a member) gets something to read:
//!
//! ```ignore
//! discord.respond("GET", "/guilds/20/roles", 200, json!([{ "id": "1", "name": "PC", … }]));
//! discord.respond("GET", "/guilds/20/members/30", 404, json!({ "code": 10007, "message": "Unknown Member" }));
//! ```

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use serenity::all::{Cache, HttpBuilder, Interaction};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

use crate::{Bot, Tempcord};

/// A request a handler sent to Discord.
#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub body: Value,
}

/// An answer registered with [`FakeDiscord::respond`].
#[derive(Debug, Clone)]
struct Canned {
    method: String,
    path: String,
    status: u16,
    body: Value,
}

type Answers = Arc<Mutex<Vec<Canned>>>;

/// A stand-in for Discord's REST API on a local port.
pub struct FakeDiscord {
    address: String,
    requests: Arc<Mutex<Vec<Request>>>,
    answers: Answers,
}

impl FakeDiscord {
    /// # Panics
    ///
    /// When no local port is free.
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free local port");
        let address = format!("http://{}", listener.local_addr().expect("bound"));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let answers: Answers = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&requests);
        let canned = Arc::clone(&answers);

        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let recorded = Arc::clone(&recorded);
                let canned = Arc::clone(&canned);
                tokio::spawn(async move {
                    let _ = answer(stream, &recorded, &canned).await;
                });
            }
        });

        Self { address, requests, answers }
    }

    /// Answer every later `method` request whose path ends with `path` with `status` and the
    /// JSON `body`, instead of `204 No Content`. The query string is not part of the path, and
    /// `path` is matched on whole segments, so `/guilds/20/members` is the member list and not
    /// `/guilds/20/members/30`. Registering the same method and path again replaces the answer.
    pub fn respond(&self, method: &str, path: &str, status: u16, body: Value) {
        let mut answers = self.answers.lock().expect("not poisoned");
        answers.retain(|canned| !(canned.method.eq_ignore_ascii_case(method) && canned.path == path));
        answers.push(Canned { method: method.to_owned(), path: path.to_owned(), status, body });
    }

    /// A bot whose REST calls reach this fake.
    pub fn bot(&self, tempcord: Arc<Tempcord>) -> Bot {
        let http = HttpBuilder::new("test-token")
            .proxy(&self.address)
            .ratelimiter_disabled(true)
            .application_id(serenity::all::ApplicationId::new(1))
            .build();

        Bot::new(Arc::new(http), Arc::new(Cache::new()), tempcord)
    }

    pub fn requests(&self) -> Vec<Request> {
        self.requests.lock().expect("not poisoned").clone()
    }

    /// The bodies of every interaction response, in order.
    pub fn replies(&self) -> Vec<Value> {
        self.requests()
            .into_iter()
            .filter(|request| request.path.ends_with("/callback"))
            .map(|request| request.body)
            .collect()
    }
}

async fn answer(
    stream: tokio::net::TcpStream,
    recorded: &Mutex<Vec<Request>>,
    answers: &Mutex<Vec<Canned>>,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).await?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let path = parts.next().unwrap_or_default().to_owned();

    let mut length = 0;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).await?;
        if header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }

    let mut body = vec![0; length];
    reader.read_exact(&mut body).await?;
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let canned = canned_for(answers, &method, &path);
    recorded.lock().expect("not poisoned").push(Request { method, path, body });

    let response = match canned {
        Some(canned) => {
            let body = canned.body.to_string();
            format!(
                "HTTP/1.1 {} Canned\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                canned.status,
                body.len()
            )
        }
        None => "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n".to_owned(),
    };
    reader.get_mut().write_all(response.as_bytes()).await
}

/// The answer registered for a request, if any: the method matches and the path, without its
/// query string, ends with the registered one on a segment boundary.
fn canned_for(answers: &Mutex<Vec<Canned>>, method: &str, path: &str) -> Option<Canned> {
    let path = path.split('?').next().unwrap_or_default();
    answers
        .lock()
        .expect("not poisoned")
        .iter()
        .find(|canned| {
            let on_boundary = |rest: &str| rest.is_empty() || rest.ends_with('/') || canned.path.starts_with('/');
            canned.method.eq_ignore_ascii_case(method)
                && path.strip_suffix(canned.path.as_str()).is_some_and(on_boundary)
        })
        .cloned()
}

fn member() -> Value {
    json!({
        "user": { "id": "30", "username": "tester", "discriminator": "0", "avatar": null, "global_name": null },
        "roles": [],
        "joined_at": "2020-01-01T00:00:00Z",
        "deaf": false,
        "mute": false,
        "flags": 0,
        "permissions": "0",
    })
}

fn envelope(kind: u8, data: Value) -> Value {
    json!({
        "id": "1",
        "application_id": "1",
        "type": kind,
        "token": "interaction-token",
        "version": 1,
        "guild_id": "20",
        "channel_id": "10",
        "locale": "en-US",
        "entitlements": [],
        "app_permissions": "0",
        "attachment_size_limit": 8_388_608,
        "member": member(),
        "data": data,
    })
}

/// Set the permissions the member holds, such as `Permissions::KICK_MEMBERS.bits()`.
#[must_use]
pub fn with_permissions(mut interaction: Value, bits: u64) -> Value {
    interaction["member"]["permissions"] = Value::String(bits.to_string());
    interaction
}

/// # Panics
///
/// When the JSON isn't a valid interaction.
pub fn build(value: Value) -> Interaction {
    serde_json::from_value(value).expect("a valid interaction")
}

/// A slash command, with options as Discord sends them: `[{"name": "x", "type": 3, "value": "…"}]`.
pub fn slash(name: &str, options: Value) -> Value {
    slash_resolved(name, options, json!({}))
}

/// A slash command whose options name users, roles or channels described in `resolved`.
pub fn slash_resolved(name: &str, options: Value, resolved: Value) -> Value {
    envelope(2, json!({ "id": "100", "name": name, "type": 1, "options": options, "resolved": resolved }))
}

/// An autocomplete request while the user types into `option`.
pub fn autocomplete(name: &str, options: Value) -> Value {
    envelope(4, json!({ "id": "100", "name": name, "type": 1, "options": options }))
}

/// The message a component sits on.
fn bot_message() -> Value {
    json!({
        "id": "50",
        "channel_id": "10",
        "author": { "id": "1", "username": "bot", "discriminator": "0", "avatar": null, "global_name": null, "bot": true },
        "content": "",
        "timestamp": "2020-01-01T00:00:00Z",
        "edited_timestamp": null,
        "tts": false,
        "mention_everyone": false,
        "mentions": [],
        "mention_roles": [],
        "attachments": [],
        "embeds": [],
        "pinned": false,
        "type": 0,
    })
}

fn component(data: Value) -> Value {
    let mut interaction = envelope(3, data);
    interaction["message"] = bot_message();
    interaction
}

/// A button click.
pub fn button(custom_id: &str) -> Value {
    component(json!({ "custom_id": custom_id, "component_type": 2 }))
}

/// A string select menu pick.
pub fn select(custom_id: &str, values: &[&str]) -> Value {
    component(json!({ "custom_id": custom_id, "component_type": 3, "values": values }))
}

/// A submitted modal: `fields` are `(custom_id, value)` pairs.
pub fn modal(custom_id: &str, fields: &[(&str, &str)]) -> Value {
    let rows: Vec<Value> = fields
        .iter()
        .map(|(id, value)| {
            json!({ "type": 1, "components": [{ "type": 4, "custom_id": id, "value": value }] })
        })
        .collect();

    envelope(5, json!({ "custom_id": custom_id, "components": rows }))
}

/// A user context menu used on `target`.
pub fn user_menu(name: &str, target: Value) -> Value {
    let id = target["id"].clone();
    envelope(2, json!({
        "id": "100",
        "name": name,
        "type": 2,
        "target_id": id,
        "resolved": { "users": { id.as_str().unwrap_or_default(): target } },
    }))
}
