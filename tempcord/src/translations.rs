use std::collections::BTreeMap;
use std::path::Path;

/// Discord's locales. A translation file is named after one: `uk.json`, `en-US.json`.
pub const DISCORD_LOCALES: [&str; 34] = [
    "id", "da", "de", "en-GB", "en-US", "es-ES", "es-419", "fr", "hr", "it", "lt", "hu", "nl",
    "no", "pl", "pt-BR", "ro", "fi", "sv-SE", "vi", "tr", "cs", "el", "bg", "ru", "uk", "hi",
    "th", "zh-CN", "ja", "zh-TW", "ko", "he", "ar",
];

/// Translations from `lang/<locale>.json`: command names and descriptions, keyed like
/// `commands.music.playlist.name`, and whatever the bot says, read with
/// [`Context::t`](crate::Context::t).
///
/// Only locales that have a translation are sent; Discord falls back to the declared text for
/// the rest, so a partly translated command is fine.
#[derive(Debug, Clone)]
pub struct Translations {
    locales: BTreeMap<String, BTreeMap<String, String>>,
    fallback: String,
}

impl Default for Translations {
    fn default() -> Self {
        Self { locales: BTreeMap::new(), fallback: "en-US".to_owned() }
    }
}

impl Translations {
    /// Read every `<locale>.json` file in `dir`. A missing directory means no translations.
    ///
    /// # Errors
    ///
    /// When a file isn't a JSON object of strings, or isn't named after a Discord locale.
    pub fn load(dir: &Path) -> crate::Result<Self> {
        let mut translations = Self::default();
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Ok(translations);
        };

        for entry in entries {
            let path = entry?.path();
            if path.extension().is_none_or(|extension| extension != "json") {
                continue;
            }
            let locale = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default()
                .to_owned();
            if !DISCORD_LOCALES.contains(&locale.as_str()) {
                return Err(crate::Error::msg(format!(
                    "`{}` isn't named after a Discord locale, such as `uk.json` or `en-US.json`.",
                    path.display()
                )));
            }

            let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path)?)
                .map_err(|error| crate::Error::msg(format!("`{}`: {error}", path.display())))?;
            let mut strings = BTreeMap::new();
            flatten("", &json, &mut strings).map_err(|key| {
                crate::Error::msg(format!(
                    "`{}`: `{key}` must be a string or an object of strings.",
                    path.display()
                ))
            })?;
            translations.locales.insert(locale, strings);
        }

        Ok(translations)
    }

    /// The locale used when the user's has no translation of a key. `en-US` unless changed.
    #[must_use]
    pub fn fallback(mut self, locale: &str) -> Self {
        locale.clone_into(&mut self.fallback);
        self
    }

    /// `key` in the first of `locales` that has it, then in the fallback locale.
    pub fn get<'a>(&'a self, locales: &[&str], key: &str) -> Option<&'a str> {
        locales
            .iter()
            .copied()
            .chain([self.fallback.as_str()])
            .find_map(|locale| self.locales.get(locale)?.get(key))
            .map(String::as_str)
    }

    pub fn insert(&mut self, locale: &str, key: &str, value: &str) {
        self.locales
            .entry(locale.to_owned())
            .or_default()
            .insert(key.to_owned(), value.to_owned());
    }

    /// Every locale's translation of `key`.
    pub fn of<'a>(&'a self, key: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
        self.locales.iter().filter_map(move |(locale, strings)| {
            strings.get(key).map(|value| (locale.as_str(), value.as_str()))
        })
    }
}

/// Nested objects become dotted keys, so `{"wave": {"reply": "…"}}` is `wave.reply`.
fn flatten(
    prefix: &str,
    value: &serde_json::Value,
    into: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    match value {
        serde_json::Value::String(text) => {
            into.insert(prefix.to_owned(), text.clone());
            Ok(())
        }
        serde_json::Value::Object(map) => {
            for (key, value) in map {
                let key = if prefix.is_empty() { key.clone() } else { format!("{prefix}.{key}") };
                flatten(&key, value, into)?;
            }
            Ok(())
        }
        _ => Err(prefix.to_owned()),
    }
}
