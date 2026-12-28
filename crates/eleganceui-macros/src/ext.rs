//! The extension traits of views: the attribute that `elg-ui` defines a family of modifiers with, and the derives
//! that give them to components.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{DeriveInput, Fields, Ident, ItemTrait, Type};

/// `#[crate::modifier_family(add_layout)]` on `trait LayoutExt<Out = Self>` of `elg-ui`: who has the family.
///
/// The trait is implemented through one of its own, `HasLayout`, for the views of the framework and for the wrappers of
/// a component that has it. That each type meets only that implementation, whatever it lacks, is what lets the compiler
/// say in every case that the family is missing and how a component gets it.
pub fn modifier_family(hook: TokenStream, input: TokenStream) -> TokenStream {
    family_definition(hook, input).unwrap_or_else(|error| error.to_compile_error())
}

fn family_definition(hook: TokenStream, input: TokenStream) -> syn::Result<TokenStream> {
    let hook: Ident = syn::parse2(hook)?;
    let family: ItemTrait = syn::parse2(input)?;
    let name = &family.ident;
    let text = name.to_string();
    let has = format_ident!("Has{}", text.trim_end_matches("Ext"));
    let message = format!("`{{Self}}` does not have the modifiers of `{text}`");
    let note = format!(
        "a component has the modifiers it derives: `#[derive({text})]` for these, `#[derive(ViewExt)]` for all"
    );
    let modifier = quote!(impl crate::ext::ModifierFn);

    Ok(quote! {
        #[crate::dot_helpers]
        #family

        #[doc(hidden)]
        #[diagnostic::on_unimplemented(
            message = #message,
            label = "not a modifier of `{Self}`",
            note = #note
        )]
        pub trait #has<Out>: Sized {
            fn give(self, modifier: #modifier) -> Out;
        }

        impl<V: #has<Out>, Out> #name<Out> for V {
            fn #hook(self, modifier: #modifier) -> Out {
                self.give(modifier)
            }
        }

        impl<V: crate::ext::BasicView> #has<crate::View> for V {
            fn give(self, modifier: #modifier) -> crate::View {
                modifier(crate::IntoView::into_view(self))
            }
        }

        impl<C: #name<crate::ext::Modified<C>>> #has<Self> for crate::ext::Modified<C> {
            fn give(self, modifier: #modifier) -> Self {
                self.with(modifier)
            }
        }

        impl<C: #name<Out>, Out> #has<crate::ext::Placed<Out>> for crate::ext::Placed<C> {
            fn give(self, modifier: #modifier) -> crate::ext::Placed<Out> {
                self.map(|content| content.#hook(modifier))
            }
        }

        impl #has<Self> for crate::ext::ViewModifiers {
            fn give(mut self, modifier: #modifier) -> Self {
                self.push(modifier);

                self
            }
        }
    })
}

/// The families of modifiers, and the method that each is made of.
pub const FAMILIES: [(&str, &str); 10] = [
    ("LayoutExt", "add_layout"),
    ("StyleExt", "add_style"),
    ("TextExt", "add_text"),
    ("EventExt", "add_event"),
    ("OverlayExt", "add_overlay"),
    ("AnimationExt", "add_animation"),
    ("EnvironmentExt", "add_environment"),
    ("LifecycleExt", "add_lifecycle"),
    ("AccessibilityExt", "add_accessibility"),
    ("ModifierExt", "add_modifier"),
];

/// `#[derive(LayoutExt)]` and the others: the one family named `name`.
pub fn derive_family(name: &str, input: TokenStream) -> TokenStream {
    derive(input, |input| {
        let hook = FAMILIES
            .iter()
            .find(|(family, _)| *family == name)
            .map(|(_, hook)| *hook)
            .expect("a family");

        Ok(family_impl(input, name, hook))
    })
}

/// `#[derive(ViewExt)]`: every family.
pub fn derive_every_family(input: TokenStream) -> TokenStream {
    derive(input, |input| {
        Ok(FAMILIES
            .iter()
            .map(|(name, hook)| family_impl(input, name, hook))
            .collect())
    })
}

fn derive(
    input: TokenStream,
    make: impl FnOnce(&DeriveInput) -> syn::Result<TokenStream>,
) -> TokenStream {
    syn::parse2(input)
        .and_then(|input| make(&input))
        .unwrap_or_else(|error| error.to_compile_error())
}

/// The implementation of a family for a component: its modifiers go around it.
fn family_impl(input: &DeriveInput, family: &str, hook: &str) -> TokenStream {
    let private = quote!(::eleganceui::__private);
    let (family, hook) = (format_ident!("{family}"), format_ident!("{hook}"));
    let name = &input.ident;
    let (generics, arguments, where_clause) = input.generics.split_for_impl();
    let bounds = where_clause.map(|clause| &clause.predicates);

    quote! {
        impl #generics #private::#family<#private::Modified<Self>> for #name #arguments
        where
            Self: #private::IntoView,
            #bounds
        {
            fn #hook(self, modifier: impl #private::ModifierFn) -> #private::Modified<Self> {
                #private::Modified::new(self, modifier)
            }
        }
    }
}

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
    derive(input, children)
}

fn children(input: &DeriveInput) -> syn::Result<TokenStream> {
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
