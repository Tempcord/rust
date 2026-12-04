//! A database for Tempcord bots: [SeaORM](https://www.sea-ql.org/SeaORM/) on MySQL or SQLite,
//! with migrations that run as the bot starts.
//!
//! ```ignore
//! #[tokio::main]
//! async fn main() -> tempcord::Result {
//!     let database = Database::from_env().await?;
//!     Tempcord::builder().service(database).run().await
//! }
//!
//! #[command]
//! async fn top(ctx: &Context, db: Inject<Database>) -> tempcord::Result {
//!     let players = player::Entity::find().all(&*db).await?;
//!     …
//! }
//! ```
//!
//! Migrations are SQL, one list per database, declared with [`migrations!`] anywhere in the
//! bot. Their ledger is the `migrations` table Tempest uses, with the same names and hashes, so
//! a database a Tempest bot migrated carries on here without running anything twice.

mod migrations;

use std::ops::Deref;
use std::time::Duration;

use async_trait::async_trait;
use sea_orm::{ConnectOptions, DatabaseConnection, DbBackend};
use tempcord::{Bot, Plugin};

pub use migrations::{LEDGER, Migration, MigrationRegistration, discovered};
pub use sea_orm;

/// A pool of connections, shared by every handler as `Inject<Database>`. Derefs to SeaORM's
/// connection, so `Entity::find().all(&*db)` works.
#[derive(Clone)]
pub struct Database {
    connection: DatabaseConnection,
}

impl Database {
    /// `mysql://user:password@host:3306/name` or `sqlite://path.sqlite?mode=rwc`.
    ///
    /// # Errors
    ///
    /// When the database can't be reached.
    pub async fn connect(url: &str) -> tempcord::Result<Self> {
        let mut options = ConnectOptions::new(url.to_owned());
        options.connect_timeout(Duration::from_secs(10)).sqlx_logging(false);
        Self::connect_with(options).await
    }

    /// # Errors
    ///
    /// When the database can't be reached.
    pub async fn connect_with(options: ConnectOptions) -> tempcord::Result<Self> {
        Ok(Self { connection: sea_orm::Database::connect(options).await? })
    }

    /// From `DATABASE_URL`, after reading `.env`.
    ///
    /// # Errors
    ///
    /// When `DATABASE_URL` isn't set, or the database can't be reached.
    pub async fn from_env() -> tempcord::Result<Self> {
        let _ = tempcord::TempcordConfig::from_env();
        let url = std::env::var("DATABASE_URL").map_err(|_| {
            tempcord::anyhow!("Set `DATABASE_URL`, such as `mysql://user:password@127.0.0.1:3306/bot`.")
        })?;
        Self::connect(&url).await
    }

    /// An empty SQLite database in memory, for tests. One connection, so every query sees the
    /// same database.
    ///
    /// # Errors
    ///
    /// When SQLite can't open it.
    pub async fn in_memory() -> tempcord::Result<Self> {
        let mut options = ConnectOptions::new("sqlite::memory:");
        options.max_connections(1).min_connections(1).sqlx_logging(false);
        Self::connect_with(options).await
    }

    pub fn backend(&self) -> DbBackend {
        self.connection.get_database_backend()
    }

    pub fn connection(&self) -> &DatabaseConnection {
        &self.connection
    }

    /// Run every discovered migration that hasn't run yet, in name order.
    ///
    /// # Errors
    ///
    /// The first statement that fails, with the migration it belongs to.
    pub async fn migrate(&self) -> tempcord::Result<Vec<&'static str>> {
        migrations::run(self, &discovered()).await
    }

    /// Run these migrations, rather than the discovered ones, where they haven't run yet.
    ///
    /// # Errors
    ///
    /// The first statement that fails, with the migration it belongs to.
    pub async fn migrate_with(&self, migrations: &[&'static Migration]) -> tempcord::Result<Vec<&'static str>> {
        migrations::run(self, migrations).await
    }
}

impl Deref for Database {
    type Target = DatabaseConnection;

    fn deref(&self) -> &DatabaseConnection {
        &self.connection
    }
}

/// Runs the migrations before the gateway opens, when the bot was built with a [`Database`]
/// service. Found on its own.
#[derive(Default)]
pub struct DatabasePlugin;

#[async_trait]
impl Plugin for DatabasePlugin {
    async fn boot(&self, bot: &Bot) -> tempcord::Result {
        let Some(database) = bot.service::<Database>() else {
            return Ok(());
        };
        let ran = database.migrate().await?;
        if ran.is_empty() {
            tracing::info!(target: "tempcord::database", "Migrations are up to date.");
        } else {
            tracing::info!(target: "tempcord::database", "Ran {} migration(s): {}", ran.len(), ran.join(", "));
        }
        Ok(())
    }

    fn list(&self) -> Vec<String> {
        discovered().iter().map(|migration| format!("migration {}", migration.name)).collect()
    }
}

tempcord::plugin!(DatabasePlugin);

/// Declare migrations:
///
/// ```ignore
/// tempcord_database::migrations![
///     Migration {
///         name: "2026-09-01_01_create_violations_table",
///         mysql: &["CREATE TABLE `violations` (…)"],
///         sqlite: &["CREATE TABLE `violations` (…)"],
///         mysql_hash: None,
///         sqlite_hash: None,
///     },
/// ];
/// ```
#[macro_export]
macro_rules! migrations {
    ($($migration:expr),* $(,)?) => {
        $(
            $crate::__private::inventory::submit! {
                $crate::MigrationRegistration(&$migration)
            }
        )*
    };
}

#[doc(hidden)]
pub mod __private {
    pub use inventory;
}
