use proc_macro2::{Span, TokenStream as Tokens};
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Field, Fields, GenericParam, Ident, LitStr, parse_quote};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    Plain,
    Redacted,
    Skipped,
}

fn shown(field: &Field) -> syn::Result<Shown> {
    let mut shown = Shown::Plain;
    for attribute in field
        .attrs
        .iter()
        .filter(|attribute| attribute.path().is_ident("debug"))
    {
        attribute.parse_nested_meta(|meta| {
            let chosen = if meta.path.is_ident("skip") {
                Shown::Skipped
            } else if meta.path.is_ident("redact") {
                Shown::Redacted
            } else {
                return Err(meta.error("debug takes `skip` or `redact`"));
            };
            if shown != Shown::Plain && shown != chosen {
                return Err(meta.error("a field is either skipped or redacted"));
            }
            shown = chosen;
            Ok(())
        })?;
    }
    Ok(shown)
}

fn arm(path: &Tokens, name: &Ident, fields: &Fields) -> syn::Result<Tokens> {
    let label = LitStr::new(&name.to_string(), name.span());
    let mut bindings = Vec::new();
    let mut calls = Vec::new();
    let mut skipped = false;
    for (index, field) in fields.iter().enumerate() {
        let binding = format_ident!("__field_{index}", span = Span::mixed_site());
        let shown = shown(field)?;
        bindings.push((
            field.ident.clone(),
            if shown == Shown::Plain {
                quote!(#binding)
            } else {
                quote!(_)
            },
        ));
        let value = match shown {
            Shown::Plain => quote!(#binding),
            Shown::Redacted => quote!(&::core::format_args!("<redacted>")),
            Shown::Skipped => {
                skipped = true;
                continue;
            }
        };
        calls.push(field.ident.as_ref().map_or_else(
            || quote!(.field(#value)),
            |ident| {
                let text = ident.to_string();
                let key = LitStr::new(text.strip_prefix("r#").unwrap_or(&text), ident.span());
                quote!(.field(#key, #value))
            },
        ));
    }
    let finish = if skipped {
        quote!(.finish_non_exhaustive())
    } else {
        quote!(.finish())
    };
    Ok(match fields {
        Fields::Named(_) => {
            let pattern = bindings
                .iter()
                .map(|(ident, binding)| quote!(#ident: #binding));
            quote!(#path { #(#pattern),* } => f.debug_struct(#label) #(#calls)* #finish,)
        }
        Fields::Unnamed(_) => {
            let pattern = bindings.iter().map(|(_, binding)| binding);
            quote!(#path ( #(#pattern),* ) => f.debug_tuple(#label) #(#calls)* #finish,)
        }
        Fields::Unit => quote!(#path => f.write_str(#label),),
    })
}

fn name_only(input: &DeriveInput) -> syn::Result<bool> {
    let mut name_only = false;
    for attribute in input
        .attrs
        .iter()
        .filter(|attribute| attribute.path().is_ident("debug"))
    {
        attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("name_only") {
                name_only = true;
                Ok(())
            } else {
                Err(meta.error("debug on a type takes `name_only`"))
            }
        })?;
    }
    Ok(name_only)
}

fn fields(input: &DeriveInput) -> Vec<&Field> {
    match &input.data {
        Data::Struct(data) => data.fields.iter().collect(),
        Data::Enum(data) => data
            .variants
            .iter()
            .flat_map(|variant| &variant.fields)
            .collect(),
        Data::Union(data) => data.fields.named.iter().collect(),
    }
}

fn names(input: &DeriveInput) -> syn::Result<Tokens> {
    if let Some(attribute) = fields(input)
        .into_iter()
        .flat_map(|field| &field.attrs)
        .find(|attribute| attribute.path().is_ident("debug"))
    {
        return Err(syn::Error::new(
            attribute.span(),
            "a name_only type prints no field, so no field takes `debug`",
        ));
    }
    if let Data::Enum(data) = &input.data {
        let arms = data.variants.iter().map(|variant| {
            let name = &variant.ident;
            let label = LitStr::new(&name.to_string(), name.span());
            quote!(Self::#name { .. } => f.write_str(#label),)
        });
        return Ok(if data.variants.is_empty() {
            quote!(match *self {})
        } else {
            quote!(match self { #(#arms)* })
        });
    }
    let label = LitStr::new(&input.ident.to_string(), input.ident.span());
    Ok(quote!(f.write_str(#label)))
}

fn fields_shown(input: &DeriveInput) -> syn::Result<Tokens> {
    let ident = &input.ident;
    let arms = match &input.data {
        Data::Struct(data) => vec![arm(&quote!(Self), ident, &data.fields)?],
        Data::Enum(data) => data
            .variants
            .iter()
            .map(|variant| {
                let name = &variant.ident;
                arm(&quote!(Self::#name), name, &variant.fields)
            })
            .collect::<syn::Result<_>>()?,
        Data::Union(_) => Vec::new(),
    };
    Ok(if arms.is_empty() {
        quote!(match *self {})
    } else {
        quote!(match self { #(#arms)* })
    })
}

pub fn expand(input: &DeriveInput) -> syn::Result<Tokens> {
    if matches!(input.data, Data::Union(_)) {
        return Err(syn::Error::new(
            input.span(),
            "DebugCustom applies to structs and enums",
        ));
    }
    let name_only = name_only(input)?;
    let body = if name_only {
        names(input)?
    } else {
        fields_shown(input)?
    };
    let mut generics = input.generics.clone();
    if !name_only {
        let bounded: Vec<Ident> = generics
            .params
            .iter()
            .filter_map(|param| match param {
                GenericParam::Type(param) => Some(param.ident.clone()),
                _ => None,
            })
            .collect();
        let clause = generics.make_where_clause();
        for param in bounded {
            clause
                .predicates
                .push(parse_quote!(#param: ::core::fmt::Debug));
        }
    }
    let ident = &input.ident;
    let (generics, arguments, bounds) = generics.split_for_impl();
    Ok(quote! {
        impl #generics ::core::fmt::Debug for #ident #arguments #bounds {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                #body
            }
        }
    })
}
