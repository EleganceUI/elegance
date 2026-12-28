//! What every backend has to do, as an app sees it: one set of checks, that runs on SQLite, in memory and in a browser.
//!
//! The tests of the crates run it, and `examples/database-checks.rs` in a page. It panics where something is not as it
//! has to be.

use super::{Database, DatabaseError, Key, Query, Record, Schema, Transaction, database};
use elg_core::{Error, ErrorKind};
use std::cell::Cell;

/// Runs all of them, on the storage of the current thread. The databases that they make are named `check_` and a number,
/// and are not there before.
pub async fn run() {
    records_are_kept_and_found_by_their_key().await;
    every_kind_of_key_is_in_one_order().await;
    an_index_gives_ranges_in_order().await;
    a_long_query_has_every_record_once().await;
    an_index_follows_its_records().await;
    a_transaction_that_fails_changes_nothing().await;
    changes_of_a_transaction_see_those_before_them().await;
    a_database_is_there_when_it_is_opened_again().await;
    an_upgrade_over_several_versions_keeps_the_records().await;
    an_upgrade_that_fails_leaves_the_database_as_it_was().await;
    a_later_version_is_not_opened_and_ends_an_earlier_one().await;
    calls_are_carried_out_in_their_order().await;
    mistakes_of_the_app_are_usage_errors().await;
}

/// A name that no other check has.
fn new_name() -> String {
    thread_local! {
        static NEXT: Cell<u32> = const { Cell::new(0) };
    }

    format!("check_{}", NEXT.replace(NEXT.get() + 1))
}

async fn open(name: &str, schema: Schema) -> Database {
    database(name, schema).await.expect("the database opens")
}

/// No ids. On Linux a crate has another type to compare an `i64` with, so `[]` alone does not say what it is empty of.
const NONE: [i64; 0] = [];

/// Notes with an id, by their folder and date.
fn notes() -> Schema {
    Schema::new(|first| {
        first.add_table("notes", "id");
        first.add_index("notes", "by_folder", ["folder", "date"]);
    })
}

fn note(id: i64, folder: &str, date: i64) -> Record {
    Record::new()
        .with("id", id)
        .with("folder", folder)
        .with("date", date)
}

fn ids(records: &[Record]) -> Vec<i64> {
    records
        .iter()
        .map(|record| record.require("id").expect("an id"))
        .collect()
}

async fn found(database: &Database, query: Query) -> Vec<i64> {
    let records = database
        .query("notes", query.clone())
        .await
        .expect("the query answers");
    let count = database.count("notes", query).await;

    assert_eq!(count, Ok(records.len() as u64));

    ids(&records)
}

async fn records_are_kept_and_found_by_their_key() {
    let database = open(&new_name(), notes()).await;
    let first = note(1, "inbox", 5)
        .with("text", "ü🙂\0")
        .with("part", 0.1)
        .with("done", true)
        .with("bytes", vec![0_u8, 255]);

    assert_eq!(database.get("notes", 1).await, Ok(None));
    assert_eq!(database.put("notes", first.clone()).await, Ok(()));
    assert_eq!(database.get("notes", 1).await, Ok(Some(first)));

    // In place of the first, with all its fields.
    let second = note(1, "sent", 6);

    assert_eq!(database.put("notes", second.clone()).await, Ok(()));
    assert_eq!(database.get("notes", 1).await, Ok(Some(second)));
    assert_eq!(database.count("notes", Query::all()).await, Ok(1));

    assert_eq!(database.delete("notes", 1).await, Ok(()));
    assert_eq!(database.delete("notes", 1).await, Ok(()));
    assert_eq!(database.get("notes", 1).await, Ok(None));
}

async fn every_kind_of_key_is_in_one_order() {
    let database = open(
        &new_name(),
        Schema::new(|first| first.add_table("things", "key")),
    )
    .await;
    let large = 1_i64 << 53;
    let in_order: Vec<crate::storage::Value> = vec![
        false.into(),
        true.into(),
        (-2).into(),
        (-1.5).into(),
        0.into(),
        0.5.into(),
        large.into(),
        (large + 1).into(),
        "".into(),
        "Z".into(),
        "a".into(),
        "a\0".into(),
        "aa".into(),
        "é".into(),
        "\u{ffff}".into(),
        "🙂".into(),
        Vec::<u8>::new().into(),
        vec![0_u8].into(),
        vec![255_u8].into(),
    ];
    let mut transaction = Transaction::new();

    // Not in their order.
    for at in (0..in_order.len()).map(|at| at * 7 % in_order.len()) {
        let thing = Record::new().with("key", in_order[at].clone());

        transaction = transaction.put("things", thing.with("at", at as i64));
    }

    database.commit(transaction).await.expect("they are kept");

    let places = |records: Vec<Record>| -> Vec<i64> {
        records
            .iter()
            .map(|record| record.require("at").expect("a place"))
            .collect()
    };
    let all: Vec<i64> = (0..in_order.len() as i64).collect();
    let forward = database.query("things", Query::all()).await.unwrap();
    let back = database
        .query("things", Query::all().descending())
        .await
        .unwrap();

    assert_eq!(places(forward), all);
    assert_eq!(places(back), all.iter().rev().copied().collect::<Vec<_>>());

    // A whole number is one key, however it was given.
    let whole = database.get("things", 0.0).await.unwrap();

    assert_eq!(whole.unwrap().require("at"), Ok(4));
}

async fn an_index_gives_ranges_in_order() {
    let database = open(&new_name(), notes()).await;
    let mut transaction = Transaction::new();

    for (id, folder, date) in [
        (1, "sent", 3),
        (2, "inbox", 9),
        (3, "inbox", 1),
        (4, "inboxes", 2),
        (5, "inbox", 4),
        // As the one before it, which is first by its key.
        (6, "inbox", 4),
    ] {
        transaction = transaction.put("notes", note(id, folder, date));
    }

    // Without a date it is not in the index.
    let undated = Record::new().with("id", 7).with("folder", "inbox");

    database
        .commit(transaction.put("notes", undated))
        .await
        .expect("they are kept");

    let by = || Query::by("by_folder");

    assert_eq!(found(&database, Query::all()).await, [1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(found(&database, Query::all().range(2..5)).await, [2, 3, 4]);
    assert_eq!(found(&database, by()).await, [3, 5, 6, 2, 4, 1]);
    assert_eq!(
        found(&database, by().descending()).await,
        [1, 4, 2, 6, 5, 3]
    );
    assert_eq!(found(&database, by().at("inbox")).await, [3, 5, 6, 2]);
    assert_eq!(found(&database, by().at(("inbox", 4))).await, [5, 6]);
    assert_eq!(
        found(&database, by().at("inbox").descending().limit(2)).await,
        [2, 6]
    );
    assert_eq!(
        found(&database, by().range(("inbox", 2)..("inbox", 9))).await,
        [5, 6]
    );
    assert_eq!(
        found(&database, by().range(("inbox", 4)..=("inbox", 9))).await,
        [5, 6, 2]
    );
    // The first field alone stands for all that begin with it.
    assert_eq!(
        found(&database, by().range(.."inboxes")).await,
        [3, 5, 6, 2]
    );
    assert_eq!(
        found(&database, by().range("inboxes"..="sent")).await,
        [4, 1]
    );
    assert_eq!(found(&database, by().range("t"..)).await, NONE);
    assert_eq!(found(&database, by().range("b".."a")).await, NONE);
    assert_eq!(found(&database, by().limit(0)).await, NONE);
    assert_eq!(found(&database, by().limit(100)).await.len(), 6);
}

async fn a_long_query_has_every_record_once() {
    let database = open(&new_name(), notes()).await;
    let mut transaction = Transaction::new();

    // Many of each date, so that a part of what is read ends among records with the same one.
    for id in 0..1200 {
        transaction = transaction.put("notes", note(id, "inbox", id % 3));
    }

    database.commit(transaction).await.expect("they are kept");

    let all: Vec<i64> = (0..1200).collect();
    let mut by_date = all.clone();

    by_date.sort_by_key(|id| id % 3);

    let by = || Query::by("by_folder");

    assert_eq!(found(&database, Query::all()).await, all);
    assert_eq!(found(&database, by()).await, by_date);
    assert_eq!(found(&database, by().limit(700)).await, by_date[..700]);
    assert_eq!(
        found(&database, by().at(("inbox", 1))).await,
        by_date[400..800]
    );

    by_date.reverse();

    assert_eq!(found(&database, by().descending()).await, by_date);
    assert_eq!(
        found(&database, by().descending().limit(700)).await,
        by_date[..700]
    );
}

async fn an_index_follows_its_records() {
    let database = open(&new_name(), notes()).await;
    let inbox = || Query::by("by_folder").at("inbox");

    database.put("notes", note(1, "inbox", 1)).await.unwrap();
    database.put("notes", note(2, "inbox", 2)).await.unwrap();
    assert_eq!(found(&database, inbox()).await, [1, 2]);

    database.put("notes", note(1, "sent", 1)).await.unwrap();
    assert_eq!(found(&database, inbox()).await, [2]);

    database.delete("notes", 2).await.unwrap();
    assert_eq!(found(&database, inbox()).await, NONE);
}

async fn a_transaction_that_fails_changes_nothing() {
    let database = open(&new_name(), notes()).await;

    database.put("notes", note(1, "inbox", 1)).await.unwrap();

    let failed = database
        .commit(
            Transaction::new()
                .put("notes", note(2, "inbox", 2))
                .delete("notes", 1)
                .update("notes", 1, |note| {
                    assert_eq!(note, None);

                    Err(Error::platform("the app changed its mind"))
                })
                .put("notes", note(3, "inbox", 3)),
        )
        .await;

    // The app gets its own error back.
    assert_eq!(
        failed,
        Err(DatabaseError::Failed(Error::platform(
            "the app changed its mind"
        )))
    );
    assert_eq!(found(&database, Query::all()).await, [1]);

    // One whose key was changed fails as well.
    let moved =
        Transaction::new().update("notes", 1, |note| Ok(note.map(|note| note.with("id", 4))));

    assert!(database.commit(moved).await.is_err());
    assert_eq!(found(&database, Query::all()).await, [1]);
}

async fn changes_of_a_transaction_see_those_before_them() {
    let database = open(&new_name(), notes()).await;
    let add = |note: Option<Record>| {
        let note = note.unwrap_or_else(|| note_without_visits(1));
        let visits: i64 = note.require("visits")?;

        Ok(Some(note.with("visits", visits + 1)))
    };
    let transaction = Transaction::new()
        .update("notes", 1, add)
        .update("notes", 1, add)
        .put("notes", note(2, "inbox", 2))
        .update("notes", 2, |_| Ok(None))
        .update("notes", 3, |_| Ok(None));

    assert_eq!(database.commit(transaction).await, Ok(()));

    let note = database.get("notes", 1).await.unwrap().unwrap();

    assert_eq!(note.require("visits"), Ok(2));
    assert_eq!(found(&database, Query::all()).await, [1]);
    assert_eq!(database.commit(Transaction::new()).await, Ok(()));
}

fn note_without_visits(id: i64) -> Record {
    note(id, "inbox", 1).with("visits", 0)
}

async fn a_database_is_there_when_it_is_opened_again() {
    let name = new_name();
    let database = open(&name, notes()).await;

    database.put("notes", note(1, "inbox", 1)).await.unwrap();
    drop(database);

    let database = open(&name, notes()).await;

    assert_eq!(found(&database, Query::by("by_folder")).await, [1]);

    // Two that are open at a time see what the other did, and one of another name does not.
    let second = open(&name.to_uppercase(), notes()).await;

    assert!(database == database.clone() && database != second);

    second.put("notes", note(2, "inbox", 2)).await.unwrap();
    assert_eq!(found(&database, Query::all()).await, [1, 2]);
    assert_eq!(
        found(&open(&new_name(), notes()).await, Query::all()).await,
        NONE
    );
}

async fn an_upgrade_over_several_versions_keeps_the_records() {
    let name = new_name();
    let first = || Schema::new(|first| first.add_table("notes", "id"));
    let database = open(&name, first()).await;
    let mut transaction = Transaction::new();

    // More than are changed at a time.
    for id in 0..450 {
        transaction = transaction.put("notes", note(id, "inbox", 1000 - id));
    }

    database.commit(transaction).await.unwrap();
    drop(database);

    let last = first()
        .then(|second| {
            second.add_table("folders", "name");
            second.add_index("notes", "by_date", ["date"]);
            second.add_index("notes", "by_folder", ["folder"]);
        })
        .then(|third| {
            third.change("notes", |note| {
                let date: i64 = note.require("date")?;

                Ok(note.with("date", date * 2))
            });
            third.remove_index("notes", "by_folder");
        })
        .then(|fourth| fourth.remove_table("folders"));

    assert_eq!(last.version(), 4);

    let database = open(&name, last).await;
    let latest = Query::by("by_date").descending().limit(2);

    assert_eq!(found(&database, latest).await, [0, 1]);
    assert_eq!(
        found(&database, Query::by("by_date").at(2000 - 2 * 449)).await,
        [449]
    );
    assert_eq!(database.count("notes", Query::by("by_date")).await, Ok(450));
}

async fn an_upgrade_that_fails_leaves_the_database_as_it_was() {
    let name = new_name();
    let database = open(&name, notes()).await;

    database.put("notes", note(1, "inbox", 1)).await.unwrap();
    database.put("notes", note(2, "inbox", 2)).await.unwrap();
    drop(database);

    let failing = notes()
        .then(|second| {
            second.add_table("folders", "name");
            second.change("notes", |note| Ok(note.with("date", 100)));
        })
        .then(|third| {
            third.change("notes", |note| match note.require::<i64>("id")? {
                2 => Err(Error::platform("the second cannot be changed")),
                _ => Ok(note),
            });
        });

    assert_eq!(
        self::database(&name, failing).await.err(),
        Some(DatabaseError::Failed(Error::platform(
            "the second cannot be changed"
        )))
    );

    // It is still one of the first version, with the records of it.
    let database = open(&name, notes()).await;

    assert_eq!(
        database.get("notes", 1).await,
        Ok(Some(note(1, "inbox", 1)))
    );
    assert_eq!(found(&database, Query::all()).await, [1, 2]);
}

async fn a_later_version_is_not_opened_and_ends_an_earlier_one() {
    let name = new_name();
    let earlier = open(&name, notes()).await;

    earlier.put("notes", note(1, "inbox", 1)).await.unwrap();

    // As another tab, or another copy of the app, does while this one is open.
    let later = open(
        &name,
        notes().then(|second| second.add_table("folders", "name")),
    )
    .await;

    assert_eq!(
        earlier.put("notes", note(2, "inbox", 2)).await,
        Err(DatabaseError::Outdated)
    );
    assert_eq!(earlier.get("notes", 1).await, Err(DatabaseError::Outdated));
    // Also where there is nothing to ask of it.
    assert_eq!(
        earlier.commit(Transaction::new()).await,
        Err(DatabaseError::Outdated)
    );
    assert_eq!(
        earlier.query("notes", Query::all().limit(0)).await,
        Err(DatabaseError::Outdated)
    );
    assert_eq!(
        earlier.count("notes", Query::all().range("b".."a")).await,
        Err(DatabaseError::Outdated)
    );
    assert_eq!(found(&later, Query::all()).await, [1]);
    drop(later);

    assert_eq!(
        self::database(&name, notes()).await.err(),
        Some(DatabaseError::Outdated)
    );
}

async fn calls_are_carried_out_in_their_order() {
    let database = open(&new_name(), notes()).await;
    // None is awaited before the next is made.
    let writes: Vec<_> = (1..=20)
        .map(|date| database.put("notes", note(1, "inbox", date)))
        .collect();
    let last = database.get("notes", 1);

    assert_eq!(last.await, Ok(Some(note(1, "inbox", 20))));

    for write in writes {
        assert_eq!(write.await, Ok(()));
    }
}

async fn mistakes_of_the_app_are_usage_errors() {
    let database = open(&new_name(), notes()).await;
    let is_usage = |error: Option<DatabaseError>| {
        assert!(
            matches!(&error, Some(DatabaseError::Failed(error)) if error.kind() == ErrorKind::Usage),
            "{error:?}"
        );
    };

    is_usage(database.get("mail", 1).await.err());
    is_usage(database.query("notes", Query::by("by_mail")).await.err());
    is_usage(database.put("notes", Record::new()).await.err());
    is_usage(database.get("notes", f64::NAN).await.err());
    is_usage(database.get("notes", Key::of([])).await.err());
    is_usage(database.delete("notes", Key::of([])).await.err());
    is_usage(self::database("no name", notes()).await.err());
    is_usage(
        self::database(&new_name(), Schema::new(|v| v.add_index("a", "b", ["c"])))
            .await
            .err(),
    );

    assert_eq!(
        database.get("notes", Key::of([1.into(), 2.into()])).await,
        Ok(None)
    );
}
