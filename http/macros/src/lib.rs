//! `#[route]` for Tempcord HTTP.

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::{format_ident, quote};
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Expr, FnArg, Ident, ItemFn, LitStr, Pat, Token, Type};

// The same parser the runtime uses, so a path that builds also matches.
use tempcord_http_path as path;

/// Answer HTTP requests.
///
/// ```ignore
/// #[route(get, "/guilds/{guild}/members/{member}")]
/// #[route([get, head], "/health")]
/// #[route(post, "/webhook", middleware = [VerifySignature::new(secret)])]
/// ```
///
/// Parameters, in any order: one named after each `{segment}` (a `String` or anything that
/// parses from text; a value that doesn't parse answers `404`), `&Request`, `&Bot` or `Bot`,
/// and services as `Inject<T>`. Returns a `Response`, `()` for `204`, a `String`, a JSON
/// `Value`, or a `tempcord::Result` of one.
#[proc_macro_attribute]
pub fn route(args: TokenStream, item: TokenStream) -> TokenStream {
    let args = syn::parse_macro_input!(args as Args);
    let function = syn::parse_macro_input!(item as ItemFn);
    expand(args, function).unwrap_or_else(syn::Error::into_compile_error).into()
}

struct Args {
    methods: Vec<Ident>,
    path: LitStr,
    middleware: Vec<Expr>,
}

impl Parse for Args {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let methods = if input.peek(syn::token::Bracket) {
            let content;
            syn::bracketed!(content in input);
            Punctuated::<Ident, Token![,]>::parse_terminated(&content)?.into_iter().collect()
        } else {
            vec![input.parse::<Ident>()?]
        };
        input.parse::<Token![,]>()?;
        let path: LitStr = input.parse()?;

        let mut middleware = Vec::new();
        if input.parse::<Option<Token![,]>>()?.is_some() && !input.is_empty() {
            let key: Ident = input.parse()?;
            if key != "middleware" {
                return Err(syn::Error::new(key.span(), "expected `middleware = [...]`"));
            }
            input.parse::<Token![=]>()?;
            let content;
            syn::bracketed!(content in input);
            middleware = Punctuated::<Expr, Token![,]>::parse_terminated(&content)?.into_iter().collect();
            input.parse::<Option<Token![,]>>()?;
        }

        Ok(Self { methods, path, middleware })
    }
}

const METHODS: [&str; 7] = ["get", "post", "put", "patch", "delete", "head", "options"];
const SEGMENT_TYPES: [&str; 15] = ["String", "str", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize", "bool"];

fn expand(args: Args, function: ItemFn) -> syn::Result<TokenStream2> {
    let parsed = path::Path::parse(&args.path.value()).map_err(|error| syn::Error::new(args.path.span(), error))?;
    let segments: Vec<String> = parsed.names().map(str::to_owned).collect();

    if args.methods.is_empty() {
        return Err(syn::Error::new(Span::call_site(), "name at least one method"));
    }
    let mut methods = Vec::new();
    for method in &args.methods {
        let name = method.to_string();
        if !METHODS.contains(&name.as_str()) {
            return Err(syn::Error::new(method.span(), format!("expected one of {}", METHODS.join(", "))));
        }
        let upper = format_ident!("{}", name.to_uppercase());
        methods.push(quote!(::tempcord_http::Method::#upper));
    }

    if function.sig.asyncness.is_none() {
        return Err(syn::Error::new(function.sig.fn_token.span(), "a route must be an `async fn`"));
    }

    let ident = &function.sig.ident;
    let mut stmts = Vec::new();
    let mut call = Vec::new();

    for (index, input) in function.sig.inputs.iter().enumerate() {
        let FnArg::Typed(param) = input else {
            return Err(syn::Error::new(input.span(), "a route is a free function, without `self`"));
        };
        let Pat::Ident(pat) = &*param.pat else {
            return Err(syn::Error::new(param.pat.span(), "name this parameter"));
        };
        let name = pat.ident.to_string();
        let ty = &*param.ty;
        let var = format_ident!("__arg{index}");
        let (by_ref, inner) = match ty {
            Type::Reference(reference) => (true, &*reference.elem),
            _ => (false, ty),
        };
        let type_name = last_segment(inner);

        if segments.contains(&name) {
            if by_ref {
                return Err(syn::Error::new(ty.span(), "take the segment as `String`, or a type that parses from text"));
            }
            stmts.push(quote! {
                let #var: #ty = match request.parameter(#name).and_then(|value| value.parse().ok()) {
                    ::core::option::Option::Some(value) => value,
                    ::core::option::Option::None => return ::core::result::Result::Ok(::tempcord_http::Response::not_found()),
                };
            });
            call.push(quote!(#var));
        } else if type_name.as_deref() == Some("Request") {
            call.push(if by_ref { quote!(&request) } else { quote!(request.clone()) });
        } else if type_name.as_deref() == Some("Bot") {
            call.push(if by_ref { quote!(&bot) } else { quote!(bot.clone()) });
        } else if type_name.as_deref().is_some_and(|name| SEGMENT_TYPES.contains(&name)) {
            return Err(syn::Error::new(
                pat.ident.span(),
                format!("`{}` has no `{{{name}}}` segment", args.path.value()),
            ));
        } else {
            stmts.push(quote! { let #var: #ty = <#ty as ::tempcord::FromBot>::from_bot(&bot)?; });
            call.push(quote!(#var));
        }
    }

    let path = args.path.value();
    let middleware = &args.middleware;

    Ok(quote! {
        #function

        #[allow(non_snake_case, clippy::all)]
        const _: () = {
            fn __run(
                bot: ::tempcord::Bot,
                request: ::tempcord_http::Request,
            ) -> ::tempcord::definition::BoxFuture<::tempcord::Result<::tempcord_http::Response>> {
                ::tempcord::__private::boxed(async move {
                    #(#stmts)*
                    ::tempcord_http::IntoResponse::into_response(#ident(#(#call),*).await)
                })
            }

            fn __route() -> ::tempcord_http::RouteDef {
                ::tempcord_http::RouteDef {
                    methods: ::std::vec![#(#methods),*],
                    path: ::tempcord_http::Path::parse(#path).expect("checked when the bot was built"),
                    middleware: ::std::vec![#(
                        ::std::sync::Arc::new(#middleware) as ::std::sync::Arc<dyn ::tempcord_http::Middleware>
                    ),*],
                    run: __run,
                    source: ::core::concat!(::core::module_path!(), "::", ::core::stringify!(#ident)),
                }
            }

            ::tempcord_http::__private::inventory::submit! {
                ::tempcord_http::RouteRegistration(__route)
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
