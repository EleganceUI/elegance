//! Databases in IndexedDB. One is named `<id>/<name>`, as every app on an origin has the same ones.
//!
//! A table is an object store. A row is an object with the bytes of its key (`key`) and of its record (`record`), and
//! those that each index has for it (`i_<index>`), which an index of IndexedDB is on. These end with the key of the
//! row, so that no two rows have the same and reading can go on after any of them. What the bytes are is not known here
//! (see [`database`](crate::storage::database)).
//!
//! IndexedDB ends a transaction once it has nothing to do and the page has had its turn. So a transaction here awaits
//! nothing but its own requests ([`Asked`]), whose answers come while it is still open.

use super::dom::{self, js_error};
use crate::storage::database::{
    Alteration, DatabaseBackend, DatabaseConnection, DatabaseError, OpenDatabase, Record, Rewrite,
    Row, Scan, Upgrade, Write,
};
use crate::storage::{Answer, AppId, Reply, answer};
use elg_core::Error;
use js_sys::{Array, Object, Reflect, Uint8Array};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;
use web_sys::{
    DomException, EventTarget, IdbCursorDirection, IdbCursorWithValue, IdbDatabase, IdbFactory,
    IdbIndex, IdbKeyRange, IdbObjectStore, IdbObjectStoreParameters, IdbOpenDbRequest, IdbRequest,
    IdbTransaction, IdbTransactionMode, IdbVersionChangeEvent,
};

type Result<T> = std::result::Result<T, DatabaseError>;

/// The fields of a row.
const KEY: &str = "key";
const RECORD: &str = "record";
/// How many rows are read at a time. The page draws between them.
const ROWS_AT_A_TIME: u32 = 256;
/// How long it is waited for another tab that holds the database, in milliseconds.
const PATIENCE: i32 = 5000;

#[derive(Debug, Default)]
pub(super) struct IndexedDatabases;

struct WebConnection {
    state: Rc<State>,
}

struct State {
    /// None before it is open.
    database: RefCell<Option<IdbDatabase>>,
    /// The app has let go of it: it is closed as soon as it is open.
    dropped: Cell<bool>,
    /// Another tab has a later version, and this one let go of the database for it.
    outdated: Cell<bool>,
    /// Listens for that tab.
    upgraded: RefCell<Option<Listener>>,
}

impl DatabaseBackend for IndexedDatabases {
    fn open(
        &self,
        app: &AppId,
        name: &str,
        upgrade: Upgrade,
        opened: Reply<Result<()>>,
    ) -> Result<OpenDatabase> {
        let request = factory()?
            .open_with_u32(&format!("{}/{name}", app.folded()), upgrade.version())
            .map_err(failed)?;
        let state = Rc::new(State {
            database: RefCell::default(),
            dropped: Cell::new(false),
            outdated: Cell::new(false),
            upgraded: RefCell::default(),
        });

        spawn_local({
            let state = state.clone();

            async move {
                let database = open(request, upgrade).await;

                opened.send(database.map(|database| state.opened(database)));
                state.close_if_dropped();
            }
        });

        Ok(Box::new(WebConnection { state }))
    }
}

impl DatabaseConnection for WebConnection {
    fn read(&self, scan: Scan, reply: Reply<Result<Vec<Record>>>) {
        self.run(
            &[&scan.table.clone()],
            IdbTransactionMode::Readonly,
            reply,
            async move |transaction| read(&transaction, &scan).await,
        );
    }

    fn count(&self, scan: Scan, reply: Reply<Result<u64>>) {
        self.run(
            &[&scan.table.clone()],
            IdbTransactionMode::Readonly,
            reply,
            async move |transaction| count(&transaction, &scan).await,
        );
    }

    fn write(&self, writes: Vec<Write>, reply: Reply<Result<()>>) {
        let mut tables: Vec<String> = writes.iter().map(|w| table_of(w).to_owned()).collect();

        tables.sort_unstable();
        tables.dedup();

        let tables: Vec<&str> = tables.iter().map(String::as_str).collect();

        self.run(&tables, IdbTransactionMode::Readwrite, reply, {
            async move |transaction| write_all(&transaction, writes).await
        });
    }

    fn check(&self, reply: Reply<Result<()>>) {
        // No transaction, as the browser has none without a table.
        reply.send(self.state.database().map(drop));
    }
}

impl WebConnection {
    /// Does `work` in a transaction of `tables`, which begins at once: the browser does those of the same tables in the
    /// order that they were begun in.
    fn run<T: 'static>(
        &self,
        tables: &[&str],
        mode: IdbTransactionMode,
        reply: Reply<Result<T>>,
        work: impl AsyncFnOnce(IdbTransaction) -> Result<T> + 'static,
    ) {
        match self.state.transaction(tables, mode) {
            Ok(transaction) => {
                spawn_local(async move { reply.send(work(transaction).await) });
            }
            Err(error) => reply.send(Err(error)),
        }
    }
}

impl Drop for WebConnection {
    /// Closes the database, once what was asked of it is done.
    fn drop(&mut self) {
        self.state.dropped.set(true);
        self.state.close_if_dropped();
    }
}

impl State {
    fn opened(self: &Rc<Self>, database: IdbDatabase) {
        // Another tab has a later version, and waits until this one lets go. Every later call then says so.
        let listener = Listener::on(&database, "versionchange", {
            let (closed, state) = (database.clone(), Rc::downgrade(self));

            move |_| {
                closed.close();

                if let Some(state) = state.upgrade() {
                    state.outdated.set(true);
                }
            }
        });

        *self.upgraded.borrow_mut() = Some(listener);
        *self.database.borrow_mut() = Some(database);
    }

    fn close_if_dropped(&self) {
        if self.dropped.get()
            && let Some(database) = self.database.take()
        {
            database.close();
            self.upgraded.take();
        }
    }

    /// The database, where this tab can still use it.
    fn database(&self) -> Result<IdbDatabase> {
        if self.outdated.get() {
            return Err(DatabaseError::Outdated);
        }

        self.database.borrow().clone().ok_or_else(stopped)
    }

    fn transaction(&self, tables: &[&str], mode: IdbTransactionMode) -> Result<IdbTransaction> {
        let names: Array = tables.iter().map(|name| JsValue::from_str(name)).collect();

        self.database()?
            .transaction_with_str_sequence_and_mode(&names, mode)
            .map_err(failed)
    }
}

/// The database that `request` opens, at the last version of `upgrade`.
async fn open(request: IdbOpenDbRequest, upgrade: Upgrade) -> Result<IdbDatabase> {
    let (reply, opened) = answer(Err(stopped()));
    let opening = Rc::new(Opening {
        reply: Cell::new(Some(reply)),
        patience: Cell::default(),
        transaction: Cell::default(),
        failure: Cell::default(),
        listeners: RefCell::default(),
    });

    // The browser says nothing where it waits for the tab that is before this one. So it is the time that tells.
    opening.patience.set(Some(Timeout::after(PATIENCE, {
        let opening = Rc::downgrade(&opening);

        move || {
            if let Some(opening) = opening.upgrade() {
                opening.answer(Err(DatabaseError::Blocked));
            }
        }
    })?));
    opening.listen(&request, Rc::new(upgrade));

    opened.await?;

    request.result().map(JsCast::unchecked_into).map_err(failed)
}

/// A database that is being opened. A request cannot be taken back: where nobody waits for it any more, it is still
/// upgraded as it has to be once the other tab lets go, and closed.
struct Opening {
    reply: Cell<Option<Reply<Result<()>>>>,
    /// Ends the wait for another tab. There is none once the database is this tab's: an upgrade takes its time.
    patience: Cell<Option<Timeout>>,
    /// That of the upgrade, which knows why it failed: the request says only that it was ended.
    transaction: Cell<Option<IdbTransaction>>,
    /// Why this ended the upgrade.
    failure: Cell<Option<DatabaseError>>,
    /// They have this too, until the request has ended.
    listeners: RefCell<Vec<Listener>>,
}

impl Opening {
    fn listen(self: &Rc<Self>, request: &IdbOpenDbRequest, upgrade: Rc<Upgrade>) {
        let on = |event: &str, mut call: Box<dyn FnMut(&Rc<Self>, web_sys::Event)>| {
            let opening = self.clone();

            Listener::on(request, event, move |event| call(&opening, event))
        };
        let upgrading = {
            let request = request.clone();

            on(
                "upgradeneeded",
                Box::new(move |opening, event| {
                    opening.patience.take();

                    let from = event
                        .dyn_ref::<IdbVersionChangeEvent>()
                        .map_or(0.0, IdbVersionChangeEvent::old_version);

                    spawn_local(opening.clone().bring_to(
                        request.clone(),
                        from as u32,
                        upgrade.clone(),
                    ));
                }),
            )
        };
        let succeeded = {
            let request = request.clone();

            on(
                "success",
                Box::new(move |opening, _| {
                    opening.patience.take();
                    opening.listeners.take();

                    if !opening.answer(Ok(()))
                        && let Ok(database) = request.result()
                    {
                        database.unchecked_into::<IdbDatabase>().close();
                    }
                }),
            )
        };
        let failed = {
            let request = request.clone();

            on(
                "error",
                Box::new(move |opening, _| {
                    opening.patience.take();
                    opening.listeners.take();

                    let error = opening.failure.take().unwrap_or_else(|| why(&request));
                    let transaction = opening.transaction.take();

                    opening.answer(Err(match transaction {
                        Some(transaction) => why_ended(&transaction, error),
                        None => error,
                    }));
                }),
            )
        };

        *self.listeners.borrow_mut() = vec![upgrading, succeeded, failed];
    }

    /// Answers the one who waits, and says whether there was one.
    fn answer(&self, answer: Result<()>) -> bool {
        let reply = self.reply.take();
        let waited = reply.is_some();

        if let Some(reply) = reply {
            reply.send(answer);
        }

        waited
    }

    /// Does what is left of `upgrade` for a database of version `from`, in the transaction that the browser opened for
    /// it.
    async fn bring_to(self: Rc<Self>, request: IdbOpenDbRequest, from: u32, upgrade: Rc<Upgrade>) {
        let (Ok(database), Some(transaction)) = (request.result(), request.transaction()) else {
            return;
        };
        let database: IdbDatabase = database.unchecked_into();

        self.transaction.set(Some(transaction.clone()));

        for alteration in upgrade.after(from) {
            if let Err(error) = alter(&database, &transaction, alteration).await {
                self.failure.set(Some(error));

                let _ = transaction.abort();

                return;
            }
        }
    }
}

fn factory() -> Result<IdbFactory> {
    dom::window()?
        .indexed_db()
        .map_err(|error| js_error("the browser blocks the databases of this page", error))?
        .ok_or_else(|| Error::platform("this browser has no IndexedDB, or blocks it here").into())
}

async fn alter(
    database: &IdbDatabase,
    transaction: &IdbTransaction,
    alteration: &Alteration,
) -> Result<()> {
    let store = |name: &str| transaction.object_store(name).map_err(failed);

    match alteration {
        Alteration::AddTable(name) => {
            let options = IdbObjectStoreParameters::new();

            options.set_key_path(&JsValue::from_str(KEY));

            database
                .create_object_store_with_optional_parameters(name, &options)
                .map(drop)
        }
        Alteration::RemoveTable(name) => database.delete_object_store(name),
        Alteration::AddIndex { table, index } => store(table)?
            .create_index_with_str(index, &field(index))
            .map(drop),
        Alteration::RemoveIndex { table, index } => store(table)?.delete_index(index),
        Alteration::Rewrite { table, rewrite } => {
            return rewrite_all(&store(table)?, rewrite).await;
        }
    }
    .map_err(failed)
}

/// Changes every row, some at a time.
async fn rewrite_all(store: &IdbObjectStore, rewrite: &Rewrite) -> Result<()> {
    let mut rows = Rows {
        source: Source::Table(store.clone()),
        from: None,
        after: None,
        to: None,
    };

    loop {
        let some = rows.next(ROWS_AT_A_TIME).await?;

        if some.length() == 0 {
            return Ok(());
        }

        for row in some.iter() {
            put(store, &rewrite(record_of(&row)?)?)?;
        }
    }
}

/// Does all of `writes` or none, and answers once they are saved.
async fn write_all(transaction: &IdbTransaction, writes: Vec<Write>) -> Result<()> {
    let (ended, _listeners) = end_of(transaction);

    for change in writes {
        if let Err(error) = write(transaction, change).await {
            // It has ended by itself where a request failed.
            let _ = transaction.abort();
            let _ = ended.await;

            return Err(why_ended(transaction, error));
        }
    }

    ended.await
}

async fn write(transaction: &IdbTransaction, write: Write) -> Result<()> {
    let store = transaction.object_store(table_of(&write)).map_err(failed)?;

    // What a request that nobody awaits fails with ends the transaction, which says so at its end.
    match write {
        Write::Put { row, .. } => put(&store, &row),
        Write::Delete { key, .. } => delete(&store, &key),
        Write::Update { key, change, .. } => {
            let found = Asked::of(&store.get(&bytes(&key)).map_err(failed)?).await?;
            let record = (!found.is_undefined())
                .then(|| record_of(&found))
                .transpose()?;

            match change(record)? {
                Some(row) => put(&store, &row),
                None => delete(&store, &key),
            }
        }
    }
}

fn table_of(write: &Write) -> &str {
    match write {
        Write::Put { table, .. } | Write::Delete { table, .. } | Write::Update { table, .. } => {
            table
        }
    }
}

fn put(store: &IdbObjectStore, row: &Row) -> Result<()> {
    store.put(&object_of(row)?).map(drop).map_err(failed)
}

fn delete(store: &IdbObjectStore, key: &[u8]) -> Result<()> {
    store.delete(&bytes(key)).map(drop).map_err(failed)
}

async fn read(transaction: &IdbTransaction, scan: &Scan) -> Result<Vec<Record>> {
    let source = Source::of(transaction, scan)?;

    // The browser gives many rows at a time from the first on, and one after the other from the last.
    if let (true, Some(limit)) = (scan.descending, scan.limit) {
        return read_the_last(&source, scan, limit).await;
    }

    let mut rows = Rows {
        source,
        from: scan.from.as_deref().map(bytes),
        after: None,
        to: scan.to.as_deref().map(bytes),
    };
    let mut records = Vec::new();
    let mut left = scan.limit.unwrap_or(u32::MAX);

    while left > 0 {
        let some = rows.next(left.min(ROWS_AT_A_TIME)).await?;

        if some.length() == 0 {
            break;
        }

        for row in some.iter() {
            records.push(record_of(&row)?);
        }

        left -= some.length().min(left);
    }

    if scan.descending {
        records.reverse();
    }

    Ok(records)
}

async fn read_the_last(source: &Source, scan: &Scan, limit: u32) -> Result<Vec<Record>> {
    let request = source.backwards(&range(scan)?)?;
    let mut records = Vec::new();

    while let Some(cursor) = Asked::of(&request).await?.dyn_ref::<IdbCursorWithValue>() {
        records.push(record_of(&cursor.value().map_err(failed)?)?);

        if records.len() == limit as usize {
            break;
        }

        cursor.continue_().map_err(failed)?;
    }

    Ok(records)
}

async fn count(transaction: &IdbTransaction, scan: &Scan) -> Result<u64> {
    let range = range(scan)?;
    let request = match Source::of(transaction, scan)? {
        Source::Table(store) => store.count_with_key(&range),
        Source::Index { index, .. } => index.count_with_key(&range),
    };
    let count = Asked::of(&request.map_err(failed)?).await?;

    Ok(count.as_f64().unwrap_or(0.0) as u64)
}

/// Rows in the order of their keys in `source`, some at a time.
struct Rows {
    source: Source,
    from: Option<JsValue>,
    /// The key of the last that were given, which is in place of `from` then.
    after: Option<JsValue>,
    to: Option<JsValue>,
}

impl Rows {
    /// The next, at most `most` of them. There are none after the last.
    async fn next(&mut self, most: u32) -> Result<Array> {
        let from = self.after.as_ref().or(self.from.as_ref());
        let range = key_range(from, self.after.is_some(), self.to.as_ref())?;
        let request = match &self.source {
            Source::Table(store) => store.get_all_with_key_and_limit(&range, most),
            Source::Index { index, .. } => index.get_all_with_key_and_limit(&range, most),
        };
        let rows = Array::from(&Asked::of(&request.map_err(failed)?).await?);

        if let Some(last) = rows.length().checked_sub(1) {
            let field = match &self.source {
                Source::Table(_) => KEY,
                Source::Index { field, .. } => field,
            };

            self.after =
                Some(Reflect::get(&rows.get(last), &JsValue::from_str(field)).map_err(failed)?);
        }

        Ok(rows)
    }
}

/// What the keys of a scan are those of.
enum Source {
    Table(IdbObjectStore),
    Index { index: IdbIndex, field: String },
}

impl Source {
    fn of(transaction: &IdbTransaction, scan: &Scan) -> Result<Self> {
        let store = transaction.object_store(&scan.table).map_err(failed)?;
        let Some(name) = &scan.index else {
            return Ok(Self::Table(store));
        };

        Ok(Self::Index {
            index: store.index(name).map_err(failed)?,
            field: field(name),
        })
    }

    fn backwards(&self, range: &JsValue) -> Result<IdbRequest> {
        let direction = IdbCursorDirection::Prev;

        match self {
            Self::Table(store) => store.open_cursor_with_range_and_direction(range, direction),
            Self::Index { index, .. } => {
                index.open_cursor_with_range_and_direction(range, direction)
            }
        }
        .map_err(failed)
    }
}

/// The keys of `scan`.
fn range(scan: &Scan) -> Result<JsValue> {
    let from = scan.from.as_deref().map(bytes);
    let to = scan.to.as_deref().map(bytes);

    key_range(from.as_ref(), false, to.as_ref())
}

/// The keys between two, the second of which is not among them, nor the first where `after` says so. Undefined stands
/// for all keys.
fn key_range(from: Option<&JsValue>, after: bool, to: Option<&JsValue>) -> Result<JsValue> {
    match (from, to) {
        (None, None) => return Ok(JsValue::UNDEFINED),
        (Some(from), None) => IdbKeyRange::lower_bound_with_open(from, after),
        (None, Some(to)) => IdbKeyRange::upper_bound_with_open(to, true),
        (Some(from), Some(to)) => {
            IdbKeyRange::bound_with_lower_open_and_upper_open(from, to, after, true)
        }
    }
    .map(JsValue::from)
    .map_err(failed)
}

fn bytes(bytes: &[u8]) -> JsValue {
    Uint8Array::from(bytes).into()
}

fn field(index: &str) -> String {
    format!("i_{index}")
}

/// What a table has for `row`. An index does not have an object that has no field for it.
fn object_of(row: &Row) -> Result<JsValue> {
    let object = Object::new();
    let set = |name: &str, value: &[u8]| {
        Reflect::set(&object, &JsValue::from_str(name), &bytes(value)).map_err(failed)
    };

    set(KEY, &row.key)?;
    set(RECORD, &row.record)?;

    for (index, key) in &row.indexes {
        if let Some(key) = key {
            set(&field(index), &[key.as_slice(), &row.key].concat())?;
        }
    }

    Ok(object.into())
}

fn record_of(object: &JsValue) -> Result<Record> {
    let record = Reflect::get(object, &JsValue::from_str(RECORD))
        .ok()
        .and_then(|record| record.dyn_into::<Uint8Array>().ok())
        .ok_or_else(|| DatabaseError::Damaged("a row has no record".to_owned()))?;

    Record::from_bytes(&record.to_vec())
}

/// The answer of a request.
struct Asked;

impl Asked {
    async fn of(request: &IdbRequest) -> Result<JsValue> {
        let (reply, answered) = answer(Err(stopped()));
        let reply = Rc::new(Cell::new(Some(reply)));
        let on = |event: &str, succeeded: bool| {
            let (reply, request) = (reply.clone(), request.clone());

            Listener::on(&request.clone(), event, move |_| {
                if let Some(reply) = reply.take() {
                    reply.send(if succeeded {
                        Ok(())
                    } else {
                        Err(why(&request))
                    });
                }
            })
        };
        let _listeners = [on("success", true), on("error", false)];

        answered.await?;

        request.result().map_err(failed)
    }
}

/// The end of a transaction: that all of it is saved, or why nothing is.
fn end_of(transaction: &IdbTransaction) -> (Answer<Result<()>>, [Listener; 2]) {
    let (reply, ended) = answer(Err(stopped()));
    let reply = Rc::new(Cell::new(Some(reply)));
    let on = |event: &str, succeeded: bool| {
        let (reply, transaction) = (reply.clone(), transaction.clone());

        Listener::on(&transaction.clone(), event, move |_| {
            if let Some(reply) = reply.take() {
                reply.send(if succeeded {
                    Ok(())
                } else {
                    Err(transaction.error().map_or_else(stopped, error_of))
                });
            }
        })
    };

    (ended, [on("complete", true), on("abort", false)])
}

/// Something that is called when an event comes, until this is dropped.
struct Listener {
    target: EventTarget,
    event: String,
    call: Closure<dyn FnMut(web_sys::Event)>,
}

impl Listener {
    fn on(target: &EventTarget, event: &str, call: impl FnMut(web_sys::Event) + 'static) -> Self {
        let call = Closure::<dyn FnMut(web_sys::Event)>::new(call);
        let _ = target.add_event_listener_with_callback(event, call.as_ref().unchecked_ref());

        Self {
            target: target.clone(),
            event: event.to_owned(),
            call,
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self
            .target
            .remove_event_listener_with_callback(&self.event, self.call.as_ref().unchecked_ref());
    }
}

/// Something that is called after a time, unless this is dropped before.
struct Timeout {
    id: i32,
    _call: Closure<dyn FnMut()>,
}

impl Timeout {
    fn after(milliseconds: i32, call: impl FnMut() + 'static) -> Result<Self> {
        let call = Closure::<dyn FnMut()>::new(call);
        let id = dom::window()?
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                call.as_ref().unchecked_ref(),
                milliseconds,
            )
            .map_err(failed)?;

        Ok(Self { id, _call: call })
    }
}

impl Drop for Timeout {
    fn drop(&mut self) {
        if let Ok(window) = dom::window() {
            window.clear_timeout_with_handle(self.id);
        }
    }
}

/// Why `request` failed.
fn why(request: &IdbRequest) -> DatabaseError {
    request
        .error()
        .ok()
        .flatten()
        .map_or_else(stopped, error_of)
}

/// Why nothing of `transaction` was done, where `error` ended the work in it. A request that nobody awaited can have
/// failed before, as where the disk is full: the later ones then say only that the transaction has ended, and it knows
/// why. It knows of nothing where it was ended here.
fn why_ended(transaction: &IdbTransaction, error: DatabaseError) -> DatabaseError {
    transaction.error().map_or(error, error_of)
}

fn failed(error: JsValue) -> DatabaseError {
    match error.dyn_into::<DomException>() {
        Ok(error) => error_of(error),
        Err(error) => js_error("IndexedDB", error).into(),
    }
}

fn error_of(error: DomException) -> DatabaseError {
    match error.name().as_str() {
        "QuotaExceededError" => DatabaseError::Full,
        "VersionError" => DatabaseError::Outdated,
        name => Error::platform(format!("IndexedDB: {name}: {}", error.message())).into(),
    }
}

/// The answer where the browser ended the work without a reason.
fn stopped() -> DatabaseError {
    Error::platform("the browser ended the work of the database").into()
}
