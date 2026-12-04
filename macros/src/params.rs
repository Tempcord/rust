//! Turning a command handler's parameters into options and the code that reads them.

use std::collections::HashMap;

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Expr, FnArg, Ident, Pat, Path, Signature, Type};

use crate::args::{check_description, check_name, docs, is_injected, lit, option_inner, parse_list, strip_docs, type_name};

/// Where an option's suggestions come from.
pub enum Autocomplete {
    Function(Path),
    List(Vec<Expr>),
}

#[derive(Default)]
struct OptionSpec {
    name: Option<syn::LitStr>,
    description: Option<syn::LitStr>,
    default: Option<Expr>,
    choices: Option<Vec<Expr>>,
    min: Option<Expr>,
    max: Option<Expr>,
    min_length: Option<Expr>,
    max_length: Option<Expr>,
    channel_types: Vec<Expr>,
    autocomplete: Option<Autocomplete>,
}

pub struct Handler {
    /// Code building each `OptionDef`.
    pub options: Vec<TokenStream>,
    /// Helper functions the handler needs: its runner and any autocompletes.
    pub items: Vec<TokenStream>,
    /// The runner's name.
    pub run: Ident,
}

/// Replace a leading `Self` with the type, since the generated code lives outside the `impl`.
pub fn replace_self(path: &mut Path, self_ty: Option<&Ident>) {
    if let (Some(first), Some(ty)) = (path.segments.first_mut(), self_ty)
        && first.ident == "Self"
    {
        first.ident = ty.clone();
    }
}

pub struct HandlerInput<'a> {
    pub sig: &'a mut Signature,
    pub callee: TokenStream,
    pub prefix: String,
    pub menu: bool,
    pub self_ty: Option<&'a Ident>,
    /// Autocompletes declared with `#[autocomplete("option")]` on the same `impl`.
    pub autocompletes: &'a HashMap<String, Path>,
}

pub fn command_handler(input: HandlerInput<'_>) -> syn::Result<Handler> {
    let HandlerInput { sig, callee, prefix, menu, self_ty, autocompletes } = input;

    if sig.asyncness.is_none() {
        return Err(syn::Error::new(sig.fn_token.span, "Tempcord handlers are `async fn`"));
    }

    let mut stmts = Vec::new();
    let mut args = Vec::new();
    let mut options = Vec::new();
    let mut items = Vec::new();
    let mut optional_seen: Option<Span> = None;

    for (index, input) in sig.inputs.iter_mut().enumerate() {
        let FnArg::Typed(param) = input else {
            return Err(syn::Error::new(
                input.span(),
                "Tempcord handlers take no `self`; take services as `Inject<T>` instead",
            ));
        };
        let Pat::Ident(pat) = &*param.pat else {
            return Err(syn::Error::new(param.pat.span(), "name this parameter"));
        };
        let ident = pat.ident.clone();
        let ty = (*param.ty).clone();
        let var = format_ident!("__arg{index}");

        if let Type::Reference(reference) = &ty {
            match type_name(&reference.elem).as_deref() {
                Some("Context") => args.push(quote!(&ctx)),
                Some("Bot") => args.push(quote!(ctx.bot())),
                _ => {
                    return Err(syn::Error::new(
                        ty.span(),
                        "a handler takes `&Context` or `&Bot` by reference; options are owned values",
                    ));
                }
            }
            continue;
        }

        if is_injected(&ty) {
            stmts.push(quote! { let #var: #ty = <#ty as ::tempcord::FromBot>::from_bot(ctx.bot())?; });
            args.push(quote!(#var));
            continue;
        }

        if type_name(&ty).as_deref() == Some("Bot") {
            args.push(quote!(ctx.bot().clone()));
            continue;
        }

        if menu {
            if ident != "target" {
                return Err(syn::Error::new(
                    ident.span(),
                    "a context menu has no options; name the parameter `target` to receive what it was used on",
                ));
            }
            stmts.push(quote! { let #var: #ty = ctx.target::<#ty>()?; });
            args.push(quote!(#var));
            continue;
        }

        let spec = take_option(&mut param.attrs, self_ty)?;
        let name = spec
            .name
            .as_ref()
            .map_or_else(|| ident.to_string().trim_start_matches("r#").to_owned(), syn::LitStr::value);
        check_name(&name, ident.span())?;
        let description = check_description(
            spec.description.as_ref().map(syn::LitStr::value).or_else(|| docs(&param.attrs)).as_deref(),
            ident.span(),
            &format!("option `{name}`"),
        )?;
        strip_docs(&mut param.attrs);

        let optional = spec.default.is_some() || option_inner(&ty).is_some();
        if optional {
            optional_seen.get_or_insert(ident.span());
        } else if optional_seen.is_some() {
            return Err(syn::Error::new(
                ident.span(),
                format!("required option `{name}` comes after an optional one; Discord wants required options first"),
            ));
        }

        let name_lit = lit(&name);
        let description_lit = lit(&description);

        if let Some(default) = &spec.default {
            stmts.push(quote! {
                let #var: #ty = ctx.option::<::core::option::Option<#ty>>(#name_lit)?
                    .unwrap_or_else(|| ::core::convert::Into::into(#default));
            });
        } else {
            stmts.push(quote! { let #var: #ty = ctx.option::<#ty>(#name_lit)?; });
        }
        args.push(quote!(#var));

        let required = if spec.default.is_some() {
            quote!(false)
        } else {
            quote!(<#ty as ::tempcord::FromOption>::REQUIRED)
        };

        let mut setters = Vec::new();
        if let Some(choices) = &spec.choices {
            let pairs = choices.iter().map(|choice| match choice {
                Expr::Tuple(tuple) if tuple.elems.len() == 2 => {
                    let label = &tuple.elems[0];
                    let value = &tuple.elems[1];
                    quote! { (::std::string::ToString::to_string(&#label), ::tempcord::__private::serde_json::Value::from(#value)) }
                }
                value => quote! { (::std::string::ToString::to_string(&#value), ::tempcord::__private::serde_json::Value::from(#value)) },
            });
            setters.push(quote! { option.choices = ::std::vec![#(#pairs),*]; });
        }
        if let Some(min) = &spec.min {
            setters.push(quote! { option.min_value = ::core::option::Option::Some((#min) as f64); });
        }
        if let Some(max) = &spec.max {
            setters.push(quote! { option.max_value = ::core::option::Option::Some((#max) as f64); });
        }
        if let Some(min) = &spec.min_length {
            setters.push(quote! { option.min_length = ::core::option::Option::Some((#min) as u16); });
        }
        if let Some(max) = &spec.max_length {
            setters.push(quote! { option.max_length = ::core::option::Option::Some((#max) as u16); });
        }
        if !spec.channel_types.is_empty() {
            let types = spec.channel_types.iter().map(|ty| match ty {
                Expr::Path(path) if path.path.get_ident().is_some() => {
                    quote! { ::tempcord::__private::serenity::all::ChannelType::#path }
                }
                other => quote!(#other),
            });
            setters.push(quote! { option.channel_types = ::std::vec![#(#types),*]; });
        }

        let autocomplete = spec
            .autocomplete
            .or_else(|| autocompletes.get(&name).cloned().map(Autocomplete::Function));
        if let Some(autocomplete) = autocomplete {
            let function = format_ident!("__tempcord_{prefix}_autocomplete_{index}");
            let body = match autocomplete {
                Autocomplete::Function(path) => quote! {
                    ::tempcord::__private::choices(#path(&ctx, &typed).await)
                },
                Autocomplete::List(list) => quote! {
                    ::core::result::Result::Ok(::tempcord::filter_list(&[#(#list),*], &typed))
                },
            };
            items.push(quote! {
                fn #function(
                    ctx: ::tempcord::Context,
                    typed: ::std::string::String,
                ) -> ::tempcord::definition::BoxFuture<
                    ::tempcord::Result<::std::vec::Vec<::tempcord::__private::serenity::all::AutocompleteChoice>>,
                > {
                    ::tempcord::__private::boxed(async move { #body })
                }
            });
            setters.push(quote! { option.autocomplete = ::core::option::Option::Some(#function); });
        }

        options.push(quote! {{
            let mut option = ::tempcord::definition::OptionDef::new(
                #name_lit,
                #description_lit,
                <#ty as ::tempcord::FromOption>::KIND,
                #required,
            );
            option.choices = <#ty as ::tempcord::FromOption>::choices();
            #(#setters)*
            option
        }});
    }

    let run = format_ident!("__tempcord_{prefix}_run");
    items.push(runner(&run, &stmts, &callee, &args));

    Ok(Handler { options, items, run })
}

pub fn runner(run: &Ident, stmts: &[TokenStream], callee: &TokenStream, args: &[TokenStream]) -> TokenStream {
    quote! {
        fn #run(
            ctx: ::tempcord::Context,
        ) -> ::tempcord::definition::BoxFuture<::tempcord::Result<()>> {
            ::tempcord::__private::boxed(async move {
                #(#stmts)*
                ::tempcord::__private::IntoResult::into_result(#callee(#(#args),*).await)
            })
        }
    }
}

fn take_option(attrs: &mut Vec<syn::Attribute>, self_ty: Option<&Ident>) -> syn::Result<OptionSpec> {
    let mut spec = OptionSpec::default();
    let mut error = None;

    attrs.retain(|attr| {
        if !attr.path().is_ident("option") {
            return true;
        }
        if matches!(attr.meta, syn::Meta::Path(_)) {
            return false;
        }
        let result = attr.parse_nested_meta(|meta| {
            let key = meta.path.get_ident().map(ToString::to_string).unwrap_or_default();
            match key.as_str() {
                "name" => spec.name = Some(meta.value()?.parse()?),
                "description" => spec.description = Some(meta.value()?.parse()?),
                "default" => spec.default = Some(meta.value()?.parse()?),
                "choices" => spec.choices = Some(parse_list(&meta)?),
                "min" => spec.min = Some(meta.value()?.parse()?),
                "max" => spec.max = Some(meta.value()?.parse()?),
                "min_length" => spec.min_length = Some(meta.value()?.parse()?),
                "max_length" => spec.max_length = Some(meta.value()?.parse()?),
                "channel_types" => spec.channel_types = parse_list(&meta)?,
                "autocomplete" => {
                    let value: Expr = meta.value()?.parse()?;
                    spec.autocomplete = Some(match value {
                        Expr::Array(array) => Autocomplete::List(array.elems.into_iter().collect()),
                        Expr::Path(path) => {
                            let mut path = path.path;
                            replace_self(&mut path, self_ty);
                            Autocomplete::Function(path)
                        }
                        other => {
                            return Err(syn::Error::new(
                                other.span(),
                                "`autocomplete` takes a function or a list of strings",
                            ));
                        }
                    });
                }
                _ => {
                    return Err(meta.error(
                        "unknown option setting; expected name, description, default, choices, min, max, min_length, max_length, channel_types or autocomplete",
                    ));
                }
            }
            Ok(())
        });
        if let Err(e) = result {
            error = Some(e);
        }
        false
    });

    match error {
        Some(error) => Err(error),
        None => Ok(spec),
    }
}
