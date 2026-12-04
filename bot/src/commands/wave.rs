use tempcord::prelude::*;

use crate::components::wave_back;

/// Wave at someone, with a button to wave back.
#[command]
async fn wave(
    ctx: &Context,
    /// Who to wave at.
    name: String,
) -> tempcord::Result {
    let button = CreateButton::new(wave_back::id(&name)).label(ctx.t("wave.back"));

    ctx.reply(
        Reply::new()
            .content(ctx.t_with("wave.greeting", &[("name", &name)]))
            .components([CreateActionRow::Buttons(vec![button])]),
    )
    .await
}
