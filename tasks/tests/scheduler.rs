use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use tempcord::{Bot, Inject, TempcordBuilder, TempcordConfig};
use tempcord::serenity::all::{Cache, Http};
use tempcord_tasks::{Scheduler, Schedule, TaskDef, discovered, task};

static TICKS: AtomicU32 = AtomicU32::new(0);
static BOOTS: AtomicU32 = AtomicU32::new(0);

#[task(every = "10s")]
async fn ticks() {
    TICKS.fetch_add(1, Ordering::SeqCst);
}

#[task(every = "1h", run_on_boot)]
async fn on_boot(_bot: &Bot) {
    BOOTS.fetch_add(1, Ordering::SeqCst);
}

#[task(every = 10)]
async fn failing() -> tempcord::Result {
    tempcord::bail!("the database is away")
}

#[task(every = "10s")]
async fn panicking() {
    panic!("boom");
}

#[task(every = "10s", name = "slow-sync")]
async fn slow() {
    tokio::time::sleep(Duration::from_secs(25)).await;
}

pub struct Counter {
    hits: AtomicU32,
}

#[task(every = "10s")]
async fn injected(counter: Inject<Counter>) {
    counter.hits.fetch_add(1, Ordering::SeqCst);
}

#[task(cron = "@daily", enabled = false)]
async fn disabled() {}

fn bot() -> (Bot, Arc<Counter>) {
    let tempcord = TempcordBuilder::new(TempcordConfig::default())
        .service(Counter { hits: AtomicU32::new(0) })
        .build()
        .expect("valid declarations");
    let counter = tempcord.service::<Counter>().unwrap();
    (Bot::new(Arc::new(Http::new("")), Arc::new(Cache::new()), Arc::new(tempcord)), counter)
}

fn only(name: &str) -> Vec<TaskDef> {
    discovered().into_iter().filter(|task| task.name == name).collect()
}

/// Let time pass, with a moment for finished turns to be recorded.
async fn wait(seconds: u64) {
    tokio::time::sleep(Duration::from_secs(seconds)).await;
    tokio::time::sleep(Duration::from_millis(1)).await;
}

#[test]
fn tasks_are_discovered_with_their_schedules() {
    let tasks = discovered();
    let names: Vec<_> = tasks.iter().map(|task| task.name).collect();
    assert_eq!(names, ["disabled", "failing", "injected", "on_boot", "panicking", "slow-sync", "ticks"]);

    let ticks = &only("ticks")[0];
    assert_eq!(ticks.schedule, Schedule::Every(Duration::from_secs(10)));
    assert_eq!(ticks.source, "scheduler::ticks");
    assert!(only("on_boot")[0].run_on_boot);
    assert!(!only("disabled")[0].enabled);
}

#[tokio::test(start_paused = true)]
async fn a_task_runs_every_period_and_not_before() {
    let scheduler = Scheduler::start(bot().0, only("ticks")).unwrap();

    wait(9).await;
    assert_eq!(TICKS.load(Ordering::SeqCst), 0);
    wait(26).await;
    assert_eq!(TICKS.load(Ordering::SeqCst), 3);
    assert_eq!(scheduler.stats("ticks").unwrap().successes, 3);
}

#[tokio::test(start_paused = true)]
async fn run_on_boot_takes_a_turn_straight_away() {
    let _scheduler = Scheduler::start(bot().0, only("on_boot")).unwrap();
    wait(1).await;
    assert_eq!(BOOTS.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn failing_and_panicking_tasks_keep_their_place() {
    let mut tasks = only("failing");
    tasks.extend(only("panicking"));
    let scheduler = Scheduler::start(bot().0, tasks).unwrap();

    wait(25).await;
    let failing = scheduler.stats("failing").unwrap();
    assert_eq!((failing.runs, failing.failures), (2, 2));
    assert_eq!(failing.last_error.as_deref(), Some("the database is away"));
    assert_eq!(failing.success_rate(), 0.0);

    let panicking = scheduler.stats("panicking").unwrap();
    assert_eq!((panicking.runs, panicking.failures), (2, 2));
    assert_eq!(panicking.last_error.as_deref(), Some("panicked"));
}

#[tokio::test(start_paused = true)]
async fn a_task_never_runs_alongside_itself() {
    let scheduler = Scheduler::start(bot().0, only("slow-sync")).unwrap();

    // Turns due at 10 (busy until 35), 20 and 30 skipped, 40 runs.
    wait(41).await;
    let stats = scheduler.stats("slow-sync").unwrap();
    assert_eq!((stats.runs, stats.skipped), (1, 2));
    assert!(!scheduler.run_now("slow-sync"), "the turn from 40 is still going");
}

#[tokio::test(start_paused = true)]
async fn tasks_take_services_from_the_bot() {
    let (bot, counter) = bot();
    let _scheduler = Scheduler::start(bot, only("injected")).unwrap();

    wait(20).await;
    assert_eq!(counter.hits.load(Ordering::SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn disabled_and_cancelled_tasks_stay_off_the_schedule() {
    let mut tasks = only("disabled");
    tasks.extend(only("ticks").into_iter().map(|task| TaskDef { name: "ticks-copy", ..task }));
    let scheduler = Scheduler::start(bot().0, tasks).unwrap();
    assert_eq!(scheduler.scheduled(), ["ticks-copy"]);

    assert!(scheduler.cancel("ticks-copy"));
    assert!(!scheduler.cancel("ticks-copy"));
    assert!(scheduler.scheduled().is_empty());

    wait(30).await;
    assert_eq!(scheduler.stats("ticks-copy").unwrap().runs, 0);
}

#[tokio::test]
async fn tasks_sharing_a_name_are_refused() {
    let mut tasks = only("ticks");
    tasks.extend(only("ticks"));
    let error = Scheduler::start(bot().0, tasks).err().unwrap().to_string();
    assert!(error.contains("names of their own"), "{error}");
}
