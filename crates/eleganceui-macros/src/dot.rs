use std::collections::BTreeMap;

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Expr, Ident, Token, Type, braced, bracketed,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
};

struct Entry {
    name: Ident,
    conversions: Vec<(Type, Expr)>,
}

struct Dots {
    entries: Vec<Entry>,
    namespaces: Vec<(Type, Vec<Type>)>,
}

impl Parse for Dots {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut entries = Vec::new();
        let mut namespaces = Vec::new();
        while !input.is_empty() {
            let name: Ident = input.parse()?;
            let body;
            braced!(body in input);
            if name == "namespaces" {
                while !body.is_empty() {
                    let target = body.parse()?;
                    body.parse::<Token![=>]>()?;
                    let sources;
                    bracketed!(sources in body);
                    namespaces.push((
                        target,
                        Punctuated::<Type, Token![,]>::parse_terminated(&sources)?
                            .into_iter()
                            .collect(),
                    ));
                    if !body.is_empty() {
                        body.parse::<Token![,]>()?;
                    }
                }
            } else {
                let mut conversions = Vec::new();
                while !body.is_empty() {
                    let ty = body.parse()?;
                    body.parse::<Token![=>]>()?;
                    conversions.push((ty, body.parse()?));
                    if !body.is_empty() {
                        body.parse::<Token![,]>()?;
                    }
                }
                entries.push(Entry { name, conversions });
            }
        }
        Ok(Self {
            entries,
            namespaces,
        })
    }
}

pub fn expand(input: TokenStream) -> TokenStream {
    match syn::parse2::<Dots>(input).and_then(generate) {
        Ok(tokens) => tokens,
        Err(error) => error.to_compile_error(),
    }
}

/// The `Dot` type named `name` (`r#move` is `move`): `#dot::Dot<(#dot::chars::m, ...)>`, with
/// `dot` the path of `eleganceui::dot`. Spans point at `name`, for errors.
pub fn name_type(name: &Ident, dot: &TokenStream) -> TokenStream {
    let text = name.to_string();
    let text = text.trim_start_matches("r#");
    let chars = text.chars().map(|c| {
        let char_name = match c {
            '_' => "__".to_string(),
            '0'..='9' => format!("_{c}"),
            // Identifiers in elg! are ASCII; anything else gets a type that doesn't exist.
            c if c.is_ascii_alphabetic() => c.to_string(),
            _ => "unsupported_character".to_string(),
        };
        let ident = Ident::new(&char_name, name.span());
        quote!(#dot::chars::#ident)
    });
    quote!(#dot::Dot<(#(#chars,)*)>)
}

fn generate(dots: Dots) -> syn::Result<TokenStream> {
    let mut targets: BTreeMap<String, (Type, Vec<Ident>)> = BTreeMap::new();
    let markers = dots.entries.iter().map(|entry| {
        let name = &entry.name;
        let ty = name_type(name, &quote!(self));
        let conversions = entry.conversions.iter().map(|(ty, value)| {
            quote! {
                impl From<#name> for #ty {
                    fn from(_: #name) -> #ty { #value }
                }
            }
        });
        quote! {
            pub type #name = #ty;
            #(#conversions)*
        }
    });
    for entry in &dots.entries {
        for (ty, _) in &entry.conversions {
            targets
                .entry(quote!(#ty).to_string())
                .or_insert_with(|| (ty.clone(), Vec::new()))
                .1
                .push(entry.name.clone());
        }
    }
    // Namespace-only aliases describe existing blanket/IntoProp conversions, without adding
    // From impls that could overlap them. Sources always refer to the original marker table.
    let mut aliases = Vec::new();
    let mut prop_namespaces: Vec<(Type, Vec<Type>)> = Vec::new();
    for (ty, sources) in dots.namespaces {
        if let Some(inner) = prop_inner(&ty) {
            prop_namespaces.push((inner, sources.clone()));
        }

        let mut fields = Vec::new();
        for source in sources {
            let Some((_, names)) = targets.get(&quote!(#source).to_string()) else {
                return Err(syn::Error::new_spanned(
                    source,
                    "unknown dot namespace source",
                ));
            };
            for name in names {
                if !fields.contains(name) {
                    fields.push(name.clone());
                }
            }
        }
        aliases.push((ty, fields));
    }
    let namespaces = targets
        .values()
        .cloned()
        .map(|(ty, fields)| (ty, fields, true))
        .chain(aliases.into_iter().map(|(ty, fields)| (ty, fields, false)))
        .map(|(ty, fields, direct)| {
            let suffix: String = quote!(#ty)
                .to_string()
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            let name = format_ident!("{}Values", suffix);
            if direct {
                // A type with From impls holds its values, so a parameter of exactly that type
                // works.
                quote! {
                    #[derive(Clone)]
                    pub struct #name { #(pub #fields: #ty),* }
                    impl Default for #name {
                        fn default() -> Self {
                            Self { #(#fields: <#ty as From<#fields>>::from(Dot::NEW)),* }
                        }
                    }
                    impl DotValues for #ty { type Values = #name; }
                }
            } else {
                // The dots themselves, which convert through the parameter's Into/IntoProp.
                quote! {
                    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
                    pub struct #name { #(pub #fields: #fields),* }
                    impl DotValues for #ty { type Values = #name; }
                }
            }
        });
    // A name is also a prop of each type it converts to, and of what the props of the namespaces
    // take: `.accent` is a `ThemeColor`, which is a prop of a colour.
    let mut prop_impls = Vec::new();
    let mut made: Vec<(String, String)> = Vec::new();
    let mut add_prop = |name: &Ident, target: &Type, body: TokenStream| {
        let key = (name.to_string(), quote!(#target).to_string());

        if made.contains(&key) {
            return;
        }

        made.push(key);
        prop_impls.push(quote! {
            impl ::eleganceui::IntoProp<#target> for #name {
                fn into_prop(self) -> ::eleganceui::Prop<#target> {
                    #body
                }
            }
        });
    };

    for entry in &dots.entries {
        for (ty, value) in &entry.conversions {
            add_prop(&entry.name, ty, quote!(::eleganceui::Prop::Value(#value)));
        }
    }

    for (prop, sources) in &prop_namespaces {
        for source in sources {
            for entry in &dots.entries {
                for (ty, value) in &entry.conversions {
                    if quote!(#ty).to_string() == quote!(#source).to_string() {
                        add_prop(
                            &entry.name,
                            prop,
                            quote!(::eleganceui::IntoProp::<#prop>::into_prop(#value)),
                        );
                    }
                }
            }
        }
    }

    let fields = dots.entries.iter().map(|e| &e.name);
    Ok(quote! {
        #(#markers)*
        #(#prop_impls)*
        /// All leading-dot markers, for receivers without typed completion helpers.
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub struct Values { #(pub #fields: #fields),* }
        #(#namespaces)*
    })
}

/// `X` of `Prop<X>`.
fn prop_inner(ty: &Type) -> Option<Type> {
    let Type::Path(path) = ty else {
        return None;
    };
    let last = path.path.segments.last()?;

    if last.ident != "Prop" {
        return None;
    }

    match &last.arguments {
        syn::PathArguments::AngleBracketed(arguments) => match arguments.args.first()? {
            syn::GenericArgument::Type(inner) => Some(inner.clone()),
            _ => None,
        },
        _ => None,
    }
}
