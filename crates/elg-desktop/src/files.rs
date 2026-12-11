//! What the dialogs for files are asked.

use std::path::PathBuf;

/// A choice in the list of file types of a dialog: `FileFilter::new("Images", &["png", "jpg"])`. With
/// no extensions it is all files.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileFilter {
    /// What the list shows; empty: "Files".
    pub name: String,
    /// Without the dot ("png"); a leading dot, or `*.`, is dropped.
    pub extensions: Vec<String>,
}

impl FileFilter {
    pub fn new(name: impl Into<String>, extensions: &[&str]) -> Self {
        Self {
            name: name.into(),
            extensions: extensions
                .iter()
                .map(|extension| (*extension).to_owned())
                .collect(),
        }
    }
}

/// How `choose_files` asks.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OpenFilesOptions {
    /// The file type list; empty: all files.
    pub filters: Vec<FileFilter>,
    /// Where it opens; none: the system's choice.
    pub directory: Option<PathBuf>,
    /// Whether several files can be chosen.
    pub multiple: bool,
}

/// How `choose_save_file` asks.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SaveFileOptions {
    pub filters: Vec<FileFilter>,
    pub directory: Option<PathBuf>,
    /// The suggested file name.
    pub name: String,
}

/// How `choose_folders` asks.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChooseFolderOptions {
    pub directory: Option<PathBuf>,
    pub multiple: bool,
}

/// A file type as a backend gets it: with a name, and extensions that are clean. An empty list of
/// extensions is all files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogFilter {
    pub name: String,
    pub extensions: Vec<String>,
}

/// The filters of an app as the dialogs take them: an empty name is "Files", a leading `*.` or `.` of
/// an extension is dropped, and the extensions that are then empty are left out.
pub fn normalise_filters(filters: &[FileFilter]) -> Vec<DialogFilter> {
    filters
        .iter()
        .map(|filter| DialogFilter {
            name: if filter.name.trim().is_empty() {
                "Files".to_owned()
            } else {
                filter.name.clone()
            },
            extensions: filter
                .extensions
                .iter()
                .map(|extension| clean_extension(extension))
                .filter(|extension| !extension.is_empty())
                .collect(),
        })
        .collect()
}

fn clean_extension(extension: &str) -> String {
    let extension = extension.trim();
    let extension = extension.strip_prefix("*.").unwrap_or(extension);

    extension.strip_prefix('.').unwrap_or(extension).to_owned()
}

/// The name of a file that a save dialog suggests: the part after the last separator, as a path
/// with folders in it is not a name.
pub fn save_file_name(name: &str) -> String {
    name.rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filter_without_a_name_is_files_and_extensions_lose_their_dot() {
        let filters = normalise_filters(&[
            FileFilter::new("Images", &["png", ".jpg", "*.jpeg", " gif "]),
            FileFilter::new("", &["txt"]),
            FileFilter::new("  ", &[]),
        ]);

        assert_eq!(filters[0].name, "Images");
        assert_eq!(filters[0].extensions, ["png", "jpg", "jpeg", "gif"]);
        assert_eq!(filters[1].name, "Files");
        assert_eq!(filters[2].name, "Files");
    }

    #[test]
    fn extensions_that_are_nothing_are_left_out_and_no_extensions_is_all_files() {
        let filters = normalise_filters(&[FileFilter::new("Any", &["", ".", "*.", "  "])]);

        assert!(filters[0].extensions.is_empty());
        assert!(normalise_filters(&[]).is_empty());

        // Only one dot is the leading one.
        let tar = normalise_filters(&[FileFilter::new("Archives", &[".tar.gz"])]);

        assert_eq!(tar[0].extensions, ["tar.gz"]);
    }

    #[test]
    fn a_suggested_name_is_a_file_name_and_not_a_path() {
        assert_eq!(save_file_name("photo.png"), "photo.png");
        assert_eq!(save_file_name("/etc/passwd"), "passwd");
        assert_eq!(save_file_name("..\\..\\secret.txt"), "secret.txt");
        assert_eq!(save_file_name("folder/"), "");
        assert_eq!(save_file_name("  "), "");
        assert_eq!(save_file_name(""), "");
    }
}
