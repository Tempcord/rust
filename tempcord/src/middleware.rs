use std::sync::Arc;

use async_trait::async_trait;
use serenity::all::Permissions;

use crate::Context;
use crate::definition::HandlerFn;

/// A guard that runs before a handler and may decide it never runs.
///
/// Call `next.run(ctx)` to let the handler run. Answering the interaction and returning without
/// calling it stops there.
///
/// ```ignore
/// pub struct ModerationOnly(RoleId);
///
/// #[async_trait]
/// impl Middleware for ModerationOnly {
///     async fn handle(&self, ctx: &Context, next: Next<'_>) -> tempcord::Result {
///         if !ctx.member().is_some_and(|m| m.roles.contains(&self.0)) {
///             return ctx.reply_ephemeral("Only moderation may do that.").await;
///         }
///         next.run(ctx).await
///     }
/// }
/// ```
#[async_trait]
pub trait Middleware: Send + Sync + 'static {
    async fn handle(&self, ctx: &Context, next: Next<'_>) -> crate::Result<()>;
}

/// The rest of the chain: the middleware after this one, then the handler.
pub struct Next<'a> {
    chain: &'a [Arc<dyn Middleware>],
    handler: HandlerFn,
}

impl<'a> Next<'a> {
    pub(crate) fn new(chain: &'a [Arc<dyn Middleware>], handler: HandlerFn) -> Self {
        Self { chain, handler }
    }

    pub async fn run(self, ctx: &Context) -> crate::Result<()> {
        match self.chain.split_first() {
            Some((middleware, rest)) => {
                middleware
                    .handle(ctx, Next::new(rest, self.handler))
                    .await
            }
            None => (self.handler)(ctx.clone()).await,
        }
    }
}

/// Lets through only members holding every given permission in the channel. An administrator
/// holds everything; nobody holds anything in a direct message.
pub struct RequiresPermissions {
    permissions: Permissions,
    message: String,
}

impl RequiresPermissions {
    pub fn new(permissions: Permissions) -> Self {
        Self {
            permissions,
            message: "You don't have permission to do that.".to_owned(),
        }
    }

    #[must_use]
    pub fn message(mut self, message: impl Into<String>) -> Self {
        self.message = message.into();
        self
    }
}

#[async_trait]
impl Middleware for RequiresPermissions {
    async fn handle(&self, ctx: &Context, next: Next<'_>) -> crate::Result<()> {
        let allowed = ctx.permissions().is_some_and(|held| {
            held.contains(Permissions::ADMINISTRATOR) || held.contains(self.permissions)
        });

        if !allowed {
            return ctx.reply_ephemeral(self.message.as_str()).await;
        }

        next.run(ctx).await
    }
}
