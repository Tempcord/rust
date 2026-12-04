# tempcord-database

A database for [Tempcord](https://github.com/Tempcord/rust) bots: [SeaORM](https://www.sea-ql.org/SeaORM/)
on MySQL or SQLite, with migrations that run as the bot starts.

```rust
#[tokio::main]
async fn main() -> tempcord::Result {
    let database = Database::from_env().await?;   // DATABASE_URL
    Tempcord::builder().service(database).run().await
}

#[command]
async fn top(ctx: &Context, db: Inject<Database>) -> tempcord::Result {
    let players = player::Entity::find().all(&*db).await?;
    …
}
```

## Migrations

SQL, one list per database, declared anywhere in the bot:

```rust
static CREATE_PLAYERS: Migration = Migration {
    name: "2026-01-01_01_create_players",
    mysql: &["CREATE TABLE `players` (`id` INTEGER PRIMARY KEY AUTO_INCREMENT, `name` TEXT NOT NULL)"],
    sqlite: &["CREATE TABLE `players` (`id` INTEGER PRIMARY KEY AUTOINCREMENT, `name` TEXT NOT NULL)"],
    mysql_hash: None,
    sqlite_hash: None,
};

tempcord_database::migrations![CREATE_PLAYERS];
```

They run in name order before the gateway opens, each once. The ledger is the `migrations` table
Tempest uses, with the same names and hashes, so a database a Tempest bot migrated carries on
without running anything twice. A failing migration stops the bot and isn't recorded.

Tests: `Database::in_memory()` gives an empty SQLite database; `migrate()` builds the schema.
