// #[component] fn Name(props...) -> impl IntoView { body }
//
// becomes a struct `Name` whose props are set by builder methods (named arguments in elg!),
// and which is a Component once every required prop is set. Required props are type
// parameters that start as `Missing`, so a missing one is a compile error. A prop `children: Children`
// takes the block, and is empty without one. A prop `on_remove: impl Fn()` takes any closure, which the component
// keeps in an `Rc`; the body has one that it can clone. A `derive` or an `ext` under the attribute is the struct's.
//
// On an impl or a trait it is `methods.rs` that expands it.

use crate::ext::{children_impl, is_type};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{FnArg, Item, ItemFn, Pat, Token, Type, parse::Parser, punctuated::Punctuated};

struct Prop {
    name: syn::Ident,
    /// What the component keeps.
    ty: Type,
    /// What it is asked for as, where it is a closure.
    closure: Option<Closure>,
    default: Option<TokenStream>,
    /// The `#[ext(..)]` of a `ViewModifiers`: the families that it takes.
    ext: Vec<syn::Attribute>,
    /// Whether the function takes it. What the macro keeps in the component for itself is not.
    of_the_body: bool,
}

/// `Prop<T>` -> `T`: such a prop is reactive, set from anything `IntoProp<T>` takes.
pub(crate) fn prop_inner(ty: &Type) -> Option<&Type> {
    let Type::Path(path) = ty else { return None };
    let last = path.path.segments.last()?;
    let syn::PathArguments::AngleBracketed(args) = &last.arguments else {
        return None;
    };
    match (last.ident == "Prop", args.args.len(), args.args.first()) {
        (true, 1, Some(syn::GenericArgument::Type(inner))) => Some(inner),
        _ => None,
    }
}

/// A prop that is a closure: `impl Fn(Id) -> bool`, or an `Option` of one.
struct Closure {
    /// The `for<'a>` before the `Fn`.
    lifetimes: Option<syn::BoundLifetimes>,
    arguments: Vec<Type>,
    output: syn::ReturnType,
    optional: bool,
}

impl Closure {
    /// The closure that a prop of the type `ty` is. An `impl` of anything else is an error.
    fn of(ty: &Type) -> syn::Result<Option<Self>> {
        let inner = option_of(ty);
        let Type::ImplTrait(asked) = inner.unwrap_or(ty) else {
            return Ok(None);
        };
        let other = || {
            syn::Error::new_spanned(
                asked,
                "a prop is of one type, or a closure, `impl Fn(..)`: the component may call it any number of times",
            )
        };
        let mut found = None;

        for bound in &asked.bounds {
            let syn::TypeParamBound::Trait(bound) = bound else {
                continue;
            };
            let Some(last) = bound.path.segments.last() else {
                return Err(other());
            };

            match (&last.arguments, last.ident.to_string().as_str()) {
                (syn::PathArguments::Parenthesized(call), "Fn") => {
                    found = Some(Self {
                        lifetimes: bound.lifetimes.clone(),
                        arguments: call.inputs.iter().cloned().collect(),
                        output: call.output.clone(),
                        optional: inner.is_some(),
                    });
                }
                (syn::PathArguments::None, "Clone") => {}
                _ => return Err(other()),
            }
        }

        found.map(Some).ok_or_else(other)
    }

    fn call(&self) -> TokenStream {
        let (lifetimes, arguments, output) = (&self.lifetimes, &self.arguments, &self.output);

        quote!(#lifetimes ::std::ops::Fn(#(#arguments),*) #output)
    }

    /// The closure as it is kept.
    fn shared(&self) -> Type {
        let call = self.call();

        syn::parse_quote!(::std::rc::Rc<dyn #call>)
    }

    /// What the component keeps.
    fn kept(&self) -> Type {
        let shared = self.shared();

        if self.optional {
            syn::parse_quote!(::std::option::Option<#shared>)
        } else {
            shared
        }
    }

    fn returns_nothing(&self) -> bool {
        match &self.output {
            syn::ReturnType::Default => true,
            syn::ReturnType::Type(_, ty) => {
                matches!(&**ty, Type::Tuple(tuple) if tuple.elems.is_empty())
            }
        }
    }

    /// What the function of the body is given.
    fn given(&self) -> Type {
        let call = self.call();
        let closure = quote!(impl #call + ::std::clone::Clone + 'static);

        if self.optional {
            syn::parse_quote!(::std::option::Option<#closure>)
        } else {
            syn::parse_quote!(#closure)
        }
    }

    /// The setter's parameter type and the conversion to what is kept. The parameter is the closure itself, also
    /// where it is optional, so that what it is given needs no types.
    fn setter_input(&self) -> (TokenStream, TokenStream) {
        let call = self.call();
        let kept = quote!(::std::rc::Rc::new(value));

        (
            quote!(impl #call + 'static),
            if self.optional {
                quote!(::std::option::Option::Some(#kept))
            } else {
                kept
            },
        )
    }

    /// The closure for the body, which calls the one that is kept as `field`. Its types are those that the function of the
    /// body asks for: written here, a lifetime of the call could not be named.
    fn argument(&self, field: &syn::Ident) -> TokenStream {
        let names: Vec<_> = (0..self.arguments.len())
            .map(|i| format_ident!("__a{}", i))
            .collect();
        let calls = quote!(move |#(#names),*| __call(#(#names),*));

        if self.optional {
            let call = self.call();

            // Within an `Option` a closure is not told what it is to be.
            quote!({
                fn __typed<F: #call>(call: F) -> F {
                    call
                }

                ::std::clone::Clone::clone(&self.#field).map(|__call| __typed(#calls))
            })
        } else {
            quote!({
                let __call = ::std::clone::Clone::clone(&self.#field);

                #calls
            })
        }
    }

    /// What a closure is that is given as the default: `|| {}`, or `.none` where it is optional.
    fn default(&self, value: Option<TokenStream>, at: &Type) -> syn::Result<TokenStream> {
        let value = match value {
            None if self.optional => return Ok(quote!(::std::option::Option::None)),
            // One that does nothing.
            None if self.returns_nothing() => {
                let ignored = self.arguments.iter().map(|_| quote!(_));

                quote!(|#(#ignored),*| {})
            }
            None => {
                return Err(syn::Error::new_spanned(
                    at,
                    "a closure that returns something has no default of its own: `#[prop(default = || ..)]`",
                ));
            }
            Some(value) => value,
        };
        // Said here, so that what the closure is given needs no types.
        let shared = self.shared();
        let kept = quote!({
            let __default: #shared = ::std::rc::Rc::new(#value);

            __default
        });

        Ok(if self.optional {
            quote!(::std::option::Option::Some(#kept))
        } else {
            kept
        })
    }
}

/// The setter's parameter type and the conversion to the prop's type.
fn setter_input(prop: &Prop) -> (TokenStream, TokenStream) {
    if let Some(closure) = &prop.closure {
        return closure.setter_input();
    }

    let ty = &prop.ty;

    match prop_inner(ty) {
        Some(inner) => (
            quote!(impl ::eleganceui::IntoProp<#inner>),
            quote!(::eleganceui::IntoProp::into_prop(value)),
        ),
        None => (quote!(impl ::std::convert::Into<#ty>), quote!(value.into())),
    }
}

/// `Option<T>` -> `T`.
fn option_of(ty: &Type) -> Option<&Type> {
    let Type::Path(path) = ty else { return None };
    let last = path.path.segments.last()?;
    let syn::PathArguments::AngleBracketed(args) = &last.arguments else {
        return None;
    };

    match args.args.first() {
        Some(syn::GenericArgument::Type(inner)) if last.ident == "Option" => Some(inner),
        _ => None,
    }
}

// `#[prop(default)]` or `#[prop(default = expr)]`, where `expr` may use the DSL's leading-dot
// names: `#[prop(default = .compact)]`, `#[prop(default = Font::platform(12.0, .bold))]`.
fn prop_default(
    attrs: &mut Vec<syn::Attribute>,
    ty: &Type,
    closure: Option<&Closure>,
) -> syn::Result<Option<TokenStream>> {
    let mut default: Option<TokenStream> = None;
    let mut error: Option<syn::Error> = None;
    attrs.retain(|attr| {
        if !attr.path().is_ident("prop") {
            return true;
        }
        let result = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("default") {
                if default.is_some() {
                    return Err(meta.error("duplicate `default` in `#[prop(...)]`"));
                }
                if meta.input.peek(Token![=]) {
                    let tokens: TokenStream = meta.value()?.parse()?;
                    let items: Vec<_> = tokens.clone().into_iter().collect();
                    let dot_name = match items.as_slice() {
                        [
                            proc_macro2::TokenTree::Punct(dot),
                            proc_macro2::TokenTree::Ident(name),
                        ] if dot.as_char() == '.' => Some(crate::rewrite::dot_value(name, None)),
                        _ => None,
                    };
                    let is_dot = dot_name.is_some();
                    let value = match dot_name {
                        Some(value) => value,
                        None => {
                            let rewritten = crate::rewrite::rewrite(tokens);
                            syn::parse2::<syn::Expr>(rewritten.clone())?;
                            rewritten
                        }
                    };

                    if let Some(closure) = closure {
                        default = Some(closure.default(Some(value), ty)?);

                        return Ok(());
                    }

                    // Converted as the setter converts, so `default = "Untitled"` works for both
                    // `Prop<String>` and `String`; a lone `.name` converts into the prop's type.
                    default = Some(match (prop_inner(ty), is_dot) {
                        (Some(inner), _) => {
                            quote!(::eleganceui::IntoProp::<#inner>::into_prop(#value))
                        }
                        (None, true) => quote!(<#ty as ::std::convert::From<_>>::from(#value)),
                        (None, false) => quote!(::std::convert::Into::<#ty>::into(#value)),
                    });
                } else if let Some(closure) = closure {
                    default = Some(closure.default(None, ty)?);
                } else {
                    default = Some(quote!(::std::default::Default::default()));
                }
                Ok(())
            } else {
                Err(meta.error("expected `default` or `default = ...`"))
            }
        });
        if let Err(e) = result {
            match &mut error {
                Some(existing) => existing.combine(e),
                None => error = Some(e),
            }
        }
        false
    });
    match error {
        Some(e) => Err(e),
        None => Ok(default),
    }
}

/// Takes the attributes called `name` out of `attrs`.
fn take_attributes(attrs: &mut Vec<syn::Attribute>, name: &str) -> Vec<syn::Attribute> {
    let (taken, rest) = attrs.drain(..).partition(|a| a.path().is_ident(name));

    *attrs = rest;

    taken
}

pub fn expand(attr: TokenStream, item: TokenStream) -> TokenStream {
    match expand_inner(attr, item) {
        Ok(tokens) => tokens,
        Err(error) => error.to_compile_error(),
    }
}

/// A function is made a component. What has methods, an impl or a trait, gets what `elg!` needs to call them.
fn expand_inner(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    match syn::parse2(item)? {
        Item::Fn(function) => of_function(attr, function),
        item @ (Item::Impl(_) | Item::Trait(_)) => crate::methods::of_methods(attr, item),
        item => Err(syn::Error::new_spanned(
            item,
            "#[component] goes on a function, on the impl with the methods of a struct, or on a trait",
        )),
    }
}

fn of_function(attr: TokenStream, mut function: ItemFn) -> syn::Result<TokenStream> {
    if !attr.is_empty() {
        let _ = Punctuated::<syn::Meta, Token![,]>::parse_terminated.parse2(attr.clone())?;
        return Err(syn::Error::new_spanned(
            attr,
            "#[component] takes no arguments on a function: `constructor` is for the impl with the methods of a struct",
        ));
    }
    if !function.sig.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &function.sig.generics,
            "components can't be generic",
        ));
    }
    if matches!(function.sig.output, syn::ReturnType::Default) {
        return Err(syn::Error::new_spanned(
            &function.sig,
            "a component returns its view: `-> impl IntoView`",
        ));
    }

    let mut props = Vec::new();
    for input in function.sig.inputs.iter_mut() {
        let FnArg::Typed(typed) = input else {
            return Err(syn::Error::new_spanned(
                input,
                "components are functions, not methods",
            ));
        };
        let closure = Closure::of(&typed.ty)?;
        let default = prop_default(&mut typed.attrs, &typed.ty, closure.as_ref())?;
        // What a `ViewModifiers` takes is said to the derives, which are on the struct.
        let ext = take_attributes(&mut typed.attrs, "ext");
        let Pat::Ident(pat) = typed.pat.as_ref() else {
            return Err(syn::Error::new_spanned(
                &typed.pat,
                "a prop is a plain name: `title: String`",
            ));
        };
        let default =
            default.or_else(|| option_of(&typed.ty).map(|_| quote!(::std::option::Option::None)));
        let ty = match &closure {
            Some(closure) => {
                *typed.ty = closure.given();
                closure.kept()
            }
            None => (*typed.ty).clone(),
        };
        // A component made without a block has no children, and one that is given no modifiers has none.
        let default = default.or_else(|| {
            (is_type(&ty, "Children") || is_type(&ty, "ViewModifiers"))
                .then(|| quote!(::std::default::Default::default()))
        });
        props.push(Prop {
            name: pat.ident.clone(),
            ty,
            closure,
            default,
            ext,
            of_the_body: true,
        });
    }

    let vis = function.vis.clone();
    let name = function.sig.ident.clone();
    let body_fn = format_ident!("__elg_{}_body", name);
    let docs: Vec<&syn::Attribute> = function
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("doc"))
        .collect();
    let docs: Vec<syn::Attribute> = docs.into_iter().cloned().collect();
    function.attrs.retain(|a| !a.path().is_ident("doc"));

    // What is derived is of the component, which is a struct, and not of the function of its body.
    let mut derives = take_attributes(&mut function.attrs, "derive");
    let places_modifiers = crate::ext::derives_a_family(&derives);

    derives.extend(take_attributes(&mut function.attrs, "ext"));

    // Modifiers one by one are kept in the component. Where the function does not ask for them, they go around what
    // it returns.
    let kept = format_ident!("__elg_modifiers");
    let keeps_modifiers = crate::ext::takes_single_modifiers(&derives)
        && !props
            .iter()
            .any(|p| p.ext.is_empty() && is_type(&p.ty, "ViewModifiers"));

    if keeps_modifiers {
        props.push(Prop {
            name: kept.clone(),
            ty: syn::parse_quote!(::eleganceui::__private::ViewModifiers),
            closure: None,
            default: Some(quote!(::std::default::Default::default())),
            ext: Vec::new(),
            of_the_body: false,
        });
    }
    function.sig.ident = body_fn.clone();
    function.vis = syn::Visibility::Inherited;

    let private = quote!(::eleganceui::__private);

    if props.is_empty() {
        return Ok(quote! {
            #[allow(non_snake_case)]
            #function

            #(#docs)*
            #[derive(Clone, Copy, Debug, Default)]
            #(#derives)*
            #vis struct #name;

            impl #private::Element for #name {
                type Out = Self;
            }

            impl #private::ElgNew<()> for #name {
                fn elg_new(_: ()) -> #name {
                    #name
                }
            }

            impl #private::Component for #name {
                fn body(&self) -> impl #private::IntoView {
                    #body_fn()
                }

                fn same_as(&self, _other: &Self) -> bool {
                    true
                }
            }
        });
    }

    // One type parameter per required prop.
    let params: Vec<syn::Ident> = props
        .iter()
        .enumerate()
        .filter(|(_, p)| p.default.is_none())
        .map(|(i, _)| format_ident!("__P{}", i))
        .collect();
    let param_of = |i: usize| -> Option<syn::Ident> {
        props[i]
            .default
            .is_none()
            .then(|| format_ident!("__P{}", i))
    };

    let fields = props.iter().enumerate().map(|(i, p)| {
        let (field, ext) = (&p.name, &p.ext);
        match param_of(i) {
            Some(param) => quote!(#field: #param),
            None => {
                let ty = &p.ty;
                quote!(#(#ext)* #field: #ty)
            }
        }
    });
    let defaults = params.iter().map(|p| quote!(#p = #private::Missing));
    let missing: Vec<_> = params.iter().map(|_| quote!(#private::Missing)).collect();
    let initial = props.iter().map(|p| {
        let field = &p.name;
        match &p.default {
            Some(default) => quote!(#field: #default),
            None => quote!(#field: #private::Missing),
        }
    });

    // The modifiers of a component are given with its modifiers, not as a prop.
    let is_set = |p: &Prop| !(places_modifiers && is_type(&p.ty, "ViewModifiers"));
    let set = || props.iter().enumerate().filter(|(_, p)| is_set(p));
    let setters = set().map(|(i, p)| {
        let field = &p.name;
        let ty = &p.ty;
        let (input, convert) = setter_input(p);
        let moved = props.iter().filter(|q| q.name != p.name).map(|q| {
            let f = &q.name;
            quote!(#f: self.#f)
        });
        match param_of(i) {
            Some(_) => {
                let result_params = props.iter().enumerate().filter_map(|(j, _)| {
                    param_of(j).map(|param| if j == i { quote!(#ty) } else { quote!(#param) })
                });
                quote! {
                    #vis fn #field(self, value: #input) -> #name<#(#result_params),*> {
                        #name { #field: #convert, #(#moved),* }
                    }
                }
            }
            None => quote! {
                #vis fn #field(mut self, value: #input) -> Self {
                    self.#field = #convert;
                    self
                }
            },
        }
    });

    let dot_helpers = set()
        .filter(|(_, p)| p.closure.is_none())
        .filter_map(|(_, p)| {
            crate::methods::target(&p.ty, &[], crate::methods::Mode::Facade).map(|target| {
                crate::methods::helper(&p.name, 0, &target, &vis, &[], crate::methods::Mode::Facade)
            })
        });

    let children = props
        .iter()
        .any(|p| p.name == "children" && is_type(&p.ty, "Children"))
        .then(|| {
            children_impl(
                &quote!(<#(#params),*>),
                &quote!(#name<#(#params),*>),
                &TokenStream::new(),
            )
        });

    let complete = props
        .iter()
        .enumerate()
        .filter_map(|(i, p)| param_of(i).map(|_| &p.ty));
    let args = props.iter().filter(|p| p.of_the_body).map(|p| {
        let field = &p.name;

        match &p.closure {
            Some(closure) => closure.argument(field),
            None => quote!(::std::clone::Clone::clone(&self.#field)),
        }
    });
    let body = quote!(#body_fn(#(#args),*));
    let body = if keeps_modifiers {
        quote! {
            #private::ModifierExt::modifiers(
                #private::IntoView::into_view(#body),
                ::std::clone::Clone::clone(&self.#kept),
            )
        }
    } else {
        body
    };
    // A prop is the same where its type compares (`==`), and never where it does not (a closure).
    let same = props.iter().map(|p| {
        let field = &p.name;
        quote! {
            {
                #[allow(unused_imports)]
                use #private::{SameByEq as _, SameNever as _};
                (&#private::Same(&self.#field, &other.#field)).same()
            }
        }
    });

    Ok(quote! {
        #[allow(non_snake_case)]
        #function

        #(#docs)*
        #(#derives)*
        #vis struct #name<#(#defaults),*> {
            #(#fields),*
        }

        impl #name<#(#missing),*> {
            /// A builder for this component: set its props, then use it as a view.
            #vis fn new() -> Self {
                Self { #(#initial),* }
            }
        }

        impl #private::Element for #name<#(#missing),*> {
            type Out = Self;
        }

        impl #private::ElgNew<()> for #name<#(#missing),*> {
            fn elg_new(_: ()) -> Self {
                Self::new()
            }
        }

        impl<#(#params),*> #name<#(#params),*> {
            #(#setters)*
            #(#dot_helpers)*
        }

        #children

        impl #private::Component for #name<#(#complete),*> {
            fn body(&self) -> impl #private::IntoView {
                #body
            }

            fn same_as(&self, other: &Self) -> bool {
                true #(&& #same)*
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::expand_inner;
    use quote::quote;

    #[test]
    fn non_prop_default_converts_with_into() {
        let out = expand_inner(
            quote!(),
            quote! {
                fn Banner(#[prop(default = "Untitled")] title: String) -> impl IntoView {
                    Text(title)
                }
            },
        )
        .expect("expands")
        .to_string();

        assert!(
            out.contains("Into :: < String > :: into (\"Untitled\")"),
            "{out}"
        );
    }

    #[test]
    fn a_prop_of_an_impl_is_a_closure_that_can_be_called_again() {
        let error = |prop: proc_macro2::TokenStream| {
            expand_inner(quote!(), quote!(fn Row(#prop) -> impl IntoView {}))
                .expect_err("it is no prop")
                .to_string()
        };

        for prop in [
            quote!(action: impl FnMut()),
            quote!(action: Option<impl FnOnce()>),
            quote!(content: impl IntoView),
            quote!(action: impl Fn() + Send),
        ] {
            assert!(error(prop.clone()).contains("`impl Fn(..)`"), "{prop}");
        }

        let answer = error(quote!(#[prop(default)] asks: impl Fn() -> bool));

        assert!(answer.contains("no default of its own"), "{answer}");
    }

    #[test]
    fn duplicate_prop_default_is_rejected() {
        let err = expand_inner(
            quote!(),
            quote! {
                fn Banner(
                    #[prop(default = "A")]
                    #[prop(default = "B")]
                    title: String,
                ) -> impl IntoView {
                    Text(title)
                }
            },
        )
        .expect_err("duplicate default must fail");

        assert!(err.to_string().contains("duplicate `default`"), "{err}");
    }

    #[test]
    fn a_component_keeps_modifiers_of_its_own_only_for_single_ones() {
        let keeps = |only: proc_macro2::TokenStream| {
            let component = quote! {
                #[derive(ViewExt)]
                #[ext(only(#only))]
                fn Field(#[ext(EventExt)] input: ViewModifiers) -> impl IntoView {
                    Rectangle().modifiers(input)
                }
            };

            expand_inner(quote!(), component)
                .expect("expands")
                .to_string()
                .contains("__elg_modifiers")
        };

        assert!(keeps(quote!(padding, EventExt)));
        assert!(!keeps(quote!(EventExt)));
    }

    #[test]
    fn the_methods_of_a_struct_can_be_called_in_the_dsl() {
        let card = quote! {
            impl Card {
                pub fn new() -> Self { todo!() }
                pub fn density(mut self, density: Density) -> Self { todo!() }
            }
        };
        let expand = |attr| {
            expand_inner(attr, card.clone())
                .expect("expands")
                .to_string()
        };

        let made = expand(quote!(constructor));
        let bare = expand(quote!());

        for out in [&made, &bare] {
            assert!(out.contains("__elg_dot_density_0"), "{out}");
        }
        assert!(made.contains("ElgNew < () > for Card"), "{made}");
        assert!(!bare.contains("ElgNew"), "{bare}");
    }

    #[test]
    fn what_is_neither_a_function_nor_has_methods_is_an_error() {
        let error = |attr, item| {
            expand_inner(attr, item)
                .expect_err("it is no component")
                .to_string()
        };

        let of_function = error(
            quote!(constructor),
            quote!(
                fn Badge() -> impl IntoView {}
            ),
        );
        let of_struct = error(
            quote!(),
            quote!(
                struct Card;
            ),
        );
        let of_trait_impl = error(quote!(), quote!(impl Component for Card {}));

        assert!(
            of_function.contains("takes no arguments on a function"),
            "{of_function}"
        );
        assert!(of_struct.contains("goes on a function"), "{of_struct}");
        assert!(
            of_trait_impl.contains("the methods of a type itself"),
            "{of_trait_impl}"
        );
    }
}
