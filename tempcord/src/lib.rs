//! Tempcord: Discord bots whose commands, components and listeners are declared with
//! attributes and found on their own.
//!
//! ```ignore
//! use tempcord::prelude::*;
//!
//! /// Say hello.
//! #[command]
//! async fn hello(
//!     ctx: &Context,
//!     /// Who to greet.
//!     name: Option<String>,
//! ) -> tempcord::Result {
//!     ctx.reply(format!("Hello, {}! 👋", name.as_deref().unwrap_or("World"))).await
//! }
//!
//! #[tokio::main]
//! async fn main() -> tempcord::Result {
//!     Tempcord::builder().run().await
//! }
//! ```

mod bot;
mod config;
mod context;
mod custom_id;
pub mod definition;
mod dispatcher;
mod middleware;
mod options;
mod registry;
mod runner;
mod services;
pub mod testing;
mod translations;

pub use anyhow::{Error, anyhow, bail};
pub use async_trait::async_trait;
pub use serenity;
pub use tempcord_macros::{Choice, button, command, event, modal, select_menu};

pub use bot::{Bot, Discord};
pub use config::TempcordConfig;
pub use context::{Context, FromTarget, Reply};
pub use custom_id::CustomId;
pub use middleware::{Middleware, Next, RequiresPermissions};
pub use options::{FromOption, FromParam, IntoChoices, filter_list};
pub use registry::Tempcord;
pub use runner::{Plugin, TempcordBuilder};
pub use services::{FromBot, Inject};
pub use translations::{DISCORD_LOCALES, Translations};

/// What handlers, middleware and plugins return. Any error converts into it with `?`.
pub type Result<T = (), E = Error> = std::result::Result<T, E>;

/// The usual imports for a bot.
pub mod prelude {
    pub use crate::{
        Bot, Choice, Context, Discord, Inject, Middleware, Next, Reply, RequiresPermissions, Tempcord,
        async_trait, button, command, event, modal, select_menu,
    };
    pub use serenity::all::{
        Attachment, ChannelId, ChannelType, CreateActionRow, CreateButton, CreateEmbed,
        CreateInputText, CreateModal, FullEvent, InputTextStyle, Member, Message, PartialChannel,
        Permissions, Role, RoleId, User, UserId,
    };
}

/// Used by the generated code; not part of the public API.
#[doc(hidden)]
pub mod __private {
    pub use inventory;
    pub use anyhow;
    pub use serde_json;
    pub use serenity;

    use crate::options::IntoChoices;

    pub fn boxed<F>(future: F) -> crate::definition::BoxFuture<F::Output>
    where
        F: Future + Send + 'static,
    {
        Box::pin(future)
    }

    pub fn choices<T: IntoChoices>(value: T) -> crate::Result<Vec<serenity::all::AutocompleteChoice>> {
        value.into_choices()
    }

    /// What a handler may return: nothing, or a `tempcord::Result`.
    pub trait IntoResult {
        fn into_result(self) -> crate::Result<()>;
    }

    impl IntoResult for () {
        fn into_result(self) -> crate::Result<()> {
            Ok(())
        }
    }

    impl IntoResult for crate::Result<()> {
        fn into_result(self) -> crate::Result<()> {
            self
        }
    }
}
