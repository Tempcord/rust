use std::path::PathBuf;

use serenity::all::GatewayIntents;

/// How the bot connects, read from the environment and a `.env` file:
///
/// | Variable | Default |
/// | --- | --- |
/// | `DISCORD_TOKEN` | required to connect or register |
/// | `DISCORD_INTENTS` | the non-privileged intents, as a raw bit set |
/// | `DISCORD_CACHE` | `true` |
/// | `DISCORD_LANG_PATH` | `lang` |
/// | `DISCORD_FALLBACK_LOCALE` | `en-US` |
///
/// [`TempcordBuilder`](crate::TempcordBuilder) can override each in code.
#[derive(Debug, Clone)]
pub struct TempcordConfig {
    /// The bot token from the "Bot" page of your Discord application.
    pub token: Option<String>,
    pub intents: GatewayIntents,
    /// Keep what the gateway reports in memory, so reads need no HTTP round trip.
    pub cache: bool,
    /// Where `<locale>.json` translation files live.
    pub lang_path: PathBuf,
    /// The language used when the user's has no translation.
    pub fallback_locale: String,
}

impl Default for TempcordConfig {
    fn default() -> Self {
        Self {
            token: None,
            intents: GatewayIntents::non_privileged(),
            cache: true,
            lang_path: PathBuf::from("lang"),
            fallback_locale: "en-US".to_owned(),
        }
    }
}

impl TempcordConfig {
    /// Read `.env` if there is one, then the environment. Variables already set win over the
    /// file.
    pub fn from_env() -> Self {
        let _ = dotenvy::dotenv();
        let var = |name: &str| std::env::var(name).ok().filter(|value| !value.trim().is_empty());
        let defaults = Self::default();

        Self {
            token: var("DISCORD_TOKEN"),
            intents: var("DISCORD_INTENTS")
                .and_then(|bits| bits.parse().ok())
                .map_or(defaults.intents, GatewayIntents::from_bits_truncate),
            cache: var("DISCORD_CACHE").map_or(defaults.cache, |value| {
                !matches!(value.to_ascii_lowercase().as_str(), "false" | "0" | "no" | "off")
            }),
            lang_path: var("DISCORD_LANG_PATH").map_or(defaults.lang_path, PathBuf::from),
            fallback_locale: var("DISCORD_FALLBACK_LOCALE").unwrap_or(defaults.fallback_locale),
        }
    }

    /// # Errors
    ///
    /// When there's no token.
    pub fn token(&self) -> crate::Result<&str> {
        self.token.as_deref().ok_or_else(|| {
            crate::Error::msg(
                "Set `DISCORD_TOKEN` to your bot token, from \"Bot\" in the Discord developer portal.",
            )
        })
    }
}
