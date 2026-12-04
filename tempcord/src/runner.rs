use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use clap::{Parser, Subcommand};
use serenity::all::{
    Cache, Client, Command as ApplicationCommand, GatewayIntents, Http, Settings,
};

use crate::definition::CommandBody;
use crate::dispatcher::Dispatcher;
use crate::services::Services;
use crate::{Bot, Tempcord, TempcordConfig, Translations};

/// Work a plugin crate does around the bot's life: check its setup before the gateway opens,
/// start timers once connected, add lines to `list`.
///
/// A plugin crate's commands, components and listeners need none of this; being linked is
/// enough. So is the plugin itself when the crate declares it with [`plugin!`](crate::plugin).
#[async_trait]
pub trait Plugin: Send + Sync + 'static {
    /// Before the gateway opens. `bot` has only Discord's REST API, no cache. An error stops
    /// the bot from starting.
    async fn boot(&self, _bot: &Bot) -> crate::Result<()> {
        Ok(())
    }

    /// Once, when the gateway first reports ready. `bot` has the cache.
    async fn connected(&self, _bot: &Bot) -> crate::Result<()> {
        Ok(())
    }

    /// Lines for `list`, under what the bot declares.
    fn list(&self) -> Vec<String> {
        Vec::new()
    }
}

/// Make a plugin take part by linking its crate, the way commands do:
///
/// ```ignore
/// tempcord::plugin!(TasksPlugin::default());
/// ```
#[macro_export]
macro_rules! plugin {
    ($plugin:expr) => {
        const _: () = {
            fn __tempcord_plugin() -> $crate::definition::Item {
                $crate::definition::Item::Plugin(::std::sync::Arc::new($plugin))
            }
            $crate::__private::inventory::submit! {
                $crate::definition::Registration {
                    crate_name: ::core::env!("CARGO_CRATE_NAME"),
                    item: __tempcord_plugin,
                }
            }
        };
    };
}

/// Sets up a bot: its configuration, services and plugins. Commands, components and listeners
/// need no mention; every one linked into the binary is found.
///
/// ```ignore
/// #[tokio::main]
/// async fn main() -> tempcord::Result {
///     Tempcord::builder().service(Database::connect().await?).run().await
/// }
/// ```
#[must_use]
pub struct TempcordBuilder {
    config: TempcordConfig,
    services: Services,
    plugins: Vec<Arc<dyn Plugin>>,
    translations: Option<Translations>,
    entry_point: Option<(String, String)>,
    consoles: Vec<crate::definition::ConsoleDef>,
}

impl Tempcord {
    /// Configured from the environment and `.env`; see [`TempcordConfig`].
    pub fn builder() -> TempcordBuilder {
        TempcordBuilder::new(TempcordConfig::from_env())
    }
}

impl TempcordBuilder {
    pub fn new(config: TempcordConfig) -> Self {
        Self { config, services: Services::default(), plugins: Vec::new(), translations: None, entry_point: None, consoles: Vec::new() }
    }

    pub fn token(mut self, token: impl Into<String>) -> Self {
        self.config.token = Some(token.into());
        self
    }

    pub fn intents(mut self, intents: GatewayIntents) -> Self {
        self.config.intents = intents;
        self
    }

    pub fn cache(mut self, cache: bool) -> Self {
        self.config.cache = cache;
        self
    }

    /// Where `<locale>.json` translation files live; `lang` unless changed.
    pub fn lang_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.config.lang_path = path.into();
        self
    }

    pub fn fallback_locale(mut self, locale: impl Into<String>) -> Self {
        self.config.fallback_locale = locale.into();
        self
    }

    /// Use these translations instead of reading the lang directory.
    pub fn translations(mut self, translations: Translations) -> Self {
        self.translations = Some(translations);
        self
    }

    /// A value handlers take as `Inject<T>`. One per type; a second replaces the first.
    pub fn service<T: Send + Sync + 'static>(mut self, service: T) -> Self {
        self.services.insert(Arc::new(service));
        self
    }

    /// Declare the app's Activity launcher, the command Discord shows in a voice channel and
    /// answers itself by opening the Activity. Without it, registering would delete the one
    /// Discord made when Activities were turned on.
    pub fn launch_entry_point(mut self, name: impl Into<String>, description: impl Into<String>) -> Self {
        self.entry_point = Some((name.into(), description.into()));
        self
    }

    /// A command for the terminal, `cargo run -- <name> [args…]`, for maintenance that has no
    /// place in Discord: it gets the bot's services and REST, and runs after the plugins boot.
    ///
    /// ```ignore
    /// .console("cache:clear", "Empty the cache.", |bot, args| Box::pin(async move { … }))
    /// ```
    pub fn console(
        mut self,
        name: impl Into<String>,
        description: impl Into<String>,
        run: crate::definition::ConsoleFn,
    ) -> Self {
        self.consoles.push(crate::definition::ConsoleDef { name: name.into(), description: description.into(), run });
        self
    }

    /// A service already shared elsewhere, such as one another service also holds.
    pub fn service_arc<T: Send + Sync + 'static>(mut self, service: Arc<T>) -> Self {
        self.services.insert(service);
        self
    }

    pub fn plugin(mut self, plugin: impl Plugin) -> Self {
        self.plugins.push(Arc::new(plugin));
        self
    }

    /// Find and check every declaration, and read the translations.
    ///
    /// # Errors
    ///
    /// Every problem in the declarations at once, or a broken translation file.
    pub fn build(self) -> crate::Result<Tempcord> {
        let mut tempcord = Tempcord::discover().map_err(|errors| {
            crate::Error::msg(format!(
                "Tempcord found {} problem(s) in the bot's declarations:\n  - {}",
                errors.len(),
                errors.join("\n  - ")
            ))
        })?;

        let translations = match self.translations {
            Some(translations) => translations,
            None => Translations::load(&self.config.lang_path)?,
        };
        tempcord.translations = translations.fallback(&self.config.fallback_locale);
        tempcord.services = self.services;
        tempcord.plugins.extend(self.plugins);
        tempcord.config = self.config;
        tempcord.entry_point = self.entry_point;
        tempcord.consoles = self.consoles;
        Ok(tempcord)
    }

    /// Build the bot and do what the command line asks: connect (the default), `register` the
    /// commands with Discord, or `list` what the bot declares. Logs go to the terminal;
    /// `RUST_LOG` filters them.
    ///
    /// # Errors
    ///
    /// When the declarations are broken, the token is missing or wrong, or the connection
    /// fails.
    pub async fn run(self) -> crate::Result<()> {
        let cli = Cli::parse();
        init_logging();
        let tempcord = Arc::new(self.build()?);

        match cli.command {
            None => {
                if cli.register {
                    tempcord.register().await?;
                }
                tempcord.start().await
            }
            Some(Command::Register) => tempcord.register().await,
            Some(Command::List) => {
                tempcord.print_list();
                Ok(())
            }
            Some(Command::Console(args)) => tempcord.console(args).await,
        }
    }
}

#[derive(Parser)]
#[command(about = "A Discord bot built with Tempcord.")]
struct Cli {
    /// Send the commands to Discord before connecting.
    #[arg(long)]
    register: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Send the commands to Discord, replacing the whole set, then exit.
    Register,
    /// List the commands, components and listeners the bot declares.
    List,
    /// A console command the bot declares; `list` shows them.
    #[command(external_subcommand)]
    Console(Vec<String>),
}

fn init_logging() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,serenity=warn"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}

impl Tempcord {
    pub fn config(&self) -> &TempcordConfig {
        &self.config
    }

    /// Boot the plugins, connect to Discord and answer events until Ctrl+C.
    ///
    /// # Errors
    ///
    /// When the token is missing or wrong, a plugin fails to boot, or the connection drops
    /// for good.
    pub async fn start(self: Arc<Self>) -> crate::Result<()> {
        let token = self.config.token()?.to_owned();

        let rest = Bot::new(Arc::new(Http::new(&token)), Arc::new(Cache::new()), Arc::clone(&self));
        for plugin in self.plugins() {
            plugin.boot(&rest).await?;
        }

        tracing::info!(
            target: "tempcord",
            "Booting with {} commands, {} components and {} listeners.",
            self.commands().len(),
            self.components().len(),
            self.listeners().len(),
        );

        let mut cache = Settings::default();
        if !self.config.cache {
            cache.cache_guilds = false;
            cache.cache_channels = false;
            cache.cache_users = false;
            cache.max_messages = 0;
        }

        let mut client = Client::builder(&token, self.config.intents)
            .framework(Dispatcher::new(Arc::clone(&self)))
            .cache_settings(cache)
            .await?;
        let shards = client.shard_manager.clone();

        tokio::select! {
            result = client.start() => Ok(result?),
            _ = tokio::signal::ctrl_c() => {
                tracing::info!(target: "tempcord", "Disconnecting from Discord...");
                shards.shutdown_all().await;
                Ok(())
            }
        }
    }

    /// Run a console command: the plugins boot, then it runs against REST, without the gateway.
    ///
    /// # Errors
    ///
    /// When there is no such command, a plugin fails to boot, or the command fails.
    pub async fn console(self: Arc<Self>, mut args: Vec<String>) -> crate::Result<()> {
        let name = if args.is_empty() { String::new() } else { args.remove(0) };
        let Some(console) = self.consoles.iter().find(|console| console.name == name) else {
            let known: Vec<&str> = self.consoles.iter().map(|console| console.name.as_str()).collect();
            return Err(crate::Error::msg(format!(
                "No console command `{name}`. The bot has: {}",
                if known.is_empty() { "none".to_owned() } else { known.join(", ") }
            )));
        };

        let token = self.config.token()?.to_owned();
        let bot = Bot::new(Arc::new(Http::new(&token)), Arc::new(Cache::new()), Arc::clone(&self));
        for plugin in self.plugins() {
            plugin.boot(&bot).await?;
        }

        (console.run)(bot, args).await
    }

    /// Send the bot's commands to Discord, replacing the whole set: a command deleted from the
    /// code disappears from Discord too. Run it when commands change rather than on every start.
    ///
    /// # Errors
    ///
    /// When the token is missing or wrong, or Discord rejects a command.
    pub async fn register(&self) -> crate::Result<()> {
        let http = Http::new(self.config.token()?);
        let application = http.get_current_application_info().await?;
        http.set_application_id(application.id);

        let (global, guilds) = self.application_commands();

        let count = global.len();
        ApplicationCommand::set_global_commands(&http, global).await?;
        tracing::info!(target: "tempcord", "Registered {count} global commands.");

        for (guild, commands) in guilds {
            let count = commands.len();
            guild.set_commands(&http, commands).await?;
            tracing::info!(target: "tempcord", "Registered {count} commands in guild {guild}.");
        }

        Ok(())
    }

    fn print_list(&self) {
        for command in self.commands() {
            let scope = command
                .guild
                .map_or_else(|| "global".to_owned(), |guild| format!("guild {guild}"));

            match &command.body {
                CommandBody::Handler(_) => {
                    println!("/{}  ({scope})  {}", command.name, command.source);
                }
                CommandBody::Subcommands(subcommands) => {
                    for subcommand in subcommands {
                        let path = match &subcommand.group {
                            Some(group) => format!("{} {group} {}", command.name, subcommand.name),
                            None => format!("{} {}", command.name, subcommand.name),
                        };
                        println!("/{path}  ({scope})  {}", command.source);
                    }
                }
            }
        }

        for component in self.components() {
            println!("{:?} {}  {}", component.kind, component.ids.join(", "), component.source);
        }

        for listener in self.listeners() {
            println!("on {}  {}", listener.event, listener.source);
        }

        for console in &self.consoles {
            println!("console {}  {}", console.name, console.description);
        }

        for plugin in self.plugins() {
            for line in plugin.list() {
                println!("{line}");
            }
        }
    }
}
