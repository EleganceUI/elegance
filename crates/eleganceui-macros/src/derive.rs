// #[derive(DotValues)] on an enum: each unit variant becomes a leading-dot name, in snake_case
// (`TopLeading` is `.top_leading`). It implements DotValues (a namespace whose fields are the
// variants, for typed lookup and completion), From and IntoProp from each name's Dot, so the
// names work wherever the enum is expected. The enum must be Clone: `.name` clones the field.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Fields, Ident};

pub fn expand(input: TokenStream) -> TokenStream {
    match expand_inner(input) {
        Ok(tokens) => tokens,
        Err(error) => error.to_compile_error(),
    }
}

/// The words of a name in lowercase with `between` in between: `TopLeading` -> `top_leading`, `HTTPServer` ->
/// `http_server`, `Digit0` -> `digit0`.
pub(crate) fn words(name: &Ident, between: char) -> String {
    let name = name.to_string();
    let name = name.trim_start_matches("r#");
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            let prev = chars[i - 1];
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_ascii_lowercase());
            if prev.is_ascii_lowercase()
                || prev.is_ascii_digit()
                || (prev.is_ascii_uppercase() && next_lower)
            {
                out.push(between);
            }
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// An error for an enum with parameters, which the derive called `derive` cannot make.
pub(crate) fn no_generics(input: &DeriveInput, derive: &str) -> syn::Result<()> {
    if input.generics.params.is_empty() {
        return Ok(());
    }

    Err(syn::Error::new_spanned(
        &input.generics,
        format!("#[derive({derive})] doesn't support generic enums"),
    ))
}

fn expand_inner(input: TokenStream) -> syn::Result<TokenStream> {
    let input: DeriveInput = syn::parse2(input)?;
    let Data::Enum(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "#[derive(DotValues)] works on enums",
        ));
    };

    no_generics(&input, "DotValues")?;

    let name = &input.ident;
    let vis = &input.vis;
    let values = format_ident!("{}DotValues", name);
    let dot = quote!(::eleganceui::dot);

    let mut fields = Vec::new();
    let mut variants = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for variant in &data.variants {
        // Only unit variants have a single value to name.
        if !matches!(variant.fields, Fields::Unit) {
            continue;
        }
        let text = words(&variant.ident, '_');
        if matches!(text.as_str(), "self" | "Self" | "super" | "crate") {
            return Err(syn::Error::new_spanned(
                &variant.ident,
                format!("`.{text}` can't be a name"),
            ));
        }
        if !seen.insert(text.clone()) {
            return Err(syn::Error::new_spanned(
                &variant.ident,
                format!(
                    "variant `{}` collides with another variant's `.{text}` name",
                    variant.ident
                ),
            ));
        }
        // Raw, so keywords (`Move` -> `.move`) work as fields too.
        fields.push(Ident::new_raw(&text, variant.ident.span()));
        variants.push(&variant.ident);
    }

    let conversions = fields.iter().zip(&variants).map(|(field, variant)| {
        let ty = crate::dot::name_type(field, &dot);
        quote! {
            impl ::core::convert::From<#ty> for #name {
                fn from(_: #ty) -> #name { #name::#variant }
            }
            impl ::eleganceui::IntoProp<#name> for #ty {
                fn into_prop(self) -> ::eleganceui::Prop<#name> { ::eleganceui::Prop::Value(#name::#variant) }
            }
        }
    });

    Ok(quote! {
        /// The values `.name` can stand for where this enum is expected.
        #[doc(hidden)]
        #[allow(non_camel_case_types)]
        #vis struct #values { #(pub #fields: #name),* }

        impl ::core::default::Default for #values {
            fn default() -> Self {
                Self { #(#fields: #name::#variants),* }
            }
        }

        impl #dot::DotValues for #name {
            type Values = #values;
        }

        impl #dot::DotEnum for #name {}

        #(#conversions)*
    })
}

#[cfg(test)]
mod tests {
    use super::words;
    use quote::format_ident;

    #[test]
    fn variant_names_become_words_in_lowercase() {
        let snake_case = |name: &str| words(&format_ident!("{name}"), '_');

        assert_eq!(snake_case("Compact"), "compact");
        assert_eq!(snake_case("TopLeading"), "top_leading");
        assert_eq!(snake_case("HTTPServer"), "http_server");
        assert_eq!(snake_case("Digit0"), "digit0");
        assert_eq!(snake_case("F12"), "f12");
        assert_eq!(snake_case("Title2Bold"), "title2_bold");
        assert_eq!(words(&format_ident!("TopLeading"), '-'), "top-leading");
    }
}
