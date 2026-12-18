use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{DeriveInput, Error, Ident, LitBool, LitInt, LitStr, Result, Token, bracketed};

use crate::facade;

/// One parser for both macro forms, so they cannot drift apart.
#[derive(Default)]
pub struct Args {
    version: Option<LitInt>,
    name: Option<LitStr>,
    depends_on: Option<Vec<LitStr>>,
    priority: Option<LitInt>,
    transactional: Option<LitBool>,
    draft: Option<LitBool>,
    irreversible: Option<LitStr>,
    revision: Option<LitStr>,
}

impl Parse for Args {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut args = Self::default();
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            input.parse::<Token![=]>()?;
            match key.to_string().as_str() {
                "version" => set(&mut args.version, &key, input.parse()?)?,
                "name" => set(&mut args.name, &key, input.parse()?)?,
                "depends_on" => set(&mut args.depends_on, &key, names(input)?)?,
                "priority" => set(&mut args.priority, &key, input.parse()?)?,
                "transactional" => set(&mut args.transactional, &key, input.parse()?)?,
                "draft" => set(&mut args.draft, &key, input.parse()?)?,
                "irreversible" => set(&mut args.irreversible, &key, input.parse()?)?,
                "revision" => set(&mut args.revision, &key, input.parse()?)?,
                _ => {
                    return Err(Error::new(
                        key.span(),
                        "unknown key; expected version, name, depends_on, priority, transactional, draft, irreversible or revision",
                    ));
                }
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(args)
    }
}

fn set<T>(slot: &mut Option<T>, key: &Ident, value: T) -> Result<()> {
    match slot.replace(value) {
        None => Ok(()),
        Some(_) => Err(Error::new(key.span(), format!("`{key}` is set twice"))),
    }
}

/// `"users"` or `["users", "roles"]`.
fn names(input: ParseStream<'_>) -> Result<Vec<LitStr>> {
    if input.peek(LitStr) {
        return Ok(vec![input.parse()?]);
    }
    let list;
    bracketed!(list in input);
    Ok(Punctuated::<LitStr, Token![,]>::parse_terminated(&list)?
        .into_iter()
        .collect())
}

pub fn from_derive(item: &DeriveInput) -> Result<TokenStream> {
    let mut found = item
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("migration"));
    let Some(attr) = found.next() else {
        return Err(Error::new(
            item.ident.span(),
            "add #[migration(version = YYYYMMDDHHMMSS)] below the derive",
        ));
    };
    if let Some(second) = found.next() {
        return Err(Error::new_spanned(
            second,
            "only one #[migration(...)] is allowed",
        ));
    }
    expand(attr.parse_args()?, item)
}

pub fn from_attribute(args: Args, item: &DeriveInput) -> Result<TokenStream> {
    if let Some(attr) = item.attrs.iter().find(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "migration")
    }) {
        return Err(Error::new_spanned(
            attr,
            "use the derive or the attribute, not both",
        ));
    }
    let implementation = expand(args, item)?;
    Ok(quote!(#item #implementation))
}

fn expand(args: Args, item: &DeriveInput) -> Result<TokenStream> {
    let root = facade()?;
    let ident = &item.ident;
    let version = args
        .version
        .ok_or_else(|| Error::new(ident.span(), "`version` is required"))?;
    let raw: u64 = version.base10_parse()?;
    if !is_timestamp(raw) {
        return Err(Error::new(
            version.span(),
            "version must be a UTC timestamp of 14 digits, YYYYMMDDHHMMSS",
        ));
    }
    let name = args
        .name
        .map_or_else(|| snake_case(&ident.to_string()), |name| name.value());
    let depends_on = args.depends_on.unwrap_or_default();
    let priority = args
        .priority
        .map_or_else(|| quote!(0), |priority| quote!(#priority));
    let mode = match args.transactional.map(|flag| flag.value) {
        Some(true) => quote!(Required),
        Some(false) => quote!(Disabled),
        None => quote!(Preferred),
    };
    let draft = args.draft.is_some_and(|flag| flag.value);
    let irreversible = match args.irreversible {
        Some(reason) if reason.value().trim().is_empty() => {
            return Err(Error::new(
                reason.span(),
                "say why the migration cannot be reversed",
            ));
        }
        Some(reason) => quote!(::core::option::Option::Some(::std::string::String::from(#reason))),
        None => quote!(::core::option::Option::None),
    };
    let revision = match args.revision {
        Some(revision) if revision.value().trim().is_empty() => {
            return Err(Error::new(
                revision.span(),
                "a revision must not be empty; bump it whenever the native code changes",
            ));
        }
        Some(revision) => {
            quote!(::core::option::Option::Some(::std::string::String::from(#revision)))
        }
        None => quote!(::core::option::Option::None),
    };
    let (impl_generics, type_generics, where_clause) = item.generics.split_for_impl();
    Ok(quote! {
        impl #impl_generics #root::Migration for #ident #type_generics #where_clause {
            fn meta(&self) -> #root::Result<#root::MigrationMeta> {
                ::core::result::Result::Ok(#root::MigrationMeta {
                    version: #root::Version::new(#raw)?,
                    name: ::std::string::String::from(#name),
                    depends_on: ::std::vec![#(::std::string::String::from(#depends_on)),*],
                    priority: #priority,
                    transaction: #root::TransactionMode::#mode,
                    draft: #draft,
                    irreversible: #irreversible,
                    revision: #revision,
                    backends: ::std::vec::Vec::new(),
                })
            }
        }
    })
}

/// A cheap shape check for a good span. `Version::new` stays the authority.
fn is_timestamp(raw: u64) -> bool {
    (19_700_101_000_000..=99_991_231_235_959).contains(&raw)
}

/// `CreateHTTPLogs` becomes `create_http_logs`.
fn snake_case(ident: &str) -> String {
    let chars: Vec<char> = ident.chars().collect();
    let mut out = String::with_capacity(ident.len() + 4);
    for (index, &current) in chars.iter().enumerate() {
        let after_lower = index > 0 && !chars[index - 1].is_uppercase();
        let before_lower = chars.get(index + 1).is_some_and(|next| next.is_lowercase());
        if current.is_uppercase()
            && index > 0
            && (after_lower || before_lower)
            && !out.ends_with('_')
        {
            out.push('_');
        }
        out.extend(current.to_lowercase());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::snake_case;

    #[test]
    fn names_follow_the_type() {
        assert_eq!(snake_case("CreateUsers"), "create_users");
        assert_eq!(snake_case("CreateHTTPLogs"), "create_http_logs");
        assert_eq!(snake_case("AddOAuth2Tokens"), "add_o_auth2_tokens");
    }
}
