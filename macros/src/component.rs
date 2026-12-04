use std::collections::BTreeSet;

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{Expr, FnArg, ItemFn, LitStr, Pat, Type};

use crate::args::{is_injected, middleware, option_inner, parse_ids, type_name};
use crate::params::runner;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Button,
    SelectMenu,
    Modal,
}

struct Args {
    ids: Vec<LitStr>,
    middleware: Vec<Expr>,
}

fn parse_args(input: ParseStream<'_>) -> syn::Result<Args> {
    let ids = parse_ids(input)?;
    let mut middleware = Vec::new();

    while !input.is_empty() {
        let key: syn::Ident = input.parse()?;
        if key != "middleware" {
            return Err(syn::Error::new(key.span(), "expected custom IDs as strings, then `middleware = [...]`"));
        }
        input.parse::<syn::Token![=]>()?;
        let list: syn::ExprArray = input.parse()?;
        middleware = list.elems.into_iter().collect();
        if input.peek(syn::Token![,]) {
            input.parse::<syn::Token![,]>()?;
        }
    }

    Ok(Args { ids, middleware })
}

/// The `{placeholders}` in a custom ID, checked the way the runtime will compile it.
fn placeholders(id: &LitStr) -> syn::Result<Vec<String>> {
    let pattern = id.value();
    let mut names = Vec::new();
    let mut rest = pattern.as_str();
    let mut last_was_placeholder = false;
    let mut at_start = true;

    loop {
        let Some(start) = rest.find('{') else {
            if rest.contains('}') {
                return Err(syn::Error::new(id.span(), "this custom ID closes a `}` it never opened"));
            }
            break;
        };
        if start == 0 && last_was_placeholder && !at_start {
            return Err(syn::Error::new(id.span(), "two placeholders with nothing between them can't be told apart"));
        }
        if rest[..start].contains('}') {
            return Err(syn::Error::new(id.span(), "this custom ID closes a `}` it never opened"));
        }
        let Some(end) = rest[start..].find('}') else {
            return Err(syn::Error::new(id.span(), "this custom ID opens a `{` it never closes"));
        };
        let name = &rest[start + 1..start + end];
        if syn::parse_str::<syn::Ident>(name).is_err() {
            return Err(syn::Error::new(id.span(), format!("`{{{name}}}` isn't a valid placeholder; name it like a Rust variable")));
        }
        names.push(name.to_owned());
        rest = &rest[start + end + 1..];
        last_was_placeholder = true;
        at_start = false;
    }

    if pattern.len() > 100 {
        return Err(syn::Error::new(id.span(), "custom IDs have at most 100 characters"));
    }

    Ok(names)
}

pub fn expand(kind: Kind, args: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let args = syn::parse::Parser::parse2(parse_args, args)?;
    let mut function: ItemFn = syn::parse2(item)?;
    let ident = function.sig.ident.clone();

    if function.sig.asyncness.is_none() {
        return Err(syn::Error::new(function.sig.fn_token.span, "Tempcord handlers are `async fn`"));
    }

    let ids = if args.ids.is_empty() {
        vec![LitStr::new(&ident.to_string(), ident.span())]
    } else {
        args.ids
    };

    let mut all_placeholders = BTreeSet::new();
    let mut first_placeholders = Vec::new();
    for (index, id) in ids.iter().enumerate() {
        let names = placeholders(id)?;
        if index == 0 {
            first_placeholders.clone_from(&names);
        }
        all_placeholders.extend(names);
    }

    let owner = quote!(::core::concat!(::core::module_path!(), "::", ::core::stringify!(#ident)));
    let mut stmts = Vec::new();
    let mut call_args = Vec::new();

    for (index, input) in function.sig.inputs.iter_mut().enumerate() {
        let FnArg::Typed(param) = input else {
            return Err(syn::Error::new(input.span(), "Tempcord handlers take no `self`"));
        };
        let Pat::Ident(pat) = &*param.pat else {
            return Err(syn::Error::new(param.pat.span(), "name this parameter"));
        };
        let name = pat.ident.to_string();
        let name_lit = LitStr::new(&name, pat.ident.span());
        let ty = (*param.ty).clone();
        let var = format_ident!("__arg{index}");

        let mut default: Option<Expr> = None;
        let mut field_error = None;
        param.attrs.retain(|attr| {
            if !attr.path().is_ident("field") {
                return true;
            }
            let result = attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("default") {
                    default = Some(meta.value()?.parse()?);
                    Ok(())
                } else {
                    Err(meta.error("expected `default = …`"))
                }
            });
            if let Err(error) = result {
                field_error = Some(error);
            }
            false
        });
        if let Some(error) = field_error {
            return Err(error);
        }

        if let Type::Reference(reference) = &ty {
            match type_name(&reference.elem).as_deref() {
                Some("Context") => call_args.push(quote!(&ctx)),
                Some("Bot") => call_args.push(quote!(ctx.bot())),
                _ => return Err(syn::Error::new(ty.span(), "take `&Context` or `&Bot` by reference; other values are owned")),
            }
            continue;
        }

        if is_injected(&ty) {
            stmts.push(quote! { let #var: #ty = <#ty as ::tempcord::FromBot>::from_bot(ctx.bot())?; });
        } else if type_name(&ty).as_deref() == Some("Bot") {
            stmts.push(quote! { let #var: #ty = ctx.bot().clone(); });
        } else if all_placeholders.contains(&name) {
            match option_inner(&ty) {
                Some(inner) => stmts.push(quote! { let #var: #ty = ctx.param::<#inner>(#name_lit).ok(); }),
                None => stmts.push(quote! { let #var: #ty = ctx.param::<#ty>(#name_lit)?; }),
            }
        } else if kind == Kind::SelectMenu && name == "values" {
            stmts.push(quote! { let #var: #ty = ctx.values(); });
        } else if kind == Kind::SelectMenu && name == "value" {
            stmts.push(quote! { let #var: #ty = ctx.values().into_iter().next(); });
        } else if kind == Kind::Modal {
            let read = match (option_inner(&ty), &default) {
                (Some(inner), _) => quote! { <#inner as ::tempcord::FromParam>::from_param(ctx.field(#name_lit)) },
                (None, Some(default)) => quote! {
                    <#ty as ::tempcord::FromParam>::from_param(ctx.field(#name_lit))
                        .unwrap_or_else(|| ::core::convert::Into::into(#default))
                },
                (None, None) => quote! {
                    <#ty as ::tempcord::FromParam>::from_param(ctx.field(#name_lit)).ok_or_else(|| {
                        ::tempcord::Error::msg(::std::format!("The modal field `{}` is missing or invalid.", #name_lit))
                    })?
                },
            };
            stmts.push(quote! { let #var: #ty = #read; });
        } else {
            let hint = match kind {
                Kind::SelectMenu => "a select menu handler takes `&Context`, `Inject<T>`, `{placeholders}` from its ID, `values` or `value`",
                _ => "a button handler takes `&Context`, `Inject<T>` and `{placeholders}` from its ID",
            };
            return Err(syn::Error::new(pat.ident.span(), format!("`{name}` isn't a placeholder in the custom ID; {hint}")));
        }
        call_args.push(quote!(#var));
    }

    let run = format_ident!("__tempcord_{}_run", ident);
    let runner = runner(&run, &stmts, &quote!(#ident), &call_args);
    let item_fn = format_ident!("__tempcord_{}_item", ident);
    let middleware = middleware(&args.middleware);
    let kind_tokens = match kind {
        Kind::Button => quote!(Button),
        Kind::SelectMenu => quote!(SelectMenu),
        Kind::Modal => quote!(Modal),
    };

    // `accept::id(42)` builds the ID the handler answers, so the two can't drift apart.
    let vis = &function.vis;
    let pattern = &ids[0];
    let builder_params = first_placeholders.iter().map(|name| {
        let name = format_ident!("{name}");
        quote!(#name: impl ::core::fmt::Display)
    });
    let builder_args = first_placeholders.iter().map(|name| {
        let name = format_ident!("{name}");
        quote!(#name = #name)
    });
    let builder_doc = format!("Build a custom ID `{}` answers.", ident);

    Ok(quote! {
        #function

        #[doc = #builder_doc]
        #[allow(non_snake_case)]
        #vis mod #ident {
            /// The custom ID pattern, with its `{placeholders}`.
            pub const ID: &str = #pattern;

            #[must_use]
            pub fn id(#(#builder_params),*) -> ::std::string::String {
                ::std::format!(#pattern, #(#builder_args),*)
            }
        }

        #[allow(non_snake_case, clippy::all)]
        const _: () = {
            #runner

            fn #item_fn() -> ::tempcord::definition::Item {
                ::tempcord::definition::Item::Component(::tempcord::definition::ComponentDef {
                    kind: ::tempcord::definition::ComponentKind::#kind_tokens,
                    ids: ::std::vec![#(::std::string::String::from(#ids)),*],
                    middleware: #middleware,
                    run: #run,
                    source: #owner,
                })
            }

            ::tempcord::__private::inventory::submit! {
                ::tempcord::definition::Registration {
                    crate_name: ::core::env!("CARGO_CRATE_NAME"),
                    item: #item_fn,
                }
            }
        };
    })
}
