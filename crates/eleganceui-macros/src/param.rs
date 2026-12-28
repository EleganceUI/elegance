// #[derive(RouteParam)] on an enum of plain names: each variant is written in a URL as its name in kebab-case
// (`DateAdded` is `date-added`), or as `#[param("...")]` says.

use crate::derive::{no_generics, words};
use proc_macro2::TokenStream;
use quote::quote;
use std::collections::HashSet;
use syn::{Attribute, Data, DeriveInput, Fields, LitStr, Path, Variant};

pub fn expand(input: TokenStream) -> TokenStream {
    match expand_inner(input) {
        Ok(tokens) => tokens,
        Err(error) => error.to_compile_error(),
    }
}

fn expand_inner(input: TokenStream) -> syn::Result<TokenStream> {
    let input: DeriveInput = syn::parse2(input)?;
    let Data::Enum(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "`#[derive(RouteParam)]` works on enums; another type has it with `FromStr` and `Display`",
        ));
    };

    no_generics(&input, "RouteParam")?;

    let name = &input.ident;
    let krate = crate_path(&input.attrs)?;
    let mut seen = HashSet::new();
    let mut variants = Vec::new();
    let mut params = Vec::new();

    for variant in &data.variants {
        if !matches!(variant.fields, Fields::Unit) {
            return Err(syn::Error::new_spanned(
                variant,
                "`#[derive(RouteParam)]` works on variants without fields",
            ));
        }

        let param = param_of(variant)?;

        if !seen.insert(param.clone()) {
            return Err(syn::Error::new_spanned(
                variant,
                format!("another variant is written as `{param}` too"),
            ));
        }

        variants.push(&variant.ident);
        params.push(param);
    }

    Ok(quote! {
        impl #krate::RouteParam for #name {
            fn from_param(value: &str) -> ::core::option::Option<Self> {
                match value {
                    #(#params => ::core::option::Option::Some(Self::#variants),)*
                    _ => ::core::option::Option::None,
                }
            }

            fn to_param(&self) -> ::std::string::String {
                let param: &str = match self {
                    #(Self::#variants => #params,)*
                };

                ::std::string::String::from(param)
            }
        }
    })
}

/// What `variant` is written as.
fn param_of(variant: &Variant) -> syn::Result<String> {
    for attribute in &variant.attrs {
        if attribute.path().is_ident("param") {
            let written: LitStr = attribute.parse_args()?;

            if written.value().is_empty() {
                return Err(syn::Error::new_spanned(
                    written,
                    "a parameter of a URL cannot be empty",
                ));
            }

            return Ok(written.value());
        }
    }

    Ok(words(&variant.ident, '-'))
}

/// The crate the names are taken from, which `#[route_crate(..)]` says where it is not `eleganceui`.
fn crate_path(attributes: &[Attribute]) -> syn::Result<TokenStream> {
    for attribute in attributes {
        if attribute.path().is_ident("route_crate") {
            let path: Path = attribute.parse_args()?;

            return Ok(quote!(#path));
        }
    }

    Ok(quote!(::eleganceui))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variant_is_written_in_kebab_case_or_as_it_says() {
        let made = expand(quote! {
            enum Sort {
                DateAdded,
                #[param("az")]
                Name,
            }
        })
        .to_string();

        assert!(made.contains("\"date-added\""), "{made}");
        assert!(made.contains("\"az\""), "{made}");
        assert!(!made.contains("compile_error"), "{made}");
    }

    #[test]
    fn what_cannot_be_written_as_one_name_is_an_error() {
        let with_field = expand(quote!(
            enum Tab {
                Page(u32),
            }
        ));
        let twice = expand(quote!(
            enum Tab {
                #[param("same")]
                One,
                Same,
            }
        ));

        assert!(with_field.to_string().contains("without fields"));
        assert!(twice.to_string().contains("written as"));
    }
}
