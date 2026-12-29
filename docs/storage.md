# Storage

`eleganceui::storage` keeps what an app saves, with the same code on every platform.

| | For | Lasts |
| --- | --- | --- |
| `storage::kv()` | settings and other small values | until the app or the person removes it |
| `storage::session()` | values of the running app, such as a draft | until the app quits; in a browser, as long as the tab, and it survives a reload |
| `storage::secure()` | tokens, passwords and keys | until the app or the person removes it; in a browser, see [below](#secrets-in-a-browser) |

`storage::database` has records in tables, with indexes and transactions, for an app that has many: see [Databases](#databases).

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

## On another thread, and without a window

The functions above save for the app of the UI thread. Any other thread uses a `Storage`, and so does a program that runs no app, such as a service or a command line tool:

```rust
use eleganceui::prelude::*;
use eleganceui::storage::Storage;

fn remember_the_sync() -> Result<(), Error> {
    let storage = Storage::new("com.example.notes")?;
    let other = storage.clone();

    std::thread::spawn(move || other.kv().set("last_sync", 42));

    Ok(())
}
```

It has `kv()`, `session()`, `secure()` and `database(name, schema)`, which are the same as the functions. Two with the same id are the same storage, so the app finds what `Storage::new` with its id saved, and the other way round. An id that is not a valid one is a `Usage` error.

What answers later is a future, which any executor runs: `tokio` in a service, or `pollster::block_on` on a plain thread. Do not wait for it on the UI thread, which would stand still meanwhile.

A browser has one thread for the page. There a `Storage` works as well, and a database stays on that thread.

## In a folder of your own

`folder` puts the saved values and the databases of an app into a folder that you name, apart from its usual ones. That is for a second copy of an app, or for a test that leaves no trace:

```rust
let storage = Storage::new("com.example.notes")?.folder("/tmp/try-out");

storage.kv().set("theme", "dark")?;

// From here on the functions save there too.
app.storage(storage);
```

`App::storage` gives the app the id of the storage as well, so it takes the place of `App::id`.

In the folder each app has one with its id: `/tmp/try-out/com.example.notes/values` for the values, on macOS too, and `database-<name>.sqlite` beside it. The values of the session are those of this `Storage` and its clones.

Secrets stay in the keychain of the system, under the id of the app, since a file would be a less safe place. For secrets apart from the usual ones, use another id.

A browser has no folders. There the saved values and the databases of such a storage answer with an error, and everything else works. An empty path is an `ErrorKind::Usage` error, for the session too.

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

The calls are synchronous. `storage::kv()` is for the UI thread, before `App::run` too; another thread uses a [`Storage`](#on-another-thread-and-without-a-window). What was saved is there when `set` returns. That takes a file or a call to another program, so save a value when it is settled, such as at the end of a drag, and not at each step of it.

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

Nothing here is encrypted: passwords and tokens go to [`storage::secure()`](#secrets).

### What a browser does with it

- It allows about 5 MiB of `localStorage` for each origin, shared by all the pages of it. Bytes take a third more than their size.
- A person can clear it, and can block it: then every call is an error.
- Safari [deletes it](https://webkit.org/blog/10218/full-third-party-cookie-blocking-and-more/) after seven days in which the person used Safari and not the site.

## Secrets

`storage::secure()` keeps tokens, passwords and keys in what each system has for them.

| Platform | Kept in |
| --- | --- |
| macOS | the Keychain, as a password with the id of the app as its service |
| Windows | the Credential Manager, as `<id>/<key>`, on this machine alone |
| Linux | the Secret Service: GNOME Keyring, KWallet, KeePassXC |
| Web | a cookie, which is weaker |

Every call answers later, because a keychain can ask the person for a password or for permission first. The app goes on meanwhile:

```rust
use eleganceui::storage::{self, SecretError};

async fn token() -> Result<Option<String>, SecretError> {
    let token = storage::secure().get("token").await?;

    Ok(token.map(|token| token.expose().to_owned()))
}
```

In a view, await it in `TaskContext::spawn_future`:

```rust
Text("{status}").task(move |task| {
    task.spawn_future(async move {
        status.set(match storage::secure().get("token").await {
            Ok(Some(_)) => "Signed in".to_owned(),
            Ok(None) => "Signed out".to_owned(),
            Err(error) => error.to_string(),
        });
    });
})
```

`set` and `remove` are used the same way. A call begins at once, before it is awaited, and the calls are carried out in their order.

A secret is text of at most 2560 bytes, on every platform, under a key of at most 128 bytes. Its type is `Secret`, whose `Debug` output does not show the text; `expose()` gives it. No error has a part of one.

Each reason for a failure is an error of its own:

| `SecretError` | When |
| --- | --- |
| `Unavailable` | there is no keychain, such as on a Linux system without a Secret Service, or the browser takes no cookie |
| `Locked` | the keychain is locked, and the person could not be asked |
| `Refused` | the person was asked, and said no |
| `TooLarge` | the secret has more than 2560 bytes |
| `Failed` | anything else, such as an app without an id |

A secret is never saved in a less safe place instead: what to do without a keychain is for the app to say. An app can ask the person to sign in each time, for example.

On macOS the program that saved a secret can read it, and the person is asked before another one may. macOS knows a program by its signature, so an app that is not signed is another program after each build, and the person is asked again.

### Secrets in a browser

A browser has no keychain for a page. A secret is a cookie with `Secure`, `SameSite=Strict` and the prefix `__Host-`, and that is weaker:

- Any script that runs in the page can read it. Only a server can set a cookie with [`HttpOnly`](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Set-Cookie), which none can.
- The browser sends it to the server of the site with every request. Servers take a limited length of all cookies together, often 8 KB, so keep a few short ones.
- It ends: after 400 days in Chrome, and after seven in Safari. An app has to expect that a secret is gone, and ask the person to sign in again.
- The page has to come over HTTPS. Current versions of Chrome take these cookies from `http://localhost` as well.

An app with a server of its own is better off with a session in an `HttpOnly` cookie that the server sets.

## Databases

A database has tables of records, for an app that has many of them or looks for them by more than a key. It is SQLite on a desktop and IndexedDB in a browser, behind one API without SQL. The same code finds the same records in the same order on both.

It is a Cargo feature of `eleganceui`, `database`, which is off by default. SQLite is compiled into the program, so a desktop build with the feature needs a C compiler.

Cargo allows one version alone of a library like SQLite in a build. If another crate of yours brings it too, such as `rusqlite` or `sqlx`, Elegance takes any `rusqlite` from 0.39 to 0.44, so that they can agree on one: `cargo update -p rusqlite --precise 0.39.0` picks an older one where Cargo does not find it by itself.

```rust
use eleganceui::storage::database::{DatabaseError, Query, Record, Schema, database};

fn schema() -> Schema {
    Schema::new(|first| {
        first.add_table("notes", "id");
        first.add_index("notes", "by_folder", ["folder", "date"]);
    })
}

async fn latest() -> Result<Vec<Record>, DatabaseError> {
    let notes = database("notes", schema()).await?;
    let note = Record::new()
        .with("id", 7)
        .with("folder", "inbox")
        .with("date", 1_798_416_000)
        .with("title", "Milk");

    notes.put("notes", note).await?;
    notes
        .query("notes", Query::by("by_folder").at("inbox").descending().limit(20))
        .await
}
```

Every call answers later. On a desktop the database has a thread of its own, and a browser reads a large answer in parts, so the app goes on drawing meanwhile. A call begins at once, before it is awaited, and the calls are carried out in their order. Keep the `Database` that `database()` gives, in a `State` for example: a clone is the same one, on another thread too, and it is closed when the last is dropped.

### Records and keys

A `Record` has a value for each of its fields, of the types that `kv()` takes. Records of a table need not have the same fields. `get` reads one, `require` reads one that every record has, and both are an error where the value is of another type. A record has at most 64 MiB. For a type of your own, write `From<Note> for Record`, which `put` takes, and `TryFrom<Record> for Note`.

`add_table` names the field that is the key: `put` replaces the record with the same one. An index has one field or more, and a record that lacks one of them is not in it.

| `Query` | Gives |
| --- | --- |
| `Query::all()` | all records, by the key of the table |
| `Query::by("by_folder")` | all that the index has, by it |
| `.at("inbox")`, `.at(("inbox", 42))` | those with this key, or with these first fields of it |
| `.range(10..20)`, `.range(("inbox", 10)..=("inbox", 20))` | those between two keys |
| `.descending()`, `.limit(20)` | the last first, and at most so many |

Keys are in this order: `false`, `true`, numbers, text, bytes. Text is in the order of its code points, as `str` is in Rust, and not in that of a language.

### Transactions

The changes of a `Transaction` happen together or not at all:

```rust
use eleganceui::storage::database::Transaction;

let moved = Transaction::new()
    .delete("drafts", 7)
    .put("notes", note)
    .update("folders", "inbox", |folder| {
        let folder = folder.unwrap_or_else(|| Record::new().with("name", "inbox"));
        let count: i64 = folder.get("count")?.unwrap_or(0);

        Ok(Some(folder.with("count", count + 1)))
    });

notes.commit(moved).await?;
```

`update` gets the record that is there and gives the one to keep, or `None` to remove it. An error of it ends the transaction, and `commit` answers with that error. A transaction is made in full before it begins, so it cannot wait for anything else, such as a request to a server: fetch first, then commit.

The prelude has another type of this name, so import this one by name, as above, and not with `database::*`.

### A new version of the schema

`then` adds a version to a schema. A database that an earlier version of the app left is brought to the last one as it is opened, step by step:

```rust
Schema::new(|first| {
    first.add_table("notes", "id");
    first.add_index("notes", "by_folder", ["folder", "date"]);
})
.then(|second| {
    second.change("notes", |note| Ok(note.with("pinned", false)));
    second.add_index("notes", "by_date", ["date"]);
})
```

Leave a version as it is once people have it, and add another. The steps are `add_table`, `remove_table`, `add_index`, `remove_index`, and `change`, which gives every record of a table anew. An upgrade is all or nothing: after an error the database is as it was before.

### Errors of a database

| `DatabaseError` | When |
| --- | --- |
| `Blocked` | another tab or another copy of the app holds the database, and did not let go within five seconds. Try again, or ask the person to close it |
| `Outdated` | a later version of the app has upgraded the database. Ask the person to load the page or start the app again |
| `Full` | the disk is full, or what the browser gives the site is |
| `Damaged` | the database cannot be read |
| `Failed` | anything else: a table that is not in the schema, an app without an id, an error from your own `update` or `change` |

When a later version of the app upgrades the database in another tab, the earlier one lets go by itself, and its next call is `Outdated`.

### Where the databases are

On a desktop each is a file, `database-<name>.sqlite`, with two more beside it while it is open. They are in the folder of the app:

| Platform | Folder |
| --- | --- |
| macOS | `~/Library/Application Support/<id>` |
| Windows | `%APPDATA%\<id>` |
| Linux | `$XDG_DATA_HOME/<id>`, or `~/.local/share/<id>` |

The records in it are in a form of Elegance's own, so SQL finds no fields in them. A power failure can lose the last transactions, and never a part of one. The file is not encrypted.

In a browser it is IndexedDB, as `<id>/<name>`. It holds far more than `localStorage`, how much depends on the browser and the free space of the disk. The browser can remove it: a person clears the data of the site, the disk runs low, or, in Safari, the person did not visit the site for [seven days of use](https://webkit.org/blog/10218/full-third-party-cookie-blocking-and-more/). Keep what must not be lost on a server too.

## Cookies

What one platform alone has is in a module of its own, which is in every build. `storage::web::cookies()` has the cookies of the page, and answers with an `ErrorKind::Platform` error where there is no browser, so that shared code needs no `cfg`.

Cookies are the one storage of a browser that a server sees too. Use them for what is shared with it, such as a language or a theme, and `storage::kv()` for all else.

```rust
use eleganceui::storage::web::{Cookie, SameSite, cookies};
use std::time::Duration;

let month = Duration::from_secs(30 * 24 * 60 * 60);

cookies().set(Cookie::new("theme", "dark").max_age(month))?;
cookies().set(
    Cookie::new("__Host-id", id)
        .same_site(SameSite::Strict)
        .secure(true),
)?;

let theme: Option<String> = cookies().get("theme")?;

cookies().remove("theme")?;
```

A name is used as it is, without the id of the app, so that a server finds it. A cookie is for the whole site (`Path=/`), has `SameSite=Lax`, and ends with the session of the browser, unless `path`, `domain`, `same_site`, `max_age` or `expires` say otherwise. Use `max_age` for a time from now: `SystemTime::now()` panics in a browser, so `expires` is for a date that you have, as `UNIX_EPOCH + Duration::from_secs(..)`. What a value cannot hold is percent-encoded, and decoded as it is read.

A browser drops a cookie that it does not take without a word, so `set` reports it: a combination that browsers refuse, such as `SameSite::None` without `secure`, is a `Usage` error before anything is set, and a cookie that is not there after it was set is a `Platform` error. That cannot be told of a cookie whose path the page is not under.

What a page cannot do:

- Set or read a cookie with [`HttpOnly`](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Set-Cookie). Only a server can set one, so there is no option for it.
- See more than the name and the value of a cookie.
- Remove a cookie without the path and the domain that it was set with: `cookies().remove(Cookie::new("theme", "").path("/app"))`.
- Keep a cookie for as long as it likes. Safari keeps those that a page set for seven days at most, and Chrome keeps none for more than 400 days.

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

A `Storage` that is made on the thread of a test is its `FakeStorage` too. Make it there and hand it to the threads that the test starts: one that is made on such a thread is that of the person.

`FakeStorage::set_error` makes every call fail, as storage that is full does, and `restart` ends the session. `FakeStorage::set_secret_error` makes the secure storage alone fail, as `SecretError::Locked` for example, and `set_database_error` the databases, those that are open included. `FakeStorage::cookies` gives the cookies with all that they were set with; they are over by the time of the `TestClock`.
