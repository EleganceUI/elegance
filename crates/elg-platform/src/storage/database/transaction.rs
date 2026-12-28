//! Changes that happen together.

use super::schema::{Tables, same_key};
use super::{DatabaseError, Key, Record, Write};
use elg_core::{Error, Result};

/// Changes of a database that happen together or not at all: [`Database::commit`](super::Database::commit) does them,
/// in their order.
///
/// ```
/// # use elg_platform::storage::database::{Record, Transaction};
/// let moved = Transaction::new()
///     .delete("drafts", 7)
///     .put("notes", Record::new().with("id", 7).with("title", "Milk"))
///     .update("folders", "inbox", |folder| {
///         let folder = folder.unwrap_or_else(|| Record::new().with("name", "inbox"));
///         let count: i64 = folder.get("count")?.unwrap_or(0);
///
///         Ok(Some(folder.with("count", count + 1)))
///     });
/// ```
///
/// It is made in full before it begins, so that a transaction never waits for anything but the database: a browser ends
/// one that does. What depends on a record that is there is done in [`update`](Self::update).
#[derive(Default)]
#[must_use = "`Database::commit` does the changes"]
pub struct Transaction {
    changes: Vec<Planned>,
}

struct Planned {
    table: String,
    what: What,
}

enum What {
    Put(Record),
    Delete(Key),
    Update(Key, Update),
}

type Update = Box<dyn FnOnce(Option<Record>) -> Result<Option<Record>> + Send>;

impl Transaction {
    /// One without changes.
    pub fn new() -> Self {
        Self::default()
    }

    /// Keeps `record` in `table`, in place of the one with its key.
    pub fn put(self, table: &str, record: impl Into<Record>) -> Self {
        self.and(table, What::Put(record.into()))
    }

    /// Removes the record of `key` from `table`. One that is not there is no error.
    pub fn delete(self, table: &str, key: impl Into<Key>) -> Self {
        self.and(table, What::Delete(key.into()))
    }

    /// Gives the record of `key` to `change`, or none where there is none, and keeps what it returns in its place. It is
    /// removed where that is none. Nobody else changes the record in between.
    ///
    /// An error ends the transaction, nothing of which is done, and `commit` answers with it.
    pub fn update(
        self,
        table: &str,
        key: impl Into<Key>,
        change: impl FnOnce(Option<Record>) -> Result<Option<Record>> + Send + 'static,
    ) -> Self {
        self.and(table, What::Update(key.into(), Box::new(change)))
    }

    fn and(mut self, table: &str, what: What) -> Self {
        self.changes.push(Planned {
            table: table.to_owned(),
            what,
        });

        self
    }

    /// What a backend is asked to do.
    pub(super) fn into_writes(
        self,
        tables: &Tables,
    ) -> std::result::Result<Vec<Write>, DatabaseError> {
        self.changes
            .into_iter()
            .map(|planned| planned.into_write(tables))
            .collect()
    }
}

impl Planned {
    fn into_write(self, tables: &Tables) -> std::result::Result<Write, DatabaseError> {
        let Self { table, what } = self;
        let shape = tables
            .get(&table)
            .ok_or_else(|| Error::usage(format!("the database has no table {table:?}")))?;

        Ok(match what {
            What::Put(record) => Write::Put {
                row: shape.row(&record)?,
                table,
            },
            What::Delete(key) => Write::Delete {
                table,
                key: key.to_bytes()?,
            },
            What::Update(key, change) => {
                let key = key.to_bytes()?;
                let (shape, same) = (shape.clone(), key.clone());

                Write::Update {
                    table,
                    key,
                    change: Box::new(move |record| {
                        let Some(record) = change(record)? else {
                            return Ok(None);
                        };
                        let row = shape.row(&record)?;

                        same_key(&same, &row)?;

                        Ok(Some(row))
                    }),
                }
            }
        })
    }
}
