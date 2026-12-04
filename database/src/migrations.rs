use sea_orm::{ConnectionTrait, DbBackend, Statement, Value};

use crate::Database;

/// One schema change, as SQL for each database. Its name orders it and records it.
#[derive(Debug)]
pub struct Migration {
    /// Sorted as text, so a date prefix runs them in order: `2026-09-01_01_create_bans_table`.
    pub name: &'static str,
    pub mysql: &'static [&'static str],
    pub sqlite: &'static [&'static str],
    /// What goes in the ledger's `hash` column. Tempest's own, for migrations carried over from
    /// a Tempest bot; otherwise one is worked out from the SQL.
    pub mysql_hash: Option<&'static str>,
    pub sqlite_hash: Option<&'static str>,
}

impl Migration {
    pub fn statements(&self, backend: DbBackend) -> &'static [&'static str] {
        match backend {
            DbBackend::MySql => self.mysql,
            _ => self.sqlite,
        }
    }

    fn hash(&self, backend: DbBackend) -> String {
        let given = match backend {
            DbBackend::MySql => self.mysql_hash,
            _ => self.sqlite_hash,
        };
        given.map_or_else(|| fingerprint(&self.statements(backend).join(" ")), str::to_owned)
    }
}

#[doc(hidden)]
pub struct MigrationRegistration(pub &'static Migration);

inventory::collect!(MigrationRegistration);

/// Every migration linked into the binary, by name.
pub fn discovered() -> Vec<&'static Migration> {
    let mut migrations: Vec<&'static Migration> =
        inventory::iter::<MigrationRegistration>.into_iter().map(|registration| registration.0).collect();
    migrations.sort_by_key(|migration| migration.name);
    migrations
}

/// The ledger itself, exactly as Tempest creates it.
pub static LEDGER: Migration = Migration {
    name: "0000-00-00_create_migrations_table",
    mysql: &["CREATE TABLE `migrations` (\n    `id` INTEGER PRIMARY KEY AUTO_INCREMENT, \n    `name` TEXT NOT NULL, \n    `hash` VARCHAR(32) NOT NULL\n);"],
    sqlite: &["CREATE TABLE `migrations` (\n    `id` INTEGER PRIMARY KEY AUTOINCREMENT, \n    `name` TEXT NOT NULL, \n    `hash` VARCHAR(32) NOT NULL\n);"],
    mysql_hash: Some("1ec49d5570c6ed2f0c24e9406459b839"),
    sqlite_hash: Some("88a9a2d8dd254d963dfdc3ec7dcc5d65"),
};

pub(crate) async fn run(database: &Database, migrations: &[&'static Migration]) -> tempcord::Result<Vec<&'static str>> {
    let backend = database.backend();
    let mut ran = Vec::new();

    if !ledger_exists(database).await? {
        apply(database, &LEDGER).await?;
        ran.push(LEDGER.name);
    }

    let done: Vec<String> = database
        .query_all_raw(Statement::from_string(backend, "SELECT `name` FROM `migrations`"))
        .await?
        .iter()
        .map(|row| row.try_get::<String>("", "name"))
        .collect::<Result<_, _>>()?;

    let mut pending: Vec<&'static Migration> =
        migrations.iter().copied().filter(|migration| !done.iter().any(|name| name == migration.name)).collect();
    pending.sort_by_key(|migration| migration.name);

    for migration in pending {
        apply(database, migration).await?;
        ran.push(migration.name);
    }

    Ok(ran)
}

async fn ledger_exists(database: &Database) -> tempcord::Result<bool> {
    let sql = match database.backend() {
        DbBackend::MySql => {
            "SELECT 1 FROM information_schema.TABLES WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'migrations'"
        }
        _ => "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'migrations'",
    };
    Ok(database.query_one_raw(Statement::from_string(database.backend(), sql)).await?.is_some())
}

async fn apply(database: &Database, migration: &Migration) -> tempcord::Result {
    let backend = database.backend();
    for sql in migration.statements(backend) {
        database
            .execute_unprepared(sql)
            .await
            .map_err(|error| tempcord::anyhow!("Migration {} failed: {error}\n{sql}", migration.name))?;
    }
    database
        .execute_raw(Statement::from_sql_and_values(
            backend,
            "INSERT INTO `migrations` (`name`, `hash`) VALUES (?, ?)",
            [Value::from(migration.name), Value::from(migration.hash(backend))],
        ))
        .await?;
    Ok(())
}

/// 32 hex digits from the SQL, for migrations that don't bring Tempest's hash. FNV-1a, twice
/// over, so it needs no dependency; it only has to tell one migration's SQL from another's.
fn fingerprint(sql: &str) -> String {
    let normalized = sql.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut halves = [0xcbf2_9ce4_8422_2325_u64, 0x8422_2325_cbf2_9ce4_u64];
    for (index, half) in halves.iter_mut().enumerate() {
        for byte in normalized.bytes().chain([index as u8]) {
            *half ^= u64::from(byte);
            *half = half.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{:016x}{:016x}", halves[0], halves[1])
}
