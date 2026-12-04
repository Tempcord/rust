use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::meta::ParseNestedMeta;
use syn::{Attribute, Expr, ExprArray, GenericArgument, Ident, LitStr, PathArguments, Type};

/// The text of an item's doc comment, joined into one line.
pub fn docs(attrs: &[Attribute]) -> Option<String> {
    let lines: Vec<String> = attrs
        .iter()
        .filter(|attr| attr.path().is_ident("doc"))
        .filter_map(|attr| match &attr.meta {
            syn::Meta::NameValue(nv) => match &nv.value {
                Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(s), .. }) => Some(s.value()),
                _ => None,
            },
            _ => None,
        })
        .map(|line| line.trim().to_owned())
        .collect();

    // The first paragraph is the description; the rest is for people reading the code.
    let first: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .skip_while(|line| line.is_empty())
        .take_while(|line| !line.is_empty())
        .collect();

    (!first.is_empty()).then(|| first.join(" "))
}

pub fn strip_docs(attrs: &mut Vec<Attribute>) {
    attrs.retain(|attr| !attr.path().is_ident("doc"));
}

/// The middleware list, as code building `Vec<Arc<dyn Middleware>>`.
pub fn middleware(exprs: &[Expr]) -> TokenStream {
    quote! {
        ::std::vec![#(::std::sync::Arc::new(#exprs) as ::std::sync::Arc<dyn ::tempcord::Middleware>),*]
    }
}

pub fn parse_list(meta: &ParseNestedMeta<'_>) -> syn::Result<Vec<Expr>> {
    let array: ExprArray = meta.value()?.parse()?;
    Ok(array.elems.into_iter().collect())
}

/// `ModerationCommand` → `moderation`, `TempVoice` → `temp-voice`.
pub fn command_name(ident: &Ident) -> String {
    let name = ident.to_string();
    let name = name.strip_suffix("Command").filter(|s| !s.is_empty()).unwrap_or(&name);
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 {
                out.push('-');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

pub fn valid_name(name: &str) -> bool {
    (1..=32).contains(&name.chars().count())
        && name.chars().all(|c| c == '-' || c == '_' || c.is_alphanumeric())
        && name.to_lowercase() == name
}

pub fn check_name(name: &str, span: Span) -> syn::Result<()> {
    if valid_name(name) {
        return Ok(());
    }
    Err(syn::Error::new(
        span,
        format!("`{name}` isn't a valid Discord name: use 1 to 32 lowercase letters, digits, `-` or `_`"),
    ))
}

pub fn check_description(description: Option<&str>, span: Span, what: &str) -> syn::Result<String> {
    match description {
        Some(text) if (1..=100).contains(&text.chars().count()) => Ok(text.to_owned()),
        Some(text) => Err(syn::Error::new(
            span,
            format!("{what}'s description has {} characters; Discord allows 1 to 100", text.chars().count()),
        )),
        None => Err(syn::Error::new(
            span,
            format!("{what} needs a description: write a doc comment (on the `impl` block for subcommand commands) or `description = \"…\"`"),
        )),
    }
}

pub fn lit(value: &str) -> LitStr {
    LitStr::new(value, Span::call_site())
}

/// The last path segment's name: `Inject` for `tempcord::Inject<T>`.
pub fn type_name(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(path) => path.path.segments.last().map(|s| s.ident.to_string()),
        Type::Reference(reference) => type_name(&reference.elem),
        _ => None,
    }
}

/// `T` in `Option<T>`.
pub fn option_inner(ty: &Type) -> Option<&Type> {
    let Type::Path(path) = ty else { return None };
    let segment = path.path.segments.last()?;
    if segment.ident != "Option" {
        return None;
    }
    let PathArguments::AngleBracketed(args) = &segment.arguments else {
        return None;
    };
    match args.args.first()? {
        GenericArgument::Type(inner) => Some(inner),
        _ => None,
    }
}

pub fn is_injected(ty: &Type) -> bool {
    !matches!(ty, Type::Reference(_))
        && matches!(type_name(ty).as_deref(), Some("Inject"))
}

/// A string written as `"key"` in an attribute: `#[button("a.{b}")]`.
pub fn parse_ids(input: syn::parse::ParseStream<'_>) -> syn::Result<Vec<LitStr>> {
    let mut ids = Vec::new();
    while input.peek(LitStr) {
        ids.push(input.parse()?);
        if input.peek(syn::Token![,]) {
            input.parse::<syn::Token![,]>()?;
        } else {
            break;
        }
    }
    Ok(ids)
}
