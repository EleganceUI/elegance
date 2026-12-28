//! Files that the person gave the app without a path: on the web, a page is given the bytes of a file that is
//! dropped on it or chosen in the browser's file picker, and not where it is. They are kept here under paths of their
//! own (`/given/<n>/<name>`), which the drop and the dialog tell as they tell the paths of a desktop's files, and
//! [`read_file`] reads either kind: so an app that reads a file with it reads it on every platform.

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// What the files that are kept may come to (256 MiB): the oldest go first, and a larger one is not kept.
pub const KEPT_BYTES: usize = 256 * 1024 * 1024;

/// The files that were given, oldest first.
#[derive(Default)]
struct GivenFiles {
    files: VecDeque<(PathBuf, Arc<[u8]>)>,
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
    fn add(&mut self, name: &str, bytes: Vec<u8>) -> Option<PathBuf> {
        if bytes.len() > self.budget() {
            return None;
        }

        // A name is a name and not a path: what would make it one is taken out.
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
        let name = if name.is_empty() || name == "." || name == ".." {
            "file".to_owned()
        } else {
            name
        };

        self.next += 1;

        let path = PathBuf::from(format!("/given/{}/{name}", self.next));

        while self.bytes + bytes.len() > self.budget() {
            let Some((_, oldest)) = self.files.pop_front() else {
                break;
            };

            self.bytes -= oldest.len();
        }

        self.bytes += bytes.len();
        self.files.push_back((path.clone(), bytes.into()));

        Some(path)
    }

    fn get(&self, path: &Path) -> Option<Arc<[u8]>> {
        self.files
            .iter()
            .find(|(given, _)| given == path)
            .map(|(_, bytes)| bytes.clone())
    }
}

static GIVEN: Mutex<Option<GivenFiles>> = Mutex::new(None);

/// Keeps a file that was given without a path, returning a synthetic path readable by [`read_file`].
pub fn keep_given_file(name: &str, bytes: Vec<u8>) -> Option<PathBuf> {
    let mut given = GIVEN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    given
        .get_or_insert_with(GivenFiles::default)
        .add(name, bytes)
}

/// The bytes of the file at `path`: one that a drop or a dialog told of, on any platform. A file that a page was
/// given is read from what the page kept, and any other from the file system.
pub fn read_file(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let path = path.as_ref();
    let kept = GIVEN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        .and_then(|given| given.get(path));

    match kept {
        Some(bytes) => Ok(bytes.to_vec()),
        None => std::fs::read(path),
    }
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

        let first = given.add("a", vec![1; 6]).unwrap();
        let second = given.add("b", vec![2; 4]).unwrap();
        let third = given.add("c", vec![3; 5]).unwrap();

        assert!(given.get(&first).is_none());
        assert_eq!(given.get(&second).as_deref(), Some(&[2; 4][..]));
        assert_eq!(given.get(&third).as_deref(), Some(&[3; 5][..]));
        assert!(given.add("d", vec![0; 11]).is_none());
    }

    #[test]
    fn a_path_that_was_not_given_is_read_from_the_file_system() {
        let path = std::env::temp_dir().join(format!("elg-given-{}", std::process::id()));

        std::fs::write(&path, b"on disk").unwrap();

        let read = read_file(&path);

        std::fs::remove_file(&path).unwrap();

        assert_eq!(read.unwrap(), b"on disk");
    }
}
