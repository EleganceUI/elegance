//! The editor: the cases of the C++ text input tests, and what moving, selecting, erasing and undoing
//! do, with a stop on each character.

use super::*;
use crate::environment::clipboard::ClipboardBackend;
use std::cell::RefCell;
use std::rc::Rc;

/// A clipboard that holds a text, and records what was put on it.
#[derive(Default)]
struct Pad {
    content: RefCell<Option<String>>,
    written: RefCell<Vec<String>>,
}

impl ClipboardBackend for Pad {
    fn text(&self) -> Option<String> {
        self.content.borrow().clone()
    }

    fn set_text(&self, text: &str) {
        self.written.borrow_mut().push(text.to_owned());
        *self.content.borrow_mut() = Some(text.to_owned());
    }
}

struct Fixture {
    editor: Editor,
    pad: Rc<Pad>,
    clipboard: ClipboardHandle,
}

impl Fixture {
    fn new() -> Self {
        Self::of(Editor::new(false))
    }

    fn of(editor: Editor) -> Self {
        let pad = Rc::new(Pad::default());
        let clipboard = ClipboardHandle::new();

        clipboard.connect(pad.clone());

        Self {
            editor,
            pad,
            clipboard,
        }
    }

    fn type_(&mut self, text: &str) {
        self.editor
            .text_input(&TextInputEvent::Commit(text.to_owned()));
    }

    fn press(&mut self, key: Key) -> KeyOutcome {
        self.press_with(key, Modifiers::default())
    }

    fn press_with(&mut self, key: Key, modifiers: Modifiers) -> KeyOutcome {
        let mut event = KeyEvent::new(KeyKind::Down, key);

        event.modifiers = modifiers;

        self.editor.key(&event, &self.clipboard)
    }

    fn primary(&mut self, letter: char) -> KeyOutcome {
        self.press_with(Key::Letter(letter), primary_modifier())
    }

    fn text(&self) -> &str {
        self.editor.text()
    }
}

fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Modifiers::default()
    }
}

fn with_shift(base: Modifiers) -> Modifiers {
    Modifiers {
        shift: true,
        ..base
    }
}

#[test]
fn typing_makes_the_text_and_moves_the_caret_after_it() {
    let mut f = Fixture::new();

    f.type_("abc");

    assert_eq!(f.text(), "abc");
    assert_eq!(f.editor.selection(), (3, 3));
    assert!(f.editor.take_dirty());
    assert!(!f.editor.take_dirty());

    f.press(Key::Left);
    f.type_("é");

    assert_eq!(f.text(), "abéc");
    assert_eq!(f.editor.caret(), 4);
}

#[test]
fn a_secure_field_hides_its_text_until_it_is_revealed() {
    let mut f = Fixture::new();

    f.editor.set_secure(true);
    f.type_("hunter2");

    assert_eq!(f.text(), "hunter2");
    assert_eq!(f.editor.shown(), "\u{2022}".repeat(7));

    f.editor.set_secure(false);

    assert_eq!(f.editor.shown(), "hunter2");
    // Revealing is not editing.
    f.editor.take_dirty();
    f.editor.set_secure(false);
    assert!(!f.editor.take_dirty());
}

#[test]
fn a_field_takes_new_lines_only_with_a_line_limit_and_only_with_shift_enter() {
    let mut f = Fixture::new();

    f.type_("one");

    // One line: it submits like Enter.
    assert!(f.press_with(Key::Enter, shift()).submit);
    assert_eq!(f.text(), "one");

    f.editor.set_max_lines(3);

    let outcome = f.press_with(Key::Enter, shift());

    assert!(!outcome.submit);

    f.type_("two");

    assert_eq!(f.text(), "one\ntwo");
    assert!(f.press(Key::Enter).submit);
}

#[test]
fn a_field_that_becomes_one_line_or_secure_joins_its_lines() {
    let mut f = Fixture::new();

    f.editor.set_max_lines(3);
    f.type_("one");
    f.press_with(Key::Enter, shift());
    f.type_("two");

    assert_eq!(f.text(), "one\ntwo");

    f.editor.take_dirty();
    f.editor.set_secure(true);

    assert!(!f.text().contains('\n'));
    assert_eq!(f.text(), "one two");
    assert!(f.editor.take_dirty());
    assert_eq!(f.editor.caret(), f.text().len());
}

#[test]
fn a_text_area_starts_new_lines_on_enter_and_submits_on_the_primary_modifier() {
    let mut f = Fixture::of(Editor::new(true));

    f.type_("one");

    let outcome = f.press(Key::Enter);

    assert!(!outcome.submit && outcome.consumed);

    f.type_("two");

    assert_eq!(f.text(), "one\ntwo");
    assert!(f.press_with(Key::Enter, primary_modifier()).submit);
    assert_eq!(f.text(), "one\ntwo");
}

#[test]
fn a_line_has_no_line_breaks_tabs_or_carriage_returns_and_an_area_keeps_its_line_breaks() {
    let mut f = Fixture::new();

    f.type_("a\r\nb\tc");

    assert_eq!(f.text(), "a b c");

    let mut area = Fixture::of(Editor::new(true));

    area.type_("a\r\nb\tc");

    assert_eq!(area.text(), "a\nb c");
}

#[test]
fn text_set_from_outside_puts_the_caret_at_the_end_and_its_own_echo_changes_nothing() {
    let mut f = Fixture::new();

    f.type_("abc");
    f.press(Key::Home);

    assert!(!f.editor.set_text("abc"), "the same text is the echo");
    assert_eq!(f.editor.caret(), 0);

    assert!(f.editor.set_text("hello"));
    assert_eq!(f.editor.selection(), (5, 5));

    // What the app set is not the field's to write back.
    let mut g = Fixture::new();

    g.editor.set_text("x\ny");
    assert_eq!(g.text(), "x y");
    assert!(!g.editor.take_dirty());
}

#[test]
fn the_arrows_move_by_a_character_and_a_selection_collapses_to_its_end() {
    let mut f = Fixture::new();

    f.type_("héllo");
    f.press(Key::Left);
    assert_eq!(f.editor.caret(), 5);

    f.press(Key::Home);
    assert_eq!(f.editor.caret(), 0);

    f.press(Key::Right);
    f.press(Key::Right);
    // After the two bytes of é.
    assert_eq!(f.editor.caret(), 3);

    // Shift extends; then Left goes to the start of the selection, without moving a character more.
    f.press_with(Key::Right, shift());
    f.press_with(Key::Right, shift());
    assert_eq!(f.editor.selection(), (3, 5));
    f.press(Key::Left);
    assert_eq!(f.editor.selection(), (3, 3));

    f.press_with(Key::Left, shift());
    f.press_with(Key::Left, shift());
    f.press(Key::Right);
    assert_eq!(f.editor.selection(), (3, 3));

    f.press(Key::End);
    f.press(Key::Right);
    assert_eq!(f.editor.caret(), 6);
}

#[test]
fn the_word_modifier_moves_to_the_start_of_the_next_word_and_the_start_of_this_one() {
    let mut f = Fixture::new();
    let word = word_modifier();

    f.type_("one two  three");
    f.press(Key::Home);

    f.press_with(Key::Right, word);
    assert_eq!(f.editor.caret(), 4);
    f.press_with(Key::Right, word);
    assert_eq!(f.editor.caret(), 9);
    f.press_with(Key::Right, word);
    assert_eq!(f.editor.caret(), 14);

    f.press_with(Key::Left, word);
    assert_eq!(f.editor.caret(), 9);
    f.press_with(Key::Left, word);
    assert_eq!(f.editor.caret(), 4);
    f.press_with(Key::Left, word);
    assert_eq!(f.editor.caret(), 0);

    // Selecting with it.
    f.press_with(Key::Right, with_shift(word));
    assert_eq!(f.editor.selection(), (0, 4));
}

#[test]
fn backspace_and_delete_erase_a_character_or_a_word_or_the_selection() {
    let mut f = Fixture::new();
    let word = word_modifier();

    f.type_("one two three");
    f.press(Key::Backspace);
    assert_eq!(f.text(), "one two thre");

    f.press_with(Key::Backspace, word);
    assert_eq!(f.text(), "one two ");

    f.press(Key::Home);
    f.press(Key::Delete);
    assert_eq!(f.text(), "ne two ");

    f.press_with(Key::Delete, word);
    assert_eq!(f.text(), "two ");

    f.press_with(Key::Right, shift());
    f.press_with(Key::Right, shift());
    f.press(Key::Backspace);
    assert_eq!(f.text(), "o ");

    // At the ends, nothing.
    f.press(Key::Home);
    let before = f.text().to_owned();

    f.press(Key::Backspace);
    assert_eq!(f.text(), before);

    f.press(Key::End);
    f.press(Key::Delete);
    assert_eq!(f.text(), before);
}

#[test]
fn up_and_down_in_a_line_go_to_its_ends_and_in_lines_to_the_same_place_in_the_next() {
    let mut single = Fixture::new();

    single.type_("abc");
    single.press(Key::Left);
    single.press(Key::Up);
    assert_eq!(single.editor.caret(), 0);
    single.press(Key::Down);
    assert_eq!(single.editor.caret(), 3);

    let mut f = Fixture::of(Editor::new(true));

    f.type_("abcd\nef\ngh");
    f.press_with(Key::Home, primary_modifier());
    f.press(Key::Right);
    f.press(Key::Right);
    f.press(Key::Right);
    assert_eq!(f.editor.caret(), 3);

    // The second line has two characters, so the nearest to the third is its end.
    f.press(Key::Down);
    assert_eq!(f.editor.caret(), 7);
    f.press(Key::Down);
    assert_eq!(f.editor.caret(), 10);
    f.press(Key::Down);
    assert_eq!(f.editor.caret(), 10);
    f.press(Key::Up);
    f.press(Key::Up);
    assert_eq!(f.editor.caret(), 2);
    f.press(Key::Up);
    assert_eq!(f.editor.caret(), 0);
}

#[test]
fn home_and_end_go_to_the_ends_of_the_line_in_several_lines_and_of_all_with_the_primary_modifier() {
    let mut f = Fixture::of(Editor::new(true));

    f.type_("abc\ndef");
    f.press(Key::Up);
    f.press(Key::End);
    assert_eq!(f.editor.caret(), 3);

    f.press(Key::Down);
    f.press(Key::Home);
    assert_eq!(f.editor.caret(), 4);
    f.press(Key::End);
    assert_eq!(f.editor.caret(), 7);

    f.press_with(Key::Home, primary_modifier());
    assert_eq!(f.editor.caret(), 0);
    f.press_with(Key::End, primary_modifier());
    assert_eq!(f.editor.caret(), 7);
}

#[test]
fn select_all_copy_cut_and_paste_use_the_clipboard() {
    let mut f = Fixture::new();

    f.type_("hello world");
    f.primary('A');
    assert_eq!(f.editor.selection(), (0, 11));

    f.primary('C');
    assert_eq!(f.pad.written.borrow().as_slice(), ["hello world"]);
    assert_eq!(f.text(), "hello world");

    f.primary('X');
    assert_eq!(f.text(), "");
    assert_eq!(f.pad.written.borrow().len(), 2);

    f.type_("ab");
    f.primary('V');
    assert_eq!(f.text(), "abhello world");

    // Nothing selected: copy and cut write nothing, and are still taken.
    let writes = f.pad.written.borrow().len();
    let outcome = f.primary('C');

    assert!(outcome.consumed);
    f.primary('X');
    assert_eq!(f.pad.written.borrow().len(), writes);

    // Pasting over a selection replaces it; a line takes a pasted line break as a space.
    f.primary('A');
    *f.pad.content.borrow_mut() = Some("x\ny\r".to_owned());
    f.primary('V');
    assert_eq!(f.text(), "x y");

    // An empty clipboard pastes nothing.
    *f.pad.content.borrow_mut() = None;
    f.primary('V');
    assert_eq!(f.text(), "x y");

    // With no clipboard, the keys are taken and do nothing.
    let mut bare = Fixture::new();

    bare.clipboard = ClipboardHandle::new();
    bare.type_("a");
    bare.primary('A');
    assert!(bare.primary('C').consumed);
    assert!(bare.primary('V').consumed);
    assert_eq!(bare.text(), "a");
}

#[test]
fn undo_goes_back_by_typing_runs_and_erases_and_redo_goes_forward_and_new_edits_end_redo() {
    let mut f = Fixture::new();

    f.type_("a");
    f.type_("b");
    f.type_("c");
    f.press(Key::Backspace);
    assert_eq!(f.text(), "ab");

    // The typing is one step, the erase another.
    f.primary('Z');
    assert_eq!(f.text(), "abc");
    f.primary('Z');
    assert_eq!(f.text(), "");
    f.primary('Z');
    assert_eq!(f.text(), "");

    f.press_with(Key::Letter('Z'), with_shift(primary_modifier()));
    assert_eq!(f.text(), "abc");
    f.primary('Y');
    assert_eq!(f.text(), "ab");

    f.primary('Z');
    f.type_("x");
    assert_eq!(f.text(), "abcx");
    f.primary('Y');
    assert_eq!(f.text(), "abcx", "typing ended the redo");
}

#[test]
fn what_the_app_changes_in_the_text_is_a_step_of_its_own_with_the_caret_as_it_was() {
    let mut f = Fixture::new();

    f.type_("hello @ad there");

    for _ in 0..6 {
        f.press(Key::Left);
    }

    assert!(f.editor.take_dirty());
    f.editor.answered();

    // Someone was picked from the suggestions, and writing goes on after the name.
    assert!(f.editor.set_text("hello @Ada there"));
    f.editor.set_selection(10, 10);
    f.type_("!");
    assert_eq!(f.text(), "hello @Ada! there");

    f.primary('Z');
    assert_eq!(f.text(), "hello @Ada there");
    f.primary('Z');
    assert_eq!(f.text(), "hello @ad there");
    assert_eq!(f.editor.caret(), 9);

    f.primary('Y');
    assert_eq!(f.text(), "hello @Ada there");
}

#[test]
fn what_the_app_makes_of_an_edit_is_undone_together_with_it() {
    let mut f = Fixture::new();
    // An app that writes everything in capitals.
    let answer = |f: &mut Fixture| {
        if f.editor.take_dirty() {
            let capitals = f.text().to_uppercase();

            f.editor.set_text(&capitals);
        }

        f.editor.answered();
    };

    f.type_("ab");
    answer(&mut f);
    f.press(Key::Backspace);
    answer(&mut f);
    assert_eq!(f.text(), "A");

    f.primary('Z');
    answer(&mut f);
    assert_eq!(f.text(), "AB");
    f.primary('Z');
    answer(&mut f);
    assert_eq!(f.text(), "");
}

#[test]
fn a_text_that_the_app_begins_with_or_takes_away_is_no_step() {
    let mut f = Fixture::new();

    f.editor.set_text("a draft");
    f.primary('Z');
    assert_eq!(f.text(), "a draft");

    f.type_("!");
    f.editor.take_dirty();
    f.editor.answered();
    f.editor.set_text("");
    f.primary('Z');
    assert_eq!(
        f.text(),
        "a draft",
        "what was typed is undone, and not that it is gone"
    );
}

#[test]
fn command_goes_to_the_ends_of_the_line_and_of_the_text_where_it_does_not_go_by_words() {
    let mut f = Fixture::of(Editor::new(true));

    if primary_modifier() == word_modifier() {
        return;
    }

    f.type_("one two\nthree four\nfive");
    f.press(Key::Up);
    f.press_with(Key::Right, primary_modifier());
    assert_eq!(f.editor.caret(), 18);
    f.press_with(Key::Left, with_shift(primary_modifier()));
    assert_eq!(f.editor.selection(), (8, 18));
    f.press_with(Key::Left, primary_modifier());
    assert_eq!(f.editor.selection(), (8, 8));

    f.press_with(Key::Up, primary_modifier());
    assert_eq!(f.editor.caret(), 0);
    f.press_with(Key::Down, primary_modifier());
    assert_eq!(f.editor.caret(), f.text().len());

    // To the start of the line, and at the start over the break before it.
    f.press_with(Key::Backspace, primary_modifier());
    assert_eq!(f.text(), "one two\nthree four\n");
    f.press_with(Key::Backspace, primary_modifier());
    assert_eq!(f.text(), "one two\nthree four");
    f.press_with(Key::Up, primary_modifier());
    f.press_with(Key::Delete, primary_modifier());
    assert_eq!(f.text(), "\nthree four");
}

#[test]
fn moving_ends_a_typing_run_and_typing_over_a_selection_is_a_step_of_its_own() {
    let mut f = Fixture::new();

    f.type_("ab");
    f.press(Key::Left);
    f.type_("x");
    f.primary('Z');
    assert_eq!(f.text(), "ab");

    f.primary('A');
    f.type_("z");
    f.type_("w");
    assert_eq!(f.text(), "zw");
    f.primary('Z');
    assert_eq!(f.text(), "z");
    f.primary('Z');
    assert_eq!(f.text(), "ab");
}

#[test]
fn the_history_has_a_limit_and_keeps_the_most_recent() {
    let mut f = Fixture::new();

    for _ in 0..(UNDO_LIMIT + 50) {
        f.type_("a");
        f.press(Key::Left);
        f.press(Key::End);
    }

    for _ in 0..(UNDO_LIMIT + 100) {
        f.primary('Z');
    }

    assert_eq!(f.text().len(), 50);
}

#[test]
fn a_secure_field_has_no_undo_or_redo_and_takes_the_keys() {
    let mut f = Fixture::new();

    f.editor.set_secure(true);
    f.type_("hunter2");
    f.press(Key::Backspace);
    assert_eq!(f.text(), "hunter");

    assert!(f.primary('Z').consumed);
    assert_eq!(f.text(), "hunter");
    f.press_with(Key::Letter('Z'), with_shift(primary_modifier()));
    assert_eq!(f.text(), "hunter");
    assert!(f.primary('Y').consumed);
    assert_eq!(f.text(), "hunter");
}

#[test]
fn a_field_that_becomes_secure_loses_its_history() {
    let mut f = Fixture::new();

    f.type_("abc");
    f.press(Key::Backspace);
    f.editor.set_secure(true);
    f.primary('Z');
    assert_eq!(f.text(), "ab");

    // Revealed again, the field does not get its earlier texts back.
    f.editor.set_secure(false);
    f.primary('Z');
    assert_eq!(f.text(), "ab");

    // From here on it keeps history again.
    f.type_("c");
    f.primary('Z');
    assert_eq!(f.text(), "ab");
}

#[test]
fn text_set_to_empty_in_a_secure_field_clears_it_with_the_caret_at_the_start_and_no_history() {
    let mut f = Fixture::new();

    f.editor.set_secure(true);
    f.type_("hunter2");
    f.primary('A');
    f.editor.take_dirty();

    assert!(f.editor.set_text(""));
    assert_eq!(f.text(), "");
    assert_eq!(f.editor.selection(), (0, 0));
    assert!(!f.editor.composing());
    assert!(!f.editor.take_dirty(), "nothing is written back");

    f.primary('Z');
    assert_eq!(f.text(), "");

    f.type_("x");
    f.type_("y");
    assert_eq!(f.text(), "xy");

    // An empty field cleared again changes nothing.
    let mut empty = Fixture::new();

    empty.editor.set_secure(true);
    assert!(!empty.editor.set_text(""));
    assert!(!empty.editor.set_text(""));
}

#[test]
fn a_secure_field_takes_pasted_committed_and_set_text_and_gives_none_away() {
    let mut f = Fixture::new();

    f.editor.set_secure(true);
    *f.pad.content.borrow_mut() = Some("pasted".to_owned());
    f.primary('V');
    f.type_("+typed");
    assert_eq!(f.text(), "pasted+typed");

    f.primary('A');
    f.primary('C');
    f.primary('X');
    assert!(f.pad.written.borrow().is_empty());
    assert_eq!(f.text(), "pasted+typed", "cut did not erase");

    f.editor.replace_all("from a screen reader");
    assert_eq!(f.text(), "from a screen reader");
    assert!(f.editor.take_dirty());
}

#[test]
fn words_in_a_secure_field_reach_the_ends_and_a_double_press_selects_all() {
    let mut f = Fixture::new();

    f.editor.set_secure(true);
    f.type_("one two");
    f.press_with(Key::Left, word_modifier());
    assert_eq!(f.editor.caret(), 0);
    f.press_with(Key::Right, word_modifier());
    assert_eq!(f.editor.caret(), 7);

    f.editor.press(2, false, 2);
    assert_eq!(f.editor.selection(), (0, 7));
}

#[test]
fn a_press_puts_the_caret_a_drag_moves_it_and_shift_extends() {
    let mut f = Fixture::new();

    f.type_("hello world");
    assert!(f.editor.press(4, false, 1));
    assert_eq!(f.editor.selection(), (4, 4));
    assert!(f.editor.is_dragging());

    assert!(f.editor.drag_to(9));
    assert_eq!(f.editor.selection(), (4, 9));
    assert!(!f.editor.drag_to(9));

    f.editor.release();
    assert!(!f.editor.drag_to(2), "no press, no drag");

    f.editor.press(1, true, 1);
    f.editor.release();
    assert_eq!(f.editor.selection(), (1, 4));

    // A place past the text is its end.
    f.editor.press(500, false, 1);
    assert_eq!(f.editor.caret(), 11);
}

#[test]
fn a_double_press_selects_a_word_and_a_triple_press_all_of_the_text() {
    let mut f = Fixture::new();

    f.type_("one two\nthree");

    // A line has no line break, so this is a plain text of two words.
    f.editor.press(5, false, 2);
    assert_eq!(f.editor.selection(), (4, 7));

    f.editor.press(5, false, 3);
    assert_eq!(f.editor.selection(), (0, f.text().len()));

    let mut area = Fixture::of(Editor::new(true));

    area.type_("one two\nthree");
    area.editor.press(9, false, 3);
    assert_eq!(
        area.editor.selection(),
        (0, 13),
        "the whole text, not the paragraph"
    );
    area.editor.press(9, false, 2);
    assert_eq!(area.editor.selection(), (8, 13));
}

#[test]
fn an_input_method_composes_at_the_caret_without_the_text_changing_and_a_commit_ends_it() {
    let mut f = Fixture::new();

    f.type_("ab");
    f.editor.take_dirty();

    f.editor.text_input(&TextInputEvent::Composition {
        text: "か".to_owned(),
        cursor: 3,
    });

    assert!(f.editor.composing());
    assert_eq!(f.editor.composition(), "か");
    assert_eq!(f.editor.composition_cursor(), 3);
    assert_eq!(f.text(), "ab");
    assert!(!f.editor.take_dirty());

    // The input method has the keys, and the presses.
    let outcome = f.press(Key::Left);

    assert!(outcome.consumed && !outcome.redraw);
    assert_eq!(f.editor.caret(), 2);
    f.editor.press(0, false, 1);
    assert_eq!(f.editor.caret(), 2);

    // A cursor that is not on a character is moved back onto one.
    f.editor.text_input(&TextInputEvent::Composition {
        text: "かな".to_owned(),
        cursor: 4,
    });
    assert_eq!(f.editor.composition_cursor(), 3);

    f.editor
        .text_input(&TextInputEvent::Commit("かな".to_owned()));
    assert!(!f.editor.composing());
    assert_eq!(f.text(), "abかな");

    // An empty composition ends it.
    f.editor.text_input(&TextInputEvent::Composition {
        text: "x".to_owned(),
        cursor: 1,
    });
    f.editor.text_input(&TextInputEvent::Composition {
        text: String::new(),
        cursor: 0,
    });
    assert!(!f.editor.composing());
}

#[test]
fn starting_a_composition_over_a_selection_replaces_it_and_losing_focus_ends_it() {
    let mut f = Fixture::new();

    f.type_("hello");
    f.primary('A');
    f.editor.text_input(&TextInputEvent::Composition {
        text: "k".to_owned(),
        cursor: 1,
    });

    assert_eq!(f.text(), "");

    f.editor.focus_changed(false, false);

    assert!(!f.editor.composing());

    // A secure field has no composition, but takes what is committed.
    let mut secure = Fixture::new();

    secure.editor.set_secure(true);
    secure.editor.text_input(&TextInputEvent::Composition {
        text: "k".to_owned(),
        cursor: 1,
    });
    assert!(!secure.editor.composing());
    secure.type_("ok");
    assert_eq!(secure.text(), "ok");
}

#[test]
fn coming_to_focus_by_tab_selects_all_and_by_a_click_or_from_code_does_not() {
    let mut f = Fixture::new();

    f.type_("hello");
    f.editor.focus_changed(true, false);
    assert_eq!(f.editor.selection(), (5, 5));

    f.editor.focus_changed(false, false);
    f.editor.focus_changed(true, true);
    assert_eq!(f.editor.selection(), (0, 5));
}

#[test]
fn keys_that_the_field_does_not_use_go_on_and_typing_keys_do_not() {
    let mut f = Fixture::new();

    for key in [Key::Tab, Key::Escape, Key::Function(5), Key::PageUp] {
        assert_eq!(f.press(key), KeyOutcome::default(), "{key:?}");
    }

    // What is typed comes as text, and is kept from what is outside.
    for key in [
        Key::Letter('Q'),
        Key::Digit(4),
        Key::Symbol('/'),
        Key::Space,
        Key::Unknown,
    ] {
        let outcome = f.press(key);

        assert!(outcome.consumed && !outcome.redraw, "{key:?}");
    }

    // A shortcut that is not the field's goes on, as Control with Alt (AltGr) types.
    let control = Modifiers {
        control: true,
        ..Modifiers::default()
    };

    assert!(!f.press_with(Key::Letter('Q'), control).consumed);
    assert!(
        f.press_with(
            Key::Letter('Q'),
            Modifiers {
                control: true,
                alt: true,
                ..Modifiers::default()
            }
        )
        .consumed
    );

    // A release is no edit.
    f.type_("a");
    let mut up = KeyEvent::new(KeyKind::Up, Key::Backspace);

    up.modifiers = Modifiers::default();
    f.editor.key(&up, &f.clipboard);
    assert_eq!(f.text(), "a");
}

#[test]
fn a_geometry_of_clusters_moves_by_them_and_a_press_goes_to_the_stop_before_it() {
    let mut f = Fixture::new();

    f.type_("ae\u{301}b");

    // The accent is a part of the second letter's cluster: no stop between them.
    f.editor.set_geometry(Geometry {
        stops: vec![
            Stop {
                byte: 0,
                x: 0.0,
                line: 0,
            },
            Stop {
                byte: 1,
                x: 10.0,
                line: 0,
            },
            Stop {
                byte: 4,
                x: 20.0,
                line: 0,
            },
            Stop {
                byte: 5,
                x: 30.0,
                line: 0,
            },
        ],
        lines: 1,
    });

    f.press(Key::Home);
    f.press(Key::Right);
    f.press(Key::Right);
    assert_eq!(f.editor.caret(), 4);
    f.press(Key::Left);
    assert_eq!(f.editor.caret(), 1);

    f.editor.press(3, false, 1);
    assert_eq!(f.editor.caret(), 1);

    f.press(Key::End);
    f.press(Key::Backspace);
    assert_eq!(f.text(), "ae\u{301}");

    // Editing makes the geometry plain until the text is shaped again.
    f.editor.set_geometry(Geometry {
        stops: vec![
            Stop {
                byte: 0,
                x: 0.0,
                line: 0,
            },
            Stop {
                byte: 1,
                x: 10.0,
                line: 0,
            },
            Stop {
                byte: 4,
                x: 20.0,
                line: 0,
            },
        ],
        lines: 1,
    });
    f.press(Key::Left);
    f.press(Key::Delete);
    assert_eq!(f.text(), "a");
}

#[test]
fn the_pieces_a_secure_field_made_for_a_moment_are_overwritten() {
    // What is in memory cannot be looked at, so what is checked is that the text of a secure field is
    // made again at the size it needs when it grows, and is the text it should be.
    let mut f = Fixture::new();

    f.editor.set_secure(true);

    for _ in 0..100 {
        f.type_("0123456789");
    }

    assert_eq!(f.text().len(), 1000);
    assert_eq!(f.editor.text.capacity(), 1000);

    f.primary('A');
    f.press(Key::Backspace);
    assert_eq!(f.text(), "");
}

#[test]
fn a_caret_that_is_not_at_a_stop_goes_to_the_nearest_one_when_the_stops_are_told() {
    let mut f = Fixture::new();

    f.type_("see <@7> now");
    f.editor.press(6, false, 1);

    // The four bytes of "<@7>" are one unit now: stops before it and after it only.
    let stop = |byte: usize, x: f32| Stop { byte, x, line: 0 };
    let mut stops: Vec<Stop> = (0..=4).map(|byte| stop(byte, byte as f32)).collect();

    stops.extend((8..=12).map(|byte| stop(byte, (byte - 3) as f32)));
    f.editor.set_geometry(Geometry { stops, lines: 1 });

    // Nearest the end of it, which is the nearer of the two: 6 is 2 from each, and the later wins.
    assert_eq!(f.editor.caret(), 8);
    assert_eq!(f.editor.selection(), (8, 8));

    f.editor.press(5, false, 1);

    let stops = f.editor.geometry().stops.clone();

    f.editor.set_geometry(Geometry { stops, lines: 1 });

    assert_eq!(f.editor.caret(), 4);
}

#[test]
fn nothing_is_snapped_where_the_stops_are_not_known() {
    let mut f = Fixture::new();

    f.type_("abc");
    f.editor.press(2, false, 1);
    f.editor.set_geometry(Geometry {
        stops: Vec::new(),
        lines: 1,
    });

    assert_eq!(f.editor.caret(), 2);
}

#[test]
fn read_only_allows_navigation_selection_and_copy_but_blocks_all_mutations() {
    let mut f = Fixture::of(Editor::new(true));

    f.type_("hello");
    f.press(Key::Enter);
    f.type_("world");
    assert_eq!(f.text(), "hello\nworld");

    // Start an active IME composition and verify becoming read-only clears it.
    f.editor.text_input(&TextInputEvent::Composition {
        text: "pre".to_owned(),
        cursor: 3,
    });
    assert!(f.editor.composing());

    f.editor.set_read_only(true);
    assert!(!f.editor.composing());
    f.editor.take_dirty();

    // Navigation, selection, Select All, and Copy still work.
    f.press(Key::Home);
    assert_eq!(f.editor.caret(), 6);
    f.press_with(Key::End, shift());
    assert_eq!(f.editor.selection(), (6, 11));
    f.primary('C');
    assert_eq!(f.pad.written.borrow().as_slice(), ["world"]);

    // Typing, IME composition/commit, Backspace, Delete, Enter, Cut, Paste, Undo, Redo, replace_all are blocked.
    assert!(!f.editor.text_input(&TextInputEvent::Commit("!".to_owned())));
    assert!(!f.editor.text_input(&TextInputEvent::Composition {
        text: "ime".to_owned(),
        cursor: 1,
    }));
    assert!(!f.editor.composing());
    f.press(Key::Backspace);
    f.press(Key::Delete);
    f.press(Key::Enter);
    f.primary('X');
    *f.pad.content.borrow_mut() = Some("pasted".to_owned());
    f.primary('V');
    f.primary('Z');
    f.primary('Y');
    f.press_with(Key::Letter('Z'), with_shift(primary_modifier()));
    assert!(!f.editor.replace_all("replaced"));

    assert_eq!(f.text(), "hello\nworld");
    assert!(!f.editor.take_dirty());
    assert_eq!(f.pad.written.borrow().as_slice(), ["world"]);

    // External set_text still updates the buffer when read-only.
    assert!(f.editor.set_text("updated"));
    assert_eq!(f.text(), "updated");

    // Leaving read-only restores editing and undo.
    f.editor.set_read_only(false);
    f.type_("!");
    assert_eq!(f.text(), "updated!");
    f.primary('Z');
    assert_eq!(f.text(), "updated");
}

#[test]
fn selection_clamps_snaps_utf8_boundaries_and_converts_char_offsets() {
    let mut f = Fixture::new();

    f.type_("hé😀z");
    assert_eq!(f.text().len(), 8);

    // Mid-UTF-8 byte offsets snap back to valid boundaries.
    assert!(f.editor.set_selection(2, 5));
    assert_eq!(f.editor.text_selection(), TextSelection::range(1, 3));
    assert_eq!(f.editor.text_selection().slice(f.text()), "é");

    // Character offsets round-trip cleanly.
    let by_chars = TextSelection::from_char_offsets(f.text(), 3, 1);
    assert_eq!(by_chars, TextSelection::range(7, 1));
    assert_eq!(by_chars.char_offsets(f.text()), (3, 1));
    assert_eq!(by_chars.slice(f.text()), "é😀");

    // Backward selection is preserved.
    assert!(f.editor.set_selection(by_chars.anchor, by_chars.caret));
    assert_eq!(f.editor.text_selection(), TextSelection::range(7, 1));

    // TextSelection::ALL clamps to text.len() and clears active composition.
    f.editor.text_input(&TextInputEvent::Composition {
        text: "x".to_owned(),
        cursor: 1,
    });
    assert!(f.editor.composing());
    assert!(
        f.editor
            .set_selection(TextSelection::ALL.anchor, TextSelection::ALL.caret)
    );
    assert!(!f.editor.composing());
    assert_eq!(
        f.editor.text_selection(),
        TextSelection::range(0, f.text().len())
    );
}

#[test]
fn max_length_and_input_filter_constrain_typing_paste_ime_and_undo() {
    let mut f = Fixture::new();

    // Digits-only transforming filter + max_length 4 (counts Unicode chars).
    f.editor.set_max_length(Some(4));
    f.editor.set_input_filter(Some(wrap_input_filter(|edit| {
        let digits: String = edit
            .replacement
            .chars()
            .filter(char::is_ascii_digit)
            .collect();

        (!digits.is_empty() || edit.replacement.is_empty()).then_some(digits)
    })));

    // Typing letters is rejected without mutating or pushing undo.
    f.type_("abc");
    assert_eq!(f.text(), "");
    assert!(!f.editor.take_dirty());

    // Pasting mixed text filters first ("12345"), then truncates to max_length 4 ("1234").
    *f.pad.content.borrow_mut() = Some("a1b2c3d4e5".to_owned());
    f.primary('V');
    assert_eq!(f.text(), "1234");
    assert!(f.editor.take_dirty());

    // Typing while already full does nothing and does not pollute undo history.
    f.type_("9");
    assert_eq!(f.text(), "1234");
    assert!(!f.editor.take_dirty());

    // Replacing a selection succeeds when room opens up.
    f.editor.set_selection(1, 3);
    // Rejected input over a selection leaves the selection intact.
    f.type_("xyz");
    assert_eq!(f.text(), "1234");
    assert_eq!(f.editor.selection(), (1, 3));

    // IME composition preedit is allowed while composing; filter + max_length run on commit.
    f.editor.set_selection(2, 4);
    f.editor.text_input(&TextInputEvent::Composition {
        text: "raw".to_owned(),
        cursor: 3,
    });
    assert!(f.editor.composing());
    f.editor
        .text_input(&TextInputEvent::Commit("x8y9z0".to_owned()));
    assert!(!f.editor.composing());
    assert_eq!(f.text(), "1289");

    // Undo restores cleanly across filtered edits.
    f.primary('Z');
    assert_eq!(f.text(), "12");
    f.primary('Z');
    assert_eq!(f.text(), "1234");

    // Unicode character count for max_length (not bytes).
    let mut unicode = Fixture::new();
    unicode.editor.set_max_length(Some(3));
    unicode.type_("hé😀!");
    assert_eq!(unicode.text(), "hé😀");
    assert!(unicode.editor.replace_all("日本語テスト"));
    assert_eq!(unicode.text(), "日本語");

    // A panicking filter is caught at the app-error boundary and rejects without mutating.
    let mut safe = Fixture::new();
    safe.type_("ok");
    safe.editor.set_input_filter(Some(wrap_input_filter(|_| {
        panic!("boom");
    })));
    elg_core::begin_app_errors();
    safe.type_("x");
    let mut caught = 0;
    elg_core::handle_app_errors(&mut |_, _| {
        caught += 1;
        elg_core::ErrorAction::Resume
    });
    elg_core::end_app_errors();
    assert_eq!(caught, 1);
    assert_eq!(safe.text(), "ok");
}
