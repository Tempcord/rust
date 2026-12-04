use serde_json::{Value, json};
use tempcord::Bot;
use tempcord_http::route;

/// Whether the gateway is up, and how much it sees.
#[route([get, head], "/health")]
async fn health(bot: &Bot) -> Value {
    json!({
        "connected": bot.serenity().is_some(),
        "guilds": bot.cache().guild_count(),
    })
}

/// What the bot declares.
#[route(get, "/api/commands")]
async fn commands(bot: &Bot) -> Value {
    let tempcord = bot.tempcord();
    let commands: Vec<Value> = tempcord
        .commands()
        .iter()
        .map(|command| json!({ "name": command.name, "description": command.description }))
        .collect();

    json!({ "commands": commands, "components": tempcord.components().len() })
}
