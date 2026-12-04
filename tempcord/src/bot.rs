use std::ops::Deref;
use std::sync::Arc;

use serenity::all::{Cache, CacheHttp, Context as SerenityContext, CreateMessage, Http, UserId};

use crate::Tempcord;

/// The running bot, given to listeners and reachable from every [`Context`](crate::Context).
#[derive(Clone)]
pub struct Bot {
    http: Arc<Http>,
    cache: Arc<Cache>,
    serenity: Option<SerenityContext>,
    pub(crate) tempcord: Arc<Tempcord>,
}

impl Bot {
    /// A bot without a gateway connection, for tests and for answering interactions that
    /// arrive some other way. Pass it to [`Tempcord::dispatch`].
    pub fn new(http: Arc<Http>, cache: Arc<Cache>, tempcord: Arc<Tempcord>) -> Self {
        Self { http, cache, serenity: None, tempcord }
    }

    pub(crate) fn connected(serenity: SerenityContext, tempcord: Arc<Tempcord>) -> Self {
        Self {
            http: Arc::clone(&serenity.http),
            cache: Arc::clone(&serenity.cache),
            serenity: Some(serenity),
            tempcord,
        }
    }

    pub fn http(&self) -> &Arc<Http> {
        &self.http
    }

    /// What the gateway has told the bot: guilds, channels, roles, members and voice states.
    /// Reads never touch the network.
    pub fn cache(&self) -> &Arc<Cache> {
        &self.cache
    }

    /// Serenity's own context, for anything Tempcord doesn't wrap. `None` without a gateway.
    pub fn serenity(&self) -> Option<&SerenityContext> {
        self.serenity.as_ref()
    }

    pub fn tempcord(&self) -> &Tempcord {
        &self.tempcord
    }

    /// A service given to the builder; handlers usually take `Inject<T>` instead.
    pub fn service<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.tempcord.service::<T>()
    }

    /// Sends someone a direct message, best effort: whether it arrived.
    ///
    /// A member who closed their DMs, blocked the bot or shares no server with it can't be
    /// written to, and that is ordinary rather than an error. The failure is logged and the
    /// caller decides whether it matters.
    pub async fn direct_message(&self, user: UserId, message: CreateMessage) -> bool {
        let sent = async {
            let channel = user.create_dm_channel(self.http()).await?;
            channel.send_message(self.http(), message).await
        };
        match sent.await {
            Ok(_) => true,
            Err(error) => {
                tracing::info!(target: "tempcord", "Could not message {user} directly: {error}");
                false
            }
        }
    }
}

impl AsRef<Http> for Bot {
    fn as_ref(&self) -> &Http {
        self.http()
    }
}

impl CacheHttp for Bot {
    fn http(&self) -> &Http {
        Bot::http(self)
    }

    fn cache(&self) -> Option<&Arc<Cache>> {
        Some(Bot::cache(self))
    }
}

/// Discord's REST client without the gateway, for HTTP handlers, jobs and scheduled tasks.
#[derive(Clone)]
pub struct Discord(pub Arc<Http>);

impl Discord {
    pub fn new(token: &str) -> Self {
        Self(Arc::new(Http::new(token)))
    }

    /// # Errors
    ///
    /// When `DISCORD_TOKEN` isn't set.
    pub fn from_env() -> crate::Result<Self> {
        Ok(Self::new(crate::TempcordConfig::from_env().token()?))
    }
}

impl Deref for Discord {
    type Target = Http;

    fn deref(&self) -> &Http {
        &self.0
    }
}

impl AsRef<Http> for Discord {
    fn as_ref(&self) -> &Http {
        &self.0
    }
}
