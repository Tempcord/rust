use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use serenity::all::{
    CommandDataOption, CommandDataOptionValue, CommandInteraction, CommandOptionType, CommandType,
    CreateCommand, CreateCommandOption, GuildId,
};

use crate::custom_id::CustomId;
use crate::definition::{
    AutocompleteFn, CommandBody, CommandDef, ComponentDef, ComponentKind, HandlerDef, Item,
    ListenerDef, OptionDef, Registration,
};
use crate::translations::Translations;
use crate::services::Services;
use crate::{Middleware, Plugin};

/// Everything the bot answers: discovered commands, components and listeners, plus the
/// plugins, services and translations it was built with.
///
/// Build one with [`Tempcord::builder`].
#[derive(Default)]
pub struct Tempcord {
    commands: Vec<CommandDef>,
    components: Vec<(CustomId, usize)>,
    component_defs: Vec<ComponentDef>,
    listeners: Vec<ListenerDef>,
    pub(crate) plugins: Vec<Arc<dyn Plugin>>,
    pub(crate) services: Services,
    pub(crate) translations: Translations,
    pub(crate) config: crate::TempcordConfig,
    /// The Activity launcher command, which Discord answers itself.
    pub(crate) entry_point: Option<(String, String)>,
    pub(crate) consoles: Vec<crate::definition::ConsoleDef>,
}

/// Where a command interaction leads: the middleware around it, outermost first, and the
/// handler.
pub(crate) struct CommandRoute<'a> {
    pub chain: Vec<Arc<dyn Middleware>>,
    pub handler: &'a HandlerDef,
}

impl Tempcord {
    /// Collect every declaration linked into the binary — the bot's own and its plugin
    /// crates' — and check it the way Discord will.
    ///
    /// # Errors
    ///
    /// Every problem found, so one start-up shows them all.
    pub(crate) fn discover() -> Result<Self, Vec<String>> {
        let mut registry = Self::default();

        for registration in inventory::iter::<Registration> {
            match (registration.item)() {
                Item::Command(command) => registry.commands.push(command),
                Item::Component(component) => registry.component_defs.push(component),
                Item::Listener(listener) => registry.listeners.push(listener),
                Item::Plugin(plugin) => registry.plugins.push(plugin),
            }
        }

        registry.commands.sort_by(|a, b| a.name.cmp(&b.name).then(a.source.cmp(b.source)));
        registry.listeners.sort_by_key(|listener| listener.source);
        registry.component_defs.sort_by_key(|component| component.source);

        let mut errors = Vec::new();
        registry.commands = fold(std::mem::take(&mut registry.commands), &mut errors);
        registry.check_commands(&mut errors);
        registry.compile_components(&mut errors);

        if errors.is_empty() { Ok(registry) } else { Err(errors) }
    }

    pub fn commands(&self) -> &[CommandDef] {
        &self.commands
    }

    pub fn components(&self) -> &[ComponentDef] {
        &self.component_defs
    }

    pub fn listeners(&self) -> &[ListenerDef] {
        &self.listeners
    }

    pub fn translations(&self) -> &Translations {
        &self.translations
    }

    /// A service given to [`TempcordBuilder::service`](crate::TempcordBuilder::service).
    pub fn service<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.services.get::<T>()
    }

    pub fn plugins(&self) -> &[Arc<dyn Plugin>] {
        &self.plugins
    }

    fn check_commands(&self, errors: &mut Vec<String>) {
        let mut seen = HashMap::new();

        for command in &self.commands {
            let at = command.source;
            let key = (command.name.clone(), command.guild, kind_code(command.kind));
            if let Some(previous) = seen.insert(key, at) {
                errors.push(format!(
                    "`{}` is declared by both `{previous}` and `{at}`",
                    command.name
                ));
            }

            if command.kind == CommandType::ChatInput {
                check_name(&command.name, at, errors);
                check_description(&command.description, at, errors);
            } else {
                if command.name.is_empty() || command.name.chars().count() > 32 {
                    errors.push(format!("`{at}`: a context menu's name has 1 to 32 characters"));
                }
                if !command.description.is_empty() {
                    errors.push(format!("`{at}`: a context menu has no description; Discord has nowhere to show it"));
                }
            }

            match &command.body {
                CommandBody::Handler(handler) => check_options(&handler.options, at, errors),
                CommandBody::Subcommands(subcommands) => {
                    let mut names = BTreeSet::new();
                    for subcommand in subcommands {
                        check_name(&subcommand.name, at, errors);
                        check_description(&subcommand.description, at, errors);
                        check_options(&subcommand.handler.options, at, errors);
                        if !names.insert((subcommand.group.clone(), subcommand.name.clone())) {
                            errors.push(format!("`{at}`: subcommand `{}` is declared twice", subcommand.name));
                        }
                        if let Some(group) = &subcommand.group
                            && !command.groups.iter().any(|g| &g.name == group)
                        {
                            errors.push(format!("`{at}`: subcommand `{}` names group `{group}`, which isn't declared", subcommand.name));
                        }
                    }
                    if subcommands.len() > 25 {
                        errors.push(format!("`{at}`: Discord allows at most 25 subcommands"));
                    }
                }
            }
        }
    }

    fn compile_components(&mut self, errors: &mut Vec<String>) {
        let mut seen: HashMap<(ComponentKind, String), &'static str> = HashMap::new();

        for (index, component) in self.component_defs.iter().enumerate() {
            for pattern in &component.ids {
                match CustomId::compile(pattern) {
                    Ok(id) => {
                        if let Some(previous) =
                            seen.insert((component.kind, pattern.clone()), component.source)
                        {
                            errors.push(format!(
                                "custom ID `{pattern}` is answered by both `{previous}` and `{}`",
                                component.source
                            ));
                        }
                        if pattern.len() > 100 {
                            errors.push(format!("`{}`: custom IDs have at most 100 characters", component.source));
                        }
                        self.components.push((id, index));
                    }
                    Err(error) => errors.push(format!("`{}`: {error}", component.source)),
                }
            }
        }

        // A literal ID always wins over a pattern that would also match it.
        self.components.sort_by_key(|(id, _)| !id.is_literal());
    }

    pub(crate) fn route_command<'a>(
        &'a self,
        interaction: &CommandInteraction,
    ) -> Option<CommandRoute<'a>> {
        let data = &interaction.data;
        let command = self
            .commands
            .iter()
            .filter(|c| c.name == data.name && kind_code(c.kind) == kind_code(data.kind))
            .max_by_key(|c| c.guild.is_some() && c.guild.map(GuildId::new) == data.guild_id)?;

        let mut chain = command.middleware.clone();

        let handler = match &command.body {
            CommandBody::Handler(handler) => handler,
            CommandBody::Subcommands(subcommands) => {
                let (group, name) = invoked_subcommand(&data.options)?;
                if let Some(group) = &group
                    && let Some(declared) = command.groups.iter().find(|g| &g.name == group)
                {
                    chain.extend(declared.middleware.iter().cloned());
                }
                let subcommand = subcommands
                    .iter()
                    .find(|s| s.name == name && s.group == group)?;
                chain.extend(subcommand.middleware.iter().cloned());
                &subcommand.handler
            }
        };

        Some(CommandRoute { chain, handler })
    }

    pub(crate) fn autocomplete_for(
        &self,
        interaction: &CommandInteraction,
        option: &str,
    ) -> Option<AutocompleteFn> {
        self.route_command(interaction)?
            .handler
            .options
            .iter()
            .find(|o| o.name == option)?
            .autocomplete
    }

    pub(crate) fn route_component(
        &self,
        kind: ComponentKind,
        custom_id: &str,
    ) -> Option<(&ComponentDef, HashMap<String, String>)> {
        self.components.iter().find_map(|(id, index)| {
            let component = &self.component_defs[*index];
            if component.kind != kind {
                return None;
            }
            id.matches(custom_id).map(|params| (component, params))
        })
    }

    /// The application commands to send Discord: global ones, then each guild's.
    pub fn application_commands(&self) -> (Vec<CreateCommand>, HashMap<GuildId, Vec<CreateCommand>>) {
        let mut global = Vec::new();
        let mut guilds: HashMap<GuildId, Vec<CreateCommand>> = HashMap::new();

        for command in &self.commands {
            let create = build_command(command, &self.translations);
            match command.guild {
                Some(guild) => guilds.entry(GuildId::new(guild)).or_default().push(create),
                None => global.push(create),
            }
        }

        // Kept in the overwrite: a command left out of it is deleted, including the one Discord
        // made when Activities were turned on.
        if let Some((name, description)) = &self.entry_point {
            global.push(
                CreateCommand::new(name)
                    .kind(CommandType::PrimaryEntryPoint)
                    .description(description)
                    .handler(serenity::all::EntryPointHandlerType::DiscordLaunchActivity),
            );
        }

        (global, guilds)
    }
}

/// Folds declarations of one command into one, so its subcommands can live next to the code
/// they belong to: `/user` can hold an account half and a records half, each in its module.
///
/// Only commands made of subcommands fold, and only when they agree on what Discord is told
/// about the command as a whole. Each half keeps its own middleware: it moves onto that half's
/// groups and subcommands, in the order it would have run.
fn fold(commands: Vec<CommandDef>, errors: &mut Vec<String>) -> Vec<CommandDef> {
    let mut folded: Vec<CommandDef> = Vec::with_capacity(commands.len());

    for command in commands {
        let same = folded.iter_mut().find(|c| {
            c.name == command.name && c.guild == command.guild && kind_code(c.kind) == kind_code(command.kind)
        });
        let Some(first) = same else {
            folded.push(command);
            continue;
        };

        let (CommandBody::Subcommands(_), CommandBody::Subcommands(_)) = (&first.body, &command.body) else {
            // Reported as declared twice by the check that follows.
            folded.push(command);
            continue;
        };

        if first.permissions != command.permissions
            || first.direct_message != command.direct_message
            || first.nsfw != command.nsfw
        {
            errors.push(format!(
                "`{}` is declared by both `{}` and `{}` with different permissions, direct-message or NSFW settings",
                command.name, first.source, command.source
            ));
            continue;
        }

        if first.description.is_empty() {
            first.description = command.description.clone();
        }
        if first.translation_key.is_none() {
            first.translation_key = command.translation_key.clone();
        }

        let first_middleware = std::mem::take(&mut first.middleware);
        push_down(first, &first_middleware);
        let mut second = command;
        let second_middleware = std::mem::take(&mut second.middleware);
        push_down(&mut second, &second_middleware);

        for group in second.groups {
            if first.groups.iter().any(|g| g.name == group.name) {
                errors.push(format!(
                    "`{}`: group `{}` is declared by both `{}` and `{}`",
                    first.name, group.name, first.source, second.source
                ));
            }
            first.groups.push(group);
        }
        if let (CommandBody::Subcommands(into), CommandBody::Subcommands(from)) = (&mut first.body, second.body) {
            into.extend(from);
        }
    }

    folded
}

/// Moves a command's own middleware onto its groups and its subcommands outside groups.
fn push_down(command: &mut CommandDef, middleware: &[Arc<dyn Middleware>]) {
    if middleware.is_empty() {
        return;
    }
    for group in &mut command.groups {
        group.middleware.splice(0..0, middleware.iter().cloned());
    }
    if let CommandBody::Subcommands(subcommands) = &mut command.body {
        for subcommand in subcommands.iter_mut().filter(|s| s.group.is_none()) {
            subcommand.middleware.splice(0..0, middleware.iter().cloned());
        }
    }
}

fn kind_code(kind: CommandType) -> u8 {
    u8::from(kind)
}

/// The subcommand that ran, and its group.
fn invoked_subcommand(options: &[CommandDataOption]) -> Option<(Option<String>, String)> {
    let first = options.first()?;
    match &first.value {
        CommandDataOptionValue::SubCommand(_) => Some((None, first.name.clone())),
        CommandDataOptionValue::SubCommandGroup(inner) => {
            let sub = inner.first()?;
            Some((Some(first.name.clone()), sub.name.clone()))
        }
        _ => None,
    }
}

fn check_name(name: &str, at: &str, errors: &mut Vec<String>) {
    let valid = (1..=32).contains(&name.chars().count())
        && name.chars().all(|c| c == '-' || c == '_' || c.is_alphanumeric())
        && name.to_lowercase() == name;

    if !valid {
        errors.push(format!(
            "`{at}`: `{name}` isn't a valid name; Discord wants 1 to 32 lowercase letters, digits, `-` or `_`"
        ));
    }
}

fn check_description(description: &str, at: &str, errors: &mut Vec<String>) {
    if !(1..=100).contains(&description.chars().count()) {
        errors.push(format!("`{at}`: descriptions have 1 to 100 characters, write one in a doc comment or `description = \"…\"`"));
    }
}

fn check_options(options: &[OptionDef], at: &str, errors: &mut Vec<String>) {
    if options.len() > 25 {
        errors.push(format!("`{at}`: Discord allows at most 25 options"));
    }

    let mut optional_seen = false;
    for option in options {
        check_name(&option.name, at, errors);
        check_description(&option.description, at, errors);

        if option.required && optional_seen {
            errors.push(format!(
                "`{at}`: required option `{}` comes after an optional one, and Discord wants required options first",
                option.name
            ));
        }
        optional_seen |= !option.required;

        if option.choices.len() > 25 {
            errors.push(format!("`{at}`: option `{}` has more than 25 choices", option.name));
        }
        if option.autocomplete.is_some() && !option.choices.is_empty() {
            errors.push(format!("`{at}`: option `{}` has both choices and autocomplete", option.name));
        }
    }
}

fn build_command(command: &CommandDef, translations: &Translations) -> CreateCommand {
    let mut create = CreateCommand::new(&command.name)
        .kind(command.kind)
        .dm_permission(command.direct_message)
        .nsfw(command.nsfw);

    if command.kind == CommandType::ChatInput {
        create = create.description(&command.description);
    }
    if let Some(permissions) = command.permissions {
        create = create.default_member_permissions(permissions);
    }

    let key = command.translation_key.as_deref();
    if let Some(key) = key {
        for (locale, name) in translations.of(&format!("{key}.name")) {
            create = create.name_localized(locale, name);
        }
        for (locale, text) in translations.of(&format!("{key}.description")) {
            create = create.description_localized(locale, text);
        }
    }

    let options = match &command.body {
        CommandBody::Handler(handler) => build_options(&handler.options, key, translations),
        CommandBody::Subcommands(subcommands) => {
            let mut top: Vec<CreateCommandOption> = Vec::new();

            for group in &command.groups {
                let group_key = key.map(|key| format!("{key}.{}", group.name));
                let mut option = localize(
                    CreateCommandOption::new(
                        CommandOptionType::SubCommandGroup,
                        &group.name,
                        &group.description,
                    ),
                    group_key.as_deref(),
                    translations,
                );
                for subcommand in subcommands.iter().filter(|s| s.group.as_ref() == Some(&group.name)) {
                    let sub_key = group_key.as_ref().map(|key| format!("{key}.{}", subcommand.name));
                    option = option.add_sub_option(build_subcommand(subcommand, sub_key.as_deref(), translations));
                }
                top.push(option);
            }

            for subcommand in subcommands.iter().filter(|s| s.group.is_none()) {
                let sub_key = key.map(|key| format!("{key}.{}", subcommand.name));
                top.push(build_subcommand(subcommand, sub_key.as_deref(), translations));
            }

            top
        }
    };

    create.set_options(options)
}

fn build_subcommand(
    subcommand: &crate::definition::SubcommandDef,
    key: Option<&str>,
    translations: &Translations,
) -> CreateCommandOption {
    let mut option = localize(
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            &subcommand.name,
            &subcommand.description,
        ),
        key,
        translations,
    );
    for sub_option in build_options(&subcommand.handler.options, key, translations) {
        option = option.add_sub_option(sub_option);
    }
    option
}

fn localize(
    mut option: CreateCommandOption,
    key: Option<&str>,
    translations: &Translations,
) -> CreateCommandOption {
    if let Some(key) = key {
        for (locale, name) in translations.of(&format!("{key}.name")) {
            option = option.name_localized(locale, name);
        }
        for (locale, text) in translations.of(&format!("{key}.description")) {
            option = option.description_localized(locale, text);
        }
    }
    option
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn build_options(
    options: &[OptionDef],
    key: Option<&str>,
    translations: &Translations,
) -> Vec<CreateCommandOption> {
    options
        .iter()
        .map(|def| {
            let option_key = key.map(|key| format!("{key}.{}", def.name));
            let mut option = localize(
                CreateCommandOption::new(def.kind, &def.name, &def.description)
                    .required(def.required)
                    .set_autocomplete(def.autocomplete.is_some()),
                option_key.as_deref(),
                translations,
            );

            for (name, value) in &def.choices {
                option = match def.kind {
                    CommandOptionType::Integer => {
                        option.add_int_choice(name, value.as_i64().unwrap_or_default() as i32)
                    }
                    CommandOptionType::Number => {
                        option.add_number_choice(name, value.as_f64().unwrap_or_default())
                    }
                    _ => option.add_string_choice(name, value.as_str().unwrap_or_default()),
                };
            }

            if def.kind == CommandOptionType::Integer {
                if let Some(min) = def.min_value {
                    option = option.min_int_value(min.max(0.0) as u64);
                }
                if let Some(max) = def.max_value {
                    option = option.max_int_value(max.max(0.0) as u64);
                }
            } else {
                if let Some(min) = def.min_value {
                    option = option.min_number_value(min);
                }
                if let Some(max) = def.max_value {
                    option = option.max_number_value(max);
                }
            }
            if let Some(min) = def.min_length {
                option = option.min_length(min);
            }
            if let Some(max) = def.max_length {
                option = option.max_length(max);
            }
            if !def.channel_types.is_empty() {
                option = option.channel_types(def.channel_types.clone());
            }

            option
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::definition::{GroupDef, SubcommandDef};
    use crate::{Context, Next};
    use async_trait::async_trait;
    use serenity::all::Permissions;

    struct Mark;

    #[async_trait]
    impl Middleware for Mark {
        async fn handle(&self, ctx: &Context, next: Next<'_>) -> crate::Result<()> {
            next.run(ctx).await
        }
    }

    fn run(_: Context) -> crate::definition::BoxFuture<crate::Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn subcommand(name: &str, group: Option<&str>) -> SubcommandDef {
        SubcommandDef {
            name: name.to_owned(),
            description: name.to_owned(),
            group: group.map(str::to_owned),
            middleware: Vec::new(),
            handler: HandlerDef { options: Vec::new(), run },
        }
    }

    fn half(source: &'static str, subcommands: Vec<SubcommandDef>, middleware: bool) -> CommandDef {
        CommandDef {
            name: "user".to_owned(),
            description: String::new(),
            kind: CommandType::ChatInput,
            guild: None,
            permissions: Some(Permissions::ADMINISTRATOR),
            direct_message: false,
            nsfw: false,
            translation_key: None,
            middleware: if middleware { vec![Arc::new(Mark)] } else { Vec::new() },
            groups: Vec::new(),
            body: CommandBody::Subcommands(subcommands),
            source,
        }
    }

    #[test]
    fn halves_of_one_command_fold_together() {
        let mut accounts = half("apex", vec![subcommand("link", None)], false);
        accounts.description = "Accounts and records".to_owned();
        let mut records = half("records", vec![subcommand("profile", None), subcommand("all", Some("bans"))], true);
        records.groups.push(GroupDef { name: "bans".to_owned(), description: "Bans".to_owned(), middleware: Vec::new() });

        let mut errors = Vec::new();
        let folded = fold(vec![accounts, records], &mut errors);

        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(folded.len(), 1);
        let user = &folded[0];
        assert_eq!(user.description, "Accounts and records");
        assert!(user.middleware.is_empty());
        let CommandBody::Subcommands(subcommands) = &user.body else { panic!() };
        let names: Vec<_> = subcommands.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["link", "profile", "all"]);
        // The records half's middleware stays on the records half.
        assert_eq!(subcommands[0].middleware.len(), 0);
        assert_eq!(subcommands[1].middleware.len(), 1);
        assert_eq!(user.groups[0].middleware.len(), 1);
        assert_eq!(subcommands[2].middleware.len(), 0, "a grouped subcommand gets it from its group");
    }

    #[test]
    fn halves_that_disagree_are_refused() {
        let accounts = half("apex", vec![subcommand("link", None)], false);
        let mut records = half("records", vec![subcommand("profile", None)], false);
        records.permissions = None;

        let mut errors = Vec::new();
        fold(vec![accounts, records], &mut errors);

        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("different permissions"));
    }
}
