//! What a page asks the browser's file picker for, from what an app asks a dialog.

use crate::desktop::DialogFilter;

/// The `accept` of an `<input type="file">` for `filters`: the extensions of all of them, as `.png,.jpg`. The picker
/// has one list of types and no choice between them. None is all files: with no filters, with one that is all files, and
/// with an extension that the list cannot say.
pub fn accept_of(filters: &[DialogFilter]) -> Option<String> {
    let mut tokens: Vec<String> = Vec::new();

    for filter in filters {
        if filter.extensions.is_empty() {
            return None;
        }

        for extension in &filter.extensions {
            // A comma ends an entry of the list, and the picker would take what is after it for another type.
            if extension.contains(',') || extension.chars().any(char::is_control) {
                return None;
            }

            let token = format!(".{}", extension.to_lowercase());

            if !tokens.contains(&token) {
                tokens.push(token);
            }
        }
    }

    (!tokens.is_empty()).then(|| tokens.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{FileFilter, normalise_filters};

    fn accept(filters: &[FileFilter]) -> Option<String> {
        accept_of(&normalise_filters(filters))
    }

    #[test]
    fn the_extensions_of_every_filter_are_accepted_once() {
        let filters = [
            FileFilter::new("Images", &["png", ".JPG", "*.jpeg"]),
            FileFilter::new("Photos", &["jpg", "heic"]),
        ];

        assert_eq!(accept(&filters).as_deref(), Some(".png,.jpg,.jpeg,.heic"));
    }

    #[test]
    fn all_files_are_accepted_with_no_filters_and_with_one_that_is_all_files() {
        assert_eq!(accept(&[]), None);
        assert_eq!(
            accept(&[
                FileFilter::new("Images", &["png"]),
                FileFilter::new("All files", &[]),
            ]),
            None
        );
    }

    #[test]
    fn an_extension_cannot_add_a_type_of_its_own() {
        assert_eq!(accept(&[FileFilter::new("Odd", &["png,image/*"])]), None);
        assert_eq!(
            accept(&[FileFilter::new("Odd", &["png\n"])]).as_deref(),
            Some(".png")
        );
        assert_eq!(accept(&[FileFilter::new("Odd", &["p\0ng"])]), None);
    }
}
