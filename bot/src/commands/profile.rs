use tempcord::prelude::*;

/// A right-click menu on a user. Discord shows the name verbatim.
#[command(kind = user, name = "Профіль")]
async fn profile(ctx: &Context, target: User) -> tempcord::Result {
    ctx.reply_ephemeral(
        CreateEmbed::new()
            .title(target.tag())
            .thumbnail(target.face())
            .field("ID", target.id.to_string(), true),
    )
    .await
}
