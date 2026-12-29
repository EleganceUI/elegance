//! Records in tables, with indexes and transactions: SQLite on a desktop, and IndexedDB in a browser.
//!
//! The two sort and compare text, numbers and bytes by rules of their own. So that an app finds the same records in the
//! same order everywhere, neither sees a value: a key is made into bytes here whose order is that of the values
//! ([`Key`]), and so is what an index has of a record. A backend keeps rows of bytes and gives those between two keys
//! ([`Scan`]). What a schema means, what an upgrade does to a record and which records an index has is all here.

mod backend;
#[cfg(any(test, feature = "database-checks"))]
pub mod checks;
mod error;
mod handle;
mod key;
mod memory;
mod query;
mod record;
mod schema;
mod transaction;

pub use backend::{
    Alteration, Change, DatabaseBackend, DatabaseConnection, OpenDatabase, Rewrite, Row, Scan,
    Upgrade, Write,
};
pub use error::DatabaseError;
pub(super) use handle::open_database;
pub use handle::{Database, DatabaseAnswer, database};
pub use key::Key;
pub use memory::MemoryDatabases;
pub use query::Query;
pub use record::{MAX_RECORD_BYTES, Record};
pub use schema::{Schema, Version};
pub use transaction::Transaction;
