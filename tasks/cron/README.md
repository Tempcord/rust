# tempcord-cron

Five-field cron expressions with no dependencies: `*/15 9-17 * * 1-5`, `@daily`. Shared by [`tempcord-tasks`](https://crates.io/crates/tempcord-tasks) and its `#[task]` macro, so an expression is checked at compile time by the same code that runs it.

Part of [Tempcord for Rust](https://github.com/Tempcord/tempcord-rs); usable on its own: `Cron::parse(…)?.matches(minute, hour, day, month, weekday)`.
