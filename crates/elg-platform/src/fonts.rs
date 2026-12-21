//! Where the fonts of the system are, as files: the one that draws text by default, and the ones
//! that draw what that does not have.
//!
//! There is no listing of what is installed: each system names the files it is known to have, as
//! its own list, and on Linux the font configuration is asked first which file is the sans-serif.
//! Files are read when they are used.

use elg_core::{Os, log_warning};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};

/// The files that can draw the system font at `weight` (100 to 900), best first. `italic` asks for
/// the slanted one where the system has one.
pub fn system_font_candidates(weight: u16, italic: bool) -> Vec<PathBuf> {
    match Os::current() {
        Os::Windows => windows_candidates(weight, italic),
        Os::MacOs => paths(&[
            "/System/Library/Fonts/SFNS.ttf",
            "/System/Library/Fonts/Helvetica.ttc",
        ]),
        Os::Linux => linux_candidates(weight, italic),
    }
}

/// The files that can draw what the system font has no glyph for, in the order they are tried.
pub fn fallback_font_candidates() -> Vec<PathBuf> {
    match Os::current() {
        Os::Windows => {
            let dir = windows_fonts_dir();

            [
                "seguisym.ttf",
                "msyh.ttc",
                "YuGothR.ttc",
                "malgun.ttf",
                "Nirmala.ttf",
                "ebrima.ttf",
                "gadugi.ttf",
                "seguihis.ttf",
                "simsun.ttc",
                "arial.ttf",
            ]
            .iter()
            .map(|name| dir.join(name))
            .collect()
        }
        Os::MacOs => paths(&[
            "/System/Library/Fonts/Apple Symbols.ttf",
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            "/System/Library/Fonts/AppleSDGothicNeo.ttc",
            "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        ]),
        Os::Linux => paths(&[
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        ]),
    }
}

/// The files with colour emoji, in the order they are tried before the fallbacks: fonts that draw
/// colour with layers of flat colours or paints (COLR), and those that have the emoji as pictures
/// (Noto Color Emoji as CBDT, Apple Color Emoji as sbix). A file is read when an emoji is first
/// drawn; one as large as Apple's (some 180 MB, each emoji at nine sizes) is read with the pictures
/// of one size (`elg-text`'s `font_file`).
pub fn emoji_font_candidates() -> Vec<PathBuf> {
    match Os::current() {
        Os::Windows => vec![windows_fonts_dir().join("seguiemj.ttf")],
        Os::MacOs => paths(&["/System/Library/Fonts/Apple Color Emoji.ttc"]),
        Os::Linux => paths(&[
            "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
            "/usr/share/fonts/noto/NotoColorEmoji.ttf",
            "/usr/share/fonts/google-noto-color-emoji-fonts/Noto-COLRv1.ttf",
            "/usr/share/fonts/twemoji/twemoji.ttf",
        ]),
    }
}

/// The first of the files that can draw the system font at `weight` that exists.
pub fn system_font_file(weight: u16, italic: bool) -> Option<PathBuf> {
    system_font_candidates(weight, italic)
        .into_iter()
        .find(|path| path.is_file())
}

fn paths(list: &[&str]) -> Vec<PathBuf> {
    list.iter().map(PathBuf::from).collect()
}

fn windows_fonts_dir() -> PathBuf {
    let windows = std::env::var_os("WINDIR")
        .filter(|dir| !dir.is_empty())
        .map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from);

    windows.join("Fonts")
}

/// Segoe UI, in the cut that is nearest the weight.
fn windows_candidates(weight: u16, italic: bool) -> Vec<PathBuf> {
    let dir = windows_fonts_dir();
    let mut names: Vec<&str> = Vec::new();

    if italic {
        match weight {
            0..=300 => names.push("seguili.ttf"),
            800.. => names.push("seguibli.ttf"),
            700..=799 => names.push("segoeuiz.ttf"),
            600..=699 => names.push("seguisbi.ttf"),
            _ => {}
        }

        names.push("segoeuii.ttf");
    }

    match weight {
        0..=300 => names.push("segoeuil.ttf"),
        800.. => names.push("seguibl.ttf"),
        700..=799 => names.push("segoeuib.ttf"),
        600..=699 => names.push("seguisb.ttf"),
        _ => {}
    }

    names.push("segoeui.ttf");
    names.push("arial.ttf");

    names.into_iter().map(|name| dir.join(name)).collect()
}

/// What `fc-match` answered for each weight and slant.
type Answers = HashMap<(u16, bool), Option<PathBuf>>;

/// What the font configuration says is the sans-serif at `weight`, if there is one, and then the
/// files that are known to be on most systems.
fn linux_candidates(weight: u16, italic: bool) -> Vec<PathBuf> {
    let mut found = Vec::new();

    if let Some(file) = configured_sans_serif(weight, italic) {
        found.push(file);
    }

    if weight >= 600 {
        found.extend(paths(&[
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        ]));
    }

    found.extend(paths(&[
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    ]));

    found
}

/// A weight of CSS (100 to 900) as the font configuration has it.
fn fontconfig_weight(weight: u16) -> u16 {
    const TABLE: [(u16, u16); 9] = [
        (100, 0),
        (200, 40),
        (300, 50),
        (400, 80),
        (500, 100),
        (600, 180),
        (700, 200),
        (800, 205),
        (900, 210),
    ];

    TABLE
        .iter()
        .find(|(css, _)| *css >= weight)
        .map_or(210, |(_, config)| *config)
}

/// The file of the sans-serif that the font configuration of the system gives, asked of its
/// `fc-match` and remembered for each weight; none where there is no such program or it knows of
/// no font.
fn configured_sans_serif(weight: u16, italic: bool) -> Option<PathBuf> {
    static ASKED: OnceLock<Mutex<Answers>> = OnceLock::new();

    let asked = ASKED.get_or_init(Mutex::default);
    let mut asked = asked.lock().unwrap_or_else(|e| e.into_inner());

    asked
        .entry((weight, italic))
        .or_insert_with(|| ask_fc_match(weight, italic))
        .clone()
}

fn ask_fc_match(weight: u16, italic: bool) -> Option<PathBuf> {
    let pattern = format!(
        "sans-serif:weight={}:slant={}",
        fontconfig_weight(weight),
        if italic { 100 } else { 0 }
    );
    let output = Command::new("fc-match")
        .args(["-f", "%{file}", &pattern])
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    let file = String::from_utf8(output.stdout).ok()?;
    let path = Path::new(file.trim());

    if file.trim().is_empty() || !path.is_file() {
        return None;
    }

    Some(path.to_owned())
}

/// Says once that there is no font, which is why no text shows.
pub fn warn_no_system_font() {
    log_warning(
        "no system font was found, so text has no face to be drawn with: give the app fonts",
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_map_to_the_font_configuration_by_the_first_row_that_is_at_least_as_heavy() {
        assert_eq!(fontconfig_weight(100), 0);
        assert_eq!(fontconfig_weight(400), 80);
        assert_eq!(fontconfig_weight(450), 100);
        assert_eq!(fontconfig_weight(700), 200);
        assert_eq!(fontconfig_weight(1000), 210);
    }

    #[test]
    fn a_heavy_weight_tries_the_bold_files_before_the_regular_ones() {
        let regular = linux_candidates(400, false);
        let bold = linux_candidates(700, false);

        assert!(bold.len() > regular.len());
        assert!(
            bold.iter()
                .position(|path| path.to_string_lossy().contains("Bold"))
                < bold
                    .iter()
                    .position(|path| path.ends_with("DejaVuSans.ttf"))
        );
    }

    #[test]
    fn the_cuts_of_segoe_ui_follow_the_weight() {
        let first = |weight, italic| {
            windows_candidates(weight, italic)[0]
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        };

        assert_eq!(first(300, false).as_deref(), Some("segoeuil.ttf"));
        assert_eq!(first(400, false).as_deref(), Some("segoeui.ttf"));
        assert_eq!(first(700, false).as_deref(), Some("segoeuib.ttf"));
        assert_eq!(first(600, true).as_deref(), Some("seguisbi.ttf"));
    }
}
