//! Scheduled tasks for Tempcord: work the bot does on a timer rather than in reply to anything.
//!
//! ```ignore
//! use tempcord_tasks::task;
//!
//! /// Lift bans that have run out.
//! #[task(every = "1m")]
//! async fn lift_bans(bot: &Bot, bans: Inject<Bans>) -> tempcord::Result {
//!     for ban in bans.expired().await? {
//!         ban.guild.unban(bot, ban.user).await?;
//!     }
//!     Ok(())
//! }
//! ```
//!
//! Adding the crate is the whole setup: its plugin is found like a command, and puts every
//! task on the schedule once the bot connects.

mod schedule;
mod scheduler;

use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use tempcord::definition::BoxFuture;
use tempcord::{Bot, Plugin};

pub use tempcord_cron::Cron;
pub use schedule::{Schedule, next_run};
pub use scheduler::{Scheduler, TaskStats};
pub use tempcord_tasks_macros::task;

/// What a `#[task]` function becomes.
pub type TaskFn = fn(Bot) -> BoxFuture<tempcord::Result>;

/// A task: what it's called, when it runs, and what it runs.
#[derive(Clone)]
pub struct TaskDef {
    /// The function's name unless `name = "…"` says otherwise.
    pub name: &'static str,
    pub schedule: Schedule,
    /// Also take a turn as soon as the bot connects, rather than after the first wait.
    pub run_on_boot: bool,
    /// `false` leaves it off the schedule.
    pub enabled: bool,
    pub run: TaskFn,
    /// Where it's declared, as `module::function`.
    pub source: &'static str,
}

#[doc(hidden)]
pub struct TaskRegistration(pub fn() -> TaskDef);

inventory::collect!(TaskRegistration);

/// Every task linked into the binary, by name.
pub fn discovered() -> Vec<TaskDef> {
    let mut tasks: Vec<TaskDef> = inventory::iter::<TaskRegistration>
        .into_iter()
        .map(|registration| (registration.0)())
        .collect();
    tasks.sort_by_key(|task| task.name);
    tasks
}

static SCHEDULER: OnceLock<Arc<Scheduler>> = OnceLock::new();

/// The running schedule, for stats and cancelling. `None` until the bot connects.
///
/// ```ignore
/// let stats = tempcord_tasks::scheduler().and_then(|s| s.stats("lift_bans"));
/// ```
pub fn scheduler() -> Option<&'static Arc<Scheduler>> {
    SCHEDULER.get()
}

/// Puts every discovered task on the schedule once the bot connects, so a task can count on
/// the cache. Found on its own; nothing to register.
#[derive(Default)]
pub struct TasksPlugin;

#[async_trait]
impl Plugin for TasksPlugin {
    /// Two tasks of one name would share stats and couldn't be cancelled apart, so that stops
    /// the bot from starting.
    async fn boot(&self, _bot: &Bot) -> tempcord::Result {
        scheduler::check_names(&discovered())
    }

    async fn connected(&self, bot: &Bot) -> tempcord::Result {
        let scheduler = Scheduler::start(bot.clone(), discovered())?;
        let names = scheduler.scheduled();
        if !names.is_empty() {
            tracing::info!(
                target: "tempcord::tasks",
                "Scheduled {} task(s): {}",
                names.len(),
                names.join(", ")
            );
        }
        let _ = SCHEDULER.set(scheduler);
        Ok(())
    }

    fn list(&self) -> Vec<String> {
        discovered()
            .iter()
            .map(|task| {
                let mut line = format!("task {}  {}", task.name, task.schedule);
                if task.run_on_boot {
                    line.push_str(", runs on boot");
                }
                if !task.enabled {
                    line.push_str(", disabled");
                }
                format!("{line}  {}", task.source)
            })
            .collect()
    }
}

tempcord::plugin!(TasksPlugin);

#[doc(hidden)]
pub mod __private {
    pub use inventory;
}
