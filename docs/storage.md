# Storage

`eleganceui::storage` keeps what an app saves, with the same code on every platform.

| | For | Lasts |
| --- | --- | --- |
| `storage::kv()` | settings and other small values | until the app or the person removes it |
| `storage::session()` | values of the running app, such as a draft | until the app quits; in a browser, as long as the tab, and it survives a reload |

## The id of the app

An app saves under its id, which it gives before anything else:

```rust
use eleganceui::prelude::*;
use eleganceui::storage;

fn main() -> Result<std::process::ExitCode, Error> {
    let app = App::new();

    app.id("com.example.notes");

    let width = storage::kv().get("window.width")?.unwrap_or(800);

    app.window(WindowDesc::new("Notes").size(width, 600), Notes);
    app.run()
}
```

The id is in reverse-DNS form: two parts or more with dots between them, of ASCII letters, digits, `-` and `_`. Keep it for good. Under another id the app does not find what it saved. The name of the executable does not matter, and two apps with different ids never see each other's values, also where one site serves both. Upper and lower case make no other id, but write it the same way in every version: on a Mac whose disk tells them apart, the preferences may not be found under another spelling. For an app in a bundle on macOS, use the identifier of the bundle.

Using the storage without an id is an `ErrorKind::Usage` error.

## Saving and reading

```rust
let kv = storage::kv();

kv.set("sidebar.width", 240.0)?;
kv.set("theme", "dark")?;

let width: Option<f64> = kv.get("sidebar.width")?;
let theme = kv.get::<String>("theme")?;

kv.remove("theme")?;

for key in kv.keys()? {
    println!("{key}");
}

kv.clear()?;
```

A value is text, a number (`f32`, `f64`, and integers up to `i64`), a `bool`, or bytes. For a type of your own, write `From<Theme> for storage::Value` and `storage::FromValue for Theme`. A value that is there and is not of the type you ask for is an error.

The calls are synchronous and are made on the UI thread, before `App::run` too. What was saved is there when `set` returns. That takes a file or a call to another program, so save a value when it is settled, such as at the end of a drag, and not at each step of it.

## Errors

Every call returns a `Result`, and none panics:

| `ErrorKind` | When |
| --- | --- |
| `Usage` | no id, a key that is empty, longer than 1024 bytes or has control characters, or a value of another type |
| `Platform` | the storage is full, blocked, or not supported |
| `Resource` | what is saved cannot be read. It is left as it is; `clear()` removes it |

## Where the values are

| Platform | `kv()` | `session()` |
| --- | --- | --- |
| macOS | the preferences of the app (`UserDefaults`), with `storage.` before each key: `defaults read com.example.notes` shows them | memory |
| Windows | `%APPDATA%\<id>\values` | memory |
| Linux | `$XDG_DATA_HOME/<id>/values`, or `~/.local/share/<id>/values` | memory |
| Web | `localStorage`, with the id before each key | `sessionStorage` |

The file on Windows and Linux is replaced as a whole, so a crash leaves the values from before or those from after. It holds 16 MiB. Two running copies of an app can save at the same time.

Nothing here is encrypted: do not save passwords or tokens in it.

### What a browser does with it

- It allows about 5 MiB of `localStorage` for each origin, shared by all the pages of it. Bytes take a third more than their size.
- A person can clear it, and can block it: then every call is an error.
- Safari [deletes it](https://webkit.org/blog/10218/full-third-party-cookie-blocking-and-more/) after seven days in which the person used Safari and not the site.

## Tests

A `TestWindow` and an `AppHarness` save to a `FakeStorage`, in memory, and never to a person's data. Give the same one to two windows to see that the second finds what the first saved:

```rust
let storage = FakeStorage::new();
let options = || TestWindowOptions::new().storage(storage.clone());

let mut window = TestWindow::with_options(elg! { Counter() }, options());
window.press_by_label("+");
drop(window);

let window = TestWindow::with_options(elg! { Counter() }, options());
assert_eq!(window.text_labels(), ["Count: 1"]);
```

`FakeStorage::set_error` makes every call fail, as storage that is full does, and `restart` ends the session.
