use tempcord::prelude::*;

/// Ping? Pong!
#[command]
async fn ping(
    ctx: &Context,
    /// Whom to ping?
    #[option(autocomplete = ["Vlad", "Mikield"])]
    user: Option<String>,
    /// How many times?
    #[option(min = 1, max = 5, default = 1)]
    times: i64,
) -> tempcord::Result {
    let user = user.as_deref().unwrap_or("world");
    let pings = vec![format!("Ping, {user}!"); usize::try_from(times).unwrap_or(1)];

    ctx.reply_ephemeral(pings.join(" ")).await
}
