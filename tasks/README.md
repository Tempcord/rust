# Tempcord Tasks

Work the bot does on a timer rather than in reply to anything: sweeping rows that have run their
course, lifting bans that have expired, polling a service with no gateway event of its own.

A port of [tempcord/tasks](https://github.com/Tempcord/tasks).

## Setup

Add `tempcord-tasks` to the bot's dependencies. That's all: the plugin is found like a command,
and puts every task on the schedule once the gateway is ready, so tasks can count on the cache.

## Declaring a task

```rust
use tempcord::prelude::*;
use tempcord_tasks::task;

/// Lift bans that have run out.
#[task(every = "1m")]
async fn lift_bans(bot: &Bot, bans: Inject<Bans>) -> tempcord::Result {
    for ban in bans.expired().await? {
        ban.guild.unban(bot, ban.user).await?;
    }
    Ok(())
}
```

A task takes `&Bot`, `Bot`, and services (`Inject<T>`), and returns `()` or `tempcord::Result`.

## Options

```rust
#[task(
    every = "10m",        // "30s", "10m", "2h", "1d", or a number of seconds
    cron = "0 * * * *",   // or a cron expression; one of the two
    run_on_boot,          // also take a turn as soon as the bot connects
    name = "sync",        // for logs, stats and `list`; the function's name otherwise
    enabled = false,      // leave it off the schedule
)]
```

Checked when the bot is compiled: a task with neither `every` nor `cron`, or both; one under a
second; a cron expression that can't be read or names a day that never comes (`0 0 31 2 *`);
a function that isn't `async`. Two tasks with one name stop the bot at start.

## What the plugin guarantees

- **A task that fails or panics is logged and keeps its place.**
- **A task never runs alongside itself.** A turn due while the last is still going is skipped,
  logged and counted.
- **Cron doesn't drift.** Each turn waits for the exact next matching minute, counted from the
  turn just due, so a timer waking early or late can't run a minute twice or step over one.
- An ordinary turn is logged at debug, not info.

## Cron

Five fields, `minute hour day month weekday` (Sunday = 0), in the machine's time zone. Lists
(`1,15,30`), ranges (`9-17`) and steps (`*/5`, `1-10/2`, counted from the start of the range).
Aliases: `@yearly`, `@annually`, `@monthly`, `@weekly`, `@daily`, `@midnight`, `@hourly`. With
both day fields restricted, either one matches, as in cron.

## At runtime

```rust
if let Some(scheduler) = tempcord_tasks::scheduler() {
    scheduler.stats("lift_bans");    // runs, failures, skipped, durations, last error
    scheduler.run_now("lift_bans");
    scheduler.cancel("lift_bans");
}
```

`cargo run -- list` shows every task with its schedule.

## Not ported

Tasks declared on methods of a type: in Rust, keep related tasks as functions in one module.
