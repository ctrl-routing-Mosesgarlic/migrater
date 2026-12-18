//! Resolves the facade's path in the calling crate (M4).
/// The facade's path in the calling crate, even if the caller renamed it.
pub(crate) fn facade() -> syn::Result<proc_macro2::TokenStream> {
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
