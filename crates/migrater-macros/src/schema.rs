use std::collections::HashSet;

use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Error, Ident, LitBool, LitInt, LitStr, Result, Token, braced, bracketed, parenthesized};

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
        sizes: Vec<LitInt>,
        modifiers: Vec<Modifier>,
    },
    Timestamps(Ident),
}

struct Modifier {
    name: Ident,
    value: Option<Value>,
}

/// What a modifier takes in parentheses.
enum Value {
    Literal(TokenStream),
    /// `now`, `cascade`, `set_null` and the like.
    Word(Ident),
    /// `table.column`.
    Column(Ident, Ident),
}

impl Parse for Value {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let next = input.lookahead1();
        if next.peek(LitBool) {
            let value: LitBool = input.parse()?;
            Ok(Self::Literal(quote!(#value)))
        } else if next.peek(LitStr) {
            let value: LitStr = input.parse()?;
            Ok(Self::Literal(quote!(#value)))
        } else if next.peek(LitInt) || next.peek(Token![-]) {
            let sign: Option<Token![-]> = input.parse()?;
            let value: LitInt = input.parse()?;
            Ok(Self::Literal(quote!(#sign #value)))
        } else if next.peek(Ident) {
            let word = input.parse()?;
            if input.parse::<Option<Token![.]>>()?.is_some() {
                Ok(Self::Column(word, input.parse()?))
            } else {
                Ok(Self::Word(word))
            }
        } else {
            Err(next.error())
        }
    }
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
        let sizes = if input.peek(syn::token::Paren) {
            let inner;
            parenthesized!(inner in input);
            Punctuated::<LitInt, Token![,]>::parse_terminated(&inner)?
                .into_iter()
                .collect()
        } else {
            Vec::new()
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
            sizes,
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
                sizes,
                modifiers,
            } => column(name, ty, sizes, modifiers)?,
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
    sizes: &[LitInt],
    modifiers: &[Modifier],
) -> Result<TokenStream> {
    let root = facade()?;
    let text = name.to_string();
    let mut call = match (ty.to_string().as_str(), sizes) {
        ("BigInt", []) => quote!(table.big_integer(#text)),
        ("Integer", []) => quote!(table.integer(#text)),
        ("Text", []) => quote!(table.text(#text)),
        ("Boolean", []) => quote!(table.boolean(#text)),
        ("Timestamp", []) => quote!(table.timestamp(#text)),
        ("Date", []) => quote!(table.date(#text)),
        ("Uuid", []) => quote!(table.uuid(#text)),
        ("Json", []) => quote!(table.json(#text)),
        ("Binary", []) => quote!(table.binary(#text)),
        ("String", []) => quote!(table.string(#text)),
        ("String", [len]) => quote!(table.varchar::<#len>(#text)),
        ("Decimal", [precision, scale]) => quote!(table.decimal(#text, #precision, #scale)),
        ("Decimal", _) => {
            return Err(Error::new(
                ty.span(),
                "Decimal takes a precision and a scale, such as Decimal(10, 2)",
            ));
        }
        (
            "BigInt" | "Integer" | "Text" | "Boolean" | "Timestamp" | "Date" | "Uuid" | "Json"
            | "Binary" | "String",
            [first, ..],
        ) => {
            return Err(Error::new(
                first.span(),
                "only String takes a length, and only one",
            ));
        }
        _ => {
            return Err(Error::new(
                ty.span(),
                "unknown type; expected BigInt, Integer, Decimal, String, Text, Boolean, Timestamp, Date, Uuid, Json or Binary",
            ));
        }
    };
    let mut references = false;
    for Modifier {
        name: modifier,
        value,
    } in modifiers
    {
        let wrong = |message: &str| Err(Error::new(modifier.span(), message));
        call = match (modifier.to_string().as_str(), value) {
            ("primary", None) => quote!(#call.primary()),
            ("auto_increment", None) if ty == "BigInt" || ty == "Integer" => {
                quote!(#call.auto_increment())
            }
            ("auto_increment", None) => return wrong("auto_increment needs BigInt or Integer"),
            ("unique", None) => quote!(#call.unique()),
            ("required", None) => quote!(#call.not_null()),
            ("nullable", None) => quote!(#call.nullable()),
            ("default", Some(Value::Literal(value))) => quote!(#call.default(#value)),
            ("default", Some(Value::Word(word))) if word == "now" => {
                quote!(#call.default(#root::DefaultValue::CurrentTimestamp))
            }
            ("default", _) => {
                return wrong("default takes true, false, a whole number, \"text\" or now");
            }
            ("references", Some(Value::Column(table, column))) => {
                references = true;
                let (table, column) = (table.to_string(), column.to_string());
                quote!(#call.references(#table, #column))
            }
            ("references", _) => return wrong("references takes table.column"),
            ("on_delete" | "on_update", _) if !references => {
                return wrong("write references(table.column) before on_delete and on_update");
            }
            ("on_delete", Some(Value::Word(word))) => {
                let action = action(word)?;
                quote!(#call.on_delete(#root::ForeignKeyAction::#action))
            }
            ("on_update", Some(Value::Word(word))) => {
                let action = action(word)?;
                quote!(#call.on_update(#root::ForeignKeyAction::#action))
            }
            _ => {
                return wrong(
                    "unknown modifier; expected primary, auto_increment, unique, required, nullable, default(...), references(table.column), on_delete(...) or on_update(...)",
                );
            }
        };
    }
    Ok(quote!(#call;))
}

fn action(word: &Ident) -> Result<Ident> {
    let name = match word.to_string().as_str() {
        "cascade" => "Cascade",
        "restrict" => "Restrict",
        "set_null" => "SetNull",
        "set_default" => "SetDefault",
        "no_action" => "NoAction",
        _ => {
            return Err(Error::new(
                word.span(),
                "expected cascade, restrict, set_null, set_default or no_action",
            ));
        }
    };
    Ok(Ident::new(name, word.span()))
}
