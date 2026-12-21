//! What an example says of its page, in the `[package.metadata.web.<example>]` table of its
//! `Cargo.toml` (`title`, `lang`, `icon`, `background-light`, `background-dark`, and `features`, the
//! features of `eleganceui` that the build has instead of its defaults, and `early-fonts`, the complete
//! Latin fonts that the page fetches before the program starts), read from what
//! `cargo metadata` prints. What it does not say is taken from the example's name and from the
//! design tokens, which are the colours of the app.

use super::page::Meta;
use crate::json::{Json, parse};
use std::process::Command;

/// The page of `example`.
pub fn meta_of(example: &str) -> Result<Meta, String> {
    let (light, dark) = crate::tokens::background_colours()?;
    let table = web_table(example).unwrap_or_default();
    let text = |key: &str| {
        table
            .get(key)
            .and_then(|v| v.text().ok())
            .map(str::to_owned)
    };

    Ok(Meta {
        title: text("title").unwrap_or_else(|| capitalised(example)),
        lang: text("lang").unwrap_or_else(|| "en".to_owned()),
        icon: text("icon"),
        background_light: text("background-light").unwrap_or(light),
        background_dark: text("background-dark").unwrap_or(dark),
    })
}

/// The features of `eleganceui` that `features` of the example names, when it names any: the build then has
/// these and no others. Without the key the build has the defaults.
pub fn features_of(example: &str) -> Option<Vec<String>> {
    let table = web_table(example)?;

    features_in(&table)
}

/// The fonts (`Inter`, `InterItalic`, `JetBrainsMono`) that the page of the example fetches before the
/// program starts, when it names them: the others are fetched by the program. Without the key, all three.
pub fn early_fonts_of(example: &str) -> Option<Vec<String>> {
    let table = web_table(example)?;

    strings_in(&table, "early-fonts")
}

fn features_in(table: &std::collections::BTreeMap<String, Json>) -> Option<Vec<String>> {
    strings_in(table, "features")
}

fn strings_in(table: &std::collections::BTreeMap<String, Json>, key: &str) -> Option<Vec<String>> {
    let Some(Json::Array(names)) = table.get(key) else {
        return None;
    };

    Some(
        names
            .iter()
            .filter_map(|name| name.text().ok())
            .map(str::to_owned)
            .collect(),
    )
}

/// The members of `metadata.web.<example>` of the package that has them, if any.
fn web_table(example: &str) -> Option<std::collections::BTreeMap<String, Json>> {
    let output = Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;

    table_in(&text, example)
}

/// The table in the JSON that `cargo metadata` printed.
fn table_in(text: &str, example: &str) -> Option<std::collections::BTreeMap<String, Json>> {
    let Json::Object(root) = parse(text).ok()? else {
        return None;
    };
    let Some(Json::Array(packages)) = root.get("packages") else {
        return None;
    };

    packages.iter().find_map(
        |package| match package.get("metadata")?.get("web")?.get(example)? {
            Json::Object(members) => Some(members.clone()),
            _ => None,
        },
    )
}

fn capitalised(name: &str) -> String {
    let mut chars = name.chars();

    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const METADATA: &str = r##"{"packages": [
        {"name": "other", "metadata": null},
        {"name": "examples", "metadata": {"web": {"counter": {"title": "The counter", "background-dark": "#000000"}}}}
    ]}"##;

    #[test]
    fn the_table_of_an_example_is_found_among_the_packages() {
        let table = table_in(METADATA, "counter").expect("a table");

        assert_eq!(
            table.get("title").and_then(|t| t.text().ok()),
            Some("The counter")
        );
        assert!(table_in(METADATA, "icons").is_none());
        assert!(table_in("not json", "counter").is_none());
    }

    #[test]
    fn the_features_of_an_example_are_the_ones_it_names_and_none_when_it_names_none() {
        let named = r#"{"packages": [{"metadata": {"web": {
            "counter": {"features": ["inspector", "image-jpeg"]},
            "icons": {"title": "Icons"},
            "text": {"features": []}
        }}}]}"#;
        let features = |example: &str| table_in(named, example).and_then(|t| features_in(&t));

        assert_eq!(
            features("counter"),
            Some(vec!["inspector".to_owned(), "image-jpeg".to_owned()])
        );
        assert_eq!(features("icons"), None);
        assert_eq!(features("text"), Some(Vec::new()));
    }

    #[test]
    fn the_early_fonts_of_an_example_are_the_ones_it_names_and_none_when_it_names_none() {
        let named = r#"{"packages": [{"metadata": {"web": {
            "counter": {"early-fonts": ["Inter"]},
            "text": {"title": "Text"}
        }}}]}"#;
        let early =
            |example: &str| table_in(named, example).and_then(|t| strings_in(&t, "early-fonts"));

        assert_eq!(early("counter"), Some(vec!["Inter".to_owned()]));
        assert_eq!(early("text"), None);
    }

    #[test]
    fn a_name_is_capitalised_for_a_title() {
        assert_eq!(capitalised("counter"), "Counter");
        assert_eq!(capitalised(""), "");
    }
}
