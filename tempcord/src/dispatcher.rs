use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use serenity::all::{
    ComponentInteractionDataKind, Context as SerenityContext, CreateAutocompleteResponse,
    CreateInteractionResponse, FullEvent, Interaction,
};
use serenity::framework::Framework;

use crate::definition::ComponentKind;
use crate::middleware::Next;
use crate::{Bot, Context, Tempcord};

const MAX_CHOICES: usize = 25;

/// Receives every gateway event and routes it to commands, components and listeners.
pub(crate) struct Dispatcher {
    tempcord: Arc<Tempcord>,
    connected: AtomicBool,
}

impl Dispatcher {
    pub(crate) fn new(tempcord: Arc<Tempcord>) -> Self {
        Self { tempcord, connected: AtomicBool::new(false) }
    }

    fn spawn(&self, work: impl Future<Output = ()> + Send + 'static) {
        tokio::spawn(work);
    }

    fn handle(&self, bot: &Bot, event: FullEvent) {
        if let FullEvent::Ready { data_about_bot } = &event {
            tracing::info!(
                target: "tempcord",
                "Logged in as {} in {} servers.",
                data_about_bot.user.name,
                data_about_bot.guilds.len()
            );

            // Ready comes again after every reconnect; plugins hear about the first.
            if !self.connected.swap(true, Ordering::SeqCst) {
                for plugin in self.tempcord.plugins() {
                    let plugin = Arc::clone(plugin);
                    let bot = bot.clone();
                    self.spawn(async move {
                        if let Err(error) = plugin.connected(&bot).await {
                            report("plugin", error);
                        }
                    });
                }
            }
        }

        if let FullEvent::InteractionCreate { interaction } = &event {
            let interaction = interaction.clone();
            let bot = bot.clone();
            self.spawn(async move {
                if let Err(error) = bot.tempcord.dispatch(&bot, interaction).await {
                    report("interaction", error);
                }
            });
        }

        // Each listener runs on its own task, so a slow or failing one holds up nothing else.
        let event = Arc::new(event);
        for listener in self.tempcord.listeners() {
            let run = listener.run;
            let source = listener.source;
            let bot = bot.clone();
            let event = Arc::clone(&event);
            self.spawn(async move {
                if let Err(error) = run(bot, event).await {
                    report(source, error);
                }
            });
        }
    }
}

impl Tempcord {
    /// Answer one interaction: route it to its command, autocomplete or component, through
    /// the middleware, to the handler.
    ///
    /// The gateway calls this for every interaction. Tests call it directly with an
    /// interaction they built, and a [`Bot`] whose HTTP client points at a fake Discord.
    ///
    /// # Errors
    ///
    /// Whatever the handler or a middleware returns.
    pub async fn dispatch(&self, bot: &Bot, interaction: Interaction) -> crate::Result<()> {
        let tempcord = self;

        match &interaction {
            Interaction::Command(command) => {
                let Some(route) = tempcord.route_command(command) else {
                    return Ok(());
                };
                let ctx = Context::new(bot.clone(), interaction.clone(), HashMap::new());
                Next::new(&route.chain, route.handler.run).run(&ctx).await
            }
            Interaction::Autocomplete(command) => {
                let ctx = Context::new(bot.clone(), interaction.clone(), HashMap::new());
                let Some((option, typed)) = ctx.focused() else {
                    return Ok(());
                };
                let Some(autocomplete) = tempcord.autocomplete_for(command, &option) else {
                    return Ok(());
                };

                // A failing autocomplete shows no suggestions rather than an error.
                let mut choices = autocomplete(ctx, typed).await.unwrap_or_else(|error| {
                    report("autocomplete", error);
                    Vec::new()
                });
                choices.truncate(MAX_CHOICES);

                let response = CreateAutocompleteResponse::new().set_choices(choices);
                command
                    .create_response(bot.http(), CreateInteractionResponse::Autocomplete(response))
                    .await?;
                Ok(())
            }
            Interaction::Component(component) => {
                let kind = match component.data.kind {
                    ComponentInteractionDataKind::Button => ComponentKind::Button,
                    _ => ComponentKind::SelectMenu,
                };
                run_component(bot, tempcord, kind, &component.data.custom_id, &interaction).await
            }
            Interaction::Modal(modal) => {
                run_component(bot, tempcord, ComponentKind::Modal, &modal.data.custom_id, &interaction)
                    .await
            }
            _ => Ok(()),
        }
    }
}

/// An ID nothing answers is ignored: it's usually left over from an older version of the bot,
/// or belongs to another bot.
async fn run_component(
    bot: &Bot,
    tempcord: &Tempcord,
    kind: ComponentKind,
    custom_id: &str,
    interaction: &Interaction,
) -> crate::Result<()> {
    let Some((component, params)) = tempcord.route_component(kind, custom_id) else {
        return Ok(());
    };

    let ctx = Context::new(bot.clone(), interaction.clone(), params);
    Next::new(&component.middleware, component.run).run(&ctx).await
}

#[async_trait]
impl Framework for Dispatcher {
    async fn dispatch(&self, serenity: SerenityContext, event: FullEvent) {
        let bot = Bot::connected(serenity, Arc::clone(&self.tempcord));

        self.handle(&bot, event);
    }
}

pub(crate) fn report(source: &str, error: crate::Error) {
    tracing::error!(target: "tempcord", "{source} failed: {error:#}");
}
