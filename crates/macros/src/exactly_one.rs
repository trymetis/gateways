use proc_macro2::TokenStream as Tokens;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{LitStr, Token, bracketed};

pub struct ExactlyOne {
    features: Vec<LitStr>,
    none: LitStr,
    many: LitStr,
}

impl Parse for ExactlyOne {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let listed;
        bracketed!(listed in input);
        let features = Punctuated::<LitStr, Token![,]>::parse_terminated(&listed)?
            .into_iter()
            .collect();
        input.parse::<Token![,]>()?;
        let none = input.parse()?;
        input.parse::<Token![,]>()?;
        let many = input.parse()?;
        input.parse::<Option<Token![,]>>()?;
        Ok(Self {
            features,
            none,
            many,
        })
    }
}

pub fn expand(checked: &ExactlyOne) -> Tokens {
    let ExactlyOne {
        features,
        none,
        many,
    } = checked;
    let pairs = features.iter().enumerate().flat_map(|(index, first)| {
        features[index + 1..]
            .iter()
            .map(move |second| quote!(all(feature = #first, feature = #second)))
    });
    quote! {
        #[cfg(not(any(#(feature = #features),*)))]
        ::core::compile_error!(#none);

        #[cfg(any(#(#pairs),*))]
        ::core::compile_error!(#many);
    }
}
