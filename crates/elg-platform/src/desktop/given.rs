//! Files and folders that the person gave the app without a path: on the web, a page is given the bytes of a file that is
//! dropped on it or chosen in the browser's picker, and not where it is. They are kept here under paths of their own
//! (`/given/<n>/<name>`), which the drop and the dialog tell as they tell the paths of a desktop's files.
//! [`read_file`] and [`read_folder`] read either kind: so an app that reads with them reads on every platform.

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// What the files that are kept may come to (256 MiB): the oldest go first, and a larger one is not kept.
pub const KEPT_BYTES: usize = 256 * 1024 * 1024;

/// What is in a folder: a file, or a folder of its own. [`read_folder`] gives them.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FolderEntry {
    pub path: PathBuf,
    pub is_folder: bool,
}

/// A file, or a folder with all that is in it. It is kept as a whole and goes as a whole.
struct Given {
    root: PathBuf,
    /// The files by their paths; none for the bytes of one that was not kept.
    files: BTreeMap<PathBuf, Option<Arc<[u8]>>>,
    bytes: usize,
}

/// What was given, oldest first.
#[derive(Default)]
struct GivenFiles {
    given: VecDeque<Given>,
    bytes: usize,
    next: u64,
    budget: Option<usize>,
}

impl GivenFiles {
    fn budget(&self) -> usize {
        self.budget.unwrap_or(KEPT_BYTES)
    }

    /// Keeps `bytes` as the file `name`, and gives the path it is read by; none for a file larger than all that is
    /// kept. The oldest files go to make room.
    fn add_file(&mut self, name: &str, bytes: Vec<u8>) -> Option<PathBuf> {
        let folder = self.next_folder();
        let path = folder.join(clean_name(name));

        self.keep(path, |path| BTreeMap::from([(path, Some(bytes.into()))]))
    }

    /// Keeps the folder `name` with `files`, each by where it is in the folder, with `/` between the names. A file
    /// without bytes is listed and cannot be read. A folder without files is not kept: nothing could be read of it.
    fn add_folder(&mut self, name: &str, files: Vec<(String, Option<Vec<u8>>)>) -> Option<PathBuf> {
        if files.is_empty() {
            return None;
        }

        let folder = self.next_folder();
        let path = folder.join(clean_name(name));

        self.keep(path, |root| {
            files
                .into_iter()
                .map(|(place, bytes)| {
                    let mut path = root.clone();

                    path.extend(place.split('/').map(clean_name));

                    (path, bytes.map(Into::into))
                })
                .collect()
        })
    }

    fn next_folder(&mut self) -> PathBuf {
        self.next += 1;

        PathBuf::from(format!("/given/{}", self.next))
    }

    fn keep(
        &mut self,
        root: PathBuf,
        files: impl FnOnce(PathBuf) -> BTreeMap<PathBuf, Option<Arc<[u8]>>>,
    ) -> Option<PathBuf> {
        let files = files(root.clone());
        let bytes = files.values().flatten().map(|bytes| bytes.len()).sum();

        if bytes > self.budget() {
            return None;
        }

        while self.bytes + bytes > self.budget() {
            let Some(oldest) = self.given.pop_front() else {
                break;
            };

            self.bytes -= oldest.bytes;
        }

        self.bytes += bytes;
        self.given.push_back(Given {
            root: root.clone(),
            files,
            bytes,
        });

        Some(root)
    }

    /// What `path` was given with.
    fn holding(&self, path: &Path) -> Option<&Given> {
        self.given
            .iter()
            .find(|given| path.starts_with(&given.root))
    }

    fn file(&self, path: &Path) -> Option<Arc<[u8]>> {
        self.holding(path)?.files.get(path)?.clone()
    }

    /// What is directly in the folder `path`, by name; none where it is no folder that was given.
    fn folder(&self, path: &Path) -> Option<Vec<FolderEntry>> {
        let mut entries = Vec::<FolderEntry>::new();

        for file in self.holding(path)?.files.keys() {
            let Ok(place) = file.strip_prefix(path) else {
                continue;
            };
            let mut names = place.components();
            let Some(name) = names.next() else {
                continue;
            };
            let entry = FolderEntry {
                path: path.join(name),
                is_folder: names.next().is_some(),
            };

            // The files are in the order of their paths, so those of one folder come one after the other. One with the
            // name of the folder, which it can have where a character was taken out of it, comes before them.
            match entries.last_mut().filter(|last| last.path == entry.path) {
                Some(last) => last.is_folder |= entry.is_folder,
                None => entries.push(entry),
            }
        }

        (!entries.is_empty()).then_some(entries)
    }
}

/// A name is a name and not a path: what would make it one is taken out.
fn clean_name(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();

    if name.is_empty() || name == "." || name == ".." {
        return "file".to_owned();
    }

    name
}

static GIVEN: Mutex<Option<GivenFiles>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<GivenFiles>> {
    GIVEN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Keeps a file that was given without a path, returning a synthetic path readable by [`read_file`].
pub fn keep_given_file(name: &str, bytes: Vec<u8>) -> Option<PathBuf> {
    lock()
        .get_or_insert_with(GivenFiles::default)
        .add_file(name, bytes)
}

/// Keeps a folder that was given without a path, returning a synthetic path readable by [`read_folder`]. A file is
/// named by where it is in the folder (`2024/a.png`), and one without bytes is listed but cannot be read. None where
/// there are no files, or they come to more than [`KEPT_BYTES`].
pub fn keep_given_folder(name: &str, files: Vec<(String, Option<Vec<u8>>)>) -> Option<PathBuf> {
    lock()
        .get_or_insert_with(GivenFiles::default)
        .add_folder(name, files)
}

/// The bytes of the file at `path`: one that a drop or a dialog told of, or one of a folder that [`read_folder`] read,
/// on any platform. A file that a page was given is read from what the page kept, and any other from the file system.
pub fn read_file(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let path = path.as_ref();
    let kept = lock().as_ref().and_then(|given| given.file(path));

    match kept {
        Some(bytes) => Ok(bytes.to_vec()),
        None => std::fs::read(path),
    }
}

/// What is in the folder at `path`, by name: one that [`choose_folders`](crate::desktop::choose_folders) told of, or a
/// folder that is in one, on any platform. Read the files with [`read_file`], and the folders with this again.
///
/// A folder that a page was given is as it was when it was chosen. A browser does not tell of the folders in it that
/// have no files.
pub fn read_folder(path: impl AsRef<Path>) -> io::Result<Vec<FolderEntry>> {
    let path = path.as_ref();
    let kept = lock().as_ref().and_then(|given| given.folder(path));

    if let Some(entries) = kept {
        return Ok(entries);
    }

    let mut entries = std::fs::read_dir(path)?
        .map(|entry| {
            let path = entry?.path();

            Ok(FolderEntry {
                // A link to a folder is a folder, as it is for who chose it.
                is_folder: path.is_dir(),
                path,
            })
        })
        .collect::<io::Result<Vec<_>>>()?;

    entries.sort_unstable();

    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_given_file_is_read_by_its_path_and_its_name_cannot_leave_its_folder() {
        let path = keep_given_file("../notes.txt", b"hello".to_vec()).unwrap();

        assert_eq!(read_file(&path).unwrap(), b"hello");
        assert_eq!(path.file_name().unwrap(), ".._notes.txt");
        assert!(path.starts_with("/given"));
    }

    #[test]
    fn the_oldest_files_go_to_make_room_and_one_too_large_is_not_kept() {
        let mut given = GivenFiles {
            budget: Some(10),
            ..GivenFiles::default()
        };

        let first = given.add_file("a", vec![1; 6]).unwrap();
        let second = given.add_file("b", vec![2; 4]).unwrap();
        let third = given.add_file("c", vec![3; 5]).unwrap();

        assert!(given.file(&first).is_none());
        assert_eq!(given.file(&second).as_deref(), Some(&[2; 4][..]));
        assert_eq!(given.file(&third).as_deref(), Some(&[3; 5][..]));
        assert!(given.add_file("d", vec![0; 11]).is_none());
    }

    #[test]
    fn a_path_that_was_not_given_is_read_from_the_file_system() {
        let path = std::env::temp_dir().join(format!("elg-given-{}", std::process::id()));

        std::fs::write(&path, b"on disk").unwrap();

        let read = read_file(&path);

        std::fs::remove_file(&path).unwrap();

        assert_eq!(read.unwrap(), b"on disk");
    }

    /// The names in a folder, with a `/` after those of folders.
    fn names(entries: &[FolderEntry]) -> Vec<String> {
        entries
            .iter()
            .map(|entry| {
                let name = entry.path.file_name().unwrap().to_string_lossy();

                format!("{name}{}", if entry.is_folder { "/" } else { "" })
            })
            .collect()
    }

    #[test]
    fn a_given_folder_is_read_folder_by_folder() {
        let root = keep_given_folder(
            "Photos",
            vec![
                ("b.txt".to_owned(), Some(b"b".to_vec())),
                ("2024/may/c.png".to_owned(), Some(b"c".to_vec())),
                ("2024/a.png".to_owned(), Some(b"a".to_vec())),
                ("huge.mov".to_owned(), None),
            ],
        )
        .unwrap();

        assert_eq!(root.file_name().unwrap(), "Photos");
        assert_eq!(
            names(&read_folder(&root).unwrap()),
            ["2024/", "b.txt", "huge.mov"]
        );

        let year = read_folder(root.join("2024")).unwrap();

        assert_eq!(names(&year), ["a.png", "may/"]);
        assert_eq!(read_file(&year[0].path).unwrap(), b"a");
        assert_eq!(read_file(root.join("2024/may/c.png")).unwrap(), b"c");

        assert!(read_file(root.join("huge.mov")).is_err());
        assert!(read_folder(root.join("b.txt")).is_err());
        assert!(read_folder(root.join("2023")).is_err());
    }

    #[test]
    fn a_name_is_listed_once_and_a_folder_without_files_is_not_kept() {
        let files = ["a_/b.txt", "a\\", "a_/c.txt"];
        let files = files.map(|place| (place.to_owned(), Some(b"x".to_vec())));
        let root = keep_given_folder("Odd", files.to_vec()).unwrap();

        assert_eq!(names(&read_folder(&root).unwrap()), ["a_/"]);
        assert_eq!(
            names(&read_folder(root.join("a_")).unwrap()),
            ["b.txt", "c.txt"]
        );
        assert!(keep_given_folder("Empty", Vec::new()).is_none());
    }

    #[test]
    fn a_file_of_a_given_folder_cannot_leave_it() {
        let files = vec![("../../etc/passwd".to_owned(), Some(b"x".to_vec()))];
        let root = keep_given_folder("..", files).unwrap();

        assert_eq!(root.file_name().unwrap(), "file");
        assert_eq!(read_file(root.join("file/file/etc/passwd")).unwrap(), b"x");
    }

    #[test]
    fn a_folder_goes_as_a_whole_to_make_room() {
        let mut given = GivenFiles {
            budget: Some(10),
            ..GivenFiles::default()
        };
        let files = |bytes: usize| {
            vec![
                ("a".to_owned(), Some(vec![1; bytes])),
                ("b".to_owned(), Some(vec![2; 1])),
            ]
        };

        let folder = given.add_folder("one", files(5)).unwrap();

        assert!(given.add_folder("large", files(10)).is_none());
        assert!(given.folder(&folder).is_some());

        given.add_file("c", vec![3; 6]).unwrap();

        assert!(given.folder(&folder).is_none());
        assert!(given.file(&folder.join("b")).is_none());
    }

    #[test]
    fn a_folder_that_was_not_given_is_read_from_the_file_system() {
        let root = std::env::temp_dir().join(format!("elg-given-folder-{}", std::process::id()));

        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("a.txt"), b"a").unwrap();

        let read = read_folder(&root);

        std::fs::remove_dir_all(&root).unwrap();

        assert_eq!(names(&read.unwrap()), ["a.txt", "sub/"]);
        assert!(read_folder(&root).is_err());
    }
}
