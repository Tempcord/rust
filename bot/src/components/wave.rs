use tempcord::prelude::*;

/// Answers the button `/wave` posts. `{name}` travels inside the custom ID.
#[button("wave.back.{name}")]
pub async fn wave_back(ctx: &Context, name: String) -> tempcord::Result {
    ctx.update(format!("{name} waved back 👋")).await
}
