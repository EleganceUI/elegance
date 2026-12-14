//! Watching the files of an app: when its sources change, they are built again, and when its module
//! is a new file, it is loaded again. Files are looked at by polling, so that nothing but the standard
//! library is needed, and a change is acted on once it has been left alone for a moment, so that the
//! many writes of one save are one change.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

/// What the watcher found changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Something under the watched paths: the app is to be built again.
    Source,
    /// The module file is a new one, or has been written again: it is to be loaded again.
    Module,
}

/// What is watched, and how often.
#[derive(Debug, Clone)]
pub struct WatchOptions {
    /// Files and folders, the folders with everything inside them.
    pub paths: Vec<PathBuf>,
    /// The file of the module.
    pub module: PathBuf,
    /// How often the files are looked at: 250 ms.
    pub poll: Duration,
    /// How long a change is left alone before it is acted on: 150 ms.
    pub settle: Duration,
}

impl WatchOptions {
    pub fn new(module: impl Into<PathBuf>, paths: Vec<PathBuf>) -> Self {
        Self {
            paths,
            module: module.into(),
            poll: Duration::from_millis(250),
            settle: Duration::from_millis(150),
        }
    }
}

/// A thread that watches until it is dropped.
pub struct Watcher {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Watcher {
    /// Starts watching. `on_change` is called on the thread of the watcher, and is not to take long.
    /// What is there when the watcher starts is not a change.
    pub fn start(options: WatchOptions, on_change: impl Fn(Change) + Send + 'static) -> Self {
        let (stop, stopped) = channel::<()>();

        // Looked at here, and not on the thread, so that what is written once this has returned is a
        // change, whenever the thread begins.
        let mut sources = Watched::new(signature_of(&options.paths));
        let mut module = Watched::new(signature_of(std::slice::from_ref(&options.module)));
        let thread = std::thread::Builder::new()
            .name("elg-hot-reload-watch".into())
            .spawn(move || {
                // A message or the sender going away is the end; a timeout is a time to look.
                while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
                    stopped.recv_timeout(options.poll)
                {
                    if sources.looked(signature_of(&options.paths), options.settle) {
                        on_change(Change::Source);
                    }

                    let module_now = signature_of(std::slice::from_ref(&options.module));

                    if module.looked(module_now, options.settle) {
                        on_change(Change::Module);
                    }
                }
            })
            .ok();

        Self {
            stop: Some(stop),
            thread,
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // Dropping the sender ends the wait of the thread at once.
        self.stop.take();

        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What the files were like, so that a difference is a change: the number of files, and for each
/// the time it was written and its size.
type Signature = Vec<(PathBuf, Option<SystemTime>, u64)>;

/// A signature, and when it last changed if that is not acted on yet.
struct Watched {
    last: Signature,
    changed_at: Option<Instant>,
}

impl Watched {
    fn new(last: Signature) -> Self {
        Self {
            last,
            changed_at: None,
        }
    }

    /// Takes the signature of now. True once, when what changed has been left alone for `settle`.
    fn looked(&mut self, now: Signature, settle: Duration) -> bool {
        if now != self.last {
            self.last = now;
            self.changed_at = Some(Instant::now());

            return false;
        }

        match self.changed_at {
            Some(at) if at.elapsed() >= settle => {
                self.changed_at = None;

                true
            }
            _ => false,
        }
    }
}

fn signature_of(paths: &[PathBuf]) -> Signature {
    let mut signature = Signature::new();

    for path in paths {
        collect(path, &mut signature);
    }

    signature.sort();

    signature
}

/// The files at `path`, and in it if it is a folder. A path that is not there has none.
fn collect(path: &Path, into: &mut Signature) {
    let Ok(metadata) = std::fs::metadata(path) else {
        return;
    };

    if metadata.is_file() {
        into.push((path.to_owned(), metadata.modified().ok(), metadata.len()));

        return;
    }

    let Ok(entries) = std::fs::read_dir(path) else {
        return;
    };

    for entry in entries.flatten() {
        collect(&entry.path(), into);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn watching(folder: &Path, module: &Path) -> (Watcher, Arc<Mutex<Vec<Change>>>) {
        watching_settled(folder, module, Duration::from_millis(40))
    }

    /// With a time to settle that a busy machine does not outlast between two writes.
    fn watching_settled(
        folder: &Path,
        module: &Path,
        settle: Duration,
    ) -> (Watcher, Arc<Mutex<Vec<Change>>>) {
        let found = Arc::new(Mutex::new(Vec::new()));
        let noted = found.clone();
        let mut options = WatchOptions::new(module, vec![folder.to_owned()]);

        options.poll = Duration::from_millis(10);
        options.settle = settle;

        let watcher = Watcher::start(options, move |change| noted.lock().unwrap().push(change));

        (watcher, found)
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("elg-watch-{name}-{}", std::process::id()));

        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();

        folder
    }

    fn wait_for(found: &Arc<Mutex<Vec<Change>>>, count: usize) {
        let limit = Instant::now() + Duration::from_secs(10);

        while found.lock().unwrap().len() < count && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn what_is_there_when_the_watcher_starts_is_not_a_change_and_a_new_file_in_the_sources_is_one()
    {
        let sources = folder("sources");
        let module = sources.join("module.so");

        std::fs::write(sources.join("a.rs"), "one").unwrap();

        let (_watcher, found) = watching(&sources, &sources.join("not-there"));

        std::thread::sleep(Duration::from_millis(150));

        assert!(found.lock().unwrap().is_empty());

        std::fs::write(sources.join("b.rs"), "two").unwrap();
        wait_for(&found, 1);

        assert_eq!(*found.lock().unwrap(), [Change::Source]);

        let _ = module;
        let _ = std::fs::remove_dir_all(&sources);
    }

    #[test]
    fn writes_that_follow_each_other_are_one_change() {
        let sources = folder("burst");
        let (_watcher, found) = watching_settled(
            &sources,
            &sources.join("not-there"),
            Duration::from_millis(400),
        );

        for round in 0..6 {
            std::fs::write(sources.join("a.rs"), format!("{round}")).unwrap();
            std::thread::sleep(Duration::from_millis(15));
        }

        wait_for(&found, 1);
        std::thread::sleep(Duration::from_millis(500));

        assert_eq!(*found.lock().unwrap(), [Change::Source]);

        let _ = std::fs::remove_dir_all(&sources);
    }

    #[test]
    fn a_module_that_appears_or_is_written_again_is_a_change_of_its_own() {
        let sources = folder("module");
        let other = folder("module-file");
        let module = other.join("views.so");
        let (_watcher, found) = watching(&sources, &module);

        std::fs::write(&module, "first").unwrap();
        wait_for(&found, 1);
        std::fs::write(&module, "second, and longer").unwrap();
        wait_for(&found, 2);

        assert_eq!(*found.lock().unwrap(), [Change::Module, Change::Module]);

        let _ = std::fs::remove_dir_all(&sources);
        let _ = std::fs::remove_dir_all(&other);
    }

    #[test]
    fn a_watcher_that_is_dropped_stops_at_once_and_finds_nothing_more() {
        let sources = folder("stop");
        let (watcher, found) = watching(&sources, &sources.join("not-there"));
        let started = Instant::now();

        drop(watcher);

        assert!(started.elapsed() < Duration::from_secs(2));

        std::fs::write(sources.join("a.rs"), "late").unwrap();
        std::thread::sleep(Duration::from_millis(150));

        assert!(found.lock().unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&sources);
    }
}
