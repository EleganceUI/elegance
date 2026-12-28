//! The `index.html` of a page, written by the build: what only the build knows (the names of the
//! files, with the hash of their content, and how big they are) is in it, and so are the title and
//! the colours of the app, so that the page can never name a file that was not made, and the first
//! thing that is seen already has the colours of the app.

/// A build of the program that the page can load.
pub struct Build {
    /// The glue, as a path from the page.
    pub js: String,
    /// The wasm, as a path from the page.
    pub wasm: String,
    /// How big the wasm is once decoded, for the bar that shows how much has come.
    pub bytes: u64,
}

/// What the page says of itself and of the app.
pub struct Meta {
    pub title: String,
    pub lang: String,
    /// Optional `<base href="..." />` so relative asset/wasm URLs resolve cleanly on deep SPA routes.
    pub base: Option<String>,
    /// The icon of the page, as a path from it; none is an empty one.
    pub icon: Option<String>,
    /// The background of the app in each scheme, as `#rrggbb` or `#rrggbbaa`.
    pub background_light: String,
    pub background_dark: String,
}

/// The page that loads `gpu` (WebGPU alone) and, where there is one, `webgl` (WebGPU and WebGL).
/// `early` are the files that the program needs for its first frame (fonts): the page fetches them
/// at once, while the program downloads, and the program takes them from the page
/// (`elg_net::take_early`) before it lays out.
pub fn page(meta: &Meta, gpu: &Build, webgl: Option<&Build>, early: &[String]) -> String {
    let base_tag = meta.base.as_deref().map_or_else(String::new, |href| {
        format!("\n    <base href=\"{}\" />", escape(href))
    });
    let icon = meta.icon.as_deref().map_or_else(
        || "data:,".to_owned(),
        |icon| escape(&format!("./{}", icon.trim_start_matches("./"))),
    );
    let loader = strip_comments(include_str!("loader.js"))
        .replace("/*CONFIG*/ null", &config(gpu, webgl, early));

    format!(
        r##"<!doctype html>
<html lang="{lang}">
  <head>
    <meta charset="utf-8" />{base_tag}
    <meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover" />
    <meta name="color-scheme" content="light dark" />
    <meta name="theme-color" content="{light}" media="(prefers-color-scheme: light)" />
    <meta name="theme-color" content="{dark}" media="(prefers-color-scheme: dark)" />
    <title>{title}</title>
    <link rel="icon" href="{icon}" />
    <style>
      :root {{ color-scheme: light dark; --background: {light}; }}
      @media (prefers-color-scheme: dark) {{ :root {{ --background: {dark}; }} }}
      html, body {{ margin: 0; height: 100%; background: var(--background); overscroll-behavior: none; }}
      #app {{ position: fixed; inset: 0; }}
      #elegance-bar {{
        position: fixed; top: 0; left: 0; right: 0; height: 2px; z-index: 2;
        background: rgba(128, 128, 128, 0.7); transform: scaleX(0); transform-origin: left;
        transition: transform 0.2s ease-out;
      }}
      #elegance-error {{
        position: fixed; inset: 0; margin: 0; padding: 16px; overflow: auto; z-index: 3;
        white-space: pre-wrap; font: 14px ui-monospace, monospace; color: #b00020;
        background: var(--background);
      }}
    </style>
  </head>
  <body>
    <div id="app"></div>
    <div id="elegance-bar"></div>
    <pre id="elegance-error" hidden></pre>
    <noscript>This page needs JavaScript.</noscript>
    <script>
{loader}
    </script>
  </body>
</html>
"##,
        lang = escape(&meta.lang),
        title = escape(&meta.title),
        light = escape(&meta.background_light),
        dark = escape(&meta.background_dark),
    )
}

/// The script without the lines that are only a comment: the page does not need to send them.
fn strip_comments(script: &str) -> String {
    script
        .lines()
        .filter(|line| !line.trim_start().starts_with("//") && !line.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The object that the loader reads.
fn config(gpu: &Build, webgl: Option<&Build>, early: &[String]) -> String {
    let build = |build: &Build| {
        format!(
            "{{ js: {}, wasm: {}, bytes: {} }}",
            string(&format!("./{}", build.js)),
            string(&format!("./{}", build.wasm)),
            build.bytes
        )
    };
    let webgl = webgl.map_or_else(|| "null".to_owned(), build);

    let early = early
        .iter()
        .map(|path| string(path))
        .collect::<Vec<_>>()
        .join(", ");

    format!(
        "{{ builds: {{ gpu: {}, webgl: {webgl} }}, early: [{early}] }}",
        build(gpu)
    )
}

/// A JavaScript string literal, escaping quotes, backslashes, HTML close tags, line separators,
/// and ASCII control characters.
fn string(text: &str) -> String {
    let mut out = String::from("\"");

    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '<' => out.push_str("\\u003c"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            other => out.push(other),
        }
    }

    out.push('"');

    out
}

/// Text that is put in HTML.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(name: &str, bytes: u64) -> Build {
        Build {
            js: format!("{name}/app.0123456789.js"),
            wasm: format!("{name}/app.0123456789_bg.wasm"),
            bytes,
        }
    }

    fn meta() -> Meta {
        Meta {
            title: "A <b>\"title\"</b> & more".to_owned(),
            lang: "en".to_owned(),
            base: None,
            icon: None,
            background_light: "#F5F5F7".to_owned(),
            background_dark: "#1C1C1E".to_owned(),
        }
    }

    #[test]
    fn the_page_names_the_files_of_the_build_and_has_no_placeholder_left() {
        let html = page(&meta(), &build("gpu", 100), Some(&build("webgl", 200)), &[]);

        assert!(html.contains("./gpu/app.0123456789.js"));
        assert!(html.contains("./webgl/app.0123456789_bg.wasm"));
        assert!(html.contains("bytes: 200"));
        assert!(!html.contains("/*CONFIG*/"));
        assert!(
            !html.contains("{{"),
            "a placeholder of the template is left"
        );
    }

    #[test]
    fn the_comments_of_the_loader_are_not_sent_and_its_code_is() {
        let html = page(&meta(), &build("gpu", 1), None, &[]);

        assert!(!html.contains("The loader of a page"));
        assert!(html.contains("requestAdapter"));
        assert!(html.contains("\"use strict\""));
    }

    #[test]
    fn the_loader_asks_for_the_wasm_with_a_high_priority() {
        let html = page(&meta(), &build("gpu", 1), None, &[]);

        assert!(html.contains("priority: \"high\""));
    }

    #[test]
    fn the_page_fetches_the_files_the_program_will_ask_for_at_once() {
        let paths = ["fonts/Inter.0123456789.ttf".to_owned()];
        let html = page(&meta(), &build("gpu", 1), None, &paths);

        assert!(html.contains(r#"early: ["fonts/Inter.0123456789.ttf"]"#));
        assert!(page(&meta(), &build("gpu", 1), None, &[]).contains("early: []"));
    }

    #[test]
    fn a_page_with_no_webgl_build_says_so_to_the_loader() {
        let html = page(&meta(), &build("gpu", 100), None, &[]);

        assert!(html.contains("webgl: null"));
    }

    #[test]
    fn the_page_has_the_colours_of_each_scheme_and_a_title_that_cannot_break_it() {
        let html = page(&meta(), &build("gpu", 1), None, &[]);

        assert!(html.contains(r##"content="#F5F5F7" media="(prefers-color-scheme: light)""##));
        assert!(html.contains(r##"content="#1C1C1E" media="(prefers-color-scheme: dark)""##));
        assert!(html.contains("--background: #1C1C1E;"));
        assert!(html.contains("<title>A &lt;b&gt;&quot;title&quot;&lt;/b&gt; &amp; more</title>"));
        assert!(!html.contains("<base "));

        let mut with_base = meta();
        with_base.base = Some("/".to_owned());
        let html_with_base = page(&with_base, &build("gpu", 1), None, &[]);
        assert!(html_with_base.contains("<base href=\"/\" />"));
    }
}
