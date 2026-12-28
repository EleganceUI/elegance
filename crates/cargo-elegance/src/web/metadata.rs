//! What a package says of its web page, in `[package.metadata.web]` or
//! `[package.metadata.web.<target>]` of its `Cargo.toml` (`title`, `lang`, `base`, `icon`,
//! `assets`, `background-light`, `background-dark`, `features`, and `early-fonts`).
//!
//! What it does not say defaults to the target's name and the background colours of the `elg-ui`
//! dependency that the app builds against.

use super::page::Meta;
use crate::json::Json;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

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

/// Page and build metadata extracted from `[package.metadata.web]` (merged with
/// `[package.metadata.web.<target>]` when present).
pub struct WebMeta {
    target: String,
    table: BTreeMap<String, Json>,
}

impl WebMeta {
    /// Extracts `[package.metadata.web]` and overlays `[package.metadata.web.<target>]` if present.
    pub fn from_package(metadata: Option<&Json>, target: &str) -> Self {
        let mut table = BTreeMap::new();

        if let Some(web) = metadata
            .and_then(|meta| meta.get("web"))
            .and_then(Json::object)
        {
            for (key, value) in web {
                if !matches!(value, Json::Object(_)) {
                    table.insert(key.clone(), value.clone());
                }
            }

            if let Some(sub) = web.get(target).and_then(Json::object) {
                for (key, value) in sub {
                    table.insert(key.clone(), value.clone());
                }
            }
        }

        Self {
            target: target.to_owned(),
            table,
        }
    }

    /// Resolves the page metadata, taking default light/dark background colours from `elg_ui_root`.
    pub fn meta(&self, elg_ui_root: &Path) -> Result<Meta, String> {
        let (light, dark) = default_background_colours(elg_ui_root)?;
        let background_light = validate_hex_color(
            &self.text("background-light").unwrap_or(light),
            "background-light",
        )?;
        let background_dark = validate_hex_color(
            &self.text("background-dark").unwrap_or(dark),
            "background-dark",
        )?;

        Ok(Meta {
            title: self
                .text("title")
                .unwrap_or_else(|| capitalised(&self.target)),
            lang: self.text("lang").unwrap_or_else(|| "en".to_owned()),
            base: self.text("base"),
            icon: self.text("icon"),
            background_light,
            background_dark,
        })
    }

    /// The features that `features` names, when it names any.
    pub fn features(&self) -> Option<Vec<String>> {
        self.strings("features")
    }

    /// The fonts (`Inter`, `InterItalic`, `JetBrainsMono`) that the page fetches before startup.
    pub fn early_fonts(&self) -> Option<Vec<String>> {
        self.strings("early-fonts")
    }

    /// Optional directory (relative to the package's `Cargo.toml`) whose contents are copied into
    /// the page output folder.
    pub fn assets_dir(&self) -> Option<String> {
        self.text("assets")
    }

    fn text(&self, key: &str) -> Option<String> {
        self.table
            .get(key)
            .and_then(|v| v.text().ok())
            .map(str::to_owned)
    }

    fn strings(&self, key: &str) -> Option<Vec<String>> {
        let Some(Json::Array(names)) = self.table.get(key) else {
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
}

/// Reads the light and dark `classic.color.background` colours from `elg-ui`'s generated
/// `default_tokens.rs` so external apps get the exact framework defaults regardless of how
/// `elg-ui` was depended on (path, git, or registry).
pub(crate) fn default_background_colours(elg_ui_root: &Path) -> Result<(String, String), String> {
    let path = elg_ui_root
        .join("src")
        .join("styles")
        .join("tokens")
        .join("default_tokens.rs");
    let source = fs::read_to_string(&path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;

    parse_background_colours(&source).ok_or_else(|| {
        format!(
            "{} has no `classic.color.background` colours",
            path.display()
        )
    })
}

fn parse_background_colours(source: &str) -> Option<(String, String)> {
    let line = source
        .lines()
        .find(|line| line.contains("\"classic.color.background\""))?;
    let mut colours = Vec::new();
    let mut rest = line;

    while let Some(at) = rest.find("Value::Colour(0x") {
        let digits = &rest[at + "Value::Colour(0x".len()..];
        let hex: String = digits.chars().take_while(char::is_ascii_hexdigit).collect();

        if hex.len() == 8 {
            colours.push(rgba_hex_to_css(&hex));
        }

        rest = digits;
    }

    if colours.len() >= 2 {
        Some((colours[0].clone(), colours[1].clone()))
    } else {
        None
    }
}

fn rgba_hex_to_css(hex: &str) -> String {
    if hex[6..8].eq_ignore_ascii_case("ff") {
        format!("#{}", &hex[..6])
    } else {
        format!("#{hex}")
    }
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
    use crate::json::parse;

    #[test]
    fn package_metadata_merges_shared_keys_with_target_overrides() {
        let json = parse(
            r##"{"web": {
                "lang": "fr",
                "assets": "public",
                "title": "Default Title",
                "counter": {
                    "title": "The Counter",
                    "features": ["inspector", "image-jpeg"],
                    "early-fonts": ["Inter"]
                }
            }}"##,
        )
        .unwrap();

        let counter = WebMeta::from_package(Some(&json), "counter");
        assert_eq!(counter.text("title").as_deref(), Some("The Counter"));
        assert_eq!(counter.text("lang").as_deref(), Some("fr"));
        assert_eq!(counter.assets_dir().as_deref(), Some("public"));
        assert_eq!(
            counter.features(),
            Some(vec!["inspector".to_owned(), "image-jpeg".to_owned()])
        );
        assert_eq!(counter.early_fonts(), Some(vec!["Inter".to_owned()]));

        let other = WebMeta::from_package(Some(&json), "other");
        assert_eq!(other.text("title").as_deref(), Some("Default Title"));
        assert_eq!(other.assets_dir().as_deref(), Some("public"));
        assert_eq!(other.features(), None);
    }

    #[test]
    fn default_background_colours_are_parsed_from_default_tokens() {
        let sample = r#"
pub(super) static CLASSIC: &[(&str, Def)] = &[
    ("classic.color.background", Def::Schemes(Value::Colour(0xF5F5F7FF), Value::Colour(0x1C1C1EFF))),
];
"#;

        assert_eq!(
            parse_background_colours(sample),
            Some(("#F5F5F7".to_owned(), "#1C1C1E".to_owned()))
        );
    }

    #[test]
    fn a_name_is_capitalised_for_a_title() {
        assert_eq!(capitalised("counter"), "Counter");
        assert_eq!(capitalised(""), "");
    }
}
