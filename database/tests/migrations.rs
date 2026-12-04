use tempcord_database::sea_orm::{ConnectionTrait, Statement};
use tempcord_database::{Database, Migration, discovered, migrations};

static CREATE_PLAYERS: Migration = Migration {
    name: "2026-01-01_01_create_players",
    mysql: &["CREATE TABLE `players` (`id` INTEGER PRIMARY KEY AUTO_INCREMENT, `name` TEXT NOT NULL)"],
    sqlite: &[
        "CREATE TABLE `players` (`id` INTEGER PRIMARY KEY AUTOINCREMENT, `name` TEXT NOT NULL)",
        "CREATE INDEX `players_name` ON `players` (`name`)",
    ],
    mysql_hash: None,
    sqlite_hash: Some("feedfacefeedfacefeedfacefeedface"),
};

static ADD_SCORE: Migration = Migration {
    name: "2026-01-02_01_add_score",
    mysql: &["ALTER TABLE `players` ADD `score` INTEGER"],
    sqlite: &["ALTER TABLE `players` ADD `score` INTEGER"],
    mysql_hash: None,
    sqlite_hash: None,
};

migrations![ADD_SCORE, CREATE_PLAYERS];

async fn names(database: &Database, sql: &str) -> Vec<String> {
    database
        .query_all_raw(Statement::from_string(database.backend(), sql))
        .await
        .unwrap()
        .iter()
        .map(|row| row.try_get_by_index::<String>(0).unwrap())
        .collect()
}

#[test]
fn migrations_are_discovered_in_name_order() {
    let names: Vec<_> = discovered().iter().map(|migration| migration.name).collect();
    assert_eq!(names, ["2026-01-01_01_create_players", "2026-01-02_01_add_score"]);
}

#[tokio::test]
async fn a_fresh_database_gets_the_ledger_and_every_migration_once() {
    let database = Database::in_memory().await.unwrap();

    let ran = database.migrate().await.unwrap();
    assert_eq!(ran, ["0000-00-00_create_migrations_table", "2026-01-01_01_create_players", "2026-01-02_01_add_score"]);
    assert!(database.migrate().await.unwrap().is_empty());

    let ledger = names(&database, "SELECT `name` || ':' || `hash` FROM `migrations` ORDER BY `id`").await;
    assert_eq!(ledger[0], "0000-00-00_create_migrations_table:88a9a2d8dd254d963dfdc3ec7dcc5d65");
    assert_eq!(ledger[1], "2026-01-01_01_create_players:feedfacefeedfacefeedfacefeedface");
    assert_eq!(ledger[2].len(), "2026-01-02_01_add_score:".len() + 32);

    database.execute_unprepared("INSERT INTO `players` (`name`, `score`) VALUES ('vlad', 3)").await.unwrap();
}

#[tokio::test]
async fn a_database_another_bot_migrated_carries_on() {
    let database = Database::in_memory().await.unwrap();
    database.migrate_with(&[&CREATE_PLAYERS]).await.unwrap();

    let ran = database.migrate().await.unwrap();
    assert_eq!(ran, ["2026-01-02_01_add_score"]);
}

#[tokio::test]
async fn a_failing_migration_names_itself_and_is_not_recorded() {
    static BROKEN: Migration = Migration {
        name: "2026-02-01_01_broken",
        mysql: &["NOT SQL"],
        sqlite: &["NOT SQL"],
        mysql_hash: None,
        sqlite_hash: None,
    };
    let database = Database::in_memory().await.unwrap();
    let error = database.migrate_with(&[&BROKEN]).await.unwrap_err().to_string();
    assert!(error.contains("2026-02-01_01_broken"), "{error}");
    assert!(database.migrate_with(&[&BROKEN]).await.is_err(), "still pending");
}
