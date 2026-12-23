//! The model of a text field: the text, the caret and the selection, the composition of an input
//! method, and the history. It knows no pixels; where the caret can stop, and on which line, is told to
//! it as a [`Geometry`].

use crate::environment::clipboard::ClipboardHandle;
use crate::events::{KeyEvent, KeyKind, TextInputEvent};
use crate::text::wipe::{wipe, wipe_in_place};
use elg_platform::{Key, Modifiers, primary_modifier, word_modifier};
use elg_text::word_around;
use std::collections::VecDeque;

#[cfg(test)]
mod tests;

/// How many texts the history keeps.
const UNDO_LIMIT: usize = 200;

/// Soft upper bound on total bytes retained across undo snapshots (at least one snapshot is always
/// kept so large documents retain undo).
const UNDO_BYTES_LIMIT: usize = 8 * 1024 * 1024;

/// Where the caret can stop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stop {
    /// A byte offset into the text, on a character.
    pub byte: usize,
    /// The distance from the start of the line.
    pub x: f32,
    pub line: usize,
}

/// The places the caret can stop in the text and how the text is in lines. The stops of a line end
/// with its end, and a line break is at the end of its line.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Geometry {
    pub stops: Vec<Stop>,
    pub lines: usize,
}

impl Geometry {
    /// A stop on each character, one a point wide, and a line for each line break.
    pub fn plain(text: &str) -> Self {
        let mut stops = Vec::new();
        let (mut line, mut column) = (0, 0.0);

        for (byte, character) in text.char_indices() {
            stops.push(Stop {
                byte,
                x: column,
                line,
            });

            if character == '\n' {
                line += 1;
                column = 0.0;
            } else {
                column += 1.0;
            }
        }

        stops.push(Stop {
            byte: text.len(),
            x: column,
            line,
        });

        Self {
            stops,
            lines: line + 1,
        }
    }

    /// The stop before `byte`, or the start.
    fn previous(&self, byte: usize) -> usize {
        self.stops
            .iter()
            .map(|stop| stop.byte)
            .filter(|stop| *stop < byte)
            .max()
            .unwrap_or(0)
    }

    /// The stop after `byte`, or `end`.
    fn next(&self, byte: usize, end: usize) -> usize {
        self.stops
            .iter()
            .map(|stop| stop.byte)
            .filter(|stop| *stop > byte)
            .min()
            .unwrap_or(end)
    }

    /// The nearest stop at or before `byte`.
    fn floor(&self, byte: usize) -> usize {
        self.stops
            .iter()
            .map(|stop| stop.byte)
            .filter(|stop| *stop <= byte)
            .max()
            .unwrap_or(0)
    }

    /// The nearest stop at or after `byte`, or `end`.
    fn ceil(&self, byte: usize, end: usize) -> usize {
        self.stops
            .iter()
            .map(|stop| stop.byte)
            .filter(|stop| *stop >= byte)
            .min()
            .unwrap_or(end)
    }

    /// The line the caret at `byte` is on.
    pub fn line_of(&self, byte: usize) -> usize {
        self.stops
            .iter()
            .find(|stop| stop.byte == byte)
            .or_else(|| self.stops.iter().rev().find(|stop| stop.byte < byte))
            .map_or(0, |stop| stop.line)
    }

    /// The first and the last stop of `line`, which is `fallback` for a line with none.
    fn line_ends(&self, line: usize, fallback: usize) -> (usize, usize) {
        let on_line = || self.stops.iter().filter(|stop| stop.line == line);

        (
            on_line().map(|stop| stop.byte).min().unwrap_or(fallback),
            on_line().map(|stop| stop.byte).max().unwrap_or(fallback),
        )
    }

    /// The stop of `line` nearest `x`, which is `fallback` for a line with none.
    pub fn byte_on_line(&self, line: usize, x: f32, fallback: usize) -> usize {
        let mut nearest: Option<(usize, f32)> = None;

        for stop in self.stops.iter().filter(|stop| stop.line == line) {
            let distance = (stop.x - x).abs();

            if nearest.is_none_or(|(_, best)| distance < best) {
                nearest = Some((stop.byte, distance));
            }
        }

        nearest.map_or(fallback, |(byte, _)| byte)
    }

    /// Where the caret at `byte` is, from the start of its line.
    pub fn x_of(&self, byte: usize) -> f32 {
        self.stops
            .iter()
            .find(|stop| stop.byte == byte)
            .or_else(|| self.stops.iter().rev().find(|stop| stop.byte < byte))
            .map_or(0.0, |stop| stop.x)
    }
}

/// The text, and where the caret and the selection were.
#[derive(Clone)]
struct Snapshot {
    text: String,
    caret: usize,
    anchor: usize,
}

/// What a key did, as the field sees it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct KeyOutcome {
    pub consumed: bool,
    pub redraw: bool,
    /// Enter, to the field that submits.
    pub submit: bool,
}

/// Whether the modifiers that `wanted` has are held.
fn held(modifiers: &Modifiers, wanted: Modifiers) -> bool {
    (!wanted.control || modifiers.control)
        && (!wanted.alt || modifiers.alt)
        && (!wanted.super_key || modifiers.super_key)
        && (!wanted.shift || modifiers.shift)
}

/// Whether a byte is part of a word: a letter, a digit, an underscore, or a part of a character
/// beyond ASCII.
fn is_word_byte(byte: u8) -> bool {
    byte >= 0x80 || byte.is_ascii_alphanumeric() || byte == b'_'
}

/// The character `bullet` is shown for each character of a secure text.
pub(crate) const BULLET: char = '\u{2022}';

/// The editing state of a text field.
pub(crate) struct Editor {
    text: String,
    /// The end of the selection that moves, a byte offset on a stop.
    caret: usize,
    /// The end that stays; the selection is between the two.
    anchor: usize,
    /// The text in progress of an input method: shown at the caret, and not in the text.
    composition: String,
    composition_cursor: usize,
    secure: bool,
    /// It was a secure field at some time, so what it held may have been a secret.
    was_secure: bool,
    area: bool,
    max_lines: usize,
    geometry: Geometry,
    undo: VecDeque<Snapshot>,
    undo_bytes: usize,
    redo: Vec<Snapshot>,
    /// The last change was typing, which more typing joins.
    typing: bool,
    dragging: bool,
    /// The text changed since the app was told.
    dirty: bool,
}

impl Drop for Editor {
    fn drop(&mut self) {
        if self.secure || self.was_secure {
            wipe_in_place(&mut self.text);
            wipe_in_place(&mut self.composition);
            self.discard_history();
        }
    }
}

impl Editor {
    /// An editor of one line, or of several lines if it is for an area.
    pub fn new(area: bool) -> Self {
        Self {
            text: String::new(),
            caret: 0,
            anchor: 0,
            composition: String::new(),
            composition_cursor: 0,
            secure: false,
            was_secure: false,
            area,
            max_lines: 1,
            geometry: Geometry::plain(""),
            undo: VecDeque::new(),
            undo_bytes: 0,
            redo: Vec::new(),
            typing: false,
            dragging: false,
            dirty: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    pub fn is_secure(&self) -> bool {
        self.secure
    }

    pub fn is_area(&self) -> bool {
        self.area
    }

    pub fn max_lines(&self) -> usize {
        self.max_lines
    }

    /// Whether the text has more than one line: not for a secure field.
    pub fn multiline(&self) -> bool {
        !self.secure && (self.area || self.max_lines > 1)
    }

    pub fn composing(&self) -> bool {
        !self.composition.is_empty()
    }

    pub fn composition(&self) -> &str {
        &self.composition
    }

    pub fn composition_cursor(&self) -> usize {
        self.composition_cursor
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    pub fn geometry(&self) -> &Geometry {
        &self.geometry
    }

    /// The selected bytes, from the start to the end.
    pub fn selection(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    pub fn has_selection(&self) -> bool {
        self.caret != self.anchor
    }

    /// Whether text changed since this was last asked, and not the field's own doing from outside.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// Tells where the caret can stop in the text as it is now.
    ///
    /// A caret or an anchor that is not at a stop, as when what was shown there is now one unit
    /// (a label in the place of a range), goes to the stop nearest to it, the later one if two are.
    pub fn set_geometry(&mut self, geometry: Geometry) {
        self.geometry = geometry;
        self.caret = self.snapped(self.caret);
        self.anchor = self.snapped(self.anchor);
    }

    /// `byte` if it is a stop, or the nearest stop. There is no snapping where nothing is known of
    /// the stops yet.
    fn snapped(&self, byte: usize) -> usize {
        if byte > self.text.len()
            || self.geometry.stops.is_empty()
            || self.geometry.stops.iter().any(|stop| stop.byte == byte)
        {
            return byte;
        }

        let before = self.geometry.floor(byte);
        let after = self.geometry.ceil(byte, self.text.len());

        if byte - before < after - byte {
            before
        } else {
            after
        }
    }

    // --- The text ---

    /// `text` as this field has it: a line has no line breaks, and there are no carriage returns or
    /// tabs. A new string, with the room it needs, so that a secure field holds no copy that was
    /// left behind by growing.
    fn cleaned(&self, text: &str) -> String {
        let mut cleaned = String::with_capacity(text.len());

        for character in text.chars() {
            match character {
                '\r' => {}
                '\n' if self.multiline() => cleaned.push('\n'),
                '\n' | '\t' => cleaned.push(' '),
                character => cleaned.push(character),
            }
        }

        cleaned
    }

    /// Gives up a string made for a moment: a secure field overwrites it.
    fn let_go(&self, text: String) {
        if self.secure {
            wipe(text);
        }
    }

    /// Makes `fresh` the text, and a secure field overwrites the text it was.
    fn install(&mut self, fresh: String) {
        let old = std::mem::replace(&mut self.text, fresh);

        self.let_go(old);
        self.geometry = Geometry::plain(&self.text);
    }

    /// Replaces the bytes from `begin` to `end` with `insert`. A secure field makes a new string of
    /// the size it needs and overwrites the old, so that no copy of its text is left in memory that
    /// growing released.
    fn splice(&mut self, begin: usize, end: usize, insert: &str) {
        if self.secure {
            let mut fresh = String::with_capacity(self.text.len() - (end - begin) + insert.len());

            fresh.push_str(&self.text[..begin]);
            fresh.push_str(insert);
            fresh.push_str(&self.text[end..]);

            self.install(fresh);
        } else {
            self.text.replace_range(begin..end, insert);
            self.geometry = Geometry::plain(&self.text);
        }
    }

    /// The text was changed somewhere else, as by the app: it is the text now, with the caret at the
    /// end where typing goes on. Returns whether it was a change; the app's own writing coming back is
    /// not. The history is kept.
    pub fn set_text(&mut self, value: &str) -> bool {
        let cleaned = self.cleaned(value);

        if cleaned == self.text {
            self.let_go(cleaned);

            return false;
        }

        self.install(cleaned);

        self.caret = self.text.len();
        self.anchor = self.caret;
        self.composition.clear();
        self.composition_cursor = 0;
        self.typing = false;

        true
    }

    /// The text is replaced as an assistive technology sets it.
    pub fn replace_all(&mut self, value: &str) {
        let cleaned = self.cleaned(value);

        self.install(cleaned);

        self.caret = self.text.len();
        self.anchor = self.caret;
        self.changed();
    }

    /// Makes the field one that hides its text, or not. A secure field keeps no history, and the
    /// history it had is discarded and overwritten; it is one line.
    pub fn set_secure(&mut self, secure: bool) {
        if self.secure == secure {
            return;
        }

        if secure {
            self.discard_history();
            self.was_secure = true;
        }

        self.secure = secure;
        self.composition.clear();
        self.composition_cursor = 0;
        self.lines_changed();
    }

    /// The most lines of a field that is not an area.
    pub fn set_max_lines(&mut self, lines: usize) {
        let lines = lines.max(1);

        if self.max_lines == lines {
            return;
        }

        self.max_lines = lines;
        self.lines_changed();
    }

    /// The field has one line or several now: its text is cleaned again, and if that changed it, the
    /// history goes and the caret is at the end.
    fn lines_changed(&mut self) {
        let cleaned = self.cleaned(&self.text);

        if cleaned == self.text {
            self.let_go(cleaned);

            return;
        }

        self.install(cleaned);
        self.discard_history();

        self.caret = self.text.len();
        self.anchor = self.caret;
        self.dirty = true;
    }

    /// Forgets the earlier texts, and overwrites them: they may be a password.
    fn discard_history(&mut self) {
        for snapshot in self.undo.drain(..).chain(self.redo.drain(..)) {
            wipe(snapshot.text);
        }
        self.undo_bytes = 0;

        self.typing = false;
    }

    /// The text of the field changed by editing: the app is to be told, and what is shown follows.
    fn changed(&mut self) {
        self.dirty = true;
    }

    // --- History ---

    /// Keeps the text as it is before a change. Typing that follows typing is one change.
    fn remember(&mut self, typing: bool) {
        if self.secure {
            return;
        }

        if !(typing && self.typing) {
            let text = self.text.clone();
            self.undo_bytes = self.undo_bytes.saturating_add(text.len());
            self.undo.push_back(Snapshot {
                text,
                caret: self.caret,
                anchor: self.anchor,
            });

            while self.undo.len() > UNDO_LIMIT
                || (self.undo.len() > 1 && self.undo_bytes > UNDO_BYTES_LIMIT)
            {
                if let Some(oldest) = self.undo.pop_front() {
                    self.undo_bytes = self.undo_bytes.saturating_sub(oldest.text.len());
                }
            }
        }

        self.redo.clear();
        self.typing = typing;
    }

    fn undo(&mut self) {
        self.restore(true);
    }

    fn redo(&mut self) {
        self.restore(false);
    }

    /// Goes back to the text before the last change, or forward again. A secure field has no history.
    fn restore(&mut self, back: bool) {
        if self.secure {
            return;
        }

        let snapshot = if back {
            let popped = self.undo.pop_back();
            if let Some(ref s) = popped {
                self.undo_bytes = self.undo_bytes.saturating_sub(s.text.len());
            }
            popped
        } else {
            self.redo.pop()
        };
        let Some(snapshot) = snapshot else {
            return;
        };

        let now = Snapshot {
            text: std::mem::take(&mut self.text),
            caret: self.caret,
            anchor: self.anchor,
        };

        if back {
            self.redo.push(now);
        } else {
            self.undo_bytes = self.undo_bytes.saturating_add(now.text.len());
            self.undo.push_back(now);
        }

        self.text = snapshot.text;
        self.caret = snapshot.caret.min(self.text.len());
        self.anchor = snapshot.anchor.min(self.text.len());
        self.geometry = Geometry::plain(&self.text);
        self.typing = false;
        self.changed();
    }

    // --- Editing ---

    fn move_caret(&mut self, byte: usize, extend: bool) {
        self.caret = byte;

        if !extend {
            self.anchor = self.caret;
        }

        self.typing = false;
    }

    /// Replaces the selection with `text`, which is cleaned. Typing joins the typing before it.
    fn replace_selection(&mut self, text: &str, typing: bool) {
        let cleaned = self.cleaned(text);
        let (begin, end) = self.selection();

        if cleaned.is_empty() && begin == end {
            self.let_go(cleaned);

            return;
        }

        self.remember(typing && begin == end);
        self.splice(begin, end, &cleaned);

        self.caret = begin + cleaned.len();
        self.anchor = self.caret;
        self.let_go(cleaned);
        self.changed();
    }

    fn erase(&mut self, begin: usize, end: usize) {
        if begin >= end {
            return;
        }

        self.remember(false);
        self.splice(begin, end, "");

        self.caret = begin;
        self.anchor = begin;
        self.changed();
    }

    /// Selects all the text.
    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.text.len();
        self.typing = false;
    }

    // --- Words ---

    fn previous_word(&self, byte: usize) -> usize {
        if self.secure {
            // Words would show the shape of the text.
            return 0;
        }

        let bytes = self.text.as_bytes();
        let mut byte = byte;

        while byte > 0 && !is_word_byte(bytes[byte - 1]) {
            byte -= 1;
        }

        while byte > 0 && is_word_byte(bytes[byte - 1]) {
            byte -= 1;
        }

        self.geometry.floor(byte)
    }

    /// The start of the next word, as in the field of Windows.
    fn next_word(&self, byte: usize) -> usize {
        if self.secure {
            return self.text.len();
        }

        let bytes = self.text.as_bytes();
        let mut byte = byte;

        while byte < bytes.len() && is_word_byte(bytes[byte]) {
            byte += 1;
        }

        while byte < bytes.len() && !is_word_byte(bytes[byte]) {
            byte += 1;
        }

        self.geometry.ceil(byte, self.text.len())
    }

    fn select_word(&mut self, byte: usize) {
        if self.secure {
            self.select_all();

            return;
        }

        let (begin, end) = word_around(&self.text, byte);

        self.anchor = self.geometry.floor(begin);
        self.caret = self.geometry.ceil(end, self.text.len());
    }

    // --- Keys ---

    /// What a key does. A key of the field's own is consumed; a printable one is, too, so that what
    /// is typed is not heard by what is outside, though the text comes as text.
    pub fn key(&mut self, event: &KeyEvent, clipboard: &ClipboardHandle) -> KeyOutcome {
        if self.composing() {
            // The input method has the keys.
            return KeyOutcome {
                consumed: true,
                ..KeyOutcome::default()
            };
        }

        if event.kind == KeyKind::Down
            && let Some(outcome) = self.edit_key(event, clipboard)
        {
            return outcome;
        }

        let modifiers = &event.modifiers;
        // Control with Alt is AltGr on some systems, which types.
        let shortcut = (modifiers.control && !modifiers.alt) || modifiers.super_key;
        let printable = matches!(
            event.key,
            Key::Letter(_) | Key::Digit(_) | Key::Symbol(_) | Key::Space | Key::Unknown
        );

        KeyOutcome {
            consumed: printable && !shortcut,
            ..KeyOutcome::default()
        }
    }

    fn edit_key(&mut self, event: &KeyEvent, clipboard: &ClipboardHandle) -> Option<KeyOutcome> {
        let modifiers = &event.modifiers;
        let (shift, primary, word) = (
            modifiers.shift,
            held(modifiers, primary_modifier()),
            held(modifiers, word_modifier()),
        );
        let (begin, end) = self.selection();
        let selection = begin != end;
        let handled = KeyOutcome {
            consumed: true,
            redraw: true,
            submit: false,
        };

        match event.key {
            Key::Left => {
                if selection && !shift {
                    self.move_caret(begin, false);
                } else {
                    let to = if word {
                        self.previous_word(self.caret)
                    } else {
                        self.geometry.previous(self.caret)
                    };

                    self.move_caret(to, shift);
                }
            }
            Key::Right => {
                if selection && !shift {
                    self.move_caret(end, false);
                } else {
                    let to = if word {
                        self.next_word(self.caret)
                    } else {
                        self.geometry.next(self.caret, self.text.len())
                    };

                    self.move_caret(to, shift);
                }
            }
            Key::Home | Key::End => {
                let last = event.key == Key::End;
                let to = if self.multiline() && !primary {
                    let line = self.geometry.line_of(self.caret);
                    let (first, final_stop) = self.geometry.line_ends(line, self.caret);

                    if last { final_stop } else { first }
                } else if last {
                    self.text.len()
                } else {
                    0
                };

                self.move_caret(to, shift);
            }
            Key::Up | Key::Down => self.move_vertically(event.key == Key::Up, shift),
            Key::Backspace => {
                if selection {
                    self.erase(begin, end);
                } else {
                    let from = if word {
                        self.previous_word(self.caret)
                    } else {
                        self.geometry.previous(self.caret)
                    };

                    self.erase(from, self.caret);
                }
            }
            Key::Delete => {
                if selection {
                    self.erase(begin, end);
                } else {
                    let to = if word {
                        self.next_word(self.caret)
                    } else {
                        self.geometry.next(self.caret, self.text.len())
                    };

                    self.erase(self.caret, to);
                }
            }
            Key::Enter => {
                // A field submits, and starts a line with Shift; an area starts a line, and submits
                // with the primary modifier.
                let newline = self.multiline() && if self.area { !primary } else { shift };

                if newline {
                    self.replace_selection("\n", false);
                } else {
                    return Some(KeyOutcome {
                        submit: true,
                        ..handled
                    });
                }
            }
            Key::Letter('A') if primary => self.select_all(),
            Key::Letter('C') | Key::Letter('X') if primary => {
                // What is secret does not leave the field.
                if selection && !self.secure {
                    clipboard.set_text(&self.text[begin..end]);

                    if event.key == Key::Letter('X') {
                        self.erase(begin, end);
                    }
                }
            }
            Key::Letter('V') if primary => self.paste(clipboard),
            Key::Letter('Z') if primary => {
                if shift {
                    self.redo();
                } else {
                    self.undo();
                }
            }
            Key::Letter('Y') if primary => self.redo(),
            _ => return None,
        }

        Some(handled)
    }

    /// A line up or down at the same distance from the start of the line; past the first or last
    /// line, the start or the end of the text.
    fn move_vertically(&mut self, up: bool, extend: bool) {
        let line = self.geometry.line_of(self.caret);
        let lines = self.geometry.lines.max(1);

        if !self.multiline() || (up && line == 0) || (!up && line + 1 >= lines) {
            let to = if up { 0 } else { self.text.len() };

            self.move_caret(to, extend);

            return;
        }

        let x = self.geometry.x_of(self.caret);
        let target = if up { line - 1 } else { line + 1 };
        let to = self.geometry.byte_on_line(target, x, self.caret);

        self.move_caret(to, extend);
    }

    fn paste(&mut self, clipboard: &ClipboardHandle) {
        let Some(text) = clipboard.text() else {
            return;
        };

        self.replace_selection(&text, false);
        self.let_go(text);
    }

    // --- Text from the input method ---

    /// Text that was typed or composed. Returns whether anything is to be drawn again.
    pub fn text_input(&mut self, event: &TextInputEvent) -> bool {
        match event {
            TextInputEvent::Commit(text) => {
                self.composition.clear();
                self.composition_cursor = 0;
                self.replace_selection(text, true);
            }
            // A secure field has no input method, but takes what is committed.
            TextInputEvent::Composition { .. } if self.secure => {}
            TextInputEvent::Composition { text, cursor } => {
                // Starting one replaces the selection, as typing would.
                if !self.composing() && !text.is_empty() && self.has_selection() {
                    let (begin, end) = self.selection();

                    self.erase(begin, end);
                }

                let line: String = text
                    .chars()
                    .filter(|character| *character != '\r')
                    .map(|character| {
                        if matches!(character, '\n' | '\t') {
                            ' '
                        } else {
                            character
                        }
                    })
                    .collect();
                let mut cursor = (*cursor).min(line.len());

                while !line.is_char_boundary(cursor) {
                    cursor -= 1;
                }

                self.composition = line;
                self.composition_cursor = cursor;
            }
        }

        true
    }

    // --- The pointer ---

    /// A press at `byte`, which is the place nearest the pointer; `clicks` is how many presses went
    /// before it in a row, and the press is the first at 1. Returns whether the press is taken.
    pub fn press(&mut self, byte: usize, shift: bool, clicks: u32) -> bool {
        if self.composing() {
            return true;
        }

        let byte = self.geometry.floor(byte.min(self.text.len()));

        if clicks >= 3 {
            self.select_all();
        } else if clicks == 2 {
            self.select_word(byte);
        } else {
            self.move_caret(byte, shift);
            self.dragging = true;
        }

        self.typing = false;

        true
    }

    /// The pointer moved, with the press still down, to `byte`. Returns whether the selection changed.
    pub fn drag_to(&mut self, byte: usize) -> bool {
        if !self.dragging {
            return false;
        }

        let byte = self.geometry.floor(byte.min(self.text.len()));
        let changed = self.caret != byte;

        self.caret = byte;

        changed
    }

    pub fn release(&mut self) {
        self.dragging = false;
    }

    // --- Focus ---

    /// Focus came or went. Coming by Tab selects everything, as the fields of the web and of the
    /// systems do; a click puts the caret where it is pressed, and focus from code leaves it.
    pub fn focus_changed(&mut self, focused: bool, navigated: bool) {
        self.dragging = false;

        if focused {
            if navigated {
                self.select_all();
            }
        } else {
            // The input method ends what it was composing when text input stops.
            self.composition.clear();
            self.composition_cursor = 0;
        }
    }

    /// What the field shows for the text: a bullet for each character of a secure field.
    pub fn shown(&self) -> String {
        if self.secure {
            self.text.chars().map(|_| BULLET).collect()
        } else {
            self.text.clone()
        }
    }
}
