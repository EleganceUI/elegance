//! A command palette: `cargo run -p eleganceui-examples --example command-palette`.
//!
//! Demonstrates a `Keymap` command that opens it, a `TextField` that keeps the keyboard while it drives the list below
//! (`SelectionController`), a focus trap that gives the focus back when the palette closes, and a live region that tells
//! a screen reader how many commands match.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eleganceui::prelude::*;

const OPEN_PALETTE: &str = "palette.open";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    New,
    Duplicate,
    Sort,
    Reverse,
    DeleteLast,
    DeleteAll,
}

#[derive(Clone, Copy, PartialEq)]
struct Command {
    action: Action,
    title: &'static str,
    icon: &'static str,
}

impl Command {
    /// The key of its row, which is what the list selects.
    fn key(&self) -> u8 {
        self.action as u8
    }
}

const COMMANDS: [Command; 6] = [
    Command {
        action: Action::New,
        title: "New note",
        icon: "plus",
    },
    Command {
        action: Action::Duplicate,
        title: "Duplicate last note",
        icon: "copy",
    },
    Command {
        action: Action::Sort,
        title: "Sort notes by name",
        icon: "sort-ascending",
    },
    Command {
        action: Action::Reverse,
        title: "Reverse the order",
        icon: "arrows-down-up",
    },
    Command {
        action: Action::DeleteLast,
        title: "Delete last note",
        icon: "trash",
    },
    Command {
        action: Action::DeleteAll,
        title: "Delete all notes",
        icon: "trash",
    },
];

#[derive(Clone, PartialEq)]
struct Note {
    id: usize,
    name: String,
}

impl Action {
    fn run(self, notes: &mut Vec<Note>) {
        let id = notes.iter().map(|note| note.id + 1).max().unwrap_or(1);

        match self {
            Self::New => notes.push(Note {
                id,
                name: format!("Note {id}"),
            }),
            Self::Duplicate => {
                if let Some(name) = notes.last().map(|note| format!("{} copy", note.name)) {
                    notes.push(Note { id, name });
                }
            }
            Self::Sort => notes.sort_by(|a, b| a.name.cmp(&b.name)),
            Self::Reverse => notes.reverse(),
            Self::DeleteLast => {
                notes.pop();
            }
            Self::DeleteAll => notes.clear(),
        }
    }
}

/// The commands whose titles have every word of `query`.
fn matching(query: &str) -> Vec<Command> {
    let query = query.to_lowercase();

    COMMANDS
        .into_iter()
        .filter(|command| {
            let title = command.title.to_lowercase();

            query.split_whitespace().all(|word| title.contains(word))
        })
        .collect()
}

#[component]
#[derive(LayoutExt)]
fn Palette(open: State<bool>, notes: State<Vec<Note>>) -> impl IntoView {
    let query = State::new(String::new());
    let commands = query.map(|query| matching(query));
    let selected = State::new(Some(COMMANDS[0].key()));
    let controller = SelectionController::new();
    let list_controller = controller.clone();

    let run = move |key: u8| {
        open.set(false);

        if let Some(command) = COMMANDS.iter().find(|command| command.key() == key) {
            with_animation(Animation::smooth(0.25), || {
                command.action.run(&mut notes.write());
            });
        }
    };

    elg! {
        VStack(alignment: .leading, spacing: 10) {
            // Up, Down and Enter go from the field to the list, and the field keeps the keyboard.
            TextField("Type a command...", query)
                .selection_controller(controller)

            Text(move || match commands.read().len() {
                0 => "No commands match".to_owned(),
                1 => "1 command".to_owned(),
                count => format!("{count} commands"),
            })
            .font(.caption)
            .foreground_style(.secondary)
            .accessibility_live_region(.polite)

            VStack(spacing: 2) {
                ForEach(commands, id: |command| command.key()) { command in
                    HStack(spacing: 8) {
                        Image(command.icon).accessibility_hidden(true)
                        Text(command.title)
                    }
                    .frame(max_width: .infinity, alignment: .leading)
                    .padding(vertical: 4)
                }
            }
            .selection_with(selected, move |options| {
                options
                    .controller(list_controller)
                    .on_activate(move |key| run(*key))
            })
        }
        .padding(14)
        .frame(width: 380)
        .background_in(.surface_raised, RoundedRectangle(12))
        .shadow(Shadow::new(Color::BLACK.with_opacity(0.3), 24.0, 0.0, 8.0, 0.0))
        // The first match is selected as the text changes, so that Enter runs it.
        .on_change(commands, move |_, commands| {
            selected.set(commands.first().map(Command::key));
        })
        .on_key_press(Key::Escape, move || open.set(false))
        .focus_trap_with(true, |options| options.auto_focus(true).restore_focus(true))
    }
}

#[component]
fn Notes(open: State<bool>, notes: State<Vec<Note>>, keymap: Keymap) -> impl IntoView {
    let shortcut = keymap
        .keys_of(OPEN_PALETTE)
        .first()
        .map(|keys| keys.text())
        .unwrap_or_default();

    elg! {
        ZStack(alignment: .top) {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Text("Notes").font(.title)
                    Spacer()
                    Button(format!("Commands  {shortcut}"), move || open.set(true))
                        .style(BorderedButtonStyle)
                }
                ForEach(notes, id: |note| note.id) { note in
                    Text(note.name.clone())
                        .padding(horizontal: 12, vertical: 8)
                        .frame(max_width: .infinity, alignment: .leading)
                        .background_in(.surface, RoundedRectangle(8))
                        .transition(Transition::opacity())
                }
                if notes.read().is_empty() {
                    Text("No notes. Open the commands to make one.").foreground_style(.secondary)
                }
            }
            .padding(20)
            .frame(max_width: .infinity, max_height: .infinity, alignment: .top_leading)

            if open.get() {
                ZStack(alignment: .top) {
                    // A press beside the palette closes it.
                    Rectangle()
                        .fill(Color::BLACK.with_opacity(0.25))
                        .on_click(move |_| open.set(false))
                        .accessibility_hidden(true)
                    Palette(open: open, notes: notes).padding(top: 56)
                }
            }
        }
    }
}

fn main() -> Result<std::process::ExitCode, Error> {
    let app = App::new();
    let keymap = Keymap::new();
    let open = State::new(false);
    let notes = State::new(vec![
        Note {
            id: 1,
            name: "Groceries".to_owned(),
        },
        Note {
            id: 2,
            name: "Books to read".to_owned(),
        },
    ]);

    keymap.set_defaults(vec![KeyBinding::new(
        KeyboardShortcut::primary(Key::Letter('K')),
        OPEN_PALETTE,
    )]);
    app.keymap(&keymap);
    app.on_commands(move |command| {
        let ours = command == OPEN_PALETTE;

        if ours {
            open.set(true);
        }

        ours
    });

    app.window(
        WindowDesc::new("Command Palette").size(560, 440),
        Notes {
            open,
            notes,
            keymap,
        },
    );
    app.run()
}
