//! What keeps the typed dot helpers of `elg-ui` complete: every extension trait of the view layer
//! makes them and is one of the traits that `elg!` calls modifiers through, and no two have a
//! method of one name (a call would be ambiguous, and so would its helper).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The source files under `dir`. Hidden files are not ours: macOS keeps the attributes of `lib.rs` in a
/// file `._lib.rs` beside it on a drive that has no place for them.
fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("the folder is there") {
        let entry = entry.expect("an entry");
        let path = entry.path();

        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }

        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

fn has_attribute(attrs: &[syn::Attribute], name: &str) -> bool {
    attrs
        .iter()
        .any(|a| a.path().segments.last().is_some_and(|s| s.ident == name))
}

struct Found {
    traits: BTreeMap<String, (bool, Vec<String>)>,
    /// Inherent impls of public types, as `path: Type` with the number of builder methods, that
    /// are not marked.
    unmarked_impls: Vec<String>,
}

fn find_in(items: &[syn::Item], found: &mut Found) {
    for item in items {
        match item {
            syn::Item::Trait(tr)
                if matches!(tr.vis, syn::Visibility::Public(_))
                    && tr.ident.to_string().ends_with("Ext") =>
            {
                let methods = tr
                    .items
                    .iter()
                    .filter_map(|i| match i {
                        syn::TraitItem::Fn(f) if !f.sig.ident.to_string().starts_with("__") => {
                            Some(f.sig.ident.to_string())
                        }
                        _ => None,
                    })
                    .collect();

                found.traits.insert(
                    tr.ident.to_string(),
                    (has_attribute(&tr.attrs, "dot_helpers"), methods),
                );
            }
            syn::Item::Impl(imp)
                if imp.trait_.is_none() && !has_attribute(&imp.attrs, "dot_helpers") =>
            {
                let builders = imp
                    .items
                    .iter()
                    .filter(|i| match i {
                        syn::ImplItem::Fn(f) => {
                            matches!(f.vis, syn::Visibility::Public(_))
                                && matches!(f.sig.inputs.first(),
                                    Some(syn::FnArg::Receiver(r)) if r.reference.is_none())
                                && f.sig.inputs.len() > 1
                        }
                        _ => false,
                    })
                    .count();

                if builders > 0 {
                    let ty = &imp.self_ty;

                    found
                        .unmarked_impls
                        .push(format!("{} ({builders} methods)", quote::quote!(#ty)));
                }
            }
            syn::Item::Mod(module) => {
                if let Some((_, inner)) = &module.content {
                    find_in(inner, found);
                }
            }
            _ => {}
        }
    }
}

fn the_view_layer() -> Found {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../elg-ui/src");
    let mut files = Vec::new();
    let mut found = Found {
        traits: BTreeMap::new(),
        unmarked_impls: Vec::new(),
    };

    sources(&root, &mut files);

    for file in files {
        let text = std::fs::read_to_string(&file).expect("the source is readable");
        let parsed = syn::parse_file(&text).unwrap_or_else(|e| panic!("{}: {e}", file.display()));

        let before = found.unmarked_impls.len();

        find_in(&parsed.items, &mut found);

        for entry in &mut found.unmarked_impls[before..] {
            *entry = format!("{}: {entry}", file.display());
        }

        // The impls that `macro_rules!` make are not items for syn: each `impl $name {` is marked.
        let lines: Vec<&str> = text.lines().map(str::trim).collect();

        for (index, line) in lines.iter().enumerate() {
            if line.starts_with("impl $") && line.ends_with('{') && !line.contains(" for ") {
                let marked = index > 0
                    && matches!(
                        lines[index - 1],
                        "#[crate::dot_helpers]" | "#[eleganceui_macros::dot_helpers]"
                    );

                if !marked {
                    found
                        .unmarked_impls
                        .push(format!("{}: {line}", file.display()));
                }
            }
        }
    }

    // Also check macro-generated builder impls in the facade crate (`crates/eleganceui/src`).
    let facade_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../eleganceui/src");
    let mut facade_files = Vec::new();
    sources(&facade_root, &mut facade_files);

    for file in facade_files {
        let text = std::fs::read_to_string(&file).expect("the source is readable");
        let lines: Vec<&str> = text.lines().map(str::trim).collect();

        for (index, line) in lines.iter().enumerate() {
            if line.starts_with("impl $") && line.ends_with('{') && !line.contains(" for ") {
                let marked = index > 0
                    && matches!(
                        lines[index - 1],
                        "#[crate::dot_helpers]" | "#[eleganceui_macros::dot_helpers]"
                    );

                if !marked {
                    found
                        .unmarked_impls
                        .push(format!("{}: {line}", file.display()));
                }
            }
        }
    }

    found
}

#[test]
fn every_extension_trait_of_the_view_layer_makes_the_typed_helpers() {
    let found = the_view_layer();

    assert!(found.traits.len() >= 38, "{:?}", found.traits.keys());

    let without: Vec<_> = found
        .traits
        .iter()
        .filter(|(_, (annotated, _))| !annotated)
        .map(|(name, _)| name.as_str())
        .collect();

    assert!(
        without.is_empty(),
        "no #[crate::dot_helpers] on {without:?}"
    );
}

#[test]
fn every_extension_trait_is_one_that_elg_calls_modifiers_through() {
    let found = the_view_layer();
    let facade = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../eleganceui/src/lib.rs"),
    )
    .expect("the facade is readable");
    let missing: Vec<_> = found
        .traits
        .keys()
        .filter(|name| !facade.contains(&format!("{name} as _")))
        .map(String::as_str)
        .collect();

    assert!(missing.is_empty(), "not in __private::traits: {missing:?}");
}

#[test]
fn no_two_extension_traits_have_a_method_of_one_name() {
    let found = the_view_layer();
    let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
    let mut clashes = BTreeSet::new();

    for (name, (_, methods)) in &found.traits {
        for method in methods {
            if let Some(other) = seen.insert(method, name) {
                clashes.insert(format!("{method}: {other} and {name}"));
            }
        }
    }

    assert!(clashes.is_empty(), "{clashes:#?}");
}

#[test]
fn every_builder_impl_of_the_view_layer_makes_the_typed_helpers() {
    let found = the_view_layer();

    // A type of the view layer with builder methods that is not marked: its methods would take
    // the namespace of a modifier of the same name (`background`, `font`, `padding`, ...).
    assert!(
        found.unmarked_impls.is_empty(),
        "no #[crate::dot_helpers] on:\n{}",
        found.unmarked_impls.join("\n")
    );
}
