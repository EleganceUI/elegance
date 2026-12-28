//! Databases in memory, for tests.

use super::{
    Alteration, DatabaseBackend, DatabaseConnection, DatabaseError, Record, Row, Scan, Upgrade,
    Write,
};
use crate::storage::{AppId, Reply};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};

type Result<T> = std::result::Result<T, DatabaseError>;

/// A [`DatabaseBackend`] that keeps the databases for as long as it is there, and answers at once.
#[derive(Default)]
pub struct MemoryDatabases {
    /// By the id of the app and the name.
    databases: Mutex<HashMap<(String, String), Shared>>,
}

type Shared = Arc<Mutex<Stored>>;

#[derive(Default, Clone)]
struct Stored {
    version: u32,
    /// How often it was changed.
    changes: u64,
    tables: HashMap<String, Rows>,
}

/// The rows of a table by their keys.
type Rows = BTreeMap<Vec<u8>, Row>;

struct MemoryConnection {
    stored: Shared,
    /// The version that this was opened with.
    version: u32,
}

impl DatabaseBackend for MemoryDatabases {
    fn open(
        &self,
        app: &AppId,
        name: &str,
        upgrade: Upgrade,
        opened: Reply<Result<()>>,
    ) -> Result<Rc<dyn DatabaseConnection>> {
        let stored = self
            .databases
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry((app.folded().to_owned(), name.to_owned()))
            .or_default()
            .clone();

        let is_there = lock(&stored).version == upgrade.version();

        opened.send(if is_there {
            Ok(())
        } else {
            all_or_nothing(&stored, |stored| stored.upgrade(&upgrade))
        });

        Ok(Rc::new(MemoryConnection {
            stored,
            version: upgrade.version(),
        }))
    }
}

impl DatabaseConnection for MemoryConnection {
    fn read(&self, scan: Scan, reply: Reply<Result<Vec<Record>>>) {
        let records = self.stored().and_then(|stored| {
            let most = scan.limit.map_or(usize::MAX, |limit| limit as usize);

            stored
                .rows_of(&scan)?
                .into_iter()
                .take(most)
                .map(|row| Record::from_bytes(&row.record))
                .collect()
        });

        reply.send(records);
    }

    fn count(&self, scan: Scan, reply: Reply<Result<u64>>) {
        let count = self
            .stored()
            .and_then(|stored| Ok(stored.rows_of(&scan)?.len() as u64));

        reply.send(count);
    }

    fn write(&self, writes: Vec<Write>, reply: Reply<Result<()>>) {
        let written = self.stored().map(drop).and_then(|()| {
            all_or_nothing(&self.stored, |stored| {
                writes.into_iter().try_for_each(|write| stored.write(write))
            })
        });

        reply.send(written);
    }

    fn check(&self, reply: Reply<Result<()>>) {
        reply.send(self.stored().map(drop));
    }
}

impl MemoryConnection {
    /// What is stored, where it still has the version of this connection.
    fn stored(&self) -> Result<MutexGuard<'_, Stored>> {
        let stored = lock(&self.stored);

        if stored.version == self.version {
            Ok(stored)
        } else {
            Err(DatabaseError::Outdated)
        }
    }
}

fn lock(stored: &Shared) -> MutexGuard<'_, Stored> {
    stored.lock().unwrap_or_else(|e| e.into_inner())
}

/// Changes a copy, which takes the place of what is stored where nothing failed. The app's own code runs meanwhile, so
/// nothing is locked. Where the database was changed meanwhile, as by a change that opens it itself, the copy lacks that
/// and is not taken.
fn all_or_nothing(stored: &Shared, change: impl FnOnce(&mut Stored) -> Result<()>) -> Result<()> {
    let mut changed = lock(stored).clone();
    let before = changed.changes;

    change(&mut changed)?;
    changed.changes += 1;

    let mut stored = lock(stored);

    if stored.version > changed.version {
        return Err(DatabaseError::Outdated);
    }

    if stored.changes != before {
        return Err(DatabaseError::Blocked);
    }

    *stored = changed;

    Ok(())
}

impl Stored {
    fn upgrade(&mut self, upgrade: &Upgrade) -> Result<()> {
        if self.version > upgrade.version() {
            return Err(DatabaseError::Outdated);
        }

        for alteration in upgrade.after(self.version) {
            match alteration {
                Alteration::AddTable(name) => {
                    self.tables.insert(name.clone(), Rows::new());
                }
                Alteration::RemoveTable(name) => {
                    self.tables.remove(name);
                }
                // A row has the keys of its indexes with it.
                Alteration::AddIndex { .. } | Alteration::RemoveIndex { .. } => {}
                Alteration::Rewrite { table, rewrite } => {
                    for row in self.rows(table)?.values_mut() {
                        *row = rewrite(Record::from_bytes(&row.record)?)?;
                    }
                }
            }
        }

        self.version = upgrade.version();

        Ok(())
    }

    fn write(&mut self, write: Write) -> Result<()> {
        match write {
            Write::Put { table, row } => {
                self.rows(&table)?.insert(row.key.clone(), row);
            }
            Write::Delete { table, key } => {
                self.rows(&table)?.remove(&key);
            }
            Write::Update { table, key, change } => {
                let rows = self.rows(&table)?;
                let record = rows
                    .get(&key)
                    .map(|row| Record::from_bytes(&row.record))
                    .transpose()?;

                match change(record)? {
                    Some(row) => rows.insert(key, row),
                    None => rows.remove(&key),
                };
            }
        }

        Ok(())
    }

    fn rows(&mut self, table: &str) -> Result<&mut Rows> {
        self.tables.get_mut(table).ok_or_else(|| no_table(table))
    }

    /// The rows in the range of `scan`, in its order.
    fn rows_of(&self, scan: &Scan) -> Result<Vec<&Row>> {
        let rows = self
            .tables
            .get(&scan.table)
            .ok_or_else(|| no_table(&scan.table))?;
        let mut found: Vec<(&[u8], &Row)> = rows
            .values()
            .filter_map(|row| Some((key_in(row, scan.index.as_deref())?, row)))
            .filter(|(key, _)| {
                scan.from.as_deref().is_none_or(|from| *key >= from)
                    && scan.to.as_deref().is_none_or(|to| *key < to)
            })
            .collect();

        // Those with the same key stay in the order of the table.
        found.sort_by_key(|(key, _)| *key);

        if scan.descending {
            found.reverse();
        }

        Ok(found.into_iter().map(|(_, row)| row).collect())
    }
}

/// The key that `index` has for `row`, or that of the table.
fn key_in<'a>(row: &'a Row, index: Option<&str>) -> Option<&'a [u8]> {
    let Some(index) = index else {
        return Some(&row.key);
    };

    row.indexes
        .iter()
        .find(|(name, _)| name == index)
        .and_then(|(_, key)| key.as_deref())
}

fn no_table(name: &str) -> DatabaseError {
    DatabaseError::Damaged(format!("there is no table {name:?}"))
}
