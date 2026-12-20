use proc_macro::TokenStream;
use proc_macro2::TokenStream as Tokens;
use quote::quote;
use syn::spanned::Spanned;
use syn::{
    Expr, Field, Fields, GenericArgument, ItemStruct, LitStr, PathArguments, Type,
    parse_macro_input,
};

mod exactly_one;

#[proc_macro]
pub fn exactly_one(input: TokenStream) -> TokenStream {
    exactly_one::expand(&parse_macro_input!(input as exactly_one::ExactlyOne)).into()
}

#[proc_macro_attribute]
pub fn settings(arguments: TokenStream, item: TokenStream) -> TokenStream {
    let mut prefix = String::new();
    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("prefix") {
            prefix = meta.value()?.parse::<LitStr>()?.value();
            Ok(())
        } else {
            Err(meta.error("settings takes `prefix`"))
        }
    });
    parse_macro_input!(arguments with parser);
    let mut item = parse_macro_input!(item as ItemStruct);
    settings_impl(&mut item, &prefix)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

struct Setting {
    name: LitStr,
    default: Option<Expr>,
}

fn setting(field: &Field, prefix: &str) -> syn::Result<Setting> {
    let mut name = None;
    let mut no_prefix = false;
    let mut default = None;
    for attribute in field
        .attrs
        .iter()
        .filter(|attribute| attribute.path().is_ident("setting"))
    {
        attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("name") {
                name = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            } else if meta.path.is_ident("no_prefix") {
                no_prefix = true;
                Ok(())
            } else if meta.path.is_ident("default") {
                default = Some(meta.value()?.parse::<Expr>()?);
                Ok(())
            } else {
                Err(meta.error("a setting takes `name`, `no_prefix` and `default`"))
            }
        })?;
    }
    let name = match (name, &field.ident) {
        (Some(name), _) => name,
        (None, Some(ident)) => ident.to_string().to_uppercase(),
        (None, None) => return Err(syn::Error::new(field.span(), "a setting needs a name")),
    };
    let prefix = if no_prefix { "" } else { prefix };
    Ok(Setting {
        name: LitStr::new(&format!("{prefix}{name}"), field.span()),
        default,
    })
}

fn optional(ty: &Type) -> Option<&Type> {
    let Type::Path(path) = ty else {
        return None;
    };
    let segment = path.path.segments.last()?;
    if path.qself.is_some() || segment.ident != "Option" {
        return None;
    }
    let PathArguments::AngleBracketed(arguments) = &segment.arguments else {
        return None;
    };
    match arguments.args.first() {
        Some(GenericArgument::Type(inner)) if arguments.args.len() == 1 => Some(inner),
        _ => None,
    }
}

fn value(ty: &Type, default: Option<&Expr>) -> syn::Result<Tokens> {
    let error = quote!(::metis_gateway_config::SettingError);
    let parse = |target: &Type| {
        quote!(value.parse::<#target>().map_err(|reason| #error::Invalid {
            name,
            reason: ::std::string::ToString::to_string(&reason),
        })?)
    };
    let (unset, set) = match (optional(ty), default) {
        (Some(_), Some(default)) => {
            return Err(syn::Error::new(
                default.span(),
                "an optional setting takes no `default`",
            ));
        }
        (Some(inner), None) => {
            let parsed = parse(inner);
            (
                quote!(::std::option::Option::None),
                quote!(::std::option::Option::Some(#parsed)),
            )
        }
        (None, Some(default)) => (quote!(#default), parse(ty)),
        (None, None) => (
            quote!(return ::std::result::Result::Err(#error::Missing { name })),
            parse(ty),
        ),
    };
    Ok(quote!(match vars
        .get(name)
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
    {
        ::std::option::Option::None => #unset,
        ::std::option::Option::Some(value) => #set,
    }))
}

fn settings_impl(item: &mut ItemStruct, prefix: &str) -> syn::Result<Tokens> {
    let Fields::Named(fields) = &mut item.fields else {
        return Err(syn::Error::new(
            item.span(),
            "settings apply only to structs with named fields",
        ));
    };
    let mut values = Vec::new();
    let mut names = Vec::new();
    for field in &mut fields.named {
        let found = setting(field, prefix)?;
        field
            .attrs
            .retain(|attribute| !attribute.path().is_ident("setting"));
        let ident = &field.ident;
        let name = &found.name;
        let value = value(&field.ty, found.default.as_ref())?;
        values.push(quote!(#ident: {
            let name: &'static str = #name;
            #value
        }));
        names.push(quote!(#name));
    }
    let error = quote!(::metis_gateway_config::SettingError);
    let ident = &item.ident;
    let (generics, arguments, bounds) = item.generics.split_for_impl();
    Ok(quote! {
        #item

        impl #generics #ident #arguments #bounds {
            pub fn from_vars<S: ::std::hash::BuildHasher>(
                vars: &::std::collections::HashMap<::std::string::String, ::std::string::String, S>,
            ) -> ::std::result::Result<Self, #error> {
                ::std::result::Result::Ok(Self { #(#values),* })
            }

            pub fn load(
                vars: impl ::std::iter::IntoIterator<
                    Item = (::std::string::String, ::std::string::String),
                >,
            ) -> ::std::result::Result<Self, #error> {
                let vars: ::std::collections::HashMap<::std::string::String, ::std::string::String> =
                    vars.into_iter().collect();
                Self::from_vars(&vars)
            }

            #[must_use]
            pub fn names() -> ::std::vec::Vec<&'static str> {
                ::std::vec![#(#names),*]
            }
        }
    })
}
