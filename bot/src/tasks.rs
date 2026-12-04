use std::sync::atomic::{AtomicUsize, Ordering};

use tempcord::prelude::*;
use tempcord::serenity::all::ActivityData;
use tempcord_tasks::task;

use crate::commands::music::Library;

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// Show a different track in the bot's status every ten minutes.
#[task(every = "10m", run_on_boot)]
async fn rotate_status(bot: &Bot, library: Inject<Library>) {
    let Some(gateway) = bot.serenity() else { return };
    let index = NEXT.fetch_add(1, Ordering::Relaxed) % library.tracks.len();
    gateway.set_activity(Some(ActivityData::listening(&library.tracks[index])));
}
