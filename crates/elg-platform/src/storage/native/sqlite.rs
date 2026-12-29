//! Databases in SQLite: a file `database-<name>.sqlite` in the folder of the app.
//!
//! A table has the key and the record of each row as bytes, and a column for each index, with an SQLite index on it.
//! What the bytes are is not known here (see [`database`](crate::storage::database)).

use super::make_folder;
use super::worker::Worker;
use crate::storage::database::{
    Alteration, DatabaseBackend, DatabaseConnection, DatabaseError, OpenDatabase, Record, Rewrite,
    Row, Scan, Upgrade, Write,
};
use crate::storage::{AppId, Reply, user_data_root};
use elg_core::{Error, Os};
use rusqlite::types::Value;
use rusqlite::{
    Connection, ErrorCode, OpenFlags, OptionalExtension, Transaction, TransactionBehavior,
    params_from_iter,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Result<T> = std::result::Result<T, DatabaseError>;

/// How long a call waits for another program that writes, which takes a moment.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
/// How many rows are in memory at a time while all of a table are changed.
const ROWS_AT_A_TIME: usize = 200;

/// The databases of the person who runs this.
pub(super) struct SqliteDatabases {
    /// The folder that has those of the apps; none where the system does not say which it is.
    root: Option<PathBuf>,
}

/// A database and the thread that uses it.
struct SqliteConnection {
    worker: Worker,
    open: Arc<Mutex<Option<Open>>>,
}

struct Open {
    sql: Connection,
    /// The version that the app knows.
    version: u32,
}

impl SqliteDatabases {
    pub(super) fn of_user() -> Self {
        Self::in_folder(user_data_root(Os::current(), &|name| {
            std::env::var(name).ok()
        }))
    }

    pub(super) fn in_folder(root: Option<PathBuf>) -> Self {
        Self { root }
    }
}

impl DatabaseBackend for SqliteDatabases {
    fn open(
        &self,
        app: &AppId,
        name: &str,
        upgrade: Upgrade,
        opened: Reply<Result<()>>,
    ) -> Result<OpenDatabase> {
        let root = self.root.as_ref().ok_or_else(|| {
            Error::platform(
                "the system does not say where apps keep their data: neither HOME nor its own variable is set",
            )
        })?;
        let file = root
            .join(app.folded())
            .join(format!("database-{name}.sqlite"));
        let connection = SqliteConnection {
            worker: Worker::new("Elegance database"),
            open: Arc::default(),
        };
        let open = connection.open.clone();

        connection.worker.run(move || {
            opened.send(open_file(&file, &upgrade).map(|sql| {
                *open.lock().unwrap_or_else(|e| e.into_inner()) = Some(Open {
                    sql,
                    version: upgrade.version(),
                });
            }));
        });

        Ok(Box::new(connection))
    }
}

impl DatabaseConnection for SqliteConnection {
    fn read(&self, scan: Scan, reply: Reply<Result<Vec<Record>>>) {
        self.run(TransactionBehavior::Deferred, reply, move |sql| {
            read(sql, &scan)
        });
    }

    fn count(&self, scan: Scan, reply: Reply<Result<u64>>) {
        self.run(TransactionBehavior::Deferred, reply, move |sql| {
            count(sql, &scan)
        });
    }

    fn write(&self, writes: Vec<Write>, reply: Reply<Result<()>>) {
        self.run(TransactionBehavior::Immediate, reply, move |sql| {
            writes.into_iter().try_for_each(|change| write(sql, change))
        });
    }

    fn check(&self, reply: Reply<Result<()>>) {
        self.run(TransactionBehavior::Deferred, reply, |_| Ok(()));
    }
}

impl SqliteConnection {
    /// Does `work` in a transaction on the thread of the database. What fails or panics is undone.
    fn run<T: Send + 'static>(
        &self,
        behavior: TransactionBehavior,
        reply: Reply<Result<T>>,
        work: impl FnOnce(&Transaction<'_>) -> Result<T> + Send + 'static,
    ) {
        let open = self.open.clone();

        self.worker.run(move || {
            let mut open = open.lock().unwrap_or_else(|e| e.into_inner());

            // Where it could not be opened, that was the answer to opening it, and nobody has the database.
            if let Some(open) = open.as_mut() {
                reply.send(open.in_transaction(behavior, work));
            }
        });
    }
}

impl Drop for SqliteConnection {
    /// Closes the file on its own thread, as the last to close it writes what is left to write.
    fn drop(&mut self) {
        let open = self.open.clone();

        self.worker
            .run(move || drop(open.lock().unwrap_or_else(|e| e.into_inner()).take()));
    }
}

impl Open {
    fn in_transaction<T>(
        &mut self,
        behavior: TransactionBehavior,
        work: impl FnOnce(&Transaction<'_>) -> Result<T>,
    ) -> Result<T> {
        let transaction = self
            .sql
            .transaction_with_behavior(behavior)
            .map_err(failed)?;

        // Another program of the app can have upgraded it since.
        if version(&transaction)? != self.version {
            return Err(DatabaseError::Outdated);
        }

        let answer = work(&transaction)?;

        transaction.commit().map_err(failed)?;

        Ok(answer)
    }
}

/// Opens the file and brings it to the last version of `upgrade`.
fn open_file(file: &Path, upgrade: &Upgrade) -> Result<Connection> {
    if let Some(folder) = file.parent() {
        make_folder(folder).map_err(|error| {
            Error::platform(format!(
                "can't make the folder of the database, {}: {error}",
                folder.display()
            ))
        })?;
    }

    // Without `SQLITE_OPEN_URI`: the path is a path, whatever it begins with.
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let mut sql = Connection::open_with_flags(file, flags).map_err(failed)?;

    sql.busy_timeout(BUSY_TIMEOUT).map_err(failed)?;
    // Those who read and the one who writes do not wait for each other. A file system that cannot do it keeps the
    // journal that it had.
    sql.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))
        .map_err(failed)?;
    // A machine that loses its power can lose the last transactions, and never a part of one.
    sql.pragma_update(None, "synchronous", "NORMAL")
        .map_err(failed)?;

    if version(&sql)? != upgrade.version() {
        bring_to(&mut sql, upgrade)?;
    }

    Ok(sql)
}

fn bring_to(sql: &mut Connection, upgrade: &Upgrade) -> Result<()> {
    let transaction = sql
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(failed)?;
    // Read again now that nobody else can change it.
    let from = version(&transaction)?;

    if from > upgrade.version() {
        return Err(DatabaseError::Outdated);
    }

    for alteration in upgrade.after(from) {
        alter(&transaction, alteration)?;
    }

    transaction
        .pragma_update(None, "user_version", upgrade.version())
        .and_then(|()| transaction.commit())
        .map_err(failed)
}

/// The version of the database, which a new file has as 0.
fn version(sql: &Connection) -> Result<u32> {
    sql.query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(failed)
}

// What is in front of the names below keeps them from being names of SQLite's own.

fn table(name: &str) -> String {
    quoted(&format!("t_{name}"))
}

fn column(index: &str) -> String {
    quoted(&format!("i_{index}"))
}

fn index_of(table: &str, index: &str) -> String {
    quoted(&format!("x_{table}.{index}"))
}

/// `name` as SQL has it. The schema lets only letters, digits and `_` through; a quote would end no more than itself.
fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn alter(sql: &Transaction<'_>, alteration: &Alteration) -> Result<()> {
    let statements = match alteration {
        Alteration::AddTable(name) => format!(
            "CREATE TABLE {} (key BLOB PRIMARY KEY NOT NULL, record BLOB NOT NULL)",
            table(name)
        ),
        Alteration::RemoveTable(name) => format!("DROP TABLE {}", table(name)),
        Alteration::AddIndex { table: of, index } => format!(
            "ALTER TABLE {table} ADD COLUMN {column} BLOB;
             CREATE INDEX {name} ON {table} ({column}, key) WHERE {column} IS NOT NULL",
            table = table(of),
            column = column(index),
            name = index_of(of, index),
        ),
        Alteration::RemoveIndex { table: of, index } => format!(
            "DROP INDEX {}; ALTER TABLE {} DROP COLUMN {}",
            index_of(of, index),
            table(of),
            column(index),
        ),
        Alteration::Rewrite { table, rewrite } => return rewrite_all(sql, table, rewrite),
    };

    sql.execute_batch(&statements).map_err(failed)
}

/// Changes every row, some at a time and by their keys, so that none is seen twice.
fn rewrite_all(sql: &Transaction<'_>, name: &str, rewrite: &Rewrite) -> Result<()> {
    let mut statement = sql
        .prepare(&format!(
            "SELECT key, record FROM {} WHERE key > ? ORDER BY key LIMIT {ROWS_AT_A_TIME}",
            table(name)
        ))
        .map_err(failed)?;
    // Before every key: none is empty.
    let mut last: Vec<u8> = Vec::new();

    loop {
        let rows: Vec<(Vec<u8>, Vec<u8>)> = statement
            .query_map([&last], |row| Ok((row.get(0)?, row.get(1)?)))
            .and_then(Iterator::collect)
            .map_err(failed)?;
        let Some((key, _)) = rows.last() else {
            return Ok(());
        };

        last.clone_from(key);

        for (_, record) in rows {
            put(sql, name, rewrite(Record::from_bytes(&record)?)?)?;
        }
    }
}

fn write(sql: &Transaction<'_>, write: Write) -> Result<()> {
    match write {
        Write::Put { table, row } => put(sql, &table, row),
        Write::Delete { table, key } => delete(sql, &table, &key),
        Write::Update {
            table: name,
            key,
            change,
        } => {
            let record: Option<Vec<u8>> = sql
                .query_row(
                    &format!("SELECT record FROM {} WHERE key = ?", table(&name)),
                    [&key],
                    |row| row.get(0),
                )
                .optional()
                .map_err(failed)?;
            let record = record
                .map(|record| Record::from_bytes(&record))
                .transpose()?;

            match change(record)? {
                Some(row) => put(sql, &name, row),
                None => delete(sql, &name, &key),
            }
        }
    }
}

fn put(sql: &Transaction<'_>, name: &str, row: Row) -> Result<()> {
    let mut columns = "key, record".to_owned();
    let mut places = "?, ?".to_owned();
    let mut values = vec![Value::Blob(row.key), Value::Blob(row.record)];

    for (index, key) in row.indexes {
        columns.push_str(", ");
        columns.push_str(&column(&index));
        places.push_str(", ?");
        values.push(key.map_or(Value::Null, Value::Blob));
    }

    sql.execute(
        &format!(
            "INSERT OR REPLACE INTO {} ({columns}) VALUES ({places})",
            table(name)
        ),
        params_from_iter(values),
    )
    .map(drop)
    .map_err(failed)
}

fn delete(sql: &Transaction<'_>, name: &str, key: &[u8]) -> Result<()> {
    sql.execute(&format!("DELETE FROM {} WHERE key = ?", table(name)), [key])
        .map(drop)
        .map_err(failed)
}

fn read(sql: &Transaction<'_>, scan: &Scan) -> Result<Vec<Record>> {
    let (from_where, values) = range(scan);
    let direction = if scan.descending { "DESC" } else { "ASC" };
    let order = match &scan.index {
        Some(index) => format!("{} {direction}, key {direction}", column(index)),
        None => format!("key {direction}"),
    };
    // A limit that is negative is none.
    let limit = scan.limit.map_or(-1, i64::from);
    let mut statement = sql
        .prepare(&format!(
            "SELECT record {from_where} ORDER BY {order} LIMIT {limit}"
        ))
        .map_err(failed)?;
    let mut rows = statement.query(params_from_iter(values)).map_err(failed)?;
    let mut records = Vec::new();

    while let Some(row) = rows.next().map_err(failed)? {
        let record = row
            .get_ref(0)
            .map_err(failed)?
            .as_blob()
            .map_err(|_| DatabaseError::Damaged("a record is not bytes".to_owned()))?;

        records.push(Record::from_bytes(record)?);
    }

    Ok(records)
}

fn count(sql: &Transaction<'_>, scan: &Scan) -> Result<u64> {
    let (from_where, values) = range(scan);

    sql.query_row(
        &format!("SELECT COUNT(*) {from_where}"),
        params_from_iter(values),
        |row| row.get::<_, i64>(0),
    )
    .map(|count| count.unsigned_abs())
    .map_err(failed)
}

/// The rows that `scan` means, as `FROM` and `WHERE`, and the values in it.
fn range(scan: &Scan) -> (String, Vec<Value>) {
    let key = scan
        .index
        .as_deref()
        .map_or_else(|| "key".to_owned(), column);
    // The same words as in the index, which SQLite uses only then.
    let mut text = format!("FROM {} WHERE {key} IS NOT NULL", table(&scan.table));
    let mut values = Vec::new();

    for (bound, compared) in [(&scan.from, ">="), (&scan.to, "<")] {
        if let Some(bound) = bound {
            text.push_str(&format!(" AND {key} {compared} ?"));
            values.push(Value::Blob(bound.clone()));
        }
    }

    (text, values)
}

fn failed(error: rusqlite::Error) -> DatabaseError {
    match error.sqlite_error_code() {
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => DatabaseError::Blocked,
        Some(ErrorCode::DiskFull) => DatabaseError::Full,
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => {
            DatabaseError::Damaged(error.to_string())
        }
        _ => Error::platform(format!("SQLite: {error}")).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::database::{Database, Query, Schema, Transaction, checks, database};
    use crate::storage::{AppStorage, MemoryValues, Storage, StorageBackend, use_storage};
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A storage whose databases are in a folder of the test's own, which goes with it.
    struct Folder(PathBuf);

    struct InFolder(SqliteDatabases, MemoryValues);

    impl StorageBackend for InFolder {
        fn saved(&self) -> &dyn crate::storage::KeyValues {
            &self.1
        }

        fn session(&self) -> &dyn crate::storage::KeyValues {
            &self.1
        }

        fn databases(&self) -> Option<&dyn DatabaseBackend> {
            Some(&self.0)
        }
    }

    impl Folder {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);

            let name = format!(
                "elg-sqlite-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let folder = Self(std::env::temp_dir().join(name));

            use_storage(AppStorage {
                id: Some(AppId::new("com.Example.Notes")),
                backend: Some(Arc::new(InFolder(
                    SqliteDatabases::in_folder(Some(folder.0.clone())),
                    MemoryValues::default(),
                ))),
            });

            folder
        }

        fn file(&self) -> PathBuf {
            self.0.join("com.example.notes/database-notes.sqlite")
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            use_storage(AppStorage::default());

            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn wait<T>(answer: impl Future<Output = T>) -> T {
        crate::storage::answer::wait_for(answer)
    }

    fn notes() -> Schema {
        Schema::new(|first| {
            first.add_table("notes", "id");
            first.add_index("notes", "by_date", ["date"]);
        })
    }

    fn open(schema: Schema) -> Result<Database> {
        wait(database("notes", schema))
    }

    fn note(id: i64) -> Record {
        Record::new().with("id", id).with("date", id % 7)
    }

    #[test]
    fn a_database_is_opened_and_used_on_threads_that_have_no_app_and_no_change_is_lost() {
        let folder = Folder::new();
        let storage = Storage::new("com.example.notes").unwrap();
        let opening = storage.database("notes", notes());
        let database = std::thread::spawn(move || wait(opening))
            .join()
            .unwrap()
            .unwrap();

        let count_one = |record: Option<Record>| {
            let record = record.unwrap_or_else(|| note(1));
            let count: i64 = record.get("count")?.unwrap_or(0);

            Ok(Some(record.with("count", count + 1)))
        };
        let workers: Vec<_> = (0..4)
            .map(|_| {
                let database = database.clone();

                std::thread::spawn(move || {
                    for _ in 0..25 {
                        let change = Transaction::new().update("notes", 1, count_one);

                        wait(database.commit(change)).unwrap();
                    }
                })
            })
            .collect();

        for worker in workers {
            worker.join().unwrap();
        }

        let counted = wait(database.get("notes", 1)).unwrap().unwrap();

        assert_eq!(counted.get("count"), Ok(Some(100)));
        assert!(folder.file().is_file());
    }

    #[test]
    fn sqlite_passes_the_checks_of_every_backend() {
        let _folder = Folder::new();

        wait(checks::run());
    }

    #[test]
    fn a_query_uses_the_index() {
        let folder = Folder::new();
        let _database = open(notes()).unwrap();
        let sql = Connection::open(folder.file()).unwrap();
        let (from_where, values) = range(&Scan {
            table: "notes".to_owned(),
            index: Some("by_date".to_owned()),
            from: Some(vec![1]),
            to: None,
            descending: true,
            limit: None,
        });
        let plan: String = sql
            .query_row(
                &format!(
                    "EXPLAIN QUERY PLAN SELECT record {from_where} ORDER BY \"i_by_date\" DESC, key DESC"
                ),
                params_from_iter(values),
                |row| row.get(3),
            )
            .unwrap();

        assert!(plan.contains("USING INDEX x_notes.by_date"), "{plan}");
        assert!(!plan.contains("TEMP B-TREE"), "{plan}");
    }

    #[test]
    fn a_file_that_is_no_database_is_damaged_and_is_left_alone() {
        let folder = Folder::new();

        std::fs::create_dir_all(folder.file().parent().unwrap()).unwrap();
        std::fs::write(
            folder.file(),
            "something else, longer than a header".repeat(9),
        )
        .unwrap();

        assert!(matches!(open(notes()), Err(DatabaseError::Damaged(_))));
        assert!(
            std::fs::read_to_string(folder.file())
                .unwrap()
                .starts_with("something else")
        );
    }

    #[test]
    fn one_that_another_program_holds_is_blocked_and_works_again_later() {
        let folder = Folder::new();
        let database = open(notes()).unwrap();
        let other = Connection::open(folder.file()).unwrap();

        other.execute_batch("BEGIN IMMEDIATE").unwrap();

        // Reading goes on meanwhile.
        assert_eq!(wait(database.count("notes", Query::all())), Ok(0));
        assert_eq!(
            wait(database.put("notes", note(1))),
            Err(DatabaseError::Blocked)
        );

        other.execute_batch("COMMIT").unwrap();

        assert_eq!(wait(database.put("notes", note(1))), Ok(()));
    }

    #[test]
    fn the_caller_does_not_wait_and_a_panic_of_the_app_undoes_the_transaction() {
        let _folder = Folder::new();
        let database = open(notes()).unwrap();
        let (go, wait_here) = std::sync::mpsc::channel::<()>();
        let slow = database.commit(Transaction::new().put("notes", note(1)).update(
            "notes",
            2,
            move |_| {
                wait_here.recv().unwrap();
                panic!("a mistake of the app");
            },
        ));

        // This is reached while the transaction waits for it.
        go.send(()).unwrap();

        assert!(matches!(wait(slow), Err(DatabaseError::Failed(_))));
        assert_eq!(wait(database.get("notes", 1)), Ok(None));
        assert_eq!(wait(database.put("notes", note(1))), Ok(()));
    }
}
