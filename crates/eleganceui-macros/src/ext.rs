//! The derives of the extension traits.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Fields, Type};

/// Whether `ty` is written as `name`, with any path before it.
pub(crate) fn is_type(ty: &Type, name: &str) -> bool {
    let Type::Path(path) = ty else { return false };

    path.qself.is_none()
        && path
            .path
            .segments
            .last()
            .is_some_and(|last| last.ident == name && last.arguments.is_none())
}

/// The implementation of `ChildrenExt` for `target`, which puts the block in its field `children`.
pub(crate) fn children_impl(
    generics: &TokenStream,
    target: &TokenStream,
    where_clause: &TokenStream,
) -> TokenStream {
    quote! {
        impl #generics ::eleganceui::ChildrenExt for #target #where_clause {
            fn children(mut self, children: ::eleganceui::Children) -> Self {
                self.children = children;
                self
            }
        }
    }
}

/// `#[derive(ChildrenExt)]`.
pub fn derive_children(input: TokenStream) -> TokenStream {
    children(input).unwrap_or_else(|error| error.to_compile_error())
}

fn children(input: TokenStream) -> syn::Result<TokenStream> {
    let input: DeriveInput = syn::parse2(input)?;
    let has_children = matches!(&input.data, syn::Data::Struct(data)
    if matches!(&data.fields, Fields::Named(fields) if fields.named.iter().any(|field| {
        field.ident.as_ref().is_some_and(|name| name == "children")
            && is_type(&field.ty, "Children")
    })));

    if !has_children {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "#[derive(ChildrenExt)] needs a struct with a field `children: Children`, which takes the block",
        ));
    }

    let name = &input.ident;
    let (generics, arguments, where_clause) = input.generics.split_for_impl();

    Ok(children_impl(
        &quote!(#generics),
        &quote!(#name #arguments),
        &quote!(#where_clause),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_struct_takes_a_block_in_its_field_children() {
        let out = derive_children(quote! {
            struct Panel<T: Clone = i32> { title: T, children: eleganceui::Children }
        })
        .to_string();

        assert!(
            out.contains("impl < T : Clone > :: eleganceui :: ChildrenExt for Panel < T >"),
            "{out}"
        );
    }

    #[test]
    fn a_struct_with_nowhere_to_put_a_block_is_an_error() {
        for input in [
            quote!(
                struct Panel;
            ),
            quote!(
                struct Panel {
                    children: Vec<View>,
                }
            ),
            quote!(
                struct Panel {
                    rows: Children,
                }
            ),
            quote!(
                enum Panel {
                    A,
                }
            ),
        ] {
            let out = derive_children(input.clone()).to_string();

            assert!(out.contains("compile_error"), "{input}: {out}");
        }
    }
}
