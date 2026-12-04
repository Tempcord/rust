//! Attribute macros for Tempcord. See the `tempcord` crate for how to use them.

mod args;
mod choice;
mod command;
mod component;
mod event;
mod params;

use proc_macro::TokenStream;

/// Declare a slash command or a context menu.
///
/// On an `async fn`, the function is the handler. On an `impl` block, each `#[subcommand]`
/// function is one subcommand.
#[proc_macro_attribute]
pub fn command(args: TokenStream, item: TokenStream) -> TokenStream {
    command::expand(args.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Answer a button by custom ID. `{placeholders}` in the ID arrive as parameters.
#[proc_macro_attribute]
pub fn button(args: TokenStream, item: TokenStream) -> TokenStream {
    component::expand(component::Kind::Button, args.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Answer a select menu by custom ID. `values` receives every pick, `value` the first.
#[proc_macro_attribute]
pub fn select_menu(args: TokenStream, item: TokenStream) -> TokenStream {
    component::expand(component::Kind::SelectMenu, args.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Answer a submitted modal by custom ID. Parameters named after fields receive their text.
#[proc_macro_attribute]
pub fn modal(args: TokenStream, item: TokenStream) -> TokenStream {
    component::expand(component::Kind::Modal, args.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Listen to a gateway event, named by its `FullEvent` variant. Parameters named after the
/// variant's fields receive them.
#[proc_macro_attribute]
pub fn event(args: TokenStream, item: TokenStream) -> TokenStream {
    event::expand(args.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// An enum whose variants are a command option's fixed choices.
#[proc_macro_derive(Choice, attributes(choice))]
pub fn choice(item: TokenStream) -> TokenStream {
    choice::expand(item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
