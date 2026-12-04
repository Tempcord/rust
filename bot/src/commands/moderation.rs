use tempcord::prelude::*;

/// Lets only members who can kick through. Put it on a subcommand, a group, a command or a
/// button.
pub struct ModerationOnly;

#[async_trait]
impl Middleware for ModerationOnly {
    async fn handle(&self, ctx: &Context, next: Next<'_>) -> tempcord::Result {
        let allowed = ctx
            .permissions()
            .is_some_and(|held| held.contains(Permissions::KICK_MEMBERS));

        if !allowed {
            return ctx.reply_ephemeral("Only moderation may do that.").await;
        }

        next.run(ctx).await
    }
}

#[derive(Debug, Clone, Copy, Choice)]
pub enum Severity {
    #[choice(name = "Попередження")]
    Warning,
    #[choice(name = "Мут")]
    Mute,
    #[choice(name = "Бан")]
    Ban,
}

pub struct Moderation;

/// Moderation tools.
#[command(direct_message = false, translation_key = "commands.moderation")]
impl Moderation {
    /// Report a member to moderation.
    #[subcommand]
    async fn report(
        ctx: &Context,
        /// Who to report.
        member: User,
        /// What happened.
        #[option(min_length = 5, max_length = 200)]
        reason: String,
    ) -> tempcord::Result {
        ctx.reply_ephemeral(format!("Reported {} for: {reason}", member.name)).await
    }

    /// Punish a member.
    #[subcommand(middleware = [ModerationOnly])]
    async fn punish(
        ctx: &Context,
        /// Who to punish.
        member: User,
        /// How hard.
        severity: Severity,
    ) -> tempcord::Result {
        ctx.reply(format!("{} gets a {severity:?}.", member.name)).await
    }
}
