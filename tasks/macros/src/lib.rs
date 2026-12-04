//! `#[task]` for Tempcord Tasks.

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::{format_ident, quote};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Expr, ExprLit, FnArg, ItemFn, Lit, Meta, Pat, Token, Type};

// The same parser the runtime uses, so an expression that builds also runs.
use tempcord_cron as cron;

/// Run a function on a timer.
///
/// ```ignore
/// #[task(every = "10m")]            // or every = 600, in seconds
/// #[task(cron = "0 */6 * * *")]     // or @hourly, @daily, @weekly, @monthly, @yearly
/// #[task(every = "1h", run_on_boot, name = "sync", enabled = false)]
/// ```
///
/// Parameters: `&Bot`, `Bot`, and anything taken from the bot, such as `Inject<T>`.
#[proc_macro_attribute]
pub fn task(args: TokenStream, item: TokenStream) -> TokenStream {
    let function = syn::parse_macro_input!(item as ItemFn);
    expand(args.into(), function).unwrap_or_else(syn::Error::into_compile_error).into()
}

fn expand(args: TokenStream2, function: ItemFn) -> syn::Result<TokenStream2> {
    let metas = Punctuated::<Meta, Token![,]>::parse_terminated.parse2(args.clone())?;

    let mut every = None;
    let mut cron = None;
    let mut name = None;
    let mut run_on_boot = false;
    let mut enabled = true;

    for meta in metas {
        let key = meta.path().get_ident().map(ToString::to_string).unwrap_or_default();
        match (key.as_str(), &meta) {
            ("every", Meta::NameValue(pair)) => every = Some((seconds(&pair.value)?, pair.value.span())),
            ("cron", Meta::NameValue(pair)) => {
                let text = string(&pair.value)?;
                cron::Cron::parse(&text).map_err(|error| syn::Error::new(pair.value.span(), error))?;
                cron = Some(text);
            }
            ("name", Meta::NameValue(pair)) => name = Some(string(&pair.value)?),
            ("run_on_boot", Meta::Path(_)) => run_on_boot = true,
            ("run_on_boot", Meta::NameValue(pair)) => run_on_boot = boolean(&pair.value)?,
            ("enabled", Meta::NameValue(pair)) => enabled = boolean(&pair.value)?,
            _ => {
                return Err(syn::Error::new(
                    meta.span(),
                    "expected `every`, `cron`, `run_on_boot`, `name` or `enabled`",
                ));
            }
        }
    }

    let schedule = match (every, cron) {
        (Some((0, span)), None) => {
            return Err(syn::Error::new(span, "a task can't run more often than once a second"));
        }
        (Some((seconds, _)), None) => {
            quote!(::tempcord_tasks::Schedule::Every(::std::time::Duration::from_secs(#seconds)))
        }
        (None, Some(cron)) => quote!(::tempcord_tasks::Schedule::Cron(
            ::tempcord_tasks::Cron::parse(#cron).expect("checked when the bot was built")
        )),
        (None, None) => {
            return Err(syn::Error::new(Span::call_site(), "say when the task runs: `every = \"10m\"` or `cron = \"@daily\"`"));
        }
        (Some(_), Some(_)) => {
            return Err(syn::Error::new(args.span(), "use `every` or `cron`, not both"));
        }
    };

    if function.sig.asyncness.is_none() {
        return Err(syn::Error::new(function.sig.fn_token.span(), "a task must be an `async fn`"));
    }

    let ident = &function.sig.ident;
    let name = name.unwrap_or_else(|| ident.to_string());
    let mut stmts = Vec::new();
    let mut call = Vec::new();

    for (index, input) in function.sig.inputs.iter().enumerate() {
        let FnArg::Typed(param) = input else {
            return Err(syn::Error::new(input.span(), "a task is a free function, without `self`"));
        };
        if !matches!(&*param.pat, Pat::Ident(_)) {
            return Err(syn::Error::new(param.pat.span(), "name this parameter"));
        }
        let ty = &*param.ty;
        match ty {
            Type::Reference(reference) if last_segment(&reference.elem).as_deref() == Some("Bot") => {
                call.push(quote!(&bot));
            }
            _ if last_segment(ty).as_deref() == Some("Bot") => call.push(quote!(bot.clone())),
            _ => {
                let var = format_ident!("__arg{index}");
                stmts.push(quote! { let #var: #ty = <#ty as ::tempcord::FromBot>::from_bot(&bot)?; });
                call.push(quote!(#var));
            }
        }
    }

    Ok(quote! {
        #function

        #[allow(non_snake_case, clippy::all)]
        const _: () = {
            fn __run(
                bot: ::tempcord::Bot,
            ) -> ::tempcord::definition::BoxFuture<::tempcord::Result<()>> {
                ::tempcord::__private::boxed(async move {
                    #(#stmts)*
                    ::tempcord::__private::IntoResult::into_result(#ident(#(#call),*).await)
                })
            }

            fn __task() -> ::tempcord_tasks::TaskDef {
                ::tempcord_tasks::TaskDef {
                    name: #name,
                    schedule: #schedule,
                    run_on_boot: #run_on_boot,
                    enabled: #enabled,
                    run: __run,
                    source: ::core::concat!(::core::module_path!(), "::", ::core::stringify!(#ident)),
                }
            }

            ::tempcord_tasks::__private::inventory::submit! {
                ::tempcord_tasks::TaskRegistration(__task)
            }
        };
    })
}

fn last_segment(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(path) => path.path.segments.last().map(|segment| segment.ident.to_string()),
        _ => None,
    }
}

fn literal(expr: &Expr) -> Option<&Lit> {
    match expr {
        Expr::Lit(ExprLit { lit, .. }) => Some(lit),
        _ => None,
    }
}

fn string(expr: &Expr) -> syn::Result<String> {
    match literal(expr) {
        Some(Lit::Str(text)) => Ok(text.value()),
        _ => Err(syn::Error::new(expr.span(), "expected a string")),
    }
}

fn boolean(expr: &Expr) -> syn::Result<bool> {
    match literal(expr) {
        Some(Lit::Bool(value)) => Ok(value.value),
        _ => Err(syn::Error::new(expr.span(), "expected `true` or `false`")),
    }
}

/// `600`, `"600"`, `"30s"`, `"10m"`, `"2h"` or `"1d"`, in seconds.
fn seconds(expr: &Expr) -> syn::Result<u64> {
    let invalid = || syn::Error::new(expr.span(), "expected seconds, or a string such as \"30s\", \"10m\", \"2h\" or \"1d\"");
    let text = match literal(expr) {
        Some(Lit::Int(number)) => return number.base10_parse(),
        Some(Lit::Str(text)) => text.value(),
        _ => return Err(invalid()),
    };
    let text = text.trim();
    let (number, unit) = text.split_at(text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len()));
    let number: u64 = number.parse().map_err(|_| invalid())?;
    let scale = match unit.trim() {
        "" | "s" => 1,
        "m" => 60,
        "h" => 3_600,
        "d" => 86_400,
        _ => return Err(invalid()),
    };
    Ok(number * scale)
}
