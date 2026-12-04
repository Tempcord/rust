use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use serenity::all::{
    ActionRowComponent, Cache, ChannelId, CommandInteraction, ComponentInteraction,
    ComponentInteractionDataKind, CreateActionRow, CreateEmbed, CreateInteractionResponse,
    CreateInteractionResponseFollowup, CreateInteractionResponseMessage, CreateModal,
    EditInteractionResponse, GuildId, Http, Interaction, Member, Message, MessageId,
    ModalInteraction, Permissions, ResolvedOption, ResolvedTarget, ResolvedValue, User, UserId,
};

use crate::Bot;
use crate::options::{FromOption, FromParam};

const FRESH: u8 = 0;
const DEFERRED: u8 = 1;
const REPLIED: u8 = 2;

/// The interaction a command, component or middleware is handling, and how to answer it.
///
/// Cheap to clone. `reply` knows whether the interaction was already deferred or answered and
/// edits or follows up instead, so handlers don't track that themselves.
#[derive(Clone)]
pub struct Context(Arc<Inner>);

struct Inner {
    bot: Bot,
    interaction: Interaction,
    params: HashMap<String, String>,
    state: AtomicU8,
}

impl Context {
    pub(crate) fn new(bot: Bot, interaction: Interaction, params: HashMap<String, String>) -> Self {
        Self(Arc::new(Inner {
            bot,
            interaction,
            params,
            state: AtomicU8::new(FRESH),
        }))
    }

    pub fn bot(&self) -> &Bot {
        &self.0.bot
    }

    pub fn http(&self) -> &Arc<Http> {
        self.0.bot.http()
    }

    pub fn cache(&self) -> &Arc<Cache> {
        self.0.bot.cache()
    }

    /// The raw interaction from the gateway.
    pub fn interaction(&self) -> &Interaction {
        &self.0.interaction
    }

    /// The slash command, context menu or autocomplete interaction.
    pub fn command(&self) -> Option<&CommandInteraction> {
        match &self.0.interaction {
            Interaction::Command(command) | Interaction::Autocomplete(command) => Some(command),
            _ => None,
        }
    }

    /// The button or select menu interaction.
    pub fn component(&self) -> Option<&ComponentInteraction> {
        match &self.0.interaction {
            Interaction::Component(component) => Some(component),
            _ => None,
        }
    }

    pub fn modal(&self) -> Option<&ModalInteraction> {
        match &self.0.interaction {
            Interaction::Modal(modal) => Some(modal),
            _ => None,
        }
    }

    /// Who used the interaction.
    pub fn user(&self) -> &User {
        match &self.0.interaction {
            Interaction::Command(i) | Interaction::Autocomplete(i) => &i.user,
            Interaction::Component(i) => &i.user,
            Interaction::Modal(i) => &i.user,
            _ => unreachable!("Tempcord only builds contexts for commands, components and modals"),
        }
    }

    /// The member who used the interaction, in a server.
    pub fn member(&self) -> Option<&Member> {
        match &self.0.interaction {
            Interaction::Command(i) | Interaction::Autocomplete(i) => i.member.as_deref(),
            Interaction::Component(i) => i.member.as_ref(),
            Interaction::Modal(i) => i.member.as_ref(),
            _ => None,
        }
    }

    pub fn guild_id(&self) -> Option<GuildId> {
        match &self.0.interaction {
            Interaction::Command(i) | Interaction::Autocomplete(i) => i.guild_id,
            Interaction::Component(i) => i.guild_id,
            Interaction::Modal(i) => i.guild_id,
            _ => None,
        }
    }

    pub fn channel_id(&self) -> Option<ChannelId> {
        match &self.0.interaction {
            Interaction::Command(i) | Interaction::Autocomplete(i) => Some(i.channel_id),
            Interaction::Component(i) => Some(i.channel_id),
            Interaction::Modal(i) => Some(i.channel_id),
            _ => None,
        }
    }

    /// The permissions Discord computed for the member in this channel. `None` in direct
    /// messages.
    pub fn permissions(&self) -> Option<Permissions> {
        self.member().and_then(|member| member.permissions)
    }

    /// The language the user's Discord client is set to, such as `uk` or `en-US`.
    pub fn locale(&self) -> &str {
        match &self.0.interaction {
            Interaction::Command(i) | Interaction::Autocomplete(i) => &i.locale,
            Interaction::Component(i) => &i.locale,
            Interaction::Modal(i) => &i.locale,
            _ => "en-US",
        }
    }

    fn guild_locale(&self) -> Option<&str> {
        match &self.0.interaction {
            Interaction::Command(i) | Interaction::Autocomplete(i) => i.guild_locale.as_deref(),
            Interaction::Component(i) => i.guild_locale.as_deref(),
            Interaction::Modal(i) => i.guild_locale.as_deref(),
            _ => None,
        }
    }

    /// `key` from `lang/<locale>.json` in the user's language, else the server's, else the
    /// fallback locale. A key nobody translated comes back as itself, so a gap shows up as
    /// `wave.reply` in Discord rather than as an error.
    ///
    /// ```ignore
    /// ctx.reply(ctx.t("ping.pong")).await
    /// ```
    pub fn t(&self, key: &str) -> String {
        self.t_with(key, &[])
    }

    /// Like [`t`](Self::t), filling `{name}` placeholders.
    ///
    /// ```ignore
    /// ctx.reply(ctx.t_with("wave.reply", &[("name", &user.name)])).await
    /// ```
    pub fn t_with(&self, key: &str, replace: &[(&str, &str)]) -> String {
        let mut locales = vec![self.locale()];
        locales.extend(self.guild_locale());
        let text = self.0.bot.tempcord.translations.get(&locales, key).unwrap_or(key);

        replace.iter().fold(text.to_owned(), |text, (name, value)| {
            text.replace(&format!("{{{name}}}"), value)
        })
    }

    pub fn custom_id(&self) -> Option<&str> {
        match &self.0.interaction {
            Interaction::Component(i) => Some(&i.data.custom_id),
            Interaction::Modal(i) => Some(&i.data.custom_id),
            _ => None,
        }
    }

    /// A command option, by name.
    ///
    /// # Errors
    ///
    /// When a required option is missing or has the wrong type.
    pub fn option<T: FromOption>(&self, name: &str) -> crate::Result<T> {
        let found = self.command().and_then(|command| {
            leaf_options(command.data.options())
                .into_iter()
                .find(|option| option.name == name)
                .map(|option| T::from_value(&option.value))
        });

        match found {
            Some(Some(value)) => Ok(value),
            Some(None) => Err(crate::Error::msg(format!("The option `{name}` has the wrong type."))),
            None => T::missing()
                .ok_or_else(|| crate::Error::msg(format!("The option `{name}` is missing."))),
        }
    }

    /// What's been typed into the option being autocompleted.
    pub fn focused(&self) -> Option<(String, String)> {
        let command = self.command()?;

        leaf_options(command.data.options())
            .into_iter()
            .find_map(|option| match option.value {
                ResolvedValue::Autocomplete { value, .. } => {
                    Some((option.name.to_owned(), value.to_owned()))
                }
                _ => None,
            })
    }

    /// What a context menu was used on.
    pub fn target<T: FromTarget>(&self) -> crate::Result<T> {
        self.command()
            .and_then(|command| command.data.target())
            .and_then(|target| T::from_target(&target))
            .ok_or_else(|| crate::Error::msg("The context menu target is missing or of another kind."))
    }

    /// A `{placeholder}` from the custom ID.
    pub fn param<T: FromParam>(&self, name: &str) -> crate::Result<T> {
        T::from_param(self.0.params.get(name).map(String::as_str)).ok_or_else(|| {
            crate::Error::msg(format!("The custom ID part `{name}` is missing or invalid."))
        })
    }

    /// What was typed into a modal field, by the field's custom ID.
    pub fn field(&self, name: &str) -> Option<&str> {
        self.modal()?.data.components.iter().find_map(|row| {
            row.components.iter().find_map(|component| match component {
                ActionRowComponent::InputText(input) if input.custom_id == name => {
                    input.value.as_deref().filter(|value| !value.is_empty())
                }
                _ => None,
            })
        })
    }

    /// Everything picked in a select menu, as strings (IDs for user, role and channel menus).
    pub fn values(&self) -> Vec<String> {
        let Some(component) = self.component() else {
            return Vec::new();
        };

        match &component.data.kind {
            ComponentInteractionDataKind::StringSelect { values } => values.clone(),
            ComponentInteractionDataKind::UserSelect { values } => strings(values),
            ComponentInteractionDataKind::RoleSelect { values } => strings(values),
            ComponentInteractionDataKind::MentionableSelect { values } => strings(values),
            ComponentInteractionDataKind::ChannelSelect { values } => strings(values),
            _ => Vec::new(),
        }
    }

    /// Answer the interaction. After a `defer` this edits the deferred reply, and after an
    /// answer it sends a follow-up.
    pub async fn reply(&self, reply: impl Into<Reply>) -> crate::Result<()> {
        let reply = reply.into();
        let http = self.http();

        match self.0.state.swap(REPLIED, Ordering::SeqCst) {
            FRESH => {
                let response = CreateInteractionResponse::Message(reply.message());
                self.respond(response).await
            }
            DEFERRED => {
                self.edit(reply).await?;
                Ok(())
            }
            _ => {
                let followup = reply.followup();
                match &self.0.interaction {
                    Interaction::Command(i) => i.create_followup(http, followup).await?,
                    Interaction::Component(i) => i.create_followup(http, followup).await?,
                    Interaction::Modal(i) => i.create_followup(http, followup).await?,
                    _ => return Ok(()),
                };
                Ok(())
            }
        }
    }

    /// Answer only the person who used the interaction.
    pub async fn reply_ephemeral(&self, reply: impl Into<Reply>) -> crate::Result<()> {
        self.reply(reply.into().ephemeral()).await
    }

    /// Tell Discord the answer is coming, for work that takes longer than three seconds.
    pub async fn defer(&self, ephemeral: bool) -> crate::Result<()> {
        if self
            .0
            .state
            .compare_exchange(FRESH, DEFERRED, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Ok(());
        }

        let message = CreateInteractionResponseMessage::new().ephemeral(ephemeral);
        self.respond(CreateInteractionResponse::Defer(message)).await
    }

    /// Change the reply already sent.
    pub async fn edit(&self, reply: impl Into<Reply>) -> crate::Result<Message> {
        let edit = reply.into().edit();
        let http = self.http();

        Ok(match &self.0.interaction {
            Interaction::Command(i) => i.edit_response(http, edit).await?,
            Interaction::Component(i) => i.edit_response(http, edit).await?,
            Interaction::Modal(i) => i.edit_response(http, edit).await?,
            _ => return Err(crate::Error::msg("This interaction has no reply to edit.")),
        })
    }

    /// Replace the message a button or select menu belongs to.
    pub async fn update(&self, reply: impl Into<Reply>) -> crate::Result<()> {
        self.0.state.store(REPLIED, Ordering::SeqCst);
        let response = CreateInteractionResponse::UpdateMessage(reply.into().message());
        self.respond(response).await
    }

    /// Open the app's Activity in place. The response carries nothing: what opens is the
    /// Activity the application is configured with.
    pub async fn launch_activity(&self) -> crate::Result<()> {
        self.0.state.store(REPLIED, Ordering::SeqCst);
        self.respond(CreateInteractionResponse::LaunchActivity).await
    }

    /// Open a modal. Only a command or a component may answer with one.
    pub async fn show_modal(&self, modal: CreateModal) -> crate::Result<()> {
        self.0.state.store(REPLIED, Ordering::SeqCst);
        self.respond(CreateInteractionResponse::Modal(modal)).await
    }

    async fn respond(&self, response: CreateInteractionResponse) -> crate::Result<()> {
        let http = self.http();

        match &self.0.interaction {
            Interaction::Command(i) | Interaction::Autocomplete(i) => {
                i.create_response(http, response).await?;
            }
            Interaction::Component(i) => i.create_response(http, response).await?,
            Interaction::Modal(i) => i.create_response(http, response).await?,
            _ => {}
        }

        Ok(())
    }
}

fn strings<T: ToString>(values: &[T]) -> Vec<String> {
    values.iter().map(ToString::to_string).collect()
}

/// The options of the subcommand that ran, wherever it sits in the tree.
fn leaf_options(options: Vec<ResolvedOption<'_>>) -> Vec<ResolvedOption<'_>> {
    match options.first().map(|option| &option.value) {
        Some(ResolvedValue::SubCommand(_) | ResolvedValue::SubCommandGroup(_)) => {
            let Some(option) = options.into_iter().next() else {
                return Vec::new();
            };
            match option.value {
                ResolvedValue::SubCommand(inner) | ResolvedValue::SubCommandGroup(inner) => {
                    leaf_options(inner)
                }
                _ => Vec::new(),
            }
        }
        _ => options,
    }
}

/// What a context menu can be used on.
pub trait FromTarget: Sized {
    fn from_target(target: &ResolvedTarget<'_>) -> Option<Self>;
}

impl FromTarget for User {
    fn from_target(target: &ResolvedTarget<'_>) -> Option<Self> {
        match target {
            ResolvedTarget::User(user, _) => Some((*user).clone()),
            _ => None,
        }
    }
}

impl FromTarget for UserId {
    fn from_target(target: &ResolvedTarget<'_>) -> Option<Self> {
        User::from_target(target).map(|user| user.id)
    }
}

impl FromTarget for Message {
    fn from_target(target: &ResolvedTarget<'_>) -> Option<Self> {
        match target {
            ResolvedTarget::Message(message) => Some((*message).clone()),
            _ => None,
        }
    }
}

impl FromTarget for MessageId {
    fn from_target(target: &ResolvedTarget<'_>) -> Option<Self> {
        Message::from_target(target).map(|message| message.id)
    }
}

/// An answer to an interaction: text, embeds, components, and whether only the user sees it.
#[derive(Debug, Clone, Default)]
#[must_use]
pub struct Reply {
    content: Option<String>,
    embeds: Vec<CreateEmbed>,
    components: Vec<CreateActionRow>,
    ephemeral: bool,
}

impl Reply {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn content(mut self, content: impl Into<String>) -> Self {
        self.content = Some(content.into());
        self
    }

    pub fn embed(mut self, embed: CreateEmbed) -> Self {
        self.embeds.push(embed);
        self
    }

    pub fn components(mut self, rows: impl IntoIterator<Item = CreateActionRow>) -> Self {
        self.components.extend(rows);
        self
    }

    pub fn ephemeral(mut self) -> Self {
        self.ephemeral = true;
        self
    }

    fn message(self) -> CreateInteractionResponseMessage {
        let mut message = CreateInteractionResponseMessage::new()
            .ephemeral(self.ephemeral)
            .embeds(self.embeds)
            .components(self.components);
        if let Some(content) = self.content {
            message = message.content(content);
        }
        message
    }

    fn edit(self) -> EditInteractionResponse {
        let mut edit = EditInteractionResponse::new()
            .embeds(self.embeds)
            .components(self.components);
        if let Some(content) = self.content {
            edit = edit.content(content);
        }
        edit
    }

    fn followup(self) -> CreateInteractionResponseFollowup {
        let mut followup = CreateInteractionResponseFollowup::new()
            .ephemeral(self.ephemeral)
            .embeds(self.embeds)
            .components(self.components);
        if let Some(content) = self.content {
            followup = followup.content(content);
        }
        followup
    }
}

impl From<&str> for Reply {
    fn from(content: &str) -> Self {
        Self::new().content(content)
    }
}

impl From<String> for Reply {
    fn from(content: String) -> Self {
        Self::new().content(content)
    }
}

impl From<CreateEmbed> for Reply {
    fn from(embed: CreateEmbed) -> Self {
        Self::new().embed(embed)
    }
}
