use tempcord::prelude::*;

const TRACKS: [&str; 4] = ["Bohemian Rhapsody", "Hotel California", "Stairway to Heaven", "Smells Like Teen Spirit"];

pub struct Music;

/// The tracks the bot can play; given to the builder once and shared by every handler.
pub struct Library {
    pub tracks: Vec<String>,
}

impl Default for Library {
    fn default() -> Self {
        Self { tracks: TRACKS.map(str::to_owned).to_vec() }
    }
}

/// Music controls.
#[command(group(name = "playlist", description = "Playlist controls"))]
impl Music {
    /// Play a track.
    #[subcommand(group = "playlist")]
    async fn play(
        ctx: &Context,
        /// Track title.
        track: String,
        library: Inject<Library>,
    ) -> tempcord::Result {
        if !library.tracks.contains(&track) {
            return ctx.reply_ephemeral(format!("🤷 No track called {track}")).await;
        }
        ctx.reply(format!("▶️ Playing {track}")).await
    }

    /// Stop playback.
    #[subcommand(group = "playlist")]
    async fn stop(ctx: &Context) -> tempcord::Result {
        ctx.reply("⏹️ Stopped").await
    }

    /// Suggests tracks for every option named `track`.
    #[autocomplete("track")]
    async fn complete_track(_ctx: &Context, typed: &str) -> Vec<String> {
        let typed = typed.to_lowercase();

        TRACKS
            .iter()
            .filter(|track| track.to_lowercase().contains(&typed))
            .map(|track| (*track).to_owned())
            .collect()
    }
}
