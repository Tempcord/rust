use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{FnArg, Ident, ItemFn, Pat, Type};

use crate::args::{is_injected, type_name};

pub fn expand(args: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let variant: Ident = syn::parse2(args).map_err(|error| {
        syn::Error::new(
            error.span(),
            "name the event by its `FullEvent` variant: `#[event(Message)]`, `#[event(VoiceStateUpdate)]`",
        )
    })?;
    let mut function: ItemFn = syn::parse2(item)?;
    let ident = function.sig.ident.clone();

    if function.sig.asyncness.is_none() {
        return Err(syn::Error::new(function.sig.fn_token.span, "Tempcord listeners are `async fn`"));
    }

    let owner = quote!(::core::concat!(::core::module_path!(), "::", ::core::stringify!(#ident)));
    let mut fields = Vec::new();
    let mut stmts = Vec::new();
    let mut call_args = Vec::new();

    for (index, input) in function.sig.inputs.iter_mut().enumerate() {
        let FnArg::Typed(param) = input else {
            return Err(syn::Error::new(input.span(), "Tempcord listeners take no `self`"));
        };
        let Pat::Ident(pat) = &*param.pat else {
            return Err(syn::Error::new(param.pat.span(), "name this parameter after the event's field"));
        };
        let name = pat.ident.clone();
        let ty = &*param.ty;
        let var = format_ident!("__arg{index}");

        match ty {
            Type::Reference(reference) if type_name(&reference.elem).as_deref() == Some("Bot") => {
                call_args.push(quote!(&bot));
            }
            _ if type_name(ty).as_deref() == Some("Bot") => call_args.push(quote!(bot.clone())),
            _ if is_injected(ty) => {
                stmts.push(quote! { let #var: #ty = <#ty as ::tempcord::FromBot>::from_bot(&bot)?; });
                call_args.push(quote!(#var));
            }
            // Anything else is one of the event's fields, borrowed from it by name.
            _ => {
                fields.push(name.clone());
                call_args.push(quote!(#name));
            }
        }
    }

    let run = format_ident!("__tempcord_{}_run", ident);
    let item_fn = format_ident!("__tempcord_{}_item", ident);
    let event_name = variant.to_string();

    Ok(quote! {
        #function

        #[allow(non_snake_case, clippy::all)]
        const _: () = {
            fn #run(
                bot: ::tempcord::Bot,
                event: ::std::sync::Arc<::tempcord::__private::serenity::all::FullEvent>,
            ) -> ::tempcord::definition::BoxFuture<::tempcord::Result<()>> {
                ::tempcord::__private::boxed(async move {
                    #[allow(unused_variables)]
                    let ::tempcord::__private::serenity::all::FullEvent::#variant { #(#fields,)* .. } = &*event else {
                        return ::core::result::Result::Ok(());
                    };
                    #(#stmts)*
                    ::tempcord::__private::IntoResult::into_result(#ident(#(#call_args),*).await)
                })
            }

            fn #item_fn() -> ::tempcord::definition::Item {
                ::tempcord::definition::Item::Listener(::tempcord::definition::ListenerDef {
                    event: #event_name,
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
