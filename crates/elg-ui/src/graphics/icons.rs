//! Sets of icons: fonts whose glyphs are the icons, and the names of the glyphs. The set called
//! `phosphor` is built in; others are registered by the app.

use elg_core::Error;
use elg_text::{FontDescription, FontId, FontLibrary, Weight};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, Weak};

/// A font file for an icon set: the file, the bytes, or where to fetch them from.
#[derive(Clone)]
pub enum IconFont {
    File(PathBuf),
    Data(Arc<[u8]>),
    /// Fetched the first time an icon of the font is made, and drawn once it has come: a relative
    /// address is the page's own on the web. Until then its icons draw nothing and take no room; the
    /// windows are laid out again when it comes.
    Url(String),
}

/// What a face of a registered set is: bytes that are there, or an address to fetch them from.
#[derive(Clone)]
enum FaceData {
    Data(Arc<[u8]>),
    Url(String),
}

impl IconFont {
    fn face(&self) -> Result<FaceData, Error> {
        match self {
            Self::File(path) => std::fs::read(path)
                .map(|bytes| FaceData::Data(Arc::from(bytes)))
                .map_err(|error| {
                    Error::resource(format!(
                        "the icon font {} can't be read: {error}",
                        path.display()
                    ))
                }),
            Self::Data(data) => Ok(FaceData::Data(data.clone())),
            Self::Url(url) => Ok(FaceData::Url(url.clone())),
        }
    }

    fn is_empty(&self) -> bool {
        match self {
            Self::File(path) => path.as_os_str().is_empty(),
            Self::Data(data) => data.is_empty(),
            Self::Url(url) => url.is_empty(),
        }
    }
}

impl From<&str> for IconFont {
    fn from(path: &str) -> Self {
        Self::File(path.into())
    }
}

impl From<PathBuf> for IconFont {
    fn from(path: PathBuf) -> Self {
        Self::File(path)
    }
}

impl From<&'static [u8]> for IconFont {
    fn from(data: &'static [u8]) -> Self {
        Self::Data(Arc::from(data))
    }
}

/// Where the names of the glyphs of a font are written.
#[derive(Clone, Default)]
pub enum IconNames {
    #[default]
    None,
    File(PathBuf),
    Text(String),
}

impl IconNames {
    fn text(&self) -> Result<Option<String>, Error> {
        match self {
            Self::None => Ok(None),
            Self::Text(text) => Ok(Some(text.clone())),
            Self::File(path) => std::fs::read_to_string(path).map(Some).map_err(|error| {
                Error::resource(format!(
                    "the icon names {} can't be read: {error}",
                    path.display()
                ))
            }),
        }
    }
}

/// A look of the icons of a set, with a font of its own: such as filled ones. It has the names of
/// the set unless it has some of its own.
#[derive(Clone)]
pub struct IconVariant {
    /// Not empty, and no dots.
    pub name: String,
    pub font: IconFont,
    pub names: IconNames,
}

/// An icon set to register.
#[derive(Clone, Default)]
pub struct IconSetOptions {
    /// The regular face.
    pub font: Option<IconFont>,
    /// The faces for other weights.
    pub weights: Vec<(Weight, IconFont)>,
    pub variants: Vec<IconVariant>,
    /// The names of the glyphs: a CSS file with `:before` rules that have the codepoint as `content`,
    /// a JSON object of names and codepoints, or lines of a name and a codepoint.
    pub names: IconNames,
    /// A set of the same name is replaced; without it, that is an error.
    pub replace: bool,
}

#[derive(Clone)]
struct Layer {
    code: char,
    opacity: f32,
}

type Glyphs = BTreeMap<String, Vec<Layer>>;

struct Family {
    name: String,
    faces: Vec<(Weight, FaceData)>,
}

struct VariantSet {
    family: String,
    /// Empty: those of the set.
    glyphs: Glyphs,
}

struct IconSet {
    family: String,
    variants: BTreeMap<String, VariantSet>,
    glyphs: Glyphs,
}

struct Registry {
    sets: BTreeMap<String, IconSet>,
    families: Vec<Family>,
    default: String,
    counter: usize,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();

    REGISTRY.get_or_init(|| {
        let mut registry = Registry {
            sets: BTreeMap::new(),
            families: Vec::new(),
            default: "phosphor".to_owned(),
            counter: 0,
        };

        registry
            .add("phosphor", phosphor())
            .expect("the built-in icons are fine");

        Mutex::new(registry)
    })
}

#[cfg(any(not(target_arch = "wasm32"), feature = "embedded-icons"))]
fn bytes(data: &'static [u8]) -> IconFont {
    IconFont::Data(Arc::from(data))
}

/// Where the fonts of the built-in set are fetched from where they are not embedded, relative to the
/// page: `cargo xtask web` puts them there.
#[cfg(not(any(not(target_arch = "wasm32"), feature = "embedded-icons")))]
const FONT_URL: &str = "assets/phosphor/";

/// A font of the built-in set: the bytes of its file, or where to fetch them from.
macro_rules! phosphor_font {
    ($file:literal) => {{
        #[cfg(any(not(target_arch = "wasm32"), feature = "embedded-icons"))]
        {
            bytes(include_bytes!(concat!("../../assets/phosphor/", $file)))
        }

        #[cfg(not(any(not(target_arch = "wasm32"), feature = "embedded-icons")))]
        {
            IconFont::Url(format!("{FONT_URL}{}", $file))
        }
    }};
}

/// The icon set that is built in. Its fonts are in the program, except on the web, where they are
/// fetched (unless the `embedded-icons` feature says to embed them): a page that has no icons does
/// not pay for them, and one that has pays when the first is made.
fn phosphor() -> IconSetOptions {
    let css = IconNames::Text(include_str!("../../assets/phosphor/phosphor.css").to_owned());
    #[allow(unused_mut)]
    let mut options = IconSetOptions {
        font: Some(phosphor_font!("Phosphor.ttf")),
        weights: vec![(Weight(700), phosphor_font!("Phosphor-Bold.ttf"))],
        variants: vec![IconVariant {
            name: "fill".to_owned(),
            font: phosphor_font!("Phosphor-Fill.ttf"),
            names: IconNames::None,
        }],
        names: css,
        replace: false,
    };

    #[cfg(feature = "phosphor-extra")]
    {
        options
            .weights
            .push((Weight(200), phosphor_font!("Phosphor-Thin.ttf")));
        options
            .weights
            .push((Weight(300), phosphor_font!("Phosphor-Light.ttf")));
        options.variants.push(IconVariant {
            name: "duotone".to_owned(),
            font: phosphor_font!("Phosphor-Duotone.ttf"),
            names: IconNames::Text(
                include_str!("../../assets/phosphor/phosphor-duotone.css").to_owned(),
            ),
        });
    }

    options
}

impl Registry {
    fn family(
        &mut self,
        set: &str,
        variant: Option<&str>,
        faces: Vec<(Weight, FaceData)>,
    ) -> String {
        self.counter += 1;

        let name = match variant {
            Some(variant) => format!("elg.icons.{set}.{}.{variant}", self.counter),
            None => format!("elg.icons.{set}.{}", self.counter),
        };

        self.families.push(Family {
            name: name.clone(),
            faces,
        });

        name
    }

    /// Registers a set. Everything is checked and read before anything is kept, so a set that
    /// fails leaves nothing behind.
    fn add(&mut self, name: &str, options: IconSetOptions) -> Result<(), Error> {
        if name.is_empty() || name.contains('.') {
            return Err(Error::usage(format!(
                "register_icon_set(): \"{name}\" isn't a valid set name (non-empty, no dots)"
            )));
        }

        let Some(font) = options.font.as_ref().filter(|font| !font.is_empty()) else {
            return Err(Error::usage(format!(
                "register_icon_set(\"{name}\"): no font"
            )));
        };

        if self.sets.contains_key(name) && !options.replace {
            return Err(Error::usage(format!(
                "register_icon_set(\"{name}\"): already registered; pass replace to replace it"
            )));
        }

        for variant in &options.variants {
            if variant.name.is_empty() || variant.name.contains('.') || variant.font.is_empty() {
                return Err(Error::usage(format!(
                    "register_icon_set(\"{name}\"): variants need a name (no dots) and a font"
                )));
            }
        }

        let Some(text) = options.names.text()? else {
            return Err(Error::usage(format!(
                "register_icon_set(\"{name}\"): no names for the glyphs"
            )));
        };
        let glyphs = parse_names(&text);

        if glyphs.is_empty() {
            return Err(Error::resource(format!(
                "register_icon_set(\"{name}\"): the names have no icons"
            )));
        }

        let mut faces = vec![(Weight(400), font.face()?)];

        for (weight, font) in &options.weights {
            faces.push((*weight, font.face()?));
        }

        let mut variants = Vec::new();

        for variant in &options.variants {
            let own = match variant.names.text()? {
                Some(text) => parse_names(&text),
                None => Glyphs::new(),
            };

            variants.push((variant.name.clone(), variant.font.face()?, own));
        }

        let family = self.family(name, None, faces);
        let mut set = IconSet {
            family,
            variants: BTreeMap::new(),
            glyphs,
        };

        for (variant, data, glyphs) in variants {
            let family = self.family(name, Some(&variant), vec![(Weight(400), data)]);

            set.variants.insert(variant, VariantSet { family, glyphs });
        }

        self.sets.insert(name.to_owned(), set);

        Ok(())
    }
}

/// Registers a set of icons: its fonts and the names of their glyphs. A set that is registered
/// after the fonts of a window were made is not in them: register before.
pub fn register_icon_set(name: &str, options: IconSetOptions) -> Result<(), Error> {
    registry()
        .lock()
        .expect("the registry of icon sets")
        .add(name, options)
}

/// The set that names without a set in front of them are of. `phosphor` at first.
pub fn set_default_icon_set(name: &str) {
    registry()
        .lock()
        .expect("the registry of icon sets")
        .default = name.to_owned();
}

/// The faces of icon fonts that were registered in a library with no data, to be fetched when an icon
/// of their family is first made. [`attach`](Self::attach) them once the library is shared: without
/// that they never come.
#[must_use = "the icon fonts are not fetched until this is attached to the shared library"]
pub struct IconFontDownloads {
    faces: Vec<(FontId, String, String)>,
}

/// A face that waits to be fetched, in a library that is shared.
struct PendingFace {
    library: Weak<FontLibrary>,
    font: FontId,
    family: String,
    url: String,
    started: bool,
}

/// Pending icon font faces and the families that have already been requested before attach.
#[derive(Default)]
struct PendingIconFonts {
    faces: Vec<PendingFace>,
    requested: std::collections::HashSet<String>,
}

fn pending_faces() -> &'static Mutex<PendingIconFonts> {
    static PENDING: OnceLock<Mutex<PendingIconFonts>> = OnceLock::new();

    PENDING.get_or_init(|| Mutex::new(PendingIconFonts::default()))
}

fn start_icon_fetches(wanted: Vec<(Weak<FontLibrary>, FontId, String)>) {
    for (library, font, url) in wanted {
        let address = url.clone();

        // The answer comes on the thread of a pool, or of the page: the UI thread gets the font,
        // which is also what wakes the loop to show it. `post_to_ui_thread` survives startup
        // `begin_ui_tasks()` clears so early icon font fetches are never dropped.
        let _ = elg_net::fetch(&url, elg_net::FetchOptions::default(), move |result| {
            elg_core::ui_tasks::post_to_ui_thread(move || {
                let Some(library) = library.upgrade() else {
                    return;
                };
                let given = result.and_then(|response| library.provide(font, response.body));

                if let Err(error) = given {
                    elg_core::log_warning(&format!("the icon font {address}: {error}"));
                }
            });
        });
    }
}

#[crate::dot_helpers]
impl IconFontDownloads {
    /// Says which library the pending faces are in, now that it is shared. Any family already
    /// requested before attach starts fetching immediately.
    pub fn attach(self, library: &Arc<FontLibrary>) {
        let wanted: Vec<(Weak<FontLibrary>, FontId, String)> = {
            let mut pending = pending_faces().lock().unwrap_or_else(|e| e.into_inner());

            // The libraries that are gone have no use for their faces.
            pending.faces.retain(|face| face.library.strong_count() > 0);

            let mut to_fetch = Vec::new();

            for (font, family, url) in self.faces {
                let already_requested = pending.requested.contains(&family);
                let weak = Arc::downgrade(library);

                if already_requested {
                    to_fetch.push((weak.clone(), font, url.clone()));
                }

                pending.faces.push(PendingFace {
                    library: weak,
                    font,
                    family,
                    url,
                    started: already_requested,
                });
            }

            to_fetch
        };

        start_icon_fetches(wanted);
    }
}

/// Registers the fonts of the icon sets in `library`, so that text in them is drawn. A face that is
/// an address ([`IconFont::Url`]) is registered with no data: it is fetched when an icon of its family
/// is first made, once the result is attached to the shared library.
pub fn register_icon_fonts(library: &mut FontLibrary) -> IconFontDownloads {
    elg_core::elg_zone!("register icon fonts");

    let registry = registry().lock().expect("the registry of icon sets");
    let mut downloads = Vec::new();

    for family in &registry.families {
        for (weight, face) in &family.faces {
            let description = FontDescription {
                family: family.name.clone(),
                weight: *weight,
                italic: false,
            };

            // A face that is not a font is left out; the registration checked nothing of it. The
            // glyphs of an icon font are icons, so text in it does not fall back to other fonts.
            match face {
                FaceData::Data(data) => {
                    if let Ok(id) = library.register(data.clone(), 0, description) {
                        library.mark_icon_font(id);
                    }
                }
                FaceData::Url(url) => {
                    let id = library.register_pending(description);

                    library.mark_icon_font(id);
                    downloads.push((id, family.name.clone(), url.clone()));
                }
            }
        }
    }

    IconFontDownloads { faces: downloads }
}

/// Starts to fetch the faces of `family` that are not there, once: the first icon made in it is what
/// asks for them, and any library attached later starts fetching immediately.
fn fetch_family(family: &str) {
    let wanted: Vec<(Weak<FontLibrary>, FontId, String)> = {
        let mut pending = pending_faces().lock().unwrap_or_else(|e| e.into_inner());

        pending.requested.insert(family.to_owned());

        pending
            .faces
            .iter_mut()
            .filter(|face| !face.started && face.family == family)
            .filter_map(|face| {
                face.started = true;

                (face.library.strong_count() > 0)
                    .then(|| (face.library.clone(), face.font, face.url.clone()))
            })
            .collect()
    };

    start_icon_fetches(wanted);
}

/// An icon: the family of the font and its glyphs, one for each layer, each with the opacity it is
/// drawn with.
pub(crate) struct ResolvedIcon {
    pub family: String,
    pub layers: Vec<(String, f32)>,
}

/// The icon a name is of: `set.name`, or `name` in the default set, and `.variant` after it. The
/// first icon of a family whose fonts are to be fetched starts the fetch.
pub(crate) fn resolve(system_name: &str) -> Result<ResolvedIcon, Error> {
    let icon = lookup(system_name)?;

    fetch_family(&icon.family);

    Ok(icon)
}

fn lookup(system_name: &str) -> Result<ResolvedIcon, Error> {
    let registry = registry().lock().expect("the registry of icon sets");
    let parts: Vec<&str> = system_name.split('.').collect();
    let mut set_name = registry.default.as_str();
    let mut first = 0;

    if parts.len() > 1 && registry.sets.contains_key(parts[0]) {
        set_name = parts[0];
        first = 1;
    }

    let Some(set) = registry.sets.get(set_name) else {
        return Err(Error::usage(format!(
            "Image(\"{system_name}\"): no icon set \"{set_name}\" is registered"
        )));
    };
    let mut family = &set.family;
    let mut glyphs = &set.glyphs;
    let mut last = parts.len();

    if last - first >= 2
        && let Some(variant) = set.variants.get(parts[last - 1])
    {
        family = &variant.family;

        if !variant.glyphs.is_empty() {
            glyphs = &variant.glyphs;
        }

        last -= 1;
    }

    let icon = parts[first..last].join(".");
    let Some(layers) = glyphs.get(&icon) else {
        let mut nearest: Vec<(usize, &String)> = glyphs
            .keys()
            .map(|name| (edit_distance(&icon, name), name))
            .collect();

        nearest.sort();

        let hint = if nearest.is_empty() {
            String::new()
        } else {
            let names: Vec<String> = nearest
                .iter()
                .take(3)
                .map(|(_, name)| format!("\"{set_name}.{name}\""))
                .collect();

            format!("; did you mean {}?", names.join(", "))
        };

        return Err(Error::usage(format!(
            "Image(\"{system_name}\"): the icon set \"{set_name}\" has no icon \"{icon}\"{hint}"
        )));
    };

    Ok(ResolvedIcon {
        family: family.clone(),
        layers: layers
            .iter()
            .map(|layer| (layer.code.to_string(), layer.opacity))
            .collect(),
    })
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();

    for (i, ca) in a.chars().enumerate() {
        let mut previous = row[0];

        row[0] = i + 1;

        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != *cb);
            let next = (row[j] + 1).min(row[j + 1] + 1).min(previous + cost);

            previous = row[j + 1];
            row[j + 1] = next;
        }
    }

    row[b.len()]
}

/// The glyphs a text names, by what it looks like: a CSS file, a JSON object, or lines of a name
/// and a codepoint.
fn parse_names(text: &str) -> Glyphs {
    let first = text
        .trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n'])
        .chars()
        .next();

    if first == Some('{') && !text.contains(":before") {
        parse_json(text)
    } else if text.contains(":before") {
        parse_css(text)
    } else {
        parse_codepoints(text)
    }
}

/// A codepoint written as `e900`, `\e900`, `U+e900`-like or `0xe900`.
fn parse_codepoint(text: &str) -> Option<char> {
    let text = text.trim_start_matches(['\\', 'u', 'U']);
    let text = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    let digits: String = text.chars().take_while(char::is_ascii_hexdigit).collect();

    u32::from_str_radix(&digits, 16)
        .ok()
        .and_then(char::from_u32)
}

fn parse_css(css: &str) -> Glyphs {
    let mut glyphs = Glyphs::new();
    let mut at = 0;

    while let Some(found) = css[at..].find(':') {
        let colon = at + found;
        let rest = &css[colon..];
        let before = rest.starts_with(":before");

        if !before && !rest.starts_with(":after") {
            at = colon + 1;

            continue;
        }

        let (Some(dot), Some(open), Some(close)) = (
            css[..colon].rfind('.'),
            css[colon..].find('{').map(|i| colon + i),
            css[colon..].find('}').map(|i| colon + i),
        ) else {
            at = colon + 1;

            continue;
        };
        let content = css[colon..close].find("content").map(|i| colon + i);

        if open > close || content.is_none() {
            at = colon + 1;

            continue;
        }

        // Strip a leading `:` from CSS3 double-colon selectors (`.ph-heart::before`).
        let name = css[dot + 1..colon].trim_end_matches(':').to_owned();
        let body = &css[open..close];
        let content = content.expect("checked above");

        if let Some(quote) = css[content..close].find(['"', '\'']) {
            let start = content + quote + 1;
            let text: String = css[start..close].chars().take(12).collect();

            if let Some(code) = parse_codepoint(&text) {
                let mut opacity = 1.0;

                if let Some(at_opacity) = body.find("opacity")
                    && let Some(number) =
                        body[at_opacity..].find(|c: char| c.is_ascii_digit() || c == '.')
                {
                    let digits: String = body[at_opacity + number..]
                        .chars()
                        .take_while(|c| c.is_ascii_digit() || *c == '.')
                        .collect();

                    opacity = digits.parse::<f32>().unwrap_or(1.0).clamp(0.0, 1.0);
                }

                let layers = glyphs.entry(name).or_default();
                let layer = Layer { code, opacity };

                if before {
                    layers.insert(0, layer);
                } else {
                    layers.push(layer);
                }
            }
        }

        at = close;
    }

    strip_common_prefix(glyphs)
}

/// The class names of a font have a prefix in common, such as `ph-`: it is not part of a name.
fn strip_common_prefix(glyphs: Glyphs) -> Glyphs {
    if glyphs.len() < 2 {
        return glyphs;
    }

    let mut names = glyphs.keys();
    let mut prefix = names.next().cloned().unwrap_or_default();

    for name in names {
        let common = prefix
            .chars()
            .zip(name.chars())
            .take_while(|(a, b)| a == b)
            .count();

        prefix = prefix.chars().take(common).collect();
    }

    let Some(dash) = prefix.rfind('-') else {
        return glyphs;
    };
    let length = dash + 1;

    glyphs
        .into_iter()
        .map(|(name, layers)| (name[length..].to_owned(), layers))
        .collect()
}

fn parse_json(text: &str) -> Glyphs {
    let mut glyphs = Glyphs::new();
    let mut rest = text;

    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('"') else {
            break;
        };
        let name = &after[..end];
        let tail = after[end + 1..].trim_start();

        rest = &after[end + 1..];

        let Some(value) = tail.strip_prefix(':') else {
            continue;
        };
        let value = value.trim_start();
        let code = if let Some(quoted) = value.strip_prefix('"') {
            parse_codepoint(quoted)
        } else {
            let digits: String = value.chars().take_while(char::is_ascii_digit).collect();

            digits.parse::<u32>().ok().and_then(char::from_u32)
        };

        if let Some(code) = code {
            glyphs.insert(name.to_owned(), vec![Layer { code, opacity: 1.0 }]);
        }

        // The value is read, and the next name is after it.
        if let Some(end_of_value) = rest.find([',', '}']) {
            rest = &rest[end_of_value..];
        }
    }

    glyphs
}

fn parse_codepoints(text: &str) -> Glyphs {
    let mut glyphs = Glyphs::new();
    let mut words = text.split_whitespace();

    while let (Some(name), Some(code)) = (words.next(), words.next()) {
        if let Some(code) = parse_codepoint(code) {
            glyphs.insert(name.to_owned(), vec![Layer { code, opacity: 1.0 }]);
        }
    }

    glyphs
}
