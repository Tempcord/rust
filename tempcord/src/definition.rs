//! What the attribute macros compile declarations into.
//!
//! These are the "compiled" layer of Tempcord: plain data describing each command, component
//! and listener, plus the function that runs it. Bot authors don't build them by hand.

use std::pin::Pin;
use std::sync::Arc;

use serenity::all::{
    AutocompleteChoice, ChannelType, CommandOptionType, CommandType, FullEvent, Permissions,
};

use crate::{Bot, Context, Middleware};

pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// Runs a command, subcommand or component handler.
pub type HandlerFn = fn(Context) -> BoxFuture<crate::Result<()>>;

/// Suggests values for an option while someone types.
pub type AutocompleteFn = fn(Context, String) -> BoxFuture<crate::Result<Vec<AutocompleteChoice>>>;

/// Runs a gateway event listener. It returns without doing anything for other events.
pub type ListenerFn = fn(Bot, Arc<FullEvent>) -> BoxFuture<crate::Result<()>>;

/// Runs a console command with the arguments after its name.
pub type ConsoleFn = fn(Bot, Vec<String>) -> BoxFuture<crate::Result<()>>;

/// A maintenance command run from the terminal, `cargo run -- name args…`: the bot's services
/// and Discord's REST API, without the gateway.
pub struct ConsoleDef {
    pub name: String,
    pub description: String,
    pub run: ConsoleFn,
}

/// An application command: a slash command or a context menu.
pub struct CommandDef {
    pub name: String,
    pub description: String,
    pub kind: CommandType,
    pub guild: Option<u64>,
    pub permissions: Option<Permissions>,
    pub direct_message: bool,
    pub nsfw: bool,
    pub translation_key: Option<String>,
    pub middleware: Vec<Arc<dyn Middleware>>,
    pub groups: Vec<GroupDef>,
    pub body: CommandBody,
    /// Where it was declared, for error messages.
    pub source: &'static str,
}

pub enum CommandBody {
    /// The command runs a handler itself.
    Handler(HandlerDef),
    /// The command only holds subcommands, possibly in groups.
    Subcommands(Vec<SubcommandDef>),
}

pub struct GroupDef {
    pub name: String,
    pub description: String,
    pub middleware: Vec<Arc<dyn Middleware>>,
}

pub struct SubcommandDef {
    pub name: String,
    pub description: String,
    pub group: Option<String>,
    pub middleware: Vec<Arc<dyn Middleware>>,
    pub handler: HandlerDef,
}

pub struct HandlerDef {
    pub options: Vec<OptionDef>,
    pub run: HandlerFn,
}

pub struct OptionDef {
    pub name: String,
    pub description: String,
    pub kind: CommandOptionType,
    pub required: bool,
    pub choices: Vec<(String, serde_json::Value)>,
    pub min_value: Option<f64>,
    pub max_value: Option<f64>,
    pub min_length: Option<u16>,
    pub max_length: Option<u16>,
    pub channel_types: Vec<ChannelType>,
    pub autocomplete: Option<AutocompleteFn>,
}

impl OptionDef {
    pub fn new(name: &str, description: &str, kind: CommandOptionType, required: bool) -> Self {
        Self {
            name: name.to_owned(),
            description: description.to_owned(),
            kind,
            required,
            choices: Vec::new(),
            min_value: None,
            max_value: None,
            min_length: None,
            max_length: None,
            channel_types: Vec::new(),
            autocomplete: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ComponentKind {
    Button,
    SelectMenu,
    Modal,
}

/// A button, select menu or modal handler, matched by custom ID.
pub struct ComponentDef {
    pub kind: ComponentKind,
    pub ids: Vec<String>,
    pub middleware: Vec<Arc<dyn Middleware>>,
    pub run: HandlerFn,
    pub source: &'static str,
}

pub struct ListenerDef {
    pub event: &'static str,
    pub run: ListenerFn,
    pub source: &'static str,
}

pub enum Item {
    Command(CommandDef),
    Component(ComponentDef),
    Listener(ListenerDef),
    /// A plugin that takes part just by being linked; see [`plugin!`](crate::plugin).
    Plugin(Arc<dyn crate::Plugin>),
}

/// One declaration, collected at link time so discovery needs no registration step.
pub struct Registration {
    pub crate_name: &'static str,
    pub item: fn() -> Item,
}

inventory::collect!(Registration);
