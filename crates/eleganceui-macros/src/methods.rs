use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    FnArg, GenericArgument, Item, PathArguments, Signature, Type, TypeParamBound, Visibility,
};

/// Whose paths the generated helpers name: the facade's (`#[component]`, for apps) or those of
/// the workspace's own crates (`#[dot_helpers]`, which `elg-ui` uses and which cannot name
/// `::eleganceui`, a crate above it).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Mode {
    Facade,
    Workspace,
}

impl Mode {
    fn target_path(self) -> TokenStream {
        match self {
            Mode::Facade => quote!(::eleganceui::dot::DotTarget),
            Mode::Workspace => quote!(::elg_core::dot::DotTarget),
        }
    }

    fn nothing_path(self) -> TokenStream {
        match self {
            Mode::Facade => quote!(::eleganceui::dot::NoDotValues),
            Mode::Workspace => quote!(::elg_core::dot::NoDotValues),
        }
    }

    fn prop_path(self) -> TokenStream {
        match self {
            Mode::Facade => quote!(::eleganceui::prop::Prop),
            Mode::Workspace => quote!(::elg_ui::Prop),
        }
    }
}

/// Whether `ty` has an `impl Trait` or `_` anywhere in it, which cannot be the type argument of a
/// return type.
fn has_inferred_part(ty: &Type) -> bool {
    fn walk(tokens: TokenStream) -> bool {
        tokens.into_iter().any(|token| match token {
            proc_macro2::TokenTree::Ident(ident) => ident == "impl" || ident == "_",
            proc_macro2::TokenTree::Group(group) => walk(group.stream()),
            _ => false,
        })
    }
    walk(quote!(#ty))
}

// Extract the conversion target, not whether that target supports shorthand.
// Rust resolves DotValues at the call site, including for aliases and user types.
// Method-local generics cannot be inferred by an argument-free metadata helper;
// impl-level generics, by contrast, are already determined by the receiver.
pub(crate) fn target(ty: &Type, method_generics: &[String], mode: Mode) -> Option<Type> {
    fn mentions_generic(tokens: TokenStream, names: &[String]) -> bool {
        tokens.into_iter().any(|token| match token {
            proc_macro2::TokenTree::Ident(ident) => names.iter().any(|name| ident == name),
            proc_macro2::TokenTree::Group(group) => mentions_generic(group.stream(), names),
            _ => false,
        })
    }
    if mentions_generic(quote!(#ty), method_generics) {
        return None;
    }
    match ty {
        Type::Group(group) => target(&group.elem, method_generics, mode),
        Type::Paren(paren) => target(&paren.elem, method_generics, mode),
        Type::ImplTrait(imp) => imp.bounds.iter().find_map(|bound| {
            let TypeParamBound::Trait(bound) = bound else {
                return None;
            };
            let last = bound.path.segments.last()?;
            // Number's conversion contract is to_f32(); this is an argument
            // protocol, not a list of types eligible for completion.
            if last.ident == "Number" && matches!(last.arguments, PathArguments::None) {
                return Some(syn::parse_quote!(f32));
            }
            if last.ident != "Into" && last.ident != "IntoProp" {
                return None;
            }
            let PathArguments::AngleBracketed(args) = &last.arguments else {
                return None;
            };
            if args.args.len() != 1 {
                return None;
            }
            let Some(GenericArgument::Type(inner)) = args.args.first() else {
                return None;
            };
            if last.ident == "Into" {
                target(inner, method_generics, mode)
            } else if has_inferred_part(inner) {
                None
            } else {
                let prop = mode.prop_path();

                Some(syn::parse_quote!(#prop<#inner>))
            }
        }),
        Type::Infer(_) | Type::Never(_) => None,
        _ if has_inferred_part(ty) => None,
        _ => Some(ty.clone()),
    }
}

pub(crate) fn helper(
    name: &syn::Ident,
    index: usize,
    target: &Type,
    vis: &Visibility,
    attrs: &[syn::Attribute],
    mode: Mode,
) -> TokenStream {
    let name = format_ident!(
        "__elg_dot_{}_{}",
        name.to_string().trim_start_matches("r#"),
        index
    );
    witness_helper(&name, target, vis, attrs, mode)
}

fn witness_helper(
    name: &syn::Ident,
    target: &Type,
    vis: &Visibility,
    attrs: &[syn::Attribute],
    mode: Mode,
) -> TokenStream {
    let cfg = attrs
        .iter()
        .filter(|a| a.path().is_ident("cfg") || a.path().is_ident("cfg_attr"));
    let witness = mode.target_path();

    quote! {
        #(#cfg)*
        #[doc(hidden)]
        #[inline]
        #[allow(non_snake_case, clippy::type_complexity)]
        #vis fn #name(&self) -> #witness<#target> {
            #witness::new()
        }
    }
}

pub(crate) fn helpers(
    sig: &Signature,
    vis: &Visibility,
    attrs: &[syn::Attribute],
    mode: Mode,
) -> Vec<TokenStream> {
    // By-value receivers only in the workspace's crates: for a trait `m(self)` and an inherent
    // `m(&self)` a call takes the trait's, but a helper of `&self` would take the inherent one.
    if mode == Mode::Workspace && !takes_self_by_value(sig) {
        return Vec::new();
    }

    let generics: Vec<_> = sig
        .generics
        .params
        .iter()
        .map(|param| match param {
            syn::GenericParam::Type(param) => param.ident.to_string(),
            syn::GenericParam::Lifetime(param) => param.lifetime.ident.to_string(),
            syn::GenericParam::Const(param) => param.ident.to_string(),
        })
        .collect();
    let nothing = mode.nothing_path();
    let mut helpers: Vec<_> = sig
        .inputs
        .iter()
        .filter_map(|arg| match arg {
            FnArg::Typed(arg) => Some(arg),
            _ => None,
        })
        .enumerate()
        .map(|(index, arg)| {
            // Where nothing is known the helper says so, or the one of a trait of the same name
            // would answer for this index.
            let ty =
                target(&arg.ty, &generics, mode).unwrap_or_else(|| syn::parse_quote!(#nothing));

            helper(&sig.ident, index, &ty, vis, attrs, mode)
        })
        .collect();
    if let Some(base) = sig
        .ident
        .to_string()
        .trim_start_matches("r#")
        .strip_suffix("_with")
        && let Some(FnArg::Typed(arg)) = sig.inputs.last()
        && let Some(options) = options_target(&arg.ty, &generics, mode)
    {
        let name = format_ident!("__elg_options_{base}");
        helpers.push(witness_helper(&name, &options, vis, attrs, mode));
    }
    helpers
}

// Named-option metadata follows the closure protocol, not a list of modifiers
// or option types. Other method generics do not affect a concrete options type.
fn options_target(ty: &Type, method_generics: &[String], mode: Mode) -> Option<Type> {
    match ty {
        Type::Group(group) => options_target(&group.elem, method_generics, mode),
        Type::Paren(paren) => options_target(&paren.elem, method_generics, mode),
        Type::ImplTrait(ty) => ty.bounds.iter().find_map(|bound| {
            let TypeParamBound::Trait(bound) = bound else {
                return None;
            };
            let segment = bound.path.segments.last()?;
            if segment.ident != "FnOnce" {
                return None;
            }
            let PathArguments::Parenthesized(args) = &segment.arguments else {
                return None;
            };
            if args.inputs.len() != 1 {
                return None;
            }
            let input = args.inputs.first()?;
            let syn::ReturnType::Type(_, output) = &args.output else {
                return None;
            };
            if quote!(#input).to_string() != quote!(#output).to_string() {
                return None;
            }
            target(input, method_generics, mode)
        }),
        _ => None,
    }
}

fn constructor_impl(imp: &syn::ItemImpl) -> syn::Result<TokenStream> {
    let method = imp
        .items
        .iter()
        .find_map(|item| match item {
            syn::ImplItem::Fn(method) if method.sig.ident == "new" => Some(method),
            _ => None,
        })
        .ok_or_else(|| {
            syn::Error::new_spanned(
                &imp.self_ty,
                "#[component(constructor)] requires fn new() -> Self in this impl",
            )
        })?;
    let sig = &method.sig;
    let error = |message| syn::Error::new_spanned(sig, message);
    if !sig.inputs.is_empty() || sig.variadic.is_some() {
        return Err(error(
            "#[component(constructor)] requires a zero-argument constructor: fn new() -> Self",
        ));
    }
    if sig.asyncness.is_some() {
        return Err(error(
            "#[component(constructor)] requires a synchronous constructor; async fn new is not supported",
        ));
    }
    if sig.unsafety.is_some() {
        return Err(error(
            "#[component(constructor)] requires a safe constructor; unsafe fn new is not supported",
        ));
    }
    if !sig.generics.params.is_empty() {
        return Err(error(
            "#[component(constructor)] requires fn new without method generic parameters",
        ));
    }
    if !matches!(&sig.output, syn::ReturnType::Type(_, ty)
        if matches!(ty.as_ref(), Type::Path(path) if path.qself.is_none() && path.path.is_ident("Self")))
    {
        return Err(error(
            "#[component(constructor)] requires fn new() -> Self (return type must be Self)",
        ));
    }
    let cfg: Vec<_> = imp
        .attrs
        .iter()
        .chain(&method.attrs)
        .filter(|a| a.path().is_ident("cfg") || a.path().is_ident("cfg_attr"))
        .collect();
    let ty = &imp.self_ty;
    let (generics, _, where_clause) = imp.generics.split_for_impl();
    Ok(quote! {
        #(#cfg)*
        impl #generics ::eleganceui::dsl::Element for #ty #where_clause {
            type Out = Self;
        }

        #(#cfg)*
        impl #generics ::eleganceui::dsl::ElgNew<()> for #ty #where_clause {
            fn elg_new(_: ()) -> Self::Out {
                Self::new()
            }
        }
    })
}

/// `#[component]` on an impl or a trait of an app.
pub fn of_methods(attr: TokenStream, item: Item) -> syn::Result<TokenStream> {
    expand_inner(attr, item, Mode::Facade)
}

/// `#[dot_helpers]`: the helpers of the workspace's own crates, for by-value builder methods.
pub fn expand_workspace(item: TokenStream) -> TokenStream {
    syn::parse2(item)
        .and_then(|item| expand_inner(TokenStream::new(), item, Mode::Workspace))
        .unwrap_or_else(|error| error.to_compile_error())
}

fn takes_self_by_value(sig: &Signature) -> bool {
    match sig.inputs.first() {
        Some(FnArg::Receiver(receiver)) => {
            receiver.reference.is_none() && receiver.colon_token.is_none()
        }
        _ => false,
    }
}

fn expand_inner(attr: TokenStream, item: Item, mode: Mode) -> syn::Result<TokenStream> {
    let constructor = !attr.is_empty();
    if constructor && syn::parse2::<syn::Ident>(attr.clone())? != "constructor" {
        return Err(syn::Error::new_spanned(
            attr,
            "expected #[component] or #[component(constructor)]",
        ));
    }
    if constructor && !matches!(&item, Item::Impl(imp) if imp.trait_.is_none()) {
        return Err(syn::Error::new_spanned(
            item,
            "#[component(constructor)] goes on the impl with the methods of a struct itself, `new` among them",
        ));
    }
    match item {
        Item::Impl(mut imp) if imp.trait_.is_none() => {
            let registration = if constructor {
                constructor_impl(&imp)?
            } else {
                TokenStream::new()
            };
            let mut additions = Vec::new();
            for item in &imp.items {
                if let syn::ImplItem::Fn(method) = item
                    && matches!(method.vis, Visibility::Public(_))
                {
                    for tokens in helpers(&method.sig, &method.vis, &method.attrs, mode) {
                        additions.push(syn::parse2::<syn::ImplItem>(tokens)?);
                    }
                }
            }
            imp.items.extend(additions);
            Ok(quote!(#imp #registration))
        }
        Item::Trait(mut tr) => {
            let mut additions = Vec::new();
            for item in &tr.items {
                if let syn::TraitItem::Fn(method) = item {
                    for tokens in helpers(&method.sig, &Visibility::Inherited, &method.attrs, mode)
                    {
                        additions.push(syn::parse2::<syn::TraitItem>(tokens)?);
                    }
                }
            }
            tr.items.extend(additions);
            Ok(quote!(#tr))
        }
        item => Err(syn::Error::new_spanned(
            item,
            "expected a trait, or the impl with the methods of a type itself",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expanded(mode: Mode, item: TokenStream) -> String {
        expand_inner(
            TokenStream::new(),
            syn::parse2(item).expect("an item"),
            mode,
        )
        .expect("it expands")
        .to_string()
        .replace(' ', "")
    }

    #[test]
    fn the_workspace_helpers_name_the_core_and_the_ui_crate_not_the_facade() {
        let out = expanded(
            Mode::Workspace,
            quote! {
                impl Thing {
                    pub fn weight(self, weight: impl IntoProp<Weight>) -> View { todo!() }
                }
            },
        );

        assert!(
            out.contains("::elg_core::dot::DotTarget<::elg_ui::Prop<Weight>>"),
            "{out}"
        );
        assert!(!out.contains("::eleganceui"), "{out}");
    }

    #[test]
    fn the_facade_helpers_keep_the_facade_paths() {
        let out = expanded(
            Mode::Facade,
            quote! {
                impl Thing {
                    pub fn weight(mut self, weight: impl IntoProp<Weight>) -> Self { todo!() }
                }
            },
        );

        assert!(
            out.contains("::eleganceui::dot::DotTarget<::eleganceui::prop::Prop<Weight>>"),
            "{out}"
        );
    }

    #[test]
    fn the_workspace_helpers_are_for_methods_that_take_self_by_value() {
        let out = expanded(
            Mode::Workspace,
            quote! {
                impl Thing {
                    pub fn by_value(self, a: impl Into<Edges>) -> View { todo!() }
                    pub fn by_mut_value(mut self, a: impl Into<Edges>) -> Self { todo!() }
                    pub fn by_ref(&self, a: impl Into<Edges>) -> View { todo!() }
                    pub fn by_mut_ref(&mut self, a: impl Into<Edges>) {}
                    pub fn associated(a: impl Into<Edges>) -> Self { todo!() }
                }
            },
        );

        assert!(out.contains("__elg_dot_by_value_0"), "{out}");
        assert!(out.contains("__elg_dot_by_mut_value_0"), "{out}");
        assert!(!out.contains("__elg_dot_by_ref_0"), "{out}");
        assert!(!out.contains("__elg_dot_by_mut_ref_0"), "{out}");
        assert!(!out.contains("__elg_dot_associated_0"), "{out}");
    }

    #[test]
    fn a_number_is_a_float_and_what_cannot_be_named_is_nothing() {
        let out = expanded(
            Mode::Workspace,
            quote! {
                impl Thing {
                    pub fn sized(self, width: impl Number, action: impl Fn() + 'static, rows: Vec<impl IntoView>) -> View { todo!() }
                }
            },
        );

        assert!(
            out.contains("__elg_dot_sized_0(&self)->::elg_core::dot::DotTarget<f32>"),
            "{out}"
        );
        assert!(
            out.contains(
                "__elg_dot_sized_1(&self)->::elg_core::dot::DotTarget<::elg_core::dot::NoDotValues>"
            ),
            "{out}"
        );
        assert!(
            out.contains(
                "__elg_dot_sized_2(&self)->::elg_core::dot::DotTarget<::elg_core::dot::NoDotValues>"
            ),
            "{out}"
        );
    }

    #[test]
    fn a_with_method_gets_a_helper_for_its_options() {
        let out = expanded(
            Mode::Workspace,
            quote! {
                impl Thing {
                    pub fn frame_with(self, options: impl FnOnce(FrameOptions) -> FrameOptions) -> View { todo!() }
                }
            },
        );

        assert!(
            out.contains("__elg_options_frame(&self)->::elg_core::dot::DotTarget<FrameOptions>"),
            "{out}"
        );
    }
}
