//! A text with links and views in it, and an input that is formatted by the same function: type `*bold*`,
//! `` `code` `` or `@ada`. `cargo run -p eleganceui-examples --example rich-text`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eleganceui::prelude::*;

#[component]
fn UserPill(user: String) -> impl IntoView {
    elg! {
        Text("@{user}")
            .font_weight(.medium)
            .foreground_style(.accent)
            .padding(horizontal: 6)
            .background_in(.outline, Capsule())
    }
}

/// The stretches of `text` between two of `mark`, with the marks.
fn between(text: &str, mark: char) -> Vec<std::ops::RangeInclusive<usize>> {
    let marks: Vec<usize> = text.match_indices(mark).map(|(at, _)| at).collect();

    marks
        .chunks_exact(2)
        .map(|pair| pair[0]..=pair[1])
        .collect()
}

fn message_format(text: &TextFormat) {
    for bold in between(text, '*') {
        text.style(bold, |t| t.bold());
    }

    for code in between(text, '`') {
        text.style(code, |t| {
            t.font(Font::mono(14.0, 400_u16))
                .highlight(ThemeColor::Outline)
        });
    }

    for user in ["ada", "grace"] {
        for (at, name) in text.match_indices(&format!("@{user}")) {
            text.replace(
                at..at + name.len(),
                elg! { UserPill(user: user.to_owned()) },
            );
        }
    }
}

#[component]
fn RichText() -> impl IntoView {
    let opened = State::new(0);
    let draft = State::new(
        "Hey @ada, *could you* look at `main.rs`? The build fails since @grace changed it."
            .to_owned(),
    );

    elg! {
        VStack(alignment: .leading, spacing: 20) {
            Text {
                Text("Build ")
                Text("succeeded").bold().foreground_style(.success)
                Text(" by ")
                UserPill(user: "ada".to_owned())
                Text(". It took a little longer than the last one. ")
                Link("Inspect the output of the build", move || opened.set(opened.get() + 1))
                Text(" or ask ")
                UserPill(user: "grace".to_owned())
                Text(", who was the last to change it. Opened {opened} times.")
            }
            .selectable(true)

            Text(draft).format(message_format).selectable(true)

            TextArea("Message", draft).format(message_format).frame(height: 120)
        }
        .padding(24)
        .frame(max_width: .infinity, max_height: .infinity, alignment: .top_leading)
    }
}

fn main() -> Result<std::process::ExitCode, Error> {
    let app = App::new();

    app.window(WindowDesc::new("Rich text").size(460, 380), RichText);
    app.run()
}
