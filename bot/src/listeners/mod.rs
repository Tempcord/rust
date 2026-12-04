use tempcord::prelude::*;
use tempcord::serenity::all::{Ready, VoiceState};

#[event(Ready)]
async fn announce(data_about_bot: &Ready) {
    println!("{} is online.", data_about_bot.user.name);
}

/// Before and after a voice move, straight from the cache.
#[event(VoiceStateUpdate)]
async fn voice_moves(bot: &Bot, old: &Option<VoiceState>, new: &VoiceState) -> tempcord::Result {
    let before = old.as_ref().and_then(|state| state.channel_id);

    if before != new.channel_id
        && let (Some(guild), Some(channel)) = (new.guild_id, new.channel_id)
    {
        let name = bot
            .cache()
            .guild(guild)
            .and_then(|guild| guild.channels.get(&channel).map(|c| c.name.clone()))
            .unwrap_or_default();
        println!("{} joined #{name}", new.user_id);
    }

    Ok(())
}
