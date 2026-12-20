use proc_macro::TokenStream;
use syn::{DeriveInput, ItemStruct, parse_macro_input};

mod debug_custom;
mod exactly_one;
mod settings;

#[proc_macro_derive(DebugCustom, attributes(debug))]
pub fn debug_custom(input: TokenStream) -> TokenStream {
    debug_custom::expand(&parse_macro_input!(input as DeriveInput))
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[proc_macro]
pub fn exactly_one(input: TokenStream) -> TokenStream {
    exactly_one::expand(&parse_macro_input!(input as exactly_one::ExactlyOne)).into()
}

#[proc_macro_attribute]
pub fn settings(arguments: TokenStream, item: TokenStream) -> TokenStream {
    settings::expand(arguments.into(), parse_macro_input!(item as ItemStruct))
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
