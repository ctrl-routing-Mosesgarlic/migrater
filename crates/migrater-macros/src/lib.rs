//! All procedural macros. Expansion only names paths in the `migrater` facade.
mod facade;
mod meta;
mod schema;

use facade::facade;

use proc_macro::TokenStream;
use syn::{DeriveInput, parse_macro_input};

/// `#[derive(Migration)]` followed by `#[migration(version = ...)]`.
#[proc_macro_derive(Migration, attributes(migration))]
pub fn derive_migration(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    meta::from_derive(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// `#[migrater::migration(version = ...)]` on a type.
#[proc_macro_attribute]
pub fn migration(args: TokenStream, item: TokenStream) -> TokenStream {
    let args = parse_macro_input!(args as meta::Args);
    let item = parse_macro_input!(item as DeriveInput);
    meta::from_attribute(args, &item)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// `schema! { create users { ... } }`, a typed `Operation`.
#[proc_macro]
pub fn schema(input: TokenStream) -> TokenStream {
    let table = parse_macro_input!(input as schema::CreateTable);
    schema::expand(&table)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
