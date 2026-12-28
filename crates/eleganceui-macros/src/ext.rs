//! The extension traits of views: the attribute that `elg-ui` defines a family of modifiers with, and the derives
//! that give them to components.

use crate::methods::{Mode, helpers};
use proc_macro2::{Group, TokenStream, TokenTree};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::punctuated::Punctuated;
use syn::{Attribute, DeriveInput, Fields, FnArg, Ident, ItemTrait, Pat, Token, TraitItemFn, Type};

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
    let table = single_modifiers(&hook, &family);

    Ok(quote! {
        #table

        #[crate::dot_helpers]
        #family

        #[doc(hidden)]
        #[diagnostic::on_unimplemented(
            message = #message,
            label = "not a modifier of `{Self}`",
            note = #note,
            note = "a function gives every modifier to its callers where it returns `View`, not `impl IntoView`"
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

/// The macro that writes one modifier of a family for a component: what `#[ext(only(padding))]` is made of.
///
/// It has an arm for each modifier, which is a method that hands the modifiers of the component to the one of the family,
/// and what it does not know it hands to the macro of the next family.
fn single_modifiers(hook: &Ident, family: &ItemTrait) -> TokenStream {
    let methods: Vec<&TraitItemFn> = family
        .items
        .iter()
        .filter_map(|item| match item {
            syn::TraitItem::Fn(method) if method.sig.ident != *hook => Some(method),
            _ => None,
        })
        .collect();
    let named = |name: &str| methods.iter().find(|method| method.sig.ident == name);

    let arms = methods.iter().map(|method| {
        let name = &method.sig.ident;
        let text = name.to_string();

        // `.border(.accent, width: 2)` is a call of `border_with`, so the two come together.
        if let Some(plain) = text
            .strip_suffix("_with")
            .filter(|plain| named(plain).is_some())
        {
            let message = format!("`{text}` comes with `{plain}`: name that one");

            return quote! {
                ($slot:ident #name $rest:tt) => { ::core::compile_error!(#message); };
            };
        }

        let method = single_modifier(&family.ident, method);
        let with = named(&format!("{text}_with")).map(|with| single_modifier(&family.ident, with));

        quote! {
            ($slot:ident #name $rest:tt) => { #method #with };
        }
    });
    let table = table_name(&hook.to_string());

    quote! {
        #[doc(hidden)]
        #[macro_export]
        macro_rules! #table {
            #(#arms)*
            ($slot:ident $name:ident [$next:ident $($rest:ident)*]) => {
                $crate::$next! { $slot $name [$($rest)*] }
            };
            ($slot:ident $name:ident []) => {
                ::core::compile_error!(::core::concat!(
                    "`",
                    ::core::stringify!($name),
                    "` is not a modifier of a family: see `ViewExt` for those there are"
                ));
            };
        }
    }
}

/// The macro of the family that is made of `hook`: `__elg_only_layout` of `add_layout`.
fn table_name(hook: &str) -> Ident {
    format_ident!("__elg_only_{}", hook.trim_start_matches("add_"))
}

/// A modifier of a family as a method of a component, in the words of a `macro_rules!` whose `$slot` is the field
/// that it goes to.
fn single_modifier(family: &Ident, method: &TraitItemFn) -> TokenStream {
    let sig = &method.sig;
    let name = &sig.ident;
    let types: Vec<&Ident> = sig
        .generics
        .type_params()
        .map(|param| &param.ident)
        .collect();
    let args: Vec<&Ident> = sig
        .inputs
        .iter()
        .filter_map(|input| match input {
            FnArg::Typed(typed) => match typed.pat.as_ref() {
                Pat::Ident(pat) => Some(&pat.ident),
                _ => None,
            },
            FnArg::Receiver(_) => None,
        })
        .collect();
    let given = sig.inputs.iter().skip(1);
    let (generics, _, where_clause) = sig.generics.split_for_impl();
    let given_types = (!types.is_empty()).then(|| quote!(::<#(#types),*>));
    let visibility = syn::parse_quote!(pub);
    let dots = helpers(sig, &visibility, &[], Mode::Facade);
    let docs = format!("The modifier `{name}` of `{family}`.");

    let signature = from_outside(
        quote!(#generics (mut self, #(#given),*) -> Self #where_clause),
        &types,
    );
    let dots = from_outside(quote!(#(#dots)*), &types);

    quote! {
        #[doc = #docs]
        pub fn #name #signature {
            self.$slot = $crate::ext::#family::#name #given_types (self.$slot, #(#args),*);

            self
        }

        #dots
    }
}

/// `tokens`, of a signature in `elg-ui`, with each type named by a path that is right in another crate: those that are
/// imported there are in `ext::types`. `generics` are the type parameters, which are left as they are.
fn from_outside(tokens: TokenStream, generics: &[&Ident]) -> TokenStream {
    const OF_THE_LANGUAGE: [&str; 13] = [
        "Self",
        "Clone",
        "Copy",
        "Fn",
        "FnMut",
        "FnOnce",
        "Into",
        "IntoIterator",
        "Iterator",
        "Option",
        "PartialEq",
        "String",
        "Vec",
    ];

    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    let is = |index: usize, text: &str| tokens.get(index).is_some_and(|t| t.to_string() == text);
    let mut out = TokenStream::new();

    for (index, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Group(group) => {
                let mut inside =
                    Group::new(group.delimiter(), from_outside(group.stream(), generics));

                inside.set_span(group.span());
                inside.to_tokens(&mut out);
            }
            TokenTree::Ident(ident) => {
                let text = ident.to_string();
                let is_type = text.starts_with(|first: char| first.is_ascii_uppercase());
                let in_a_path = index > 0 && is(index - 1, ":") && index > 1 && is(index - 2, ":");
                // `Item` of `IntoIterator<Item = V>`.
                let is_a_name = is(index + 1, "=");

                if is_type
                    && !in_a_path
                    && !is_a_name
                    && !generics.contains(&ident)
                    && !OF_THE_LANGUAGE.contains(&text.as_str())
                {
                    out.extend(quote!($crate::ext::types::));
                }

                ident.to_tokens(&mut out);
            }
            _ => token.to_tokens(&mut out),
        }
    }

    out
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

/// Whether `attrs` have a derive that gives a component a family.
pub fn derives_a_family(attrs: &[Attribute]) -> bool {
    attrs
        .iter()
        .filter(|attr| attr.path().is_ident("derive"))
        .filter_map(|attr| {
            attr.parse_args_with(Punctuated::<syn::Path, Token![,]>::parse_terminated)
                .ok()
        })
        .flatten()
        .filter_map(|path| path.segments.last().map(|last| last.ident.to_string()))
        .any(|name| name == "ViewExt" || hook_of(&name).is_some())
}

/// The method that the family `name` is made of, if there is such a family.
fn hook_of(name: &str) -> Option<&'static str> {
    FAMILIES
        .iter()
        .find(|(family, _)| *family == name)
        .map(|(_, hook)| *hook)
}

/// `#[derive(LayoutExt)]` and the others: the one family named `name`.
pub fn derive_family(name: &str, input: TokenStream) -> TokenStream {
    derive(input, |input| {
        if let Some(choice) = input.attrs.iter().find(|attr| attr.path().is_ident("ext")) {
            return Err(syn::Error::new_spanned(
                choice,
                "`#[ext(..)]` on a component chooses from every family: it goes with `#[derive(ViewExt)]`",
            ));
        }

        Places::of(input)?.families(input, &[name])
    })
}

/// `#[derive(ViewExt)]`: every family, or what `#[ext(..)]` says of them.
pub fn derive_every_family(input: TokenStream) -> TokenStream {
    derive(input, |input| {
        let places = Places::of(input)?;
        let every = FAMILIES.iter().map(|(name, _)| *name);

        match Choice::of(&input.attrs)? {
            Choice::Every => places.families(input, &every.collect::<Vec<_>>()),
            Choice::Except(families) => {
                let kept: Vec<&str> = every
                    .filter(|name| !families.iter().any(|family| family == name))
                    .collect();

                places.families(input, &kept)
            }
            Choice::Only(names) => places.only(input, &names),
        }
    })
}

/// What `#[ext(..)]` on a component says of the families that `#[derive(ViewExt)]` gives it.
enum Choice {
    Every,
    /// `#[ext(except(EventExt))]`.
    Except(Vec<Ident>),
    /// `#[ext(only(padding, on_click))]`: modifiers, and families too.
    Only(Vec<Ident>),
}

impl Choice {
    fn of(attrs: &[Attribute]) -> syn::Result<Self> {
        let mut choice = Self::Every;

        for attr in attrs.iter().filter(|attr| attr.path().is_ident("ext")) {
            attr.parse_nested_meta(|meta| {
                let is_only = meta.path.is_ident("only");

                if !is_only && !meta.path.is_ident("except") {
                    return Err(meta.error("expected `only(..)` or `except(..)`"));
                }
                if !matches!(choice, Self::Every) {
                    return Err(meta.error("one `only(..)` or `except(..)` says it all"));
                }

                let content;

                syn::parenthesized!(content in meta.input);

                let names = Punctuated::<Ident, Token![,]>::parse_terminated(&content)?;
                let names: Vec<Ident> = names.into_iter().collect();

                if is_only {
                    choice = Self::Only(names);

                    return Ok(());
                }

                names.iter().try_for_each(is_a_family)?;
                choice = Self::Except(names);

                Ok(())
            })?;
        }

        Ok(choice)
    }
}

fn is_a_family(name: &Ident) -> syn::Result<()> {
    if hook_of(&name.to_string()).is_some() {
        return Ok(());
    }

    let families: Vec<&str> = FAMILIES.iter().map(|(name, _)| *name).collect();

    Err(syn::Error::new_spanned(
        name,
        format!(
            "no family is called `{name}`: there are {}",
            families.join(", ")
        ),
    ))
}

/// Whether a component has single modifiers, as of `#[ext(only(padding))]`, which need a place in it. The families that
/// `only(..)` names do not: they go where they would if they were derived.
pub fn takes_single_modifiers(attrs: &[Attribute]) -> bool {
    match Choice::of(attrs) {
        Ok(Choice::Only(names)) => names
            .iter()
            .any(|name| hook_of(&name.to_string()).is_none()),
        _ => false,
    }
}

/// Where a component puts the modifiers it is given: its fields that are `ViewModifiers`. One that has none has them
/// around it.
struct Places {
    /// The families that `#[ext(..)]` on a field names.
    named: Vec<(Ident, Ident)>,
    /// The field without one, which takes the others.
    others: Option<Ident>,
}

impl Places {
    fn of(input: &DeriveInput) -> syn::Result<Self> {
        let mut places = Self {
            named: Vec::new(),
            others: None,
        };
        let syn::Data::Struct(data) = &input.data else {
            return Ok(places);
        };

        for field in &data.fields {
            let choice = field.attrs.iter().find(|attr| attr.path().is_ident("ext"));

            if !is_type(&field.ty, "ViewModifiers") {
                if let Some(choice) = choice {
                    return Err(syn::Error::new_spanned(
                        choice,
                        "`#[ext(..)]` says which families a `ViewModifiers` takes",
                    ));
                }

                continue;
            }

            let Some(place) = &field.ident else {
                return Err(syn::Error::new_spanned(
                    field,
                    "the `ViewModifiers` of a component are in a field with a name",
                ));
            };
            let Some(choice) = choice else {
                if places.others.replace(place.clone()).is_some() {
                    return Err(syn::Error::new_spanned(
                        place,
                        "two `ViewModifiers` take the same families: say which this one takes, as in `#[ext(EventExt)]`",
                    ));
                }

                continue;
            };

            for family in
                choice.parse_args_with(Punctuated::<Ident, Token![,]>::parse_terminated)?
            {
                is_a_family(&family)?;

                if places.named.iter().any(|(named, _)| *named == family) {
                    return Err(syn::Error::new_spanned(
                        &family,
                        format!("another `ViewModifiers` takes `{family}` already"),
                    ));
                }

                places.named.push((family, place.clone()));
            }
        }

        Ok(places)
    }

    /// The field that takes the modifiers of `family`.
    fn for_family(&self, family: &str) -> Option<&Ident> {
        self.named
            .iter()
            .find(|(named, _)| named == family)
            .map(|(_, place)| place)
            .or(self.others.as_ref())
    }

    /// The implementations of `families` for the component.
    fn families(&self, input: &DeriveInput, families: &[&str]) -> syn::Result<TokenStream> {
        if self.named.is_empty() && self.others.is_none() {
            return Ok(families
                .iter()
                .map(|family| family_around(input, family))
                .collect());
        }

        let lost: Vec<String> = families
            .iter()
            .filter(|family| self.for_family(family).is_none())
            .map(|family| format!("`{family}`"))
            .collect();

        if !lost.is_empty() {
            return Err(syn::Error::new_spanned(
                &input.ident,
                format!(
                    "nothing takes the modifiers of {}: add a `modifiers: ViewModifiers`, which takes what no \
                     `#[ext(..)]` names, and put it on a view with `.modifiers(..)`",
                    lost.join(", ")
                ),
            ));
        }

        let checks = self.checks(input, families);
        let families = families
            .iter()
            .filter_map(|family| Some(family_in(input, family, self.for_family(family)?)));

        Ok(quote!(#(#families)* #checks))
    }

    /// A check for each family that a field takes and that is not one of `derived`: that the component has it in another
    /// way, or the field would stay empty. A derive sees neither the other derives nor what is written by hand, so it is
    /// the compiler that is asked. All of a check is where the field names the family, so that is where its error is, and
    /// the compiler says it once however many derives ask.
    fn checks(&self, input: &DeriveInput, derived: &[&str]) -> TokenStream {
        let (generics, arguments, where_clause) = input.generics.split_for_impl();

        self.named
            .iter()
            .filter(|(family, _)| !derived.iter().any(|derived| family == derived))
            .map(|(family, place)| {
                let component = Ident::new(&input.ident.to_string(), family.span());
                let message = format!(
                    "`{place}` takes the modifiers of `{family}`, which `{component}` does not have"
                );
                let note = format!(
                    "derive `{family}`, or take it out of this `#[ext(..)]`: the modifiers that `only(..)` names one \
                     by one go to the `ViewModifiers` that has none"
                );

                quote_spanned! {family.span()=>
                    const _: () = {
                        #[diagnostic::on_unimplemented(
                            message = #message,
                            label = "nothing is ever put here",
                            note = #note
                        )]
                        trait HasFamily {}

                        impl<C: ::eleganceui::__private::#family> HasFamily for C {}

                        #[allow(dead_code)]
                        fn check #generics () #where_clause {
                            fn has_family<C: HasFamily>() {}

                            has_family::<#component #arguments>()
                        }
                    };
                }
            })
            .collect()
    }

    /// The modifiers of `#[ext(only(..))]`, each a method of the component; a family that is named is all of its own.
    fn only(&self, input: &DeriveInput, names: &[Ident]) -> syn::Result<TokenStream> {
        let (families, modifiers): (Vec<&Ident>, Vec<&Ident>) = names
            .iter()
            .partition(|name| hook_of(&name.to_string()).is_some());
        let families: Vec<String> = families.iter().map(|family| family.to_string()).collect();
        let families: Vec<&str> = families.iter().map(String::as_str).collect();
        let whole = self.families(input, &families)?;

        if modifiers.is_empty() {
            return Ok(whole);
        }

        let Some(place) = &self.others else {
            return Err(syn::Error::new_spanned(
                &input.ident,
                "`only(..)` puts its modifiers in a `ViewModifiers`: add a `modifiers: ViewModifiers`, and put it on a \
                 view with `.modifiers(..)`",
            ));
        };
        let name = &input.ident;
        let (generics, arguments, where_clause) = input.generics.split_for_impl();
        // Each is written where it is named, which is what an error about it points at.
        let methods = modifiers.iter().map(|modifier| {
            quote_spanned! {
                modifier.span()=> ::eleganceui::__private::__elg_only! { #place #modifier }
            }
        });

        Ok(quote! {
            #whole

            impl #generics #name #arguments #where_clause {
                #(#methods)*
            }
        })
    }
}

fn derive(
    input: TokenStream,
    make: impl FnOnce(&DeriveInput) -> syn::Result<TokenStream>,
) -> TokenStream {
    syn::parse2(input)
        .and_then(|input| make(&input))
        .unwrap_or_else(|error| error.to_compile_error())
}

/// The trait of `family` and its method.
fn names_of(family: &str) -> (Ident, Ident) {
    let hook = hook_of(family).expect("a family");

    (format_ident!("{family}"), format_ident!("{hook}"))
}

/// The implementation of a family for a component that says nothing of its modifiers: they go around it.
fn family_around(input: &DeriveInput, family: &str) -> TokenStream {
    let private = quote!(::eleganceui::__private);
    let (family, hook) = names_of(family);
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

/// The implementation of a family for a component that puts its modifiers where it wants them: they go to `place`, and
/// the component is as it was.
fn family_in(input: &DeriveInput, family: &str, place: &Ident) -> TokenStream {
    let private = quote!(::eleganceui::__private);
    let (family, hook) = names_of(family);
    let name = &input.ident;
    let (generics, arguments, where_clause) = input.generics.split_for_impl();

    quote! {
        impl #generics #private::#family for #name #arguments #where_clause {
            fn #hook(mut self, modifier: impl #private::ModifierFn) -> Self {
                self.#place.push(modifier);

                self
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
    use super::{derive_children, derive_every_family, derive_family};
    use proc_macro2::TokenStream;
    use quote::quote;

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

    /// What the derive of every family says is wrong with `component`.
    fn error_of(component: TokenStream) -> String {
        let out = derive_every_family(component).to_string();

        assert!(out.contains("compile_error"), "no error: {out}");

        out
    }

    #[test]
    fn a_family_that_no_field_takes_is_an_error() {
        let error = error_of(quote! {
            struct Field {
                #[ext(EventExt, LifecycleExt)]
                input: ViewModifiers,
            }
        });

        assert!(
            error.contains("nothing takes the modifiers of `LayoutExt`"),
            "{error}"
        );
        assert!(!error.contains("`EventExt`"), "{error}");
    }

    #[test]
    fn a_family_that_two_fields_take_is_an_error() {
        let all = error_of(quote! {
            struct Field {
                one: ViewModifiers,
                other: ViewModifiers,
            }
        });
        let one = error_of(quote! {
            struct Field {
                #[ext(EventExt)]
                one: ViewModifiers,
                #[ext(StyleExt, EventExt)]
                other: ViewModifiers,
            }
        });

        assert!(all.contains("take the same families"), "{all}");
        assert!(one.contains("takes `EventExt` already"), "{one}");
    }

    #[test]
    fn a_field_for_a_family_that_is_not_derived_is_checked() {
        let field = quote! {
            struct Field<T: Clone> {
                label: T,
                modifiers: ViewModifiers,
                #[ext(EventExt)]
                input: ViewModifiers,
            }
        };
        let check = "has_family :: < Field < T > > ()";

        let left_out = derive_every_family(quote!(#[ext(except(EventExt))] #field)).to_string();
        let not_named = derive_every_family(quote!(#[ext(only(padding))] #field)).to_string();
        let of_another = derive_family("LayoutExt", field.clone()).to_string();

        for out in [left_out, not_named, of_another] {
            assert!(out.contains(check), "{out}");
            assert!(
                out.contains("`input` takes the modifiers of `EventExt`"),
                "{out}"
            );
        }

        let every = derive_every_family(field.clone()).to_string();
        let of_its_own = derive_family("EventExt", field).to_string();

        for out in [every, of_its_own] {
            assert!(!out.contains(check), "{out}");
        }
    }

    #[test]
    fn a_family_that_there_is_not_is_an_error() {
        let left_out = error_of(quote! {
            #[ext(except(ClickExt))]
            struct Avatar;
        });
        let taken = error_of(quote! {
            struct Avatar {
                #[ext(ClickExt)]
                modifiers: ViewModifiers,
            }
        });

        assert!(
            left_out.contains("no family is called `ClickExt`"),
            "{left_out}"
        );
        assert!(taken.contains("no family is called `ClickExt`"), "{taken}");
    }

    #[test]
    fn single_modifiers_need_a_place() {
        let error = error_of(quote! {
            #[ext(only(padding))]
            struct Avatar;
        });

        assert!(
            error.contains("add a `modifiers: ViewModifiers`"),
            "{error}"
        );
    }

    #[test]
    fn a_choice_of_the_families_is_made_once_and_from_all_of_them() {
        let twice = error_of(quote! {
            #[ext(except(EventExt), only(padding))]
            struct Avatar;
        });
        let of_one = derive_family(
            "LayoutExt",
            quote! {
                #[ext(only(padding))]
                struct Avatar;
            },
        )
        .to_string();

        assert!(twice.contains("says it all"), "{twice}");
        assert!(
            of_one.contains("goes with `#[derive(ViewExt)]`"),
            "{of_one}"
        );
    }
}
