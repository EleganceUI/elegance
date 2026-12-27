//! What an example says of its page, in the `[package.metadata.web.<example>]` table of its
//! `Cargo.toml` (`title`, `lang`, `icon`, `background-light`, `background-dark`, and `features`, the
//! features of `eleganceui` that the build has instead of its defaults, and `early-fonts`, the complete
//! Latin fonts that the page fetches before the program starts), read from what
//! `cargo metadata` prints. What it does not say is taken from the example's name and from the
//! design tokens, which are the colours of the app.

use super::page::Meta;
use crate::json::{Json, parse};
use std::process::Command;

/// Validates a CSS hex color (`#rrggbb` or `#rrggbbaa`) to prevent CSS injection in `<style>`.
fn validate_hex_color(value: &str, key: &str) -> Result<String, String> {
    let hex = value
        .strip_prefix('#')
        .filter(|rest| {
            (rest.len() == 6 || rest.len() == 8) && rest.bytes().all(|b| b.is_ascii_hexdigit())
        })
        .ok_or_else(|| {
            format!("`{key}` must be a `#rrggbb` or `#rrggbbaa` hex colour, got `{value}`")
        })?;

    Ok(format!("#{hex}"))
}
pub struct ExampleMeta {
    example: String,
    table: std::collections::BTreeMap<String, Json>,
}

impl ExampleMeta {
    /// Runs `cargo metadata` once and extracts `[package.metadata.web.<example>]`, returning an
    /// error if `cargo metadata` fails or produces invalid JSON.
    pub fn load(example: &str) -> Result<Self, String> {
        let table = web_table(example)?.unwrap_or_default();

        Ok(Self {
            example: example.to_owned(),
            table,
        })
    }

    /// The page metadata of `example`.
    pub fn meta(&self) -> Result<Meta, String> {
        let (light, dark) = crate::tokens::background_colours()?;
        let text = |key: &str| {
            self.table
                .get(key)
                .and_then(|v| v.text().ok())
                .map(str::to_owned)
        };

        let background_light = validate_hex_color(
            &text("background-light").unwrap_or(light),
            "background-light",
        )?;
        let background_dark =
            validate_hex_color(&text("background-dark").unwrap_or(dark), "background-dark")?;

        Ok(Meta {
            title: text("title").unwrap_or_else(|| capitalised(&self.example)),
            lang: text("lang").unwrap_or_else(|| "en".to_owned()),
            base: text("base"),
            icon: text("icon"),
            background_light,
            background_dark,
        })
    }

    /// The features of `eleganceui` that `features` of the example names, when it names any.
    pub fn features(&self) -> Option<Vec<String>> {
        features_in(&self.table)
    }

    /// The fonts (`Inter`, `InterItalic`, `JetBrainsMono`) that the page fetches before startup.
    pub fn early_fonts(&self) -> Option<Vec<String>> {
        strings_in(&self.table, "early-fonts")
    }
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
fn web_table(example: &str) -> Result<Option<std::collections::BTreeMap<String, Json>>, String> {
    let output = Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .output()
        .map_err(|error| format!("could not run `cargo metadata`: {error}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);

        return Err(format!(
            "`cargo metadata` failed ({}): {}",
            output.status,
            stderr.trim()
        ));
    }

    let text = String::from_utf8(output.stdout)
        .map_err(|error| format!("`cargo metadata` output was not UTF-8: {error}"))?;

    table_in(&text, example)
}

/// The table in the JSON that `cargo metadata` printed.
fn table_in(
    text: &str,
    example: &str,
) -> Result<Option<std::collections::BTreeMap<String, Json>>, String> {
    let Json::Object(root) = parse(text)? else {
        return Err("`cargo metadata` did not return a JSON object".to_owned());
    };
    let Some(Json::Array(packages)) = root.get("packages") else {
        return Err("`cargo metadata` had no `packages` array".to_owned());
    };

    Ok(packages.iter().find_map(|package| {
        match package.get("metadata")?.get("web")?.get(example)? {
            Json::Object(members) => Some(members.clone()),
            _ => None,
        }
    }))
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
        let table = table_in(METADATA, "counter")
            .expect("valid metadata")
            .expect("a table");

        assert_eq!(
            table.get("title").and_then(|t| t.text().ok()),
            Some("The counter")
        );
        assert!(table_in(METADATA, "icons").expect("valid").is_none());
        assert!(table_in("not json", "counter").is_err());
    }

    #[test]
    fn the_features_of_an_example_are_the_ones_it_names_and_none_when_it_names_none() {
        let named = r#"{"packages": [{"metadata": {"web": {
            "counter": {"features": ["inspector", "image-jpeg"]},
            "icons": {"title": "Icons"},
            "text": {"features": []}
        }}}]}"#;
        let features = |example: &str| {
            table_in(named, example)
                .expect("valid")
                .and_then(|t| features_in(&t))
        };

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
        let early = |example: &str| {
            table_in(named, example)
                .expect("valid")
                .and_then(|t| strings_in(&t, "early-fonts"))
        };

        assert_eq!(early("counter"), Some(vec!["Inter".to_owned()]));
        assert_eq!(early("text"), None);
    }

    #[test]
    fn a_name_is_capitalised_for_a_title() {
        assert_eq!(capitalised("counter"), "Counter");
        assert_eq!(capitalised(""), "");
    }
}
