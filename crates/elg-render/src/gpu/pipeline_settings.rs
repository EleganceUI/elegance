//! Where the pipeline cache lives and how big it may get: the app's cache folder by default, moved
//! or turned off by the app or by whoever runs it.

use crate::gpu::pipeline_cache::DEFAULT_CAP;
use elg_core::cache_folder::{self, Lookup, Os, Switch};
use elg_core::log_warning;
use std::path::{Path, PathBuf};

const FOLDER_VARIABLE: &str = "ELG_PIPELINE_CACHE";
const LIMIT_VARIABLE: &str = "ELG_PIPELINE_CACHE_LIMIT";

/// Where the pipeline cache is kept and for how many bytes.
///
/// An app gives the settings it wants, or none to take the defaults: the program's own folder
/// under the system's cache folder, with a limit of [`PIPELINE_CACHE_CAP`](crate::gpu::PIPELINE_CACHE_CAP)
/// (32 MiB). Whoever runs the app can then change them from the environment, and what the
/// environment says beats what the app chose:
///
/// - `ELG_PIPELINE_CACHE` set to a folder moves the cache there; set to nothing or to `off` it
///   turns the cache off.
/// - `ELG_PIPELINE_CACHE_LIMIT` sets the most the folder may take, in bytes or with a `K`, `M` or
///   `G` suffix. A value that is not a size above zero is logged and ignored.
///
/// [`GpuContext::apply_pipeline_cache_settings`](crate::gpu::GpuContext::apply_pipeline_cache_settings)
/// puts the result to use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelineCacheSettings {
    /// The cache's folder; `None` for no cache.
    pub folder: Option<PathBuf>,
    /// The most the folder may take, in bytes.
    pub limit: u64,
}

impl PipelineCacheSettings {
    /// No cache.
    pub fn off() -> Self {
        Self {
            folder: None,
            limit: DEFAULT_CAP,
        }
    }

    /// A cache in `folder` with the default limit.
    pub fn in_folder(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: Some(folder.into()),
            limit: DEFAULT_CAP,
        }
    }

    /// The same settings with another size limit.
    pub fn with_limit(mut self, limit: u64) -> Self {
        self.limit = limit;

        self
    }

    /// The running program's settings when its app chose none: the defaults, then the environment.
    pub fn from_environment() -> Self {
        Self::resolve(
            None,
            &current_executable(),
            Os::current(),
            &real_environment,
        )
    }

    /// The settings the app chose, then the environment on top of them.
    pub fn from_environment_over(app: Self) -> Self {
        Self::resolve(
            Some(app),
            &current_executable(),
            Os::current(),
            &real_environment,
        )
    }

    /// The settings for the program at `executable` on `os`: the app's choice, or the defaults
    /// when there is none, with what `lookup` says about the two variables applied last.
    pub fn resolve(app: Option<Self>, executable: &Path, os: Os, lookup: Lookup) -> Self {
        let chosen = app.unwrap_or_else(|| Self {
            folder: default_folder(executable, os, lookup),
            limit: DEFAULT_CAP,
        });

        let folder = match cache_folder::switch(FOLDER_VARIABLE, lookup) {
            Switch::Unset => chosen.folder,
            Switch::Off => None,
            Switch::Folder(folder) => Some(folder),
        };

        Self {
            folder,
            limit: limit_from(lookup).unwrap_or(chosen.limit),
        }
    }
}

fn current_executable() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}

fn real_environment(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// The program's own folder under the system's cache folder, if the system has one.
fn default_folder(executable: &Path, os: Os, lookup: Lookup) -> Option<PathBuf> {
    let root = cache_folder::user_cache_root(os, lookup)?;
    let app = cache_folder::app_folder_name(executable);

    Some(match os {
        Os::Linux => root.join("elegance").join(app).join("pipelines"),
        Os::MacOs | Os::Windows => root.join("Elegance").join(app).join("Pipelines"),
    })
}

/// The limit the environment sets, if it sets a usable one.
fn limit_from(lookup: Lookup) -> Option<u64> {
    let text = lookup(LIMIT_VARIABLE)?;
    let limit = cache_folder::parse_size(&text);

    if limit.is_none() {
        log_warning(&format!(
            "{LIMIT_VARIABLE} is not a size above zero, such as 64M: ignoring it"
        ));
    }

    limit
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_string())
        }
    }

    const EXE: &str = "/opt/notes/notes";

    #[test]
    fn the_default_is_the_programs_own_folder_in_the_systems_cache() {
        let env = lookup(&[("XDG_CACHE_HOME", "/cache")]);
        let settings = PipelineCacheSettings::resolve(None, Path::new(EXE), Os::Linux, &env);
        let folder = settings.folder.unwrap();

        // `Path` compares by component, so this holds with either separator.
        let program = folder.parent().unwrap();

        assert_eq!(program.parent(), Some(Path::new("/cache/elegance")));
        assert!(
            program
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("notes-")
        );
        assert!(folder.ends_with("pipelines"));
        assert_eq!(settings.limit, DEFAULT_CAP);

        let env = lookup(&[("HOME", "/Users/a")]);
        let mac = PipelineCacheSettings::resolve(None, Path::new(EXE), Os::MacOs, &env);

        let mac_program = mac.folder.unwrap();
        let mac_program = mac_program.parent().unwrap();

        assert_eq!(
            mac_program.parent(),
            Some(Path::new("/Users/a/Library/Caches/Elegance"))
        );
        assert!(
            mac_program
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("notes-")
        );
    }

    #[test]
    fn two_programs_do_not_share_a_folder() {
        let env = lookup(&[("HOME", "/h")]);
        let one = PipelineCacheSettings::resolve(None, Path::new("/a/notes"), Os::Linux, &env);
        let other = PipelineCacheSettings::resolve(None, Path::new("/b/notes"), Os::Linux, &env);

        assert_ne!(one.folder, other.folder);
    }

    #[test]
    fn the_variable_moves_the_cache_and_beats_the_default() {
        let env = lookup(&[("HOME", "/h"), (FOLDER_VARIABLE, "/elsewhere")]);
        let settings = PipelineCacheSettings::resolve(None, Path::new(EXE), Os::Linux, &env);

        assert_eq!(settings.folder, Some(PathBuf::from("/elsewhere")));
    }

    #[test]
    fn empty_or_off_turns_the_cache_off() {
        for value in ["", "off"] {
            let pairs = [("HOME", "/h"), (FOLDER_VARIABLE, value)];
            let env = lookup(&pairs);
            let settings = PipelineCacheSettings::resolve(None, Path::new(EXE), Os::Linux, &env);

            assert_eq!(settings.folder, None, "{value:?}");
        }
    }

    #[test]
    fn a_system_without_a_cache_folder_gets_no_cache() {
        let settings =
            PipelineCacheSettings::resolve(None, Path::new(EXE), Os::Linux, &lookup(&[]));

        assert_eq!(settings.folder, None);
    }

    #[test]
    fn the_limit_variable_sets_the_size_and_a_bad_value_keeps_the_default() {
        let good = lookup(&[(LIMIT_VARIABLE, "8M")]);
        let bad = lookup(&[(LIMIT_VARIABLE, "lots")]);

        let settings = |env: &dyn Fn(&str) -> Option<String>| {
            PipelineCacheSettings::resolve(None, Path::new(EXE), Os::Linux, env).limit
        };

        assert_eq!(settings(&good), 8 << 20);
        assert_eq!(settings(&bad), DEFAULT_CAP);
    }

    #[test]
    fn what_the_app_chose_beats_the_default_when_the_environment_is_silent() {
        let env = lookup(&[("HOME", "/h")]);
        let app = PipelineCacheSettings::in_folder("/mine").with_limit(1 << 20);
        let settings = PipelineCacheSettings::resolve(Some(app), Path::new(EXE), Os::Linux, &env);

        assert_eq!(settings.folder, Some(PathBuf::from("/mine")));
        assert_eq!(settings.limit, 1 << 20);

        let none = PipelineCacheSettings::resolve(
            Some(PipelineCacheSettings::off()),
            Path::new(EXE),
            Os::Linux,
            &env,
        );

        assert_eq!(none.folder, None);
    }

    #[test]
    fn the_environment_beats_what_the_app_chose() {
        let app = PipelineCacheSettings::in_folder("/mine").with_limit(1 << 20);
        let resolve = |pairs: &[(&str, &str)]| {
            PipelineCacheSettings::resolve(
                Some(app.clone()),
                Path::new(EXE),
                Os::Linux,
                &lookup(pairs),
            )
        };

        assert_eq!(resolve(&[(FOLDER_VARIABLE, "off")]).folder, None);
        assert_eq!(resolve(&[(FOLDER_VARIABLE, "")]).folder, None);
        assert_eq!(
            resolve(&[(FOLDER_VARIABLE, "/theirs")]).folder,
            Some(PathBuf::from("/theirs"))
        );
        assert_eq!(resolve(&[(LIMIT_VARIABLE, "2M")]).limit, 2 << 20);

        // A limit that is no size leaves the app's.
        assert_eq!(resolve(&[(LIMIT_VARIABLE, "lots")]).limit, 1 << 20);
    }
}
