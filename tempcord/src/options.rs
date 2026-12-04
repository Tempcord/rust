use std::str::FromStr;

use serde_json::Value;
use serenity::all::{
    Attachment, AutocompleteChoice, ChannelId, CommandOptionType, PartialChannel, ResolvedValue,
    Role, RoleId, User, UserId,
};

/// A type a command option can be. The Discord option type comes from the Rust type.
///
/// | Rust type | Discord option |
/// | --- | --- |
/// | `String` | STRING |
/// | `i64`, `i32`, `u64`, `u32`, … | INTEGER |
/// | `f64`, `f32` | NUMBER |
/// | `bool` | BOOLEAN |
/// | `User`, `UserId` | USER |
/// | `PartialChannel`, `ChannelId` | CHANNEL |
/// | `Role`, `RoleId` | ROLE |
/// | `Attachment` | ATTACHMENT |
/// | an enum deriving [`Choice`](crate::Choice) | STRING with fixed choices |
/// | `Option<T>` | `T`, not required |
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't be a command option",
    note = "options are `String`, integers, floats, `bool`, `User`, `Role`, `PartialChannel`, `Attachment`, their ids, a `#[derive(Choice)]` enum, or `Option` of one"
)]
pub trait FromOption: Sized + Send + 'static {
    const KIND: CommandOptionType;
    const REQUIRED: bool = true;

    /// Fixed choices Discord offers for this type.
    fn choices() -> Vec<(String, Value)> {
        Vec::new()
    }

    fn from_value(value: &ResolvedValue<'_>) -> Option<Self>;

    /// The value when the option wasn't sent.
    fn missing() -> Option<Self> {
        None
    }
}

impl<T: FromOption> FromOption for Option<T> {
    const KIND: CommandOptionType = T::KIND;
    const REQUIRED: bool = false;

    fn choices() -> Vec<(String, Value)> {
        T::choices()
    }

    fn from_value(value: &ResolvedValue<'_>) -> Option<Self> {
        T::from_value(value).map(Some)
    }

    fn missing() -> Option<Self> {
        Some(None)
    }
}

impl FromOption for String {
    const KIND: CommandOptionType = CommandOptionType::String;

    fn from_value(value: &ResolvedValue<'_>) -> Option<Self> {
        match value {
            ResolvedValue::String(value) => Some((*value).to_owned()),
            ResolvedValue::Autocomplete { value, .. } => Some((*value).to_owned()),
            _ => None,
        }
    }
}

macro_rules! integers {
    ($($ty:ty),*) => {$(
        impl FromOption for $ty {
            const KIND: CommandOptionType = CommandOptionType::Integer;

            fn from_value(value: &ResolvedValue<'_>) -> Option<Self> {
                match value {
                    ResolvedValue::Integer(value) => (*value).try_into().ok(),
                    ResolvedValue::Autocomplete { value, .. } => value.parse().ok(),
                    _ => None,
                }
            }
        }
    )*};
}

integers!(i64, i32, i16, i8, u64, u32, u16, u8);

macro_rules! numbers {
    ($($ty:ty),*) => {$(
        impl FromOption for $ty {
            const KIND: CommandOptionType = CommandOptionType::Number;

            #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
            fn from_value(value: &ResolvedValue<'_>) -> Option<Self> {
                match value {
                    ResolvedValue::Number(value) => Some(*value as $ty),
                    ResolvedValue::Integer(value) => Some(*value as $ty),
                    ResolvedValue::Autocomplete { value, .. } => value.parse().ok(),
                    _ => None,
                }
            }
        }
    )*};
}

numbers!(f64, f32);

impl FromOption for bool {
    const KIND: CommandOptionType = CommandOptionType::Boolean;

    fn from_value(value: &ResolvedValue<'_>) -> Option<Self> {
        match value {
            ResolvedValue::Boolean(value) => Some(*value),
            _ => None,
        }
    }
}

impl FromOption for User {
    const KIND: CommandOptionType = CommandOptionType::User;

    fn from_value(value: &ResolvedValue<'_>) -> Option<Self> {
        match value {
            ResolvedValue::User(user, _) => Some((*user).clone()),
            _ => None,
        }
    }
}

impl FromOption for UserId {
    const KIND: CommandOptionType = CommandOptionType::User;

    /// Also an ID Discord sent without the user, as it does for the other options of an
    /// autocomplete request.
    fn from_value(value: &ResolvedValue<'_>) -> Option<Self> {
        match value {
            ResolvedValue::Unresolved(serenity::all::Unresolved::User(id)) => Some(*id),
            _ => User::from_value(value).map(|user| user.id),
        }
    }
}

impl FromOption for Role {
    const KIND: CommandOptionType = CommandOptionType::Role;

    fn from_value(value: &ResolvedValue<'_>) -> Option<Self> {
        match value {
            ResolvedValue::Role(role) => Some((*role).clone()),
            _ => None,
        }
    }
}

impl FromOption for RoleId {
    const KIND: CommandOptionType = CommandOptionType::Role;

    fn from_value(value: &ResolvedValue<'_>) -> Option<Self> {
        Role::from_value(value).map(|role| role.id)
    }
}

impl FromOption for PartialChannel {
    const KIND: CommandOptionType = CommandOptionType::Channel;

    fn from_value(value: &ResolvedValue<'_>) -> Option<Self> {
        match value {
            ResolvedValue::Channel(channel) => Some((*channel).clone()),
            _ => None,
        }
    }
}

impl FromOption for ChannelId {
    const KIND: CommandOptionType = CommandOptionType::Channel;

    fn from_value(value: &ResolvedValue<'_>) -> Option<Self> {
        PartialChannel::from_value(value).map(|channel| channel.id)
    }
}

impl FromOption for Attachment {
    const KIND: CommandOptionType = CommandOptionType::Attachment;

    fn from_value(value: &ResolvedValue<'_>) -> Option<Self> {
        match value {
            ResolvedValue::Attachment(attachment) => Some((*attachment).clone()),
            _ => None,
        }
    }
}

/// Read a `{placeholder}` from a custom ID, or a modal field, as a typed value.
pub trait FromParam: Sized {
    fn from_param(value: Option<&str>) -> Option<Self>;
}

impl<T: FromStr> FromParam for T {
    fn from_param(value: Option<&str>) -> Option<Self> {
        value?.parse().ok()
    }
}

/// What an autocomplete function may return.
pub trait IntoChoices {
    fn into_choices(self) -> crate::Result<Vec<AutocompleteChoice>>;
}

impl IntoChoices for Vec<AutocompleteChoice> {
    fn into_choices(self) -> crate::Result<Vec<AutocompleteChoice>> {
        Ok(self)
    }
}

impl IntoChoices for Vec<String> {
    fn into_choices(self) -> crate::Result<Vec<AutocompleteChoice>> {
        Ok(self
            .into_iter()
            .map(|value| AutocompleteChoice::new(value.clone(), value))
            .collect())
    }
}

impl IntoChoices for Vec<&str> {
    fn into_choices(self) -> crate::Result<Vec<AutocompleteChoice>> {
        self.into_iter().map(str::to_owned).collect::<Vec<_>>().into_choices()
    }
}

/// `(label, value)` pairs: people see the label, the handler gets the value.
impl<L: Into<String>, V: Into<Value>> IntoChoices for Vec<(L, V)> {
    fn into_choices(self) -> crate::Result<Vec<AutocompleteChoice>> {
        Ok(self
            .into_iter()
            .map(|(label, value)| AutocompleteChoice::new(label, value))
            .collect())
    }
}

impl<T: IntoChoices> IntoChoices for crate::Result<T> {
    fn into_choices(self) -> crate::Result<Vec<AutocompleteChoice>> {
        self?.into_choices()
    }
}

/// Suggest the entries of a fixed list that contain what's been typed.
pub fn filter_list(list: &[&str], typed: &str) -> Vec<AutocompleteChoice> {
    let typed = typed.to_lowercase();

    list.iter()
        .filter(|item| item.to_lowercase().contains(&typed))
        .map(|item| AutocompleteChoice::new(*item, *item))
        .collect()
}
