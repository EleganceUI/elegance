//! The database that an app uses.

use super::schema::{Tables, is_name};
use super::{DatabaseError, Key, OpenDatabase, Query, Record, Scan, Schema, Transaction};
use crate::storage::Storage;
use crate::storage::answer::{Answer, Reply, answer, answer_by};
use crate::storage::current::with_backend;
use elg_core::Error;
use std::fmt;
// A database of a browser belongs to the page, which has one thread.
#[cfg(target_arch = "wasm32")]
use std::rc::Rc as Shared;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc as Shared;

type Result<T> = std::result::Result<T, DatabaseError>;

/// What a call of a database answers.
pub type DatabaseAnswer<T> = Answer<Result<T>>;

/// An open database, which [`database`] gives. A clone is the same one; it is closed when the last is dropped.
///
/// On a desktop its thread closes the file, a moment after that. Windows removes no file that is open, so a test that
/// removes the folder at once can fail there.
///
/// Every call answers later: on a desktop the database has a thread of its own, so that a large query holds up no
/// frame. A call begins before it is awaited, and the calls are carried out in their order. Any thread can call it but
/// in a browser, where it stays on that of the page.
#[derive(Clone)]
pub struct Database {
    open: Shared<Open>,
}

struct Open {
    name: String,
    tables: Tables,
    connection: OpenDatabase,
}

/// Opens the database `name` of the app, and makes it where it is not there. One that an earlier version of the app
/// left is brought to the last version of `schema` first, all the way or not at all.
///
/// It is an SQLite file in the folder of the app on a desktop, and in IndexedDB on the web. An app can have several.
///
/// ```no_run
/// # use elg_platform::storage::database::{DatabaseError, Query, Record, Schema, database};
/// # async fn notes() -> Result<(), DatabaseError> {
/// let schema = Schema::new(|first| {
///     first.add_table("notes", "id");
///     first.add_index("notes", "by_date", ["date"]);
/// });
/// let notes = database("notes", schema).await?;
///
/// notes.put("notes", Record::new().with("id", 1).with("date", 20_261_228)).await?;
///
/// for note in notes.query("notes", Query::by("by_date").descending().limit(20)).await? {
///     println!("{note:?}");
/// }
/// # Ok(())
/// # }
/// ```
pub fn database(name: &str, schema: Schema) -> impl Future<Output = Result<Database>> + use<> {
    open_database(None, name, schema)
}

/// Opens the database of `storage`, or of the app that this thread saves for.
pub(in crate::storage) fn open_database(
    storage: Option<&Storage>,
    name: &str,
    schema: Schema,
) -> impl Future<Output = Result<Database>> + use<> {
    let opening = open(storage, name, schema);

    async move {
        let (database, opened) = opening?;

        opened.await?;

        Ok(database)
    }
}

/// Begins to open a database, and says when it is.
fn open(
    storage: Option<&Storage>,
    name: &str,
    schema: Schema,
) -> Result<(Database, DatabaseAnswer<()>)> {
    if !is_name(name) {
        return Err(Error::usage(format!(
            "{name:?} is no name of a database: it has letters, digits and '_', and at most 64 of them"
        ))
        .into());
    }

    let (upgrade, tables) = schema.into_parts()?;
    // Some file systems do not tell names apart by upper and lower case.
    let name = name.to_ascii_lowercase();
    let (reply, opened) = answer(Err(stopped()));

    let connection = with_backend(storage, |backend, app| {
        let databases = backend
            .databases()
            .ok_or_else(|| Error::platform("databases are not supported on this platform"))?;

        Ok(databases.open(app, &name, upgrade, reply))
    })??;
    let database = Database {
        open: Shared::new(Open {
            name,
            tables,
            connection,
        }),
    };

    Ok((database, opened))
}

impl Database {
    /// The record of `table` with this key.
    pub fn get(&self, table: &str, key: impl Into<Key>) -> DatabaseAnswer<Option<Record>> {
        let (reply, answer) = answer_by(Err(stopped()), |found: Result<Vec<Record>>| {
            found.map(|records| records.into_iter().next())
        });

        self.read(table, Query::all().at(key).limit(1), reply);

        answer
    }

    /// The records of `table` that `query` means, in its order.
    pub fn query(&self, table: &str, query: Query) -> DatabaseAnswer<Vec<Record>> {
        let (reply, answer) = answer(Err(stopped()));

        self.read(table, query, reply);

        answer
    }

    /// How many records [`query`](Self::query) would give.
    pub fn count(&self, table: &str, query: Query) -> DatabaseAnswer<u64> {
        let most = query.most().map_or(u64::MAX, u64::from);
        let (reply, answer) = answer_by(Err(stopped()), move |count: Result<u64>| {
            count.map(|count| count.min(most))
        });

        match self.scan(table, query) {
            Ok(Some(scan)) => self.open.connection.count(scan, reply),
            Ok(None) => self.answer_nothing(0, reply),
            Err(error) => reply.send(Err(error)),
        }

        answer
    }

    /// Keeps `record` in `table`, in place of the one with its key.
    pub fn put(&self, table: &str, record: impl Into<Record>) -> DatabaseAnswer<()> {
        self.commit(Transaction::new().put(table, record))
    }

    /// Removes the record of `key` from `table`. One that is not there is no error.
    pub fn delete(&self, table: &str, key: impl Into<Key>) -> DatabaseAnswer<()> {
        self.commit(Transaction::new().delete(table, key))
    }

    /// Does the changes of `transaction`, all of them or none.
    pub fn commit(&self, transaction: Transaction) -> DatabaseAnswer<()> {
        let (reply, answer) = answer(Err(stopped()));

        match transaction.into_writes(&self.open.tables) {
            Ok(writes) if writes.is_empty() => self.open.connection.check(reply),
            Ok(writes) => self.open.connection.write(writes, reply),
            Err(error) => reply.send(Err(error)),
        }

        answer
    }

    fn read(&self, table: &str, query: Query, reply: Reply<Result<Vec<Record>>>) {
        match self.scan(table, query) {
            Ok(Some(scan)) => self.open.connection.read(scan, reply),
            Ok(None) => self.answer_nothing(Vec::new(), reply),
            Err(error) => reply.send(Err(error)),
        }
    }

    /// Answers a call that no record can be meant by with `nothing`, or with why the database can't be used any more, as
    /// it answers every other call.
    fn answer_nothing<T: Send + 'static>(&self, nothing: T, reply: Reply<Result<T>>) {
        let (checked, _) = answer_by(Err(stopped()), |checked: Result<()>| {
            reply.send(checked.map(|()| nothing));
        });

        self.open.connection.check(checked);
    }

    fn scan(&self, table: &str, query: Query) -> Result<Option<Scan>> {
        let shape = self
            .open
            .tables
            .get(table)
            .ok_or_else(|| Error::usage(format!("the database has no table {table:?}")))?;

        query.into_scan(table, shape)
    }
}

/// Two are equal where one is a clone of the other, so that a `State` can have one.
impl PartialEq for Database {
    fn eq(&self, other: &Self) -> bool {
        Shared::ptr_eq(&self.open, &other.open)
    }
}

impl fmt::Debug for Database {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Database")
            .field("name", &self.open.name)
            .finish_non_exhaustive()
    }
}

/// The answer where the work for one ended without it, as when an app's own change of a record panicked.
fn stopped() -> DatabaseError {
    Error::platform("the database stopped before it answered").into()
}
