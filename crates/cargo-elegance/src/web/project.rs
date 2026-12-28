//! Discovers the target package, binary or example, Elegance dependency paths, and resolved
//! `wasm-bindgen` version from `cargo metadata`.

use crate::json::{Json, parse};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Which binary or example to build inside the chosen package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Pick the package's `default-run` or its sole binary target.
    Auto,
    Bin(String),
    Example(String),
}

/// The resolved build target of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedTarget {
    Bin(String),
    Example(String),
}

impl ResolvedTarget {
    pub fn name(&self) -> &str {
        match self {
            Self::Bin(name) | Self::Example(name) => name,
        }
    }
}

/// What `cargo metadata` tells us about the app being built.
#[derive(Debug, Clone)]
pub struct Project {
    pub workspace_root: PathBuf,
    pub target_dir: PathBuf,
    pub package_name: String,
    pub package_dir: PathBuf,
    pub manifest_path: PathBuf,
    pub target: ResolvedTarget,
    pub package_metadata: Option<Json>,
    pub package_features: BTreeSet<String>,
    /// The dependency name in `[dependencies]` that refers to `eleganceui` (or `elg-app`),
    /// respecting `package = "eleganceui"` renames.
    pub elegance_dep: Option<String>,
    pub elg_ui_root: PathBuf,
    pub elg_ui_version: String,
    pub wasm_bindgen_version: Option<String>,
}

impl Project {
    /// Runs `cargo metadata --format-version 1` for the project at `manifest_path` (or the current
    /// directory) and resolves the package, target, and Elegance dependency details.
    pub fn discover(
        manifest_path: Option<&Path>,
        package: Option<&str>,
        target: &Target,
    ) -> Result<Self, String> {
        let mut command = Command::new("cargo");

        command.args(["metadata", "--format-version", "1"]);

        if let Some(manifest) = manifest_path {
            command.arg("--manifest-path").arg(manifest);
        }

        let text = metadata_text(command)?;
        let cwd = std::env::current_dir().ok();

        from_metadata(&text, cwd.as_deref(), manifest_path, package, target)
    }
}

/// The folder that cargo builds the workspace at `workspace` into, which an environment variable or a config file of
/// cargo can put anywhere.
pub fn target_directory(workspace: &Path) -> Result<PathBuf, String> {
    let mut command = Command::new("cargo");

    command.current_dir(workspace);

    target_directory_from(command)
}

/// What the `cargo` of `command` says is its target folder, in the folder and environment that `command` runs in.
fn target_directory_from(mut command: Command) -> Result<PathBuf, String> {
    command.args(["metadata", "--no-deps", "--format-version", "1"]);

    target_directory_of(&parse(&metadata_text(command)?)?)
}

/// What a `cargo metadata` command prints.
fn metadata_text(mut command: Command) -> Result<String, String> {
    let output = command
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

    String::from_utf8(output.stdout)
        .map_err(|error| format!("`cargo metadata` output was not UTF-8: {error}"))
}

fn target_directory_of(metadata: &Json) -> Result<PathBuf, String> {
    let folder = metadata
        .get("target_directory")
        .ok_or("`cargo metadata` had no `target_directory`")?
        .text()?;

    Ok(PathBuf::from(folder))
}

/// Checks that the `cargo-elegance` binary matches the Elegance version the app depends on.
pub fn check_elegance_version(cli_version: &str, app_version: &str) -> Result<(), String> {
    if cli_version == app_version {
        return Ok(());
    }

    Err(format!(
        "cargo-elegance {cli_version} does not match the app's Elegance version ({app_version}); \
         install cargo-elegance {app_version} so the page loader matches the program"
    ))
}

/// Parses `cargo metadata` JSON into a resolved [`Project`]. Separated from spawning `cargo` so
/// unit tests can exercise every resolution path directly.
pub(crate) fn from_metadata(
    text: &str,
    cwd: Option<&Path>,
    manifest_path: Option<&Path>,
    package_name: Option<&str>,
    target: &Target,
) -> Result<Project, String> {
    let root = parse(text)?;
    let workspace_root = PathBuf::from(
        root.get("workspace_root")
            .ok_or("`cargo metadata` had no `workspace_root`")?
            .text()?,
    );
    let target_dir = target_directory_of(&root)?;
    let packages = root
        .get("packages")
        .and_then(Json::array)
        .ok_or("`cargo metadata` had no `packages` array")?;
    let by_id: HashMap<&str, &Json> = packages
        .iter()
        .filter_map(|pkg| Some((pkg.get("id")?.text().ok()?, pkg)))
        .collect();
    let workspace_members: Vec<&str> = root
        .get("workspace_members")
        .and_then(Json::array)
        .ok_or("`cargo metadata` had no `workspace_members` array")?
        .iter()
        .filter_map(|id| id.text().ok())
        .collect();
    let default_members: Vec<&str> = root
        .get("workspace_default_members")
        .and_then(Json::array)
        .map(|items| items.iter().filter_map(|id| id.text().ok()).collect())
        .unwrap_or_default();

    let selected = select_package(
        &by_id,
        &workspace_members,
        &default_members,
        cwd,
        manifest_path,
        package_name,
    )?;
    let selected_id = selected
        .get("id")
        .ok_or("selected package had no `id`")?
        .text()?;
    let selected_name = selected
        .get("name")
        .ok_or("selected package had no `name`")?
        .text()?
        .to_owned();
    let selected_manifest = PathBuf::from(
        selected
            .get("manifest_path")
            .ok_or("selected package had no `manifest_path`")?
            .text()?,
    );
    let package_dir = selected_manifest
        .parent()
        .ok_or("selected package manifest has no parent directory")?
        .to_path_buf();
    let resolved_target = select_target(selected, &selected_name, target)?;
    let package_features = selected
        .get("features")
        .and_then(Json::object)
        .map(|obj| obj.keys().cloned().collect())
        .unwrap_or_default();
    let elegance_dep = find_elegance_dep(selected);

    let reachable = reachable_packages(&root, selected_id, &by_id);
    let elg_ui = reachable
        .iter()
        .copied()
        .find(|pkg| pkg.get("name").and_then(|v| v.text().ok()) == Some("elg-ui"))
        .ok_or_else(|| {
            format!("package `{selected_name}` does not depend on Elegance (`elg-ui`)")
        })?;
    let elg_ui_manifest = PathBuf::from(
        elg_ui
            .get("manifest_path")
            .ok_or("`elg-ui` package had no `manifest_path`")?
            .text()?,
    );
    let elg_ui_root = elg_ui_manifest
        .parent()
        .ok_or("`elg-ui` manifest has no parent directory")?
        .to_path_buf();
    let elg_ui_version = elg_ui
        .get("version")
        .ok_or("`elg-ui` package had no `version`")?
        .text()?
        .to_owned();
    let wasm_bindgen_version = reachable
        .iter()
        .copied()
        .chain(packages.iter())
        .find(|pkg| pkg.get("name").and_then(|v| v.text().ok()) == Some("wasm-bindgen"))
        .and_then(|pkg| pkg.get("version")?.text().ok())
        .map(str::to_owned);

    Ok(Project {
        workspace_root,
        target_dir,
        package_name: selected_name,
        package_dir,
        manifest_path: selected_manifest,
        target: resolved_target,
        package_metadata: selected.get("metadata").cloned(),
        package_features,
        elegance_dep,
        elg_ui_root,
        elg_ui_version,
        wasm_bindgen_version,
    })
}

fn select_package<'a>(
    by_id: &HashMap<&'a str, &'a Json>,
    workspace_members: &[&'a str],
    default_members: &[&'a str],
    cwd: Option<&Path>,
    manifest_path: Option<&Path>,
    package_name: Option<&str>,
) -> Result<&'a Json, String> {
    let members: Vec<&Json> = workspace_members
        .iter()
        .filter_map(|id| by_id.get(id).copied())
        .collect();

    if let Some(wanted) = package_name {
        return members
            .iter()
            .copied()
            .find(|pkg| pkg.get("name").and_then(|v| v.text().ok()) == Some(wanted))
            .ok_or_else(|| format!("workspace has no package named `{wanted}`"));
    }

    if let Some(manifest) = manifest_path {
        let canonical = std::fs::canonicalize(manifest).unwrap_or_else(|_| manifest.to_path_buf());

        if let Some(found) = members.iter().copied().find(|pkg| {
            pkg.get("manifest_path")
                .and_then(|v| v.text().ok())
                .is_some_and(|path| {
                    let path = Path::new(path);
                    let cand = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());

                    cand == canonical
                })
        }) {
            return Ok(found);
        }
    }

    if let Some(cwd) = cwd {
        let cwd = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
        let mut best: Option<(usize, &Json)> = None;

        for &pkg in &members {
            let Some(dir) = pkg
                .get("manifest_path")
                .and_then(|v| v.text().ok())
                .and_then(|p| Path::new(p).parent())
            else {
                continue;
            };
            let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());

            if cwd.starts_with(&dir) {
                let depth = dir.components().count();

                if best.is_none_or(|(best_depth, _)| depth > best_depth) {
                    best = Some((depth, pkg));
                }
            }
        }

        if let Some((_, pkg)) = best {
            return Ok(pkg);
        }
    }

    if default_members.len() == 1
        && let Some(&pkg) = by_id.get(default_members[0])
    {
        return Ok(pkg);
    }

    if members.len() == 1 {
        return Ok(members[0]);
    }

    let names: Vec<&str> = members
        .iter()
        .filter_map(|pkg| pkg.get("name")?.text().ok())
        .collect();

    Err(format!(
        "workspace has multiple packages ({}); choose one with `-p <PACKAGE>`",
        names.join(", ")
    ))
}

fn select_target(
    package: &Json,
    package_name: &str,
    target: &Target,
) -> Result<ResolvedTarget, String> {
    let targets = package
        .get("targets")
        .and_then(Json::array)
        .ok_or_else(|| format!("package `{package_name}` had no `targets` array"))?;
    let mut bins = Vec::new();
    let mut examples = Vec::new();

    for entry in targets {
        let Some(name) = entry.get("name").and_then(|v| v.text().ok()) else {
            continue;
        };
        let Some(kinds) = entry.get("kind").and_then(Json::array) else {
            continue;
        };

        for kind in kinds.iter().filter_map(|k| k.text().ok()) {
            match kind {
                "bin" => bins.push(name.to_owned()),
                "example" => examples.push(name.to_owned()),
                _ => {}
            }
        }
    }

    match target {
        Target::Bin(name) => {
            if bins.iter().any(|bin| bin == name) {
                Ok(ResolvedTarget::Bin(name.clone()))
            } else {
                Err(format!(
                    "package `{package_name}` has no binary target `{name}` (available: {})",
                    join_or_none(&bins)
                ))
            }
        }
        Target::Example(name) => {
            if examples.iter().any(|example| example == name) {
                Ok(ResolvedTarget::Example(name.clone()))
            } else {
                Err(format!(
                    "package `{package_name}` has no example target `{name}` (available: {})",
                    join_or_none(&examples)
                ))
            }
        }
        Target::Auto => {
            if let Some(default_run) = package.get("default_run").and_then(|v| v.text().ok()) {
                return Ok(ResolvedTarget::Bin(default_run.to_owned()));
            }

            match bins.as_slice() {
                [only] => Ok(ResolvedTarget::Bin(only.clone())),
                [] if !examples.is_empty() => Err(format!(
                    "package `{package_name}` has no binary targets; choose an example with `--example <NAME>` (available: {})",
                    examples.join(", ")
                )),
                [] => Err(format!(
                    "package `{package_name}` has no binary or example targets to build"
                )),
                many => Err(format!(
                    "package `{package_name}` has multiple binary targets ({}); choose one with `--bin <NAME>`",
                    many.join(", ")
                )),
            }
        }
    }
}

fn join_or_none(items: &[String]) -> String {
    if items.is_empty() {
        "none".to_owned()
    } else {
        items.join(", ")
    }
}

/// Finds the Cargo dependency key that refers to `eleganceui` (preferred) or `elg-app`.
fn find_elegance_dep(package: &Json) -> Option<String> {
    let deps = package.get("dependencies")?.array()?;

    for wanted in ["eleganceui", "elg-app"] {
        for dep in deps {
            if dep.get("name").and_then(|v| v.text().ok()) == Some(wanted) {
                let key = dep
                    .get("rename")
                    .and_then(|v| v.text().ok())
                    .unwrap_or(wanted);

                return Some(key.to_owned());
            }
        }
    }

    None
}

/// All packages reachable from `root_id` in `resolve.nodes` (or all packages if `resolve` is absent).
fn reachable_packages<'a>(
    root: &'a Json,
    root_id: &'a str,
    by_id: &HashMap<&'a str, &'a Json>,
) -> Vec<&'a Json> {
    let Some(nodes) = root
        .get("resolve")
        .and_then(|r| r.get("nodes"))
        .and_then(Json::array)
    else {
        return by_id.values().copied().collect();
    };
    let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();

    for node in nodes {
        let Some(id) = node.get("id").and_then(|v| v.text().ok()) else {
            continue;
        };
        let deps = node
            .get("dependencies")
            .and_then(Json::array)
            .map(|items| items.iter().filter_map(|v| v.text().ok()).collect())
            .unwrap_or_default();

        adj.insert(id, deps);
    }

    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    let mut out = Vec::new();

    visited.insert(root_id);
    queue.push_back(root_id);

    while let Some(id) = queue.pop_front() {
        if let Some(&pkg) = by_id.get(id) {
            out.push(pkg);
        }

        if let Some(deps) = adj.get(id) {
            for &dep in deps {
                if visited.insert(dep) {
                    queue.push_back(dep);
                }
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_METADATA: &str = r#"{
        "workspace_root": "/work/my-app",
        "target_directory": "/work/my-app/target",
        "workspace_members": ["my-app-id"],
        "workspace_default_members": ["my-app-id"],
        "packages": [
            {
                "id": "my-app-id",
                "name": "my-app",
                "version": "0.1.0",
                "manifest_path": "/work/my-app/Cargo.toml",
                "targets": [
                    {"name": "my-app", "kind": ["bin"]},
                    {"name": "demo", "kind": ["example"]}
                ],
                "features": {},
                "dependencies": [
                    {"name": "eleganceui", "rename": "elg"}
                ],
                "metadata": {"web": {"title": "My App"}}
            },
            {
                "id": "elg-ui-id",
                "name": "elg-ui",
                "version": "0.1.0",
                "manifest_path": "/cargo/registry/elg-ui-0.1.0/Cargo.toml",
                "targets": [],
                "features": {},
                "dependencies": []
            },
            {
                "id": "wasm-bindgen-id",
                "name": "wasm-bindgen",
                "version": "0.2.130",
                "manifest_path": "/cargo/registry/wasm-bindgen-0.2.130/Cargo.toml",
                "targets": [],
                "features": {},
                "dependencies": []
            }
        ],
        "resolve": {
            "nodes": [
                {"id": "my-app-id", "dependencies": ["elg-ui-id"]},
                {"id": "elg-ui-id", "dependencies": ["wasm-bindgen-id"]},
                {"id": "wasm-bindgen-id", "dependencies": []}
            ]
        }
    }"#;

    #[test]
    fn the_target_folder_is_the_one_that_a_config_file_of_cargo_names() {
        let workspace =
            std::env::temp_dir().join(format!("elegance-target-folder-{}", std::process::id()));
        let elsewhere = workspace.join("built").join("elsewhere");

        std::fs::create_dir_all(workspace.join(".cargo")).unwrap();
        std::fs::create_dir_all(workspace.join("src")).unwrap();
        std::fs::write(workspace.join("src/lib.rs"), "").unwrap();
        std::fs::write(
            workspace.join("Cargo.toml"),
            "[package]\nname = \"app\"\nedition = \"2024\"\n\n[workspace]\n",
        )
        .unwrap();
        std::fs::write(
            workspace.join(".cargo/config.toml"),
            "[build]\ntarget-dir = \"built/elsewhere\"\n",
        )
        .unwrap();

        // The variable goes before the file, and the machine that runs the tests can have it set.
        let mut command = Command::new("cargo");

        command
            .current_dir(&workspace)
            .env_remove("CARGO_TARGET_DIR")
            .env_remove("CARGO_BUILD_TARGET_DIR");

        let found = target_directory_from(command);

        std::fs::remove_dir_all(&workspace).unwrap();

        let found = found.unwrap();

        // The temporary folder can be a link (macOS), which cargo follows.
        assert!(
            found.ends_with(elsewhere.strip_prefix(std::env::temp_dir()).unwrap()),
            "{}",
            found.display()
        );
    }

    #[test]
    fn single_binary_project_resolves_without_arguments() {
        let project = from_metadata(SAMPLE_METADATA, None, None, None, &Target::Auto).unwrap();

        assert_eq!(project.package_name, "my-app");
        assert_eq!(project.target, ResolvedTarget::Bin("my-app".to_owned()));
        assert_eq!(project.elegance_dep.as_deref(), Some("elg"));
        assert_eq!(
            project.elg_ui_root,
            PathBuf::from("/cargo/registry/elg-ui-0.1.0")
        );
        assert_eq!(project.elg_ui_version, "0.1.0");
        assert_eq!(project.wasm_bindgen_version.as_deref(), Some("0.2.130"));
    }

    #[test]
    fn explicit_example_target_is_selected_when_requested() {
        let project = from_metadata(
            SAMPLE_METADATA,
            None,
            None,
            Some("my-app"),
            &Target::Example("demo".to_owned()),
        )
        .unwrap();

        assert_eq!(project.target, ResolvedTarget::Example("demo".to_owned()));
        assert!(
            from_metadata(
                SAMPLE_METADATA,
                None,
                None,
                None,
                &Target::Example("missing".to_owned())
            )
            .is_err()
        );
    }

    #[test]
    fn elegance_version_mismatch_is_reported() {
        assert!(check_elegance_version("0.1.0", "0.1.0").is_ok());

        let error = check_elegance_version("0.1.0", "0.2.0").unwrap_err();

        assert!(error.contains("0.1.0") && error.contains("0.2.0"));
    }
}
