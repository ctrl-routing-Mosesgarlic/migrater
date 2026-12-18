//! All procedural macros. Expansion only names paths in the `migrater` facade.
mod meta;
mod schema;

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

/// The facade's path in the calling crate, even if the caller renamed it.
fn facade() -> syn::Result<proc_macro2::TokenStream> {
    use proc_macro_crate::{FoundCrate, crate_name};
    match crate_name("migrater") {
        // `extern crate self as migrater` in the facade makes this resolve.
        Ok(FoundCrate::Itself) => Ok(quote::quote!(::migrater)),
        Ok(FoundCrate::Name(name)) => {
            let name = syn::Ident::new(&name, proc_macro2::Span::call_site());
            Ok(quote::quote!(::#name))
        }
        Err(error) => Err(syn::Error::new(proc_macro2::Span::call_site(), error)),
    }
}
