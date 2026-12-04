use std::collections::HashMap;

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Expr, Ident, ImplItem, Item, ItemFn, ItemImpl, LitStr, Path, Type};

use crate::args::{check_description, check_name, command_name, docs, lit, middleware, parse_list};
use crate::params::{HandlerInput, command_handler, replace_self};

#[derive(Default)]
struct CommandArgs {
    name: Option<LitStr>,
    description: Option<LitStr>,
    guild: Option<Expr>,
    permissions: Option<Expr>,
    direct_message: Option<Expr>,
    nsfw: Option<Expr>,
    translation_key: Option<LitStr>,
    middleware: Vec<Expr>,
    kind: Option<Ident>,
    groups: Vec<GroupArgs>,
}

#[derive(Default)]
struct GroupArgs {
    name: Option<LitStr>,
    description: Option<LitStr>,
    middleware: Vec<Expr>,
}

fn parse_args(args: TokenStream) -> syn::Result<CommandArgs> {
    let mut parsed = CommandArgs::default();
    let parser = syn::meta::parser(|meta| {
        let key = meta.path.get_ident().map(ToString::to_string).unwrap_or_default();
        match key.as_str() {
            "name" => parsed.name = Some(meta.value()?.parse()?),
            "description" => parsed.description = Some(meta.value()?.parse()?),
            "guild" => parsed.guild = Some(meta.value()?.parse()?),
            "permissions" => parsed.permissions = Some(meta.value()?.parse()?),
            "direct_message" => parsed.direct_message = Some(meta.value()?.parse()?),
            "nsfw" => parsed.nsfw = Some(meta.value()?.parse()?),
            "translation_key" => parsed.translation_key = Some(meta.value()?.parse()?),
            "middleware" => parsed.middleware = parse_list(&meta)?,
            "kind" => parsed.kind = Some(meta.value()?.parse()?),
            "group" => {
                let mut group = GroupArgs::default();
                meta.parse_nested_meta(|inner| {
                    let key = inner.path.get_ident().map(ToString::to_string).unwrap_or_default();
                    match key.as_str() {
                        "name" => group.name = Some(inner.value()?.parse()?),
                        "description" => group.description = Some(inner.value()?.parse()?),
                        "middleware" => group.middleware = parse_list(&inner)?,
                        _ => return Err(inner.error("expected name, description or middleware")),
                    }
                    Ok(())
                })?;
                parsed.groups.push(group);
            }
            _ => {
                return Err(meta.error(
                    "unknown command setting; expected name, description, guild, permissions, direct_message, nsfw, translation_key, middleware, kind or group",
                ));
            }
        }
        Ok(())
    });
    syn::parse::Parser::parse2(parser, args)?;
    Ok(parsed)
}

pub fn expand(args: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let args = parse_args(args)?;

    match syn::parse2::<Item>(item)? {
        Item::Fn(function) => expand_fn(args, function),
        Item::Impl(block) => expand_impl(args, block),
        other => Err(syn::Error::new(
            other.span(),
            "`#[command]` goes on an `async fn`, or on an `impl` block of `#[subcommand]` functions",
        )),
    }
}

/// `CommandType` for `kind = user` or `kind = message`.
fn kind(args: &CommandArgs) -> syn::Result<(TokenStream, bool)> {
    match args.kind.as_ref().map(ToString::to_string).as_deref() {
        None | Some("slash") => Ok((quote!(::tempcord::__private::serenity::all::CommandType::ChatInput), false)),
        Some("user") => Ok((quote!(::tempcord::__private::serenity::all::CommandType::User), true)),
        Some("message") => Ok((quote!(::tempcord::__private::serenity::all::CommandType::Message), true)),
        Some(_) => Err(syn::Error::new(args.kind.span(), "`kind` is `slash`, `user` or `message`")),
    }
}

struct Common {
    name: String,
    description: String,
    kind: TokenStream,
}

fn common(args: &CommandArgs, attrs: &[syn::Attribute], default_name: String, span: Span) -> syn::Result<Common> {
    let (kind, menu) = kind(args)?;

    if menu {
        let Some(name) = &args.name else {
            return Err(syn::Error::new(
                span,
                "a context menu needs `name = \"…\"`: Discord shows it verbatim, so it isn't derived from code",
            ));
        };
        if args.description.is_some() {
            return Err(syn::Error::new(args.description.span(), "a context menu has no description; Discord has nowhere to show it"));
        }
        return Ok(Common { name: name.value(), description: String::new(), kind });
    }

    let name = args.name.as_ref().map_or(default_name, LitStr::value);
    check_name(&name, args.name.as_ref().map_or(span, LitStr::span))?;
    let description = check_description(
        args.description.as_ref().map(LitStr::value).or_else(|| docs(attrs)).as_deref(),
        span,
        &format!("command `{name}`"),
    )?;

    Ok(Common { name, description, kind })
}

fn definition(args: &CommandArgs, common: &Common, groups: TokenStream, body: TokenStream, owner: &TokenStream) -> TokenStream {
    let name = lit(&common.name);
    let description = lit(&common.description);
    let kind = &common.kind;
    let guild = args.guild.as_ref().map_or_else(
        || quote!(::core::option::Option::None),
        |guild| quote!(::core::option::Option::Some((#guild) as u64)),
    );
    let permissions = args.permissions.as_ref().map_or_else(
        || quote!(::core::option::Option::None),
        |permissions| quote!(::core::option::Option::Some({
            #[allow(unused_imports)]
            use ::tempcord::__private::serenity::all::Permissions;
            #permissions
        })),
    );
    let direct_message = args.direct_message.as_ref().map_or_else(|| quote!(true), |e| quote!(#e));
    let nsfw = args.nsfw.as_ref().map_or_else(|| quote!(false), |e| quote!(#e));
    let translation_key = args.translation_key.as_ref().map_or_else(
        || quote!(::core::option::Option::None),
        |key| quote!(::core::option::Option::Some(::std::string::String::from(#key))),
    );
    let middleware = middleware(&args.middleware);

    quote! {
        ::tempcord::definition::Item::Command(::tempcord::definition::CommandDef {
            name: ::std::string::String::from(#name),
            description: ::std::string::String::from(#description),
            kind: #kind,
            guild: #guild,
            permissions: #permissions,
            direct_message: #direct_message,
            nsfw: #nsfw,
            translation_key: #translation_key,
            middleware: #middleware,
            groups: #groups,
            body: #body,
            source: #owner,
        })
    }
}

fn register(item_fn: &Ident) -> TokenStream {
    quote! {
        ::tempcord::__private::inventory::submit! {
            ::tempcord::definition::Registration {
                crate_name: ::core::env!("CARGO_CRATE_NAME"),
                item: #item_fn,
            }
        }
    }
}

fn expand_fn(args: CommandArgs, mut function: ItemFn) -> syn::Result<TokenStream> {
    let ident = function.sig.ident.clone();
    let common = common(&args, &function.attrs, ident.to_string().replace('_', "-"), ident.span())?;
    if !args.groups.is_empty() {
        return Err(syn::Error::new(ident.span(), "groups hold subcommands; put `#[command]` on an `impl` block to use them"));
    }

    let (_, menu) = kind(&args)?;
    let owner = quote!(::core::concat!(::core::module_path!(), "::", ::core::stringify!(#ident)));
    let handler = command_handler(HandlerInput {
        sig: &mut function.sig,
        callee: quote!(#ident),
        prefix: ident.to_string(),
        menu,
        self_ty: None,
        autocompletes: &HashMap::new(),
    })?;

    let options = &handler.options;
    let run = &handler.run;
    let body = quote! {
        ::tempcord::definition::CommandBody::Handler(::tempcord::definition::HandlerDef {
            options: ::std::vec![#(#options),*],
            run: #run,
        })
    };
    let definition = definition(&args, &common, quote!(::std::vec::Vec::new()), body, &owner);
    let item_fn = format_ident!("__tempcord_{}_item", ident);
    let items = &handler.items;
    let registration = register(&item_fn);

    Ok(quote! {
        #function

        #[allow(non_snake_case, clippy::all)]
        const _: () = {
            #(#items)*

            fn #item_fn() -> ::tempcord::definition::Item {
                #definition
            }

            #registration
        };
    })
}

struct SubcommandArgs {
    name: Option<LitStr>,
    description: Option<LitStr>,
    group: Option<LitStr>,
    middleware: Vec<Expr>,
}

fn expand_impl(args: CommandArgs, mut block: ItemImpl) -> syn::Result<TokenStream> {
    let Type::Path(self_path) = &*block.self_ty else {
        return Err(syn::Error::new(block.self_ty.span(), "`#[command]` goes on the `impl` of a named type"));
    };
    let self_ident = self_path.path.segments.last().expect("a path has a segment").ident.clone();
    let common = common(&args, &block.attrs, command_name(&self_ident), self_ident.span())?;
    if kind(&args)?.1 {
        return Err(syn::Error::new(self_ident.span(), "a context menu has no subcommands; put `#[command(kind = …)]` on an `async fn`"));
    }

    // `#[autocomplete("option")]` functions serve every option with that name.
    let mut autocompletes: HashMap<String, Path> = HashMap::new();
    for item in &mut block.items {
        let ImplItem::Fn(method) = item else { continue };
        let mut found = None;
        method.attrs.retain(|attr| {
            if attr.path().is_ident("autocomplete") {
                found = Some(attr.parse_args::<LitStr>());
                return false;
            }
            true
        });
        if let Some(option) = found {
            let option = option?;
            let name = &method.sig.ident;
            let mut path: Path = syn::parse_quote!(Self::#name);
            replace_self(&mut path, Some(&self_ident));
            autocompletes.insert(option.value(), path);
        }
    }

    let owner_base = quote!(::core::concat!(::core::module_path!(), "::", ::core::stringify!(#self_ident)));
    let mut subcommands = Vec::new();
    let mut items = Vec::new();

    for item in &mut block.items {
        let ImplItem::Fn(method) = item else { continue };
        let mut sub_args = None;
        let mut parse_error = None;
        method.attrs.retain(|attr| {
            if !attr.path().is_ident("subcommand") {
                return true;
            }
            let mut parsed = SubcommandArgs { name: None, description: None, group: None, middleware: Vec::new() };
            if !matches!(attr.meta, syn::Meta::Path(_)) {
                let result = attr.parse_nested_meta(|meta| {
                    let key = meta.path.get_ident().map(ToString::to_string).unwrap_or_default();
                    match key.as_str() {
                        "name" => parsed.name = Some(meta.value()?.parse()?),
                        "description" => parsed.description = Some(meta.value()?.parse()?),
                        "group" => parsed.group = Some(meta.value()?.parse()?),
                        "middleware" => parsed.middleware = parse_list(&meta)?,
                        _ => return Err(meta.error("expected name, description, group or middleware")),
                    }
                    Ok(())
                });
                if let Err(error) = result {
                    parse_error = Some(error);
                }
            }
            sub_args = Some(parsed);
            false
        });
        if let Some(error) = parse_error {
            return Err(error);
        }
        // A function without `#[subcommand]` is a helper, and is left alone.
        let Some(sub) = sub_args else { continue };

        let method_ident = method.sig.ident.clone();
        let name = sub.name.as_ref().map_or_else(|| method_ident.to_string().replace('_', "-"), LitStr::value);
        check_name(&name, method_ident.span())?;
        let description = check_description(
            sub.description.as_ref().map(LitStr::value).or_else(|| docs(&method.attrs)).as_deref(),
            method_ident.span(),
            &format!("subcommand `{name}`"),
        )?;
        if let Some(group) = &sub.group
            && !args.groups.iter().any(|g| g.name.as_ref().is_some_and(|n| n.value() == group.value()))
        {
            return Err(syn::Error::new(group.span(), format!("group `{}` isn't declared; add `group(name = \"{}\", description = \"…\")` to `#[command]`", group.value(), group.value())));
        }

        let handler = command_handler(HandlerInput {
            sig: &mut method.sig,
            callee: quote!(#self_ident::#method_ident),
            prefix: format!("{self_ident}_{method_ident}"),
            menu: false,
            self_ty: Some(&self_ident),
            autocompletes: &autocompletes,
        })?;
        items.extend(handler.items);

        let name = lit(&name);
        let description = lit(&description);
        let group = sub.group.as_ref().map_or_else(
            || quote!(::core::option::Option::None),
            |group| quote!(::core::option::Option::Some(::std::string::String::from(#group))),
        );
        let middleware = middleware(&sub.middleware);
        let options = &handler.options;
        let run = &handler.run;
        subcommands.push(quote! {
            ::tempcord::definition::SubcommandDef {
                name: ::std::string::String::from(#name),
                description: ::std::string::String::from(#description),
                group: #group,
                middleware: #middleware,
                handler: ::tempcord::definition::HandlerDef {
                    options: ::std::vec![#(#options),*],
                    run: #run,
                },
            }
        });
    }

    if subcommands.is_empty() {
        return Err(syn::Error::new(self_ident.span(), "this command has no `#[subcommand]` functions"));
    }

    let mut groups = Vec::new();
    for group in &args.groups {
        let Some(name) = &group.name else {
            return Err(syn::Error::new(self_ident.span(), "a group needs `name = \"…\"`"));
        };
        check_name(&name.value(), name.span())?;
        let description = check_description(group.description.as_ref().map(LitStr::value).as_deref(), name.span(), &format!("group `{}`", name.value()))?;
        let description = lit(&description);
        let middleware = middleware(&group.middleware);
        groups.push(quote! {
            ::tempcord::definition::GroupDef {
                name: ::std::string::String::from(#name),
                description: ::std::string::String::from(#description),
                middleware: #middleware,
            }
        });
    }

    let body = quote! { ::tempcord::definition::CommandBody::Subcommands(::std::vec![#(#subcommands),*]) };
    let definition = definition(&args, &common, quote!(::std::vec![#(#groups),*]), body, &owner_base);
    let item_fn = format_ident!("__tempcord_{}_item", self_ident);
    let registration = register(&item_fn);

    Ok(quote! {
        #block

        #[allow(non_snake_case, clippy::all)]
        const _: () = {
            #(#items)*

            fn #item_fn() -> ::tempcord::definition::Item {
                #definition
            }

            #registration
        };
    })
}
