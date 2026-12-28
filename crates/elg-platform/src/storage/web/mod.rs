//! What only a browser has for storage: its cookies.
//!
//! It is in every build, so that code that is shared by all platforms compiles without `cfg`. Elsewhere it answers with
//! an error that says that it is not supported.

mod cookie;
mod header;
mod jar;
mod secret;

pub use cookie::{Cookie, Expiry, SameSite};
pub use header::{cookie_to_header, cookies_from_header, is_sent_to};
pub use jar::{CookieJar, Cookies, cookies};
pub use secret::{cookie_of_secret, secret_of_cookies};
