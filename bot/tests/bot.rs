use std::sync::Arc;

use serde_json::{Value, json};
use tempcord::Tempcord;
use tempcord::serenity::all::Permissions;
use tempcord::testing::{self, FakeDiscord};

/// The bot as `main` builds it, with the translations in `lang/`.
fn tempcord() -> Arc<Tempcord> {
    Arc::new(bot::builder().build().expect("valid declarations"))
}

async fn run(interaction: Value) -> FakeDiscord {
    let tempcord = tempcord();
    let discord = FakeDiscord::start().await;
    let bot = discord.bot(Arc::clone(&tempcord));

    tempcord
        .dispatch(&bot, testing::build(interaction))
        .await
        .expect("the handler succeeds");

    discord
}

fn registered() -> Value {
    let (global, guilds) = tempcord().application_commands();
    assert!(guilds.is_empty());
    serde_json::to_value(global).unwrap()
}

fn command<'a>(all: &'a Value, name: &str) -> &'a Value {
    all.as_array().unwrap().iter().find(|c| c["name"] == name).unwrap()
}

#[test]
fn every_declaration_is_discovered() {
    let tempcord = tempcord();
    let names: Vec<_> = tempcord.commands().iter().map(|c| c.name.as_str()).collect();

    assert_eq!(names, ["moderation", "music", "ping", "tasks", "wave", "Профіль"]);
    assert_eq!(tempcord.components().len(), 3);
    assert_eq!(tempcord.listeners().len(), 2);
}

#[test]
fn options_are_registered_from_parameter_types() {
    let all = registered();
    let ping = command(&all, "ping");

    assert_eq!(ping["description"], "Ping? Pong!");
    assert_eq!(ping["options"][0]["name"], "user");
    assert_eq!(ping["options"][0]["required"], false);
    assert_eq!(ping["options"][0]["autocomplete"], true);
    assert_eq!(ping["options"][1]["type"], 4);
    assert_eq!(ping["options"][1]["min_value"], 1);
    assert_eq!(ping["options"][1]["max_value"], 5);
}

#[test]
fn subcommands_groups_choices_and_translations_are_registered() {
    let all = registered();

    let moderation = command(&all, "moderation");
    assert_eq!(moderation["description_localizations"]["uk"], "Інструменти модерації");
    assert_eq!(moderation["dm_permission"], false);
    let report = &moderation["options"].as_array().unwrap().iter().find(|o| o["name"] == "report").unwrap();
    assert_eq!(report["type"], 1);
    assert_eq!(report["options"][0]["type"], 6);
    assert_eq!(report["options"][0]["description_localizations"]["uk"], "На кого скарга");
    assert_eq!(report["options"][1]["min_length"], 5);
    let punish = &moderation["options"].as_array().unwrap().iter().find(|o| o["name"] == "punish").unwrap();
    assert_eq!(punish["options"][1]["choices"][1], json!({ "name": "Мут", "value": "mute" }));

    let music = command(&all, "music");
    assert_eq!(music["options"][0]["type"], 2);
    assert_eq!(music["options"][0]["name"], "playlist");
    assert_eq!(music["options"][0]["options"][0]["name"], "play");
    assert_eq!(music["options"][0]["options"][0]["options"][0]["autocomplete"], true);

    let profile = command(&all, "Профіль");
    assert_eq!(profile["type"], 2);
    assert!(profile.get("description").is_none_or(|d| d.as_str() == Some("")));
}

#[tokio::test]
async fn a_slash_command_reads_its_options_and_defaults() {
    let discord = run(testing::slash("ping", json!([{ "name": "user", "type": 3, "value": "Vlad" }]))).await;

    let reply = &discord.replies()[0];
    assert_eq!(reply["type"], 4);
    assert_eq!(reply["data"]["content"], "Ping, Vlad!");
    assert_eq!(reply["data"]["flags"], 64, "the reply is ephemeral");

    let discord = run(testing::slash("ping", json!([{ "name": "times", "type": 4, "value": 3 }]))).await;
    assert_eq!(discord.replies()[0]["data"]["content"], "Ping, world! Ping, world! Ping, world!");
}

#[tokio::test]
async fn a_subcommand_receives_resolved_users_and_choices() {
    let options = json!([{ "name": "report", "type": 1, "options": [
        { "name": "member", "type": 6, "value": "40" },
        { "name": "reason", "type": 3, "value": "spamming links" },
    ]}]);
    let resolved = json!({ "users": { "40": { "id": "40", "username": "spammer", "discriminator": "0", "avatar": null, "global_name": null } } });

    let discord = run(testing::slash_resolved("moderation", options, resolved)).await;

    assert_eq!(discord.replies()[0]["data"]["content"], "Reported spammer for: spamming links");
}

#[tokio::test]
async fn middleware_refuses_before_the_handler_runs() {
    let options = json!([{ "name": "punish", "type": 1, "options": [
        { "name": "member", "type": 6, "value": "40" },
        { "name": "severity", "type": 3, "value": "ban" },
    ]}]);
    let resolved = json!({ "users": { "40": { "id": "40", "username": "spammer", "discriminator": "0", "avatar": null, "global_name": null } } });

    let refused = run(testing::slash_resolved("moderation", options.clone(), resolved.clone())).await;
    assert_eq!(refused.replies()[0]["data"]["content"], "Only moderation may do that.");

    let interaction = testing::with_permissions(
        testing::slash_resolved("moderation", options, resolved),
        Permissions::KICK_MEMBERS.bits(),
    );
    let allowed = run(interaction).await;
    assert_eq!(allowed.replies()[0]["data"]["content"], "spammer gets a Ban.");
}

#[tokio::test]
async fn autocomplete_suggests_from_a_list_and_from_a_function() {
    let discord = run(testing::autocomplete("ping", json!([{ "name": "user", "type": 3, "value": "mik", "focused": true }]))).await;
    let reply = &discord.replies()[0];
    assert_eq!(reply["type"], 8);
    assert_eq!(reply["data"]["choices"], json!([{ "name": "Mikield", "value": "Mikield" }]));

    let options = json!([{ "name": "playlist", "type": 2, "options": [{ "name": "play", "type": 1, "options": [
        { "name": "track", "type": 3, "value": "hotel", "focused": true },
    ]}]}]);
    let discord = run(testing::autocomplete("music", options)).await;
    assert_eq!(discord.replies()[0]["data"]["choices"][0]["value"], "Hotel California");
}

#[tokio::test]
async fn a_button_gets_the_placeholder_from_its_custom_id() {
    assert_eq!(bot::components::wave_back::id("Vlad"), "wave.back.Vlad");

    let discord = run(testing::button(&bot::components::wave_back::id("Vlad"))).await;

    let reply = &discord.replies()[0];
    assert_eq!(reply["type"], 7, "the button updates its message");
    assert_eq!(reply["data"]["content"], "Vlad waved back 👋");
}

#[tokio::test]
async fn a_select_menu_and_a_modal_pass_through_middleware() {
    let kick = Permissions::KICK_MEMBERS.bits();

    let select = testing::with_permissions(testing::select(&bot::components::punishment::id(40), &["mute"]), kick);
    assert_eq!(run(select).await.replies()[0]["data"]["content"], "<@40>: mute");

    let modal = testing::with_permissions(testing::modal(&bot::components::ban::id(40), &[("reason", "raid")]), kick);
    assert_eq!(run(modal).await.replies()[0]["data"]["content"], "<@40> banned forever: raid");
}

#[tokio::test]
async fn a_context_menu_receives_its_target() {
    let target = json!({ "id": "40", "username": "spammer", "discriminator": "0", "avatar": null, "global_name": null });

    let discord = run(testing::user_menu("Профіль", target)).await;

    assert_eq!(discord.replies()[0]["data"]["embeds"][0]["title"], "spammer");
}

#[tokio::test]
async fn an_unknown_custom_id_is_ignored() {
    let discord = run(testing::button("left.over.from.an.old.version")).await;

    assert!(discord.requests().is_empty());
}

#[tokio::test]
async fn replies_speak_the_users_language() {
    let mut interaction = testing::slash("wave", json!([{ "name": "name", "type": 3, "value": "Vlad" }]));
    interaction["locale"] = json!("uk");
    let discord = run(interaction).await;
    let reply = &discord.replies()[0]["data"];
    assert_eq!(reply["content"], "👋 Привіт, Vlad!");
    assert_eq!(reply["components"][0]["components"][0]["label"], "Помахати у відповідь");

    // A language without a translation falls back to en-US.
    let mut interaction = testing::slash("wave", json!([{ "name": "name", "type": 3, "value": "Vlad" }]));
    interaction["locale"] = json!("ja");
    let discord = run(interaction).await;
    assert_eq!(discord.replies()[0]["data"]["content"], "👋 Hi, Vlad!");
}

#[tokio::test]
async fn handlers_take_services_given_to_the_builder() {
    let play = |track: &str| {
        testing::slash("music", json!([{ "name": "playlist", "type": 2, "options": [
            { "name": "play", "type": 1, "options": [{ "name": "track", "type": 3, "value": track }] }
        ] }]))
    };

    let discord = run(play("Hotel California")).await;
    assert_eq!(discord.replies()[0]["data"]["content"], "▶️ Playing Hotel California");

    let discord = run(play("Nope")).await;
    assert_eq!(discord.replies()[0]["data"]["content"], "🤷 No track called Nope");
}

#[tokio::test]
async fn the_task_report_waits_for_the_gateway() {
    let discord = run(testing::slash("tasks", json!([]))).await;
    assert_eq!(discord.replies()[0]["data"]["content"], "Tasks start once the bot connects.");
}

#[test]
fn plugins_are_found_by_linking_them() {
    let tempcord = tempcord();
    let lines: Vec<String> = tempcord.plugins().iter().flat_map(|plugin| plugin.list()).collect();
    assert!(lines.contains(&"task rotate_status  every 10m, runs on boot  bot::tasks::rotate_status".to_owned()));
    assert!(lines.contains(&"GET|HEAD /health  bot::routes::health".to_owned()));
}

#[tokio::test]
async fn routes_are_served_with_the_bot() {
    use tempcord_http::{Method, Request, Router};

    let tempcord = tempcord();
    let discord = FakeDiscord::start().await;
    let bot = discord.bot(Arc::clone(&tempcord));
    let router = Router::discover().unwrap();

    let health = router.handle(&bot, Request::builder(Method::GET, "/health").build()).await;
    assert_eq!(health.json_body(), json!({ "connected": false, "guilds": 0 }));

    let commands = router.handle(&bot, Request::builder(Method::GET, "/api/commands").build()).await;
    assert_eq!(commands.json_body()["commands"][2]["name"], "ping");
}
