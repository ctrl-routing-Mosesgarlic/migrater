use std::collections::HashSet;

use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Error, Ident, LitBool, LitInt, Result, Token, braced, bracketed, parenthesized};

use crate::facade;

mod keyword {
    syn::custom_keyword!(create);
    syn::custom_keyword!(timestamps);
}

pub struct CreateTable {
    name: Ident,
    items: Vec<Item>,
}

enum Item {
    Column {
        name: Ident,
        ty: Ident,
        len: Option<LitInt>,
        modifiers: Vec<Modifier>,
    },
    Timestamps(Ident),
}

struct Modifier {
    name: Ident,
    value: Option<LitBool>,
}

impl Parse for CreateTable {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        input.parse::<keyword::create>()?;
        let name = input.parse()?;
        let body;
        braced!(body in input);
        let items = Punctuated::<Item, Token![,]>::parse_terminated(&body)?;
        Ok(Self {
            name,
            items: items.into_iter().collect(),
        })
    }
}

impl Parse for Item {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        if input.peek(keyword::timestamps) && !input.peek2(Token![:]) {
            return input.parse().map(Self::Timestamps);
        }
        let name = input.parse()?;
        input.parse::<Token![:]>()?;
        let ty = input.parse()?;
        let len = if input.peek(syn::token::Paren) {
            let inner;
            parenthesized!(inner in input);
            Some(inner.parse()?)
        } else {
            None
        };
        let modifiers = if input.peek(syn::token::Bracket) {
            let inner;
            bracketed!(inner in input);
            Punctuated::<Modifier, Token![,]>::parse_terminated(&inner)?
                .into_iter()
                .collect()
        } else {
            Vec::new()
        };
        Ok(Self::Column {
            name,
            ty,
            len,
            modifiers,
        })
    }
}

impl Parse for Modifier {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        // `default` is a plain identifier here, not a keyword.
        let name = input.parse()?;
        let value = if input.peek(syn::token::Paren) {
            let inner;
            parenthesized!(inner in input);
            Some(inner.parse()?)
        } else {
            None
        };
        Ok(Self { name, value })
    }
}

/// Expands to the public builder, so the macro has no second rule set.
pub fn expand(table: &CreateTable) -> Result<TokenStream> {
    let root = facade()?;
    let mut seen = HashSet::new();
    let mut calls = Vec::new();
    for item in &table.items {
        let names = match item {
            Item::Column { name, .. } => vec![(name.to_string(), name.span())],
            Item::Timestamps(token) => ["created_at", "updated_at"]
                .map(|name| (name.to_owned(), token.span()))
                .to_vec(),
        };
        for (name, span) in names {
            if !seen.insert(name.clone()) {
                return Err(Error::new(
                    span,
                    format!("column `{name}` is declared twice"),
                ));
            }
        }
        calls.push(match item {
            Item::Timestamps(_) => quote!(table.timestamps();),
            Item::Column {
                name,
                ty,
                len,
                modifiers,
            } => column(name, ty, len.as_ref(), modifiers)?,
        });
    }
    let name = table.name.to_string();
    Ok(quote! {
        #root::Schema::table(#name, |table: &mut #root::TableBuilder| { #(#calls)* })
    })
}

fn column(
    name: &Ident,
    ty: &Ident,
    len: Option<&LitInt>,
    modifiers: &[Modifier],
) -> Result<TokenStream> {
    let text = name.to_string();
    let mut call = match (ty.to_string().as_str(), len) {
        ("BigInt", None) => quote!(table.big_integer(#text)),
        ("Integer", None) => quote!(table.integer(#text)),
        ("Text", None) => quote!(table.text(#text)),
        ("Boolean", None) => quote!(table.boolean(#text)),
        ("Timestamp", None) => quote!(table.timestamp(#text)),
        ("String", None) => quote!(table.string(#text)),
        ("String", Some(len)) => quote!(table.varchar::<#len>(#text)),
        (_, Some(len)) => return Err(Error::new(len.span(), "only String takes a length")),
        _ => {
            return Err(Error::new(
                ty.span(),
                "unknown type; expected BigInt, Integer, String, Text, Boolean or Timestamp",
            ));
        }
    };
    for Modifier {
        name: modifier,
        value,
    } in modifiers
    {
        call = match (modifier.to_string().as_str(), value) {
            ("primary", None) => quote!(#call.primary()),
            ("auto_increment", None) if ty == "BigInt" || ty == "Integer" => {
                quote!(#call.auto_increment())
            }
            ("auto_increment", None) => {
                return Err(Error::new(
                    modifier.span(),
                    "auto_increment needs BigInt or Integer",
                ));
            }
            ("unique", None) => quote!(#call.unique()),
            ("required", None) => quote!(#call.not_null()),
            ("default", Some(value)) if ty == "Boolean" => quote!(#call.default(#value)),
            ("default", _) => {
                return Err(Error::new(
                    modifier.span(),
                    "default takes true or false on a Boolean column",
                ));
            }
            _ => {
                return Err(Error::new(
                    modifier.span(),
                    "unknown modifier; expected primary, auto_increment, unique, required or default(...)",
                ));
            }
        };
    }
    Ok(quote!(#call;))
}
