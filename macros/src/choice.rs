use proc_macro2::TokenStream;
use quote::quote;
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Fields, LitStr};

/// `#[derive(Choice)]`: unit variants become fixed choices. People see the name; the handler
/// gets the variant back.
///
/// ```ignore
/// #[derive(Choice)]
/// enum RoomKind {
///     #[choice(name = "Стандарт")]
///     Default,
///     #[choice(name = "Турнір", value = "tournament")]
///     Tournament,
/// }
/// ```
pub fn expand(item: TokenStream) -> syn::Result<TokenStream> {
    let input: DeriveInput = syn::parse2(item)?;
    let ident = &input.ident;
    let Data::Enum(data) = &input.data else {
        return Err(syn::Error::new(input.span(), "`Choice` is derived on an enum"));
    };
    if data.variants.len() > 25 {
        return Err(syn::Error::new(input.span(), "Discord allows at most 25 choices"));
    }

    let mut names = Vec::new();
    let mut values = Vec::new();
    let mut variants = Vec::new();

    for variant in &data.variants {
        if !matches!(variant.fields, Fields::Unit) {
            return Err(syn::Error::new(variant.span(), "choices are unit variants"));
        }

        let mut name = None;
        let mut value = None;
        for attr in variant.attrs.iter().filter(|attr| attr.path().is_ident("choice")) {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("name") {
                    name = Some(meta.value()?.parse::<LitStr>()?.value());
                } else if meta.path.is_ident("value") {
                    value = Some(meta.value()?.parse::<LitStr>()?.value());
                } else {
                    return Err(meta.error("expected `name` or `value`"));
                }
                Ok(())
            })?;
        }

        let variant_ident = &variant.ident;
        names.push(name.unwrap_or_else(|| variant_ident.to_string()));
        values.push(value.unwrap_or_else(|| snake(&variant_ident.to_string())));
        variants.push(variant_ident.clone());
    }

    Ok(quote! {
        impl ::tempcord::FromOption for #ident {
            const KIND: ::tempcord::__private::serenity::all::CommandOptionType =
                ::tempcord::__private::serenity::all::CommandOptionType::String;

            fn choices() -> ::std::vec::Vec<(::std::string::String, ::tempcord::__private::serde_json::Value)> {
                ::std::vec![#((
                    ::std::string::String::from(#names),
                    ::tempcord::__private::serde_json::Value::from(#values),
                )),*]
            }

            fn from_value(value: &::tempcord::__private::serenity::all::ResolvedValue<'_>) -> ::core::option::Option<Self> {
                let value = <::std::string::String as ::tempcord::FromOption>::from_value(value)?;
                match value.as_str() {
                    #(#values => ::core::option::Option::Some(Self::#variants),)*
                    _ => ::core::option::Option::None,
                }
            }
        }
    })
}

fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push('_');
        }
        out.extend(c.to_lowercase());
    }
    out
}
