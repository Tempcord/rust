# Tempcord for Rust

[crates.io](https://crates.io/crates/tempcord) · [docs](https://docs.rs/tempcord) · [tempcord.dev](https://tempcord.dev)

A Rust port of [Tempcord](https://github.com/Tempcord/framework): a small framework of its own,
with [serenity](https://github.com/serenity-rs/serenity) talking to Discord. Anything beyond the
bot (an HTTP API, scheduled tasks, a database) comes from plugin crates and services.

A command is a function, its options are typed parameters, and the framework works out the rest.
Declarations are found on their own, like Tempest's discovery, but at compile time: a malformed
one stops the build, and the rest stop the bot at boot.

- `macros/` — `#[command]`, `#[button]`, `#[select_menu]`, `#[modal]`, `#[event]`, `#[derive(Choice)]`
- `tempcord/` — the runtime: routing, middleware, context, services, translations, registration, the command line, testing helpers
- `tasks/` — scheduled tasks, a plugin crate: `#[task(every = "10m")]`
- `http/` — an HTTP server inside the bot, a plugin crate: `#[route(get, "/health")]`
- `bot/` — the starter bot, with every feature in use and tested

## Starting a bot

```toml
[dependencies]
tempcord = "0.2"
tempcord-tasks = "0.2"      # optional: #[task]
tempcord-http = "0.2"       # optional: #[route]
tempcord-database = "0.2"   # optional: SeaORM with migrations
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

## Running the starter bot

```shell
cd bot
cp .env.example .env
# put your token in DISCORD_TOKEN
cargo run -- --register   # send the commands to Discord, then connect
cargo run                 # connect with the commands already registered
cargo run -- register     # only send the commands
cargo run -- list         # what the bot declares
cargo test                # dispatches real interactions against a fake Discord
```

The whole `main`:

```rust
#[tokio::main]
async fn main() -> tempcord::Result {
    Tempcord::builder().service(Library::default()).run().await
}
```

## A quick tour

```rust
use tempcord::prelude::*;

/// Say hello.
#[command]
async fn hello(
    ctx: &Context,
    /// Who to greet.
    #[option(default = "World")]
    name: String,
) -> tempcord::Result {
    ctx.reply(format!("Hello, {name}! 👋")).await
}
```

The function name gives the command its name, the doc comment its description. Whether an option
is required comes from its type: `Option<T>` or a `default` makes it optional.

### Subcommands and groups

```rust
pub struct Music;

/// Music controls.
#[command(group(name = "playlist", description = "Playlist controls"))]
impl Music {
    /// Play a track.
    #[subcommand(group = "playlist", middleware = [ModerationOnly])]
    async fn play(ctx: &Context, /** Track title. */ track: String) -> tempcord::Result { … }

    #[autocomplete("track")]
    async fn complete_track(ctx: &Context, typed: &str) -> Vec<String> { … }
}
```

Two `impl`s may declare the same command when both hold only subcommands and agree on its
permissions: they fold into one, so `/user` can keep its account subcommands in one module and
its records subcommands in another. Each half keeps its own middleware.

### Components

```rust
#[button("tournament.accept.{team}")]
pub async fn accept(ctx: &Context, team: u64) -> tempcord::Result { … }

// The macro also generates the builder, so the ID can't drift from its handler:
CreateButton::new(accept::id(team.id)).label("Accept");
```

`#[select_menu]` takes `values: Vec<String>` or `value: Option<String>`; `#[modal]` takes fields by
their custom IDs, with `#[field(default = …)]`.

### Events

```rust
#[event(VoiceStateUpdate)]
async fn voice_moves(bot: &Bot, old: &Option<VoiceState>, new: &VoiceState) { … }
```

Parameters are named after the event's fields, so the compiler checks them.

### Services

```rust
Tempcord::builder().service(Library::default())

#[subcommand]
async fn play(ctx: &Context, track: String, library: Inject<Library>) -> tempcord::Result { … }
```

One value per type, shared by every handler, listener and middleware.

### Translations

`lang/<locale>.json`, named after a Discord locale (`uk.json`, `en-US.json`), flat or nested:

```json
{
    "commands": { "moderation": { "description": "Інструменти модерації" } },
    "wave": { "greeting": "👋 Привіт, {name}!" }
}
```

- **Command names and descriptions**: give the command `translation_key = "commands.moderation"`.
  Keys are `….name`, `….description`, `….<subcommand>.description`,
  `….<subcommand>.<option>.description`. They are sent with `--register`, and Discord shows each
  user their language.
- **Replies**: `ctx.t("key")` or `ctx.t_with("wave.greeting", &[("name", &name)])` picks the
  user's language, then the server's, then `DISCORD_FALLBACK_LOCALE` (`en-US`).

### Plugins

A plugin is a crate. Its commands, components, listeners and tasks are found once it's a
dependency, and so is the plugin itself when it says `tempcord::plugin!(MyPlugin)`. The
`Plugin` trait has three hooks, all optional: `boot` before the gateway opens (an error stops
the bot), `connected` once the gateway is ready, and `list` for lines in `cargo run -- list`.

### Tasks

```rust
use tempcord_tasks::task;

#[task(every = "10m", run_on_boot)]
async fn rotate_status(bot: &Bot, library: Inject<Library>) { … }

#[task(cron = "0 9 * * 1-5")]
async fn standup(bot: &Bot) -> tempcord::Result { … }
```

See [tasks/README.md](https://github.com/Tempcord/rust/blob/main/tasks/README.md).

### HTTP

```rust
use tempcord_http::{Response, route};

#[route(get, "/guilds/{guild}/members/{member}")]
async fn member(bot: &Bot, guild: u64, member: String) -> tempcord::Result<Response> { … }

#[route(post, "/webhook", middleware = [VerifySignature::new(secret)])]
async fn webhook(request: &Request, bot: &Bot) -> tempcord::Result { … }
```

See [http/README.md](https://github.com/Tempcord/rust/blob/main/http/README.md).

## From PHP to Rust

| PHP | Rust |
| --- | --- |
| `#[Command]` on a class with `__invoke` | `#[command]` on an `async fn` |
| `#[Subcommand]`, `#[SubcommandGroup]` | `#[command]` on an `impl`, `#[subcommand(group = …)]` |
| `#[Option(choices: …, minValue: …)]` | `#[option(choices = […], min = …)]`, doc comment for the description |
| backed enum option | `#[derive(Choice)]` enum |
| `#[Autocomplete(option: …)]`, `ArrayAutocomplete` | `#[autocomplete("…")]`, `#[option(autocomplete = fn \| [list])]` |
| `CustomId::compile(…)->build([…])` | generated `handler::id(…)` |
| `Middleware` class or object | `impl Middleware`, `middleware = [expr]`; `RequiresPermissions` included |
| `#[Event(name: …)]` | `#[event(Variant)]` |
| Tempcord `Cache`, `oldMember`/`oldState` | serenity's cache; `FullEvent` carries the old values |
| `translationKey`, Tempest intl | `translation_key`, `lang/<locale>.json`, `ctx.t(…)` |
| Tempest container | `.service(value)`, `Inject<T>` |
| plugins discovered by Composer | plugin crates: a dependency is enough; `Plugin` trait for boot work |
| `tempcord/tasks`, `#[Task(interval: …)]` | `tempcord-tasks`, `#[task(every = …)]` |
| `tempcord/http`, `#[Route(Method::GET, …)]` | `tempcord-http`, `#[route(get, …)]` |
| `boot --register` | `--register`, `register` |
| checked at boot | checked at compile time, cross-item checks at boot |

## Not ported yet

Pagination and `chunkMembers`.
