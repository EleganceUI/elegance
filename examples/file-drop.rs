//! Files from the person, dropped or chosen: `cargo run -p eleganceui-examples --example file-drop`, and in a browser
//! `cargo xtask web file-drop --serve`.
//!
//! Demonstrates per-view drop zones with live `.on_drop(is_targeted: ..., files: ...)` targeting,
//! window-level drag state (`WindowRef::is_dragging_files`), app-wide fallback handling
//! (`App::on_drop_with`), the dialogs for files and folders (`eleganceui::files::choose_files`, `choose_folders`), and
//! reading them on every platform (`eleganceui::files::read_file`, `read_folder`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eleganceui::files::{
    ChooseFolderOptions, FileFilter, OpenFilesOptions, choose_files, choose_folders, read_file,
    read_folder,
};
use eleganceui::prelude::*;
use std::path::{Path, PathBuf};

/// The names of the files and how large they are, read in the same way whether they were dropped or chosen.
fn describe_files(files: &[PathBuf]) -> String {
    let entries: Vec<String> = files
        .iter()
        .map(|path| {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");

            match read_file(path) {
                Ok(bytes) => format!("{name} ({} bytes)", bytes.len()),
                Err(_) => name.to_owned(),
            }
        })
        .collect();

    entries.join(", ")
}

/// How many files a folder shows, so that a large one does not keep the window waiting.
const SHOWN: usize = 20;
/// In how many folders they are looked for: links between folders can lead around in a circle.
const LOOKED_IN: usize = 100;

/// The first files in `folder` and in the folders in it.
fn files_in(folder: &Path) -> Vec<PathBuf> {
    let mut folders = vec![folder.to_owned()];
    let mut files = Vec::new();

    for _ in 0..LOOKED_IN {
        let Some(folder) = folders.pop() else {
            break;
        };

        for entry in read_folder(&folder).unwrap_or_default() {
            if files.len() == SHOWN {
                return files;
            }

            if entry.is_folder {
                folders.push(entry.path);
            } else {
                files.push(entry.path);
            }
        }
    }

    files
}

fn describe_folder(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();

    format!("{name}/: {}", describe_files(&files_in(folder)))
}

fn summarize_files(target: &str, files: &[PathBuf], at: Point) -> String {
    format!(
        "{target} received {} at ({:.0}, {:.0})",
        describe_files(files),
        at.x,
        at.y
    )
}

#[component]
fn DropZone(title: String, accent: Color, status: State<String>) -> impl IntoView {
    let hovering = State::new(false);
    let label = title.clone();

    elg! {
        VStack(spacing: 6) {
            Text(title.clone()).font(.headline)
            Text(move || {
                if hovering.get() {
                    "Release to drop here".to_owned()
                } else {
                    "Drag files over this zone".to_owned()
                }
            })
            .foreground_style(.secondary)
        }
        .frame(max_width: f32::INFINITY, height: 140.0)
        .padding(16)
        .background(move || {
            if hovering.get() {
                accent.with_alpha(0.18)
            } else {
                Color::new(0.5, 0.5, 0.5, 0.08)
            }
        })
        .border(
            move || {
                if hovering.get() {
                    accent
                } else {
                    Color::new(0.5, 0.5, 0.5, 0.3)
                }
            },
            2.0,
        )
        .corner_radius(12)
        .on_drop(
            is_targeted: hovering,
            files: move |files, at| status.set(summarize_files(&label, files, at)),
        )
    }
}

#[component]
fn FileDropDemo(status: State<String>) -> impl IntoView {
    let window = Environment::<WindowKey>::new();
    let window_color = window.clone();
    let open = move || {
        choose_files(
            OpenFilesOptions {
                filters: vec![FileFilter::new("Text and images", &["txt", "md", "png"])],
                multiple: true,
                ..Default::default()
            },
            move |files| {
                status.set(if files.is_empty() {
                    "No files chosen".to_owned()
                } else {
                    format!("Chose {}", describe_files(&files))
                });
            },
        );
    };
    let open_folder = move || {
        choose_folders(ChooseFolderOptions::default(), move |folders| {
            status.set(match folders.first() {
                Some(folder) => format!("Chose {}", describe_folder(folder)),
                None => "No folder chosen".to_owned(),
            });
        });
    };

    elg! {
        VStack(spacing: 16) {
            Text("OS File Drag-and-Drop").font(.title2)
            Text(move || {
                if window.get().is_dragging_files() {
                    "Files entering window: drop on a zone or anywhere else for the app fallback"
                        .to_owned()
                } else {
                    "Drag files from your file manager onto either zone or the window background."
                        .to_owned()
                }
            })
            .foreground_style(move || {
                if window_color.get().is_dragging_files() {
                    Color::rgb(0.15, 0.45, 0.95)
                } else {
                    Color::new(0.45, 0.45, 0.48, 1.0)
                }
            })
            HStack(spacing: 16) {
                DropZone(
                    title: "Primary Zone".to_owned(),
                    accent: Color::rgb(0.2, 0.5, 0.95),
                    status: status,
                )
                DropZone(
                    title: "Secondary Zone".to_owned(),
                    accent: Color::rgb(0.15, 0.65, 0.45),
                    status: status,
                )
            }
            HStack(spacing: 8) {
                Button("Open files…", open)
                Button("Open folder…", open_folder)
            }
            Text("{status}").font(.callout)
        }
        .padding(24)
    }
}

fn main() -> Result<std::process::ExitCode, Error> {
    let app = App::new();
    let status = State::new(String::from("No files dropped yet"));

    app.on_drop_with(move |o| {
        o.files(move |files, at| {
            status.set(summarize_files("App fallback", files, at));
        })
    });
    app.window(
        WindowDesc::new("File Drop").size(620, 380),
        FileDropDemo { status },
    );
    app.run()
}
