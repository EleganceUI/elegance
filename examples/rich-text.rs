//! A text with links and views in it, and an input that is formatted by the same function: type `*bold*`,
//! `` `code` `` or `@ada`, which is suggested after an `@`. `cargo run -p eleganceui-examples --example rich-text`.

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

/// Where the name begins that is being written right before the caret, if one is.
fn at_sign(text: &str, caret: usize) -> Option<usize> {
    let written = text.get(..caret)?;
    let at = written.rfind('@')?;
    let name = &written[at + 1..];

    ["ada", "grace"]
        .iter()
        .any(|user| user.starts_with(name))
        .then_some(at)
}

/// What is written, and where in it.
#[derive(Clone, Copy, PartialEq)]
struct Draft {
    text: State<String>,
    selection: State<TextSelection>,
    /// The `@` of the name that is being written.
    at: State<Option<usize>>,
}

impl Draft {
    /// Puts `user` in the place of what was written of the name, and the caret after it.
    fn complete(self, user: &str) {
        let mut text = self.text.get();
        let caret = self.selection.get().caret;

        // The text can be another one since the place was found.
        if let Some(at) = self.at.get()
            && text.get(at..caret).is_some()
        {
            let name = format!("@{user} ");

            text.replace_range(at..caret, &name);
            self.text.set(text);
            self.selection.set(TextSelection::caret(at + name.len()));
        }

        self.at.set(None);
    }
}

#[component]
fn Suggestions(draft: Draft) -> impl IntoView {
    elg! {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(vec!["ada", "grace"], id: |user| *user) { user in
                Suggestion(user: *user, draft: draft)
            }
        }
    }
}

#[component]
fn Suggestion(user: &'static str, draft: Draft) -> impl IntoView {
    elg! {
        Button("@{user}", move || draft.complete(user)).style(PlainButtonStyle)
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
    let text = State::new(
        "Hey @ada, *could you* look at `main.rs`? The build fails since @grace changed it."
            .to_owned(),
    );
    let draft = Draft {
        text,
        selection: State::new(TextSelection::caret(0)),
        at: State::new(None),
    };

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

            Text(text).format(message_format).selectable(true)

            TextArea("Message", text)
                .format(message_format)
                .selection(draft.selection)
                .popover_at(draft.at, move || elg! { Suggestions(draft: draft) })
                .frame(height: 120)
                .on_change(draft.selection, move |_, now| {
                    draft.at.set(at_sign(&text.get(), now.caret));
                })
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
