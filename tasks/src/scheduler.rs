use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use tempcord::Bot;
use tokio::task::AbortHandle;
use tokio::time::{Instant, MissedTickBehavior};

use crate::{Schedule, TaskDef, next_run};

/// How a task has been doing since the bot connected.
#[derive(Debug, Clone, Default)]
pub struct TaskStats {
    pub runs: u64,
    pub successes: u64,
    pub failures: u64,
    /// Turns skipped because the previous one was still going.
    pub skipped: u64,
    pub total_duration: Duration,
    pub last_duration: Option<Duration>,
    pub last_run_at: Option<DateTime<Utc>>,
    pub last_success_at: Option<DateTime<Utc>>,
    pub last_failure_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

impl TaskStats {
    pub fn average_duration(&self) -> Duration {
        u32::try_from(self.runs)
            .ok()
            .filter(|runs| *runs > 0)
            .map_or(Duration::ZERO, |runs| self.total_duration / runs)
    }

    /// Successful turns out of all, as a percentage; 100 before the first.
    #[allow(clippy::cast_precision_loss)]
    pub fn success_rate(&self) -> f64 {
        if self.runs == 0 { 100.0 } else { self.successes as f64 / self.runs as f64 * 100.0 }
    }
}

struct Slot {
    task: TaskDef,
    running: AtomicBool,
    stats: Mutex<TaskStats>,
    timer: Mutex<Option<AbortHandle>>,
}

/// Runs tasks, and keeps them running.
///
/// A timer is less forgiving than an event listener: it fires again whether or not the last
/// turn finished or failed, forever. So a failing or panicking turn is logged and the task
/// keeps its place, and a turn still going when the next is due makes that one skip.
pub struct Scheduler {
    bot: Bot,
    slots: BTreeMap<&'static str, Arc<Slot>>,
}

impl Scheduler {
    /// Put `tasks` on the schedule. Disabled ones are left off.
    ///
    /// # Errors
    ///
    /// When two tasks share a name.
    pub fn start(bot: Bot, tasks: Vec<TaskDef>) -> tempcord::Result<Arc<Self>> {
        check_names(&tasks)?;

        let mut slots = BTreeMap::new();
        for task in tasks {
            if !task.enabled {
                tracing::info!(target: "tempcord::tasks", "Task {} is disabled and was left off the schedule.", task.name);
                continue;
            }
            let slot = Arc::new(Slot {
                task,
                running: AtomicBool::new(false),
                stats: Mutex::new(TaskStats::default()),
                timer: Mutex::new(None),
            });
            slots.insert(slot.task.name, slot);
        }

        let scheduler = Arc::new(Self { bot, slots });
        for slot in scheduler.slots.values() {
            let timer = tokio::spawn(arm(scheduler.bot.clone(), Arc::clone(slot)));
            *slot.timer.lock().expect("not poisoned") = Some(timer.abort_handle());
        }

        Ok(scheduler)
    }

    /// The tasks still on the schedule.
    pub fn scheduled(&self) -> Vec<&'static str> {
        self.slots
            .values()
            .filter(|slot| slot.timer.lock().expect("not poisoned").is_some())
            .map(|slot| slot.task.name)
            .collect()
    }

    pub fn stats(&self, name: &str) -> Option<TaskStats> {
        let slot = self.slots.get(name)?;
        Some(slot.stats.lock().expect("not poisoned").clone())
    }

    pub fn all_stats(&self) -> BTreeMap<&'static str, TaskStats> {
        self.slots
            .iter()
            .map(|(name, slot)| (*name, slot.stats.lock().expect("not poisoned").clone()))
            .collect()
    }

    /// Take a turn now, outside the schedule. `false` when there's no such task or its last
    /// turn is still going.
    pub fn run_now(&self, name: &str) -> bool {
        self.slots.get(name).is_some_and(|slot| fire(&self.bot, slot))
    }

    /// Take the task off the schedule. A turn already going finishes.
    pub fn cancel(&self, name: &str) -> bool {
        let Some(slot) = self.slots.get(name) else {
            return false;
        };
        let Some(timer) = slot.timer.lock().expect("not poisoned").take() else {
            return false;
        };
        timer.abort();
        tracing::info!(target: "tempcord::tasks", "Task {name} was cancelled.");
        true
    }

    pub fn cancel_all(&self) {
        for name in self.slots.keys() {
            self.cancel(name);
        }
    }
}

impl Drop for Scheduler {
    fn drop(&mut self) {
        self.cancel_all();
    }
}

pub(crate) fn check_names(tasks: &[TaskDef]) -> tempcord::Result {
    let mut seen = BTreeSet::new();
    let duplicates: BTreeSet<_> = tasks.iter().map(|task| task.name).filter(|name| !seen.insert(*name)).collect();
    if duplicates.is_empty() {
        return Ok(());
    }

    let places: Vec<String> = tasks
        .iter()
        .filter(|task| duplicates.contains(task.name))
        .map(|task| format!("`{}` in {}", task.name, task.source))
        .collect();
    tempcord::bail!(
        "Tasks need names of their own; give one `name = \"…\"`: {}",
        places.join(", ")
    )
}

async fn arm(bot: Bot, slot: Arc<Slot>) {
    if slot.task.run_on_boot {
        fire(&bot, &slot);
    }

    match &slot.task.schedule {
        Schedule::Every(period) => {
            let mut ticks = tokio::time::interval_at(Instant::now() + *period, *period);
            ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
            loop {
                ticks.tick().await;
                fire(&bot, &slot);
            }
        }
        Schedule::Cron(cron) => {
            // Armed one turn at a time for the exact wait, and the next turn counted from the
            // one just due rather than from the clock, so a timer waking a moment early can't
            // run a minute twice and one waking late can't skip the next.
            let mut due = Local::now();
            loop {
                let Some(next) = next_run(cron, &due) else {
                    tracing::warn!(target: "tempcord::tasks", "Task {} has no more turns.", slot.task.name);
                    return;
                };
                let wait = (next - Local::now()).to_std().unwrap_or(Duration::ZERO);
                tokio::time::sleep(wait).await;
                fire(&bot, &slot);
                due = next;
            }
        }
    }
}

/// Start one turn unless the last is still going.
fn fire(bot: &Bot, slot: &Arc<Slot>) -> bool {
    let name = slot.task.name;
    if slot.running.swap(true, Ordering::SeqCst) {
        slot.stats.lock().expect("not poisoned").skipped += 1;
        tracing::warn!(target: "tempcord::tasks", "Task {name} is still busy from its last turn; skipping this one.");
        return false;
    }

    let turn = (slot.task.run)(bot.clone());
    let slot = Arc::clone(slot);
    tokio::spawn(async move {
        let started = Instant::now();
        // On a task of its own, so a panic is caught here like an error.
        let outcome = match tokio::spawn(turn).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(format!("{error:#}")),
            Err(join) if join.is_panic() => Err("panicked".to_owned()),
            Err(_) => Err("was cancelled".to_owned()),
        };
        let duration = started.elapsed();

        {
            let mut stats = slot.stats.lock().expect("not poisoned");
            let now = Utc::now();
            stats.runs += 1;
            stats.total_duration += duration;
            stats.last_duration = Some(duration);
            stats.last_run_at = Some(now);
            match &outcome {
                Ok(()) => {
                    stats.successes += 1;
                    stats.last_success_at = Some(now);
                }
                Err(error) => {
                    stats.failures += 1;
                    stats.last_failure_at = Some(now);
                    stats.last_error = Some(error.clone());
                }
            }
        }

        match outcome {
            // Debug: a task every ten seconds would otherwise log thousands of lines a day.
            Ok(()) => tracing::debug!(target: "tempcord::tasks", "Task {name} finished in {duration:?}."),
            Err(error) => tracing::error!(target: "tempcord::tasks", "Task {name} failed: {error}"),
        }
        slot.running.store(false, Ordering::SeqCst);
    });

    true
}
