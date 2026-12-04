use std::fmt::Write;

use tempcord::prelude::*;

/// How the scheduled tasks are doing.
#[command(permissions = Permissions::MANAGE_GUILD)]
async fn tasks(ctx: &Context) -> tempcord::Result {
    let Some(scheduler) = tempcord_tasks::scheduler() else {
        return ctx.reply_ephemeral("Tasks start once the bot connects.").await;
    };

    let mut report = String::new();
    for (name, stats) in scheduler.all_stats() {
        writeln!(
            report,
            "**{name}**: {} runs, {:.0}% ok, {:?} on average{}",
            stats.runs,
            stats.success_rate(),
            stats.average_duration(),
            stats.last_error.map(|error| format!(", last error: {error}")).unwrap_or_default(),
        )?;
    }
    ctx.reply_ephemeral(report).await
}
