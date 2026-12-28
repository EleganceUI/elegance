//! What keeps the modifiers of `elg-ui` complete: every trait of modifiers makes the typed dot helpers and is one of
//! the traits that `elg!` calls modifiers through, no two have a method of one name (a call would be ambiguous, and so
//! would its helper), every family has its derive, and every view of the framework has the families.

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

/// A trait of modifiers.
struct Modifiers {
    makes_helpers: bool,
    /// The method that the others are made of, of a family that components derive.
    family: Option<String>,
    methods: Vec<String>,
}

struct Found {
    traits: BTreeMap<String, Modifiers>,
    /// Inherent impls of public types, as `path: Type` with the number of builder methods, that
    /// are not marked.
    unmarked_impls: Vec<String>,
}

fn find_in(items: &[syn::Item], found: &mut Found) {
    for item in items {
        match item {
            syn::Item::Trait(tr)
                if matches!(tr.vis, syn::Visibility::Public(_))
                    && (tr.ident == "Placement" || tr.ident.to_string().ends_with("Ext")) =>
            {
                let methods: Vec<String> = tr
                    .items
                    .iter()
                    .filter_map(|i| match i {
                        syn::TraitItem::Fn(f) if !f.sig.ident.to_string().starts_with("__") => {
                            Some(f.sig.ident.to_string())
                        }
                        _ => None,
                    })
                    .collect();

                // The name for all of the families together has no modifiers of its own.
                if methods.is_empty() {
                    continue;
                }

                let family = tr
                    .attrs
                    .iter()
                    .find(|a| has_attribute(std::slice::from_ref(a), "modifier_family"))
                    .map(|a| {
                        a.parse_args::<syn::Ident>()
                            .expect("the method that the family is made of")
                            .to_string()
                    });
                let makes_helpers = family.is_some() || has_attribute(&tr.attrs, "dot_helpers");

                found.traits.insert(
                    tr.ident.to_string(),
                    Modifiers {
                        makes_helpers,
                        family,
                        methods,
                    },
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
fn every_trait_of_modifiers_makes_the_typed_helpers() {
    let found = the_view_layer();

    // Ten families, `Placement` and `ShapeExt`.
    assert!(found.traits.len() >= 12, "{:?}", found.traits.keys());

    let without: Vec<_> = found
        .traits
        .iter()
        .filter(|(_, modifiers)| !modifiers.makes_helpers)
        .map(|(name, _)| name.as_str())
        .collect();

    assert!(
        without.is_empty(),
        "no #[crate::dot_helpers] or #[crate::modifier_family(..)] on {without:?}"
    );
}

#[test]
fn every_family_has_a_derive_that_writes_its_method() {
    let found = the_view_layer();
    let macros = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let derives = std::fs::read_to_string(macros.join("lib.rs")).expect("the macros are readable");
    let written = std::fs::read_to_string(macros.join("ext.rs")).expect("the macros are readable");
    let missing: Vec<_> = found
        .traits
        .iter()
        .filter_map(|(name, modifiers)| Some((name, modifiers.family.as_ref()?)))
        .filter(|(name, hook)| {
            !derives.contains(&format!("#[proc_macro_derive({name}"))
                || !written.contains(&format!("(\"{name}\", \"{hook}\")"))
        })
        .collect();

    assert!(missing.is_empty(), "no derive for {missing:?}");
}

#[test]
fn every_modifier_of_a_family_is_tested_on_its_own() {
    let found = the_view_layer();
    let test = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../eleganceui/tests/single_modifiers.rs"),
    )
    .expect("the test is readable");
    let named: BTreeSet<&str> = test
        .lines()
        .filter_map(|line| line.trim().strip_suffix(','))
        .collect();
    let mut missing = Vec::new();

    for modifiers in found.traits.values() {
        let Some(hook) = &modifiers.family else {
            continue;
        };

        for method in &modifiers.methods {
            // The one with options comes with the one without.
            let comes_with = method
                .strip_suffix("_with")
                .is_some_and(|plain| modifiers.methods.iter().any(|m| m == plain));

            if method != hook && !comes_with && !named.contains(method.as_str()) {
                missing.push(method);
            }
        }
    }

    assert!(
        missing.is_empty(),
        "not in `only(..)` of eleganceui/tests/single_modifiers.rs: {missing:?}"
    );
}

/// The types that `trait_name` is implemented for, by the lines that say so.
fn implementors(text: &str, trait_name: &str) -> BTreeSet<String> {
    let says = format!("{trait_name} for ");

    text.lines()
        .map(str::trim)
        .filter(|line| line.starts_with("impl"))
        .filter_map(|line| line.split_once(&says))
        .map(|(_, ty)| {
            let ty = ty.split(" {").next().unwrap_or(ty);

            ty.split(" where").next().unwrap_or(ty).to_owned()
        })
        .collect()
}

#[test]
fn every_view_of_the_framework_has_the_families() {
    let mut files = Vec::new();

    for source in ["../elg-ui/src", "../eleganceui/src"] {
        sources(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join(source),
            &mut files,
        );
    }

    // What is around a component has the families of the component, and `C` is every component.
    let of_components = ["Modified<C>", "Placed<C>", "C"];
    let mut views = 0;
    let mut without = Vec::new();

    for file in files {
        let text = std::fs::read_to_string(&file).expect("the source is readable");
        let basic = implementors(&text, "BasicView");

        for view in implementors(&text, "IntoView") {
            views += 1;

            if !basic.contains(&view) && !of_components.contains(&view.as_str()) {
                without.push(format!("{}: {view}", file.display()));
            }
        }
    }

    assert!(views >= 60, "only {views} views were found");
    assert!(
        without.is_empty(),
        "no `impl BasicView` for:\n{}",
        without.join("\n")
    );
}

#[test]
fn every_trait_of_modifiers_is_one_that_elg_calls_modifiers_through() {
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
fn no_two_traits_of_modifiers_have_a_method_of_one_name() {
    let found = the_view_layer();
    let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
    let mut clashes = BTreeSet::new();

    for (name, modifiers) in &found.traits {
        for method in &modifiers.methods {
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
