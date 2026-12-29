//! What a system gives for databases.

use super::{DatabaseError, Record};
use crate::storage::{AppId, Reply};
use std::sync::Arc;

type Result<T> = std::result::Result<T, DatabaseError>;

/// An open database as a backend gives it. Any thread can use it, but in a browser, where it belongs to the page.
#[cfg(not(target_arch = "wasm32"))]
pub type OpenDatabase = Box<dyn DatabaseConnection + Send + Sync>;
#[cfg(target_arch = "wasm32")]
pub type OpenDatabase = Box<dyn DatabaseConnection>;

/// The databases of apps, those of each app apart from the others'. It is asked on any thread, and returns at once.
pub trait DatabaseBackend: Send + Sync {
    /// Opens the database `name`, which has only lower case letters, digits and `_`, and makes it where it is not there.
    /// It is brought to the last version of `upgrade` first, by the versions that it has not had, all of them or none.
    ///
    /// `opened` is answered once it is open, and the connection is asked nothing before. The answer is
    /// [`DatabaseError::Outdated`] where it has a version that `upgrade` has not, and [`DatabaseError::Blocked`] where
    /// another holds it for seconds: nobody waits for ever.
    fn open(
        &self,
        app: &AppId,
        name: &str,
        upgrade: Upgrade,
        opened: Reply<Result<()>>,
    ) -> Result<OpenDatabase>;
}

/// An open database, which is closed when this is dropped. The calls are carried out in their order.
///
/// Every call is [`DatabaseError::Outdated`] once another has brought the database to a later version.
pub trait DatabaseConnection {
    /// The records of `scan`.
    fn read(&self, scan: Scan, reply: Reply<Result<Vec<Record>>>);

    /// How many records are in the range of `scan`, whatever its limit.
    fn count(&self, scan: Scan, reply: Reply<Result<u64>>);

    /// Does `writes` one after the other, all of them or none. It is answered when they are saved.
    fn write(&self, writes: Vec<Write>, reply: Reply<Result<()>>);

    /// Says whether the database can still be used, for a call that has nothing to ask of it.
    fn check(&self, reply: Reply<Result<()>>);
}

/// Records between two keys, in the order of the keys. Of those that an index has the same bytes for, it is that of
/// the keys of the table.
#[derive(Debug, Clone, PartialEq)]
pub struct Scan {
    pub table: String,
    /// The index whose keys are meant. None is the key of the table.
    pub index: Option<String>,
    /// The first key, or all from the start.
    pub from: Option<Vec<u8>>,
    /// The key that all are before, or all to the end. It is after `from`.
    pub to: Option<Vec<u8>>,
    /// Whether the last is first.
    pub descending: bool,
    /// The most records to give, which is at least one.
    pub limit: Option<u32>,
}

/// A record as a table keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub key: Vec<u8>,
    /// What [`Record::to_bytes`] gives.
    pub record: Vec<u8>,
    /// The key that each index of the table has for it, none where the record is not in the index.
    pub indexes: Vec<(String, Option<Vec<u8>>)>,
}

/// A change of a table.
pub enum Write {
    /// Keeps a row, in place of the one with its key.
    Put { table: String, row: Row },
    /// Removes the row of a key. One that is not there is no error.
    Delete { table: String, key: Vec<u8> },
    /// Gives the record of a key to `change` and keeps the row that it returns, or removes the one that is there where
    /// it returns none. An error of `change` ends the transaction.
    Update {
        table: String,
        key: Vec<u8>,
        change: Change,
    },
}

/// Makes a row of what a table has under its key, which stays the same.
pub type Change = Box<dyn FnOnce(Option<Record>) -> Result<Option<Row>> + Send>;

/// Makes the row of a record that an upgrade has changed. The key stays the same.
pub type Rewrite = Arc<dyn Fn(Record) -> Result<Row> + Send + Sync>;

/// How a database gets to its last version.
#[derive(Clone, Default)]
pub struct Upgrade {
    /// What each version changes in the one before it. The first makes version 1 of a database that is not there.
    pub versions: Vec<Vec<Alteration>>,
}

impl Upgrade {
    /// The version that the database has afterwards.
    pub fn version(&self) -> u32 {
        self.versions.len() as u32
    }

    /// What is left to do for a database of version `from`, which is 0 for one that is not there.
    pub fn after(&self, from: u32) -> impl Iterator<Item = &Alteration> {
        self.versions.iter().skip(from as usize).flatten()
    }
}

/// One change of the shape of a database. The names of tables and indexes have only letters, digits and `_`, and no two
/// of a kind differ in upper and lower case alone.
#[derive(Clone)]
pub enum Alteration {
    AddTable(String),
    RemoveTable(String),
    /// The rows that are there have nothing in it until a [`Rewrite`] that comes later gives it to them.
    AddIndex {
        table: String,
        index: String,
    },
    RemoveIndex {
        table: String,
        index: String,
    },
    /// Puts what `rewrite` makes of it in the place of every row.
    Rewrite {
        table: String,
        rewrite: Rewrite,
    },
}
