pub mod commands;
pub mod components;
pub mod listeners;
pub mod routes;
pub mod tasks;

use tempcord::{Tempcord, TempcordBuilder};

/// The bot as `main` runs it and the tests build it: add services and plugins here.
pub fn builder() -> TempcordBuilder {
    Tempcord::builder().service(commands::music::Library::default())
}
