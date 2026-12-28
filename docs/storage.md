# Storage

`eleganceui::storage` keeps what an app saves, with the same code on every platform.

| | For | Lasts |
| --- | --- | --- |
| `storage::kv()` | settings and other small values | until the app or the person removes it |
| `storage::session()` | values of the running app, such as a draft | until the app quits; in a browser, as long as the tab, and it survives a reload |
| `storage::secure()` | tokens, passwords and keys | until the app or the person removes it; in a browser, see [below](#secrets-in-a-browser) |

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

`FakeStorage::set_error` makes every call fail, as storage that is full does, and `restart` ends the session. `FakeStorage::set_secret_error` makes the secure storage alone fail, as `SecretError::Locked` for example. `FakeStorage::cookies` gives the cookies with all that they were set with; they are over by the time of the `TestClock`.
