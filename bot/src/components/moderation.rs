use tempcord::prelude::*;

use crate::commands::ModerationOnly;

/// Picks a punishment for a member.
#[select_menu("punishment.{member}", middleware = [ModerationOnly])]
pub async fn punishment(ctx: &Context, member: UserId, value: Option<String>) -> tempcord::Result {
    match value {
        Some(kind) => ctx.update(format!("<@{member}>: {kind}")).await,
        None => ctx.update("Cleared.").await,
    }
}

/// A submitted ban form. Fields arrive by their custom IDs; a missing one takes its default.
#[modal("ban.{member}", middleware = [ModerationOnly])]
pub async fn ban(
    ctx: &Context,
    member: UserId,
    reason: Option<String>,
    #[field(default = "forever")] duration: String,
) -> tempcord::Result {
    let reason = reason.unwrap_or_else(|| "no reason".to_owned());

    ctx.reply_ephemeral(format!("<@{member}> banned {duration}: {reason}")).await
}
