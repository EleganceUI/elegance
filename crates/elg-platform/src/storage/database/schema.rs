//! The tables of a database, and how it got them.

use super::{Alteration, DatabaseError, Key, Record, Row, Upgrade};
use elg_core::{Error, Result};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The longest name of a database, a table or an index, in bytes.
const MAX_NAME_BYTES: usize = 64;

/// The versions that a database has had, from the first to the one that the app uses. Each says what it changes in the
/// one before it, so that a database of any of them can be brought to the last.
///
/// ```
/// # use elg_platform::storage::database::Schema;
/// let schema = Schema::new(|first| {
///     first.add_table("notes", "id");
///     first.add_index("notes", "by_date", ["date"]);
/// })
/// // What the second version of the app needed.
/// .then(|second| {
///     second.change("notes", |note| Ok(note.with("pinned", false)));
///     second.add_index("notes", "by_folder", ["folder", "date"]);
/// });
///
/// assert_eq!(schema.version(), 2);
/// ```
///
/// Once an app that has a version was given to people, leave that version as it is and add another.
#[derive(Clone)]
pub struct Schema {
    upgrade: Upgrade,
    /// The tables of the last version.
    tables: Tables,
    /// The first mistake, which opening the database answers with.
    mistake: Option<Error>,
}

pub(super) type Tables = BTreeMap<String, Table>;

/// What a table has to know to make a row of a record.
#[derive(Debug, Clone)]
pub(super) struct Table {
    /// The field that a record is known by.
    key: String,
    /// The fields of each index.
    indexes: BTreeMap<String, Vec<String>>,
}

/// One version of a [`Schema`], and what it changes in the one before it, in the order of the calls.
pub struct Version<'a> {
    schema: &'a mut Schema,
    alterations: Vec<Alteration>,
    /// The tables that this version made, which have no records.
    made: Vec<String>,
}

impl Schema {
    /// The first version, which `first` makes the tables of.
    pub fn new(first: impl FnOnce(&mut Version<'_>)) -> Self {
        let nothing = Self {
            upgrade: Upgrade::default(),
            tables: Tables::new(),
            mistake: None,
        };

        nothing.then(first)
    }

    /// The version after this one, with what `next` changes.
    pub fn then(mut self, next: impl FnOnce(&mut Version<'_>)) -> Self {
        let mut version = Version {
            schema: &mut self,
            alterations: Vec::new(),
            made: Vec::new(),
        };

        next(&mut version);

        let alterations = version.alterations;

        self.upgrade.versions.push(alterations);

        self
    }

    /// How many versions there are, which is the number of the last.
    pub fn version(&self) -> u32 {
        self.upgrade.version()
    }

    /// The way to the last version and its tables, or the first mistake in them.
    pub(super) fn into_parts(self) -> Result<(Upgrade, Tables)> {
        match self.mistake {
            Some(mistake) => Err(mistake),
            None => Ok((self.upgrade, self.tables)),
        }
    }
}

impl Version<'_> {
    /// Makes the table `name`, whose records are known by their field `key`: each has a value in it that no other has.
    ///
    /// The names of tables and indexes have letters, digits and `_`, and at most 64 of them.
    pub fn add_table(&mut self, name: &str, key: &str) {
        let known = self.schema.tables.keys().any(|known| same(known, name));

        if !self.check_name(name) || self.mistake_if(known, || format!("there is a table {name:?}"))
        {
            return;
        }

        let table = Table {
            key: key.to_owned(),
            indexes: BTreeMap::new(),
        };

        self.schema.tables.insert(name.to_owned(), table);
        self.made.push(name.to_owned());
        self.alterations.push(Alteration::AddTable(name.to_owned()));
    }

    /// Removes the table `name` with all its records.
    pub fn remove_table(&mut self, name: &str) {
        if self.schema.tables.remove(name).is_none() {
            self.no_table(name);
            return;
        }

        self.made.retain(|made| made != name);
        self.alterations
            .push(Alteration::RemoveTable(name.to_owned()));
    }

    /// Makes the index `name` of `table`, by which its records are found and sorted by `fields`, the first of them
    /// first. A record that does not have all of them is not in the index, and several can have the same values.
    pub fn add_index<'f>(
        &mut self,
        table: &str,
        name: &str,
        fields: impl IntoIterator<Item = &'f str>,
    ) {
        let fields: Vec<String> = fields.into_iter().map(str::to_owned).collect();

        if !self.check_name(name)
            || self.mistake_if(fields.is_empty(), || {
                format!("the index {name:?} has no field")
            })
        {
            return;
        }

        let Some(shape) = self.schema.tables.get_mut(table) else {
            self.no_table(table);
            return;
        };

        if shape.indexes.keys().any(|known| same(known, name)) {
            self.mistake_if(true, || format!("{table:?} has an index {name:?}"));
            return;
        }

        shape.indexes.insert(name.to_owned(), fields);

        let shape = shape.clone();

        self.alterations.push(Alteration::AddIndex {
            table: table.to_owned(),
            index: name.to_owned(),
        });

        // The records that are there are put into it.
        if !self.made.iter().any(|made| made == table) {
            self.alterations.push(Alteration::Rewrite {
                table: table.to_owned(),
                rewrite: Arc::new(move |record| shape.row(&record)),
            });
        }
    }

    /// Removes the index `name` of `table`. The records stay.
    pub fn remove_index(&mut self, table: &str, name: &str) {
        let known = self
            .schema
            .tables
            .get_mut(table)
            .and_then(|table| table.indexes.remove(name));

        if self.mistake_if(known.is_none(), || {
            format!("there is no index {name:?} of a table {table:?}")
        }) {
            return;
        }

        self.alterations.push(Alteration::RemoveIndex {
            table: table.to_owned(),
            index: name.to_owned(),
        });
    }

    /// Puts what `change` makes of it in the place of every record of `table`. The key of a record stays the same. An
    /// error ends the upgrade, and leaves the database as it was before it.
    ///
    /// `change` takes no time for anything else: it runs inside a transaction, on another thread where there is one.
    pub fn change(
        &mut self,
        table: &str,
        change: impl Fn(Record) -> Result<Record> + Send + Sync + 'static,
    ) {
        let Some(shape) = self.schema.tables.get(table).cloned() else {
            self.no_table(table);
            return;
        };

        self.alterations.push(Alteration::Rewrite {
            table: table.to_owned(),
            rewrite: Arc::new(move |record| {
                let key = shape.key_of(&record)?;
                let row = shape.row(&change(record)?)?;

                same_key(&key, &row)?;

                Ok(row)
            }),
        });
    }

    fn no_table(&mut self, name: &str) {
        self.mistake_if(true, || format!("there is no table {name:?}"));
    }

    fn check_name(&mut self, name: &str) -> bool {
        !self.mistake_if(!is_name(name), || {
            format!("{name:?} is no name: it has letters, digits and '_', and at most 64 of them")
        })
    }

    /// Keeps the first mistake, with the number of this version, and says whether there was one.
    fn mistake_if(&mut self, wrong: bool, what: impl FnOnce() -> String) -> bool {
        if wrong && self.schema.mistake.is_none() {
            let version = self.schema.version() + 1;

            self.schema.mistake = Some(Error::usage(format!(
                "version {version} of the schema: {}",
                what()
            )));
        }

        wrong
    }
}

impl Table {
    pub(super) fn has_index(&self, name: &str) -> bool {
        self.indexes.contains_key(name)
    }

    fn key_of(&self, record: &Record) -> std::result::Result<Vec<u8>, DatabaseError> {
        let key = record.value(&self.key).cloned().ok_or_else(|| {
            Error::usage(format!(
                "the record has no field {:?}, which is the key of its table",
                self.key
            ))
        })?;

        Ok(Key::of([key]).to_bytes()?)
    }

    /// The row of `record`, with its key in each index that it is in.
    pub(super) fn row(&self, record: &Record) -> std::result::Result<Row, DatabaseError> {
        let mut indexes = Vec::with_capacity(self.indexes.len());

        for (name, fields) in &self.indexes {
            let values: Option<Vec<_>> = fields
                .iter()
                .map(|field| record.value(field).cloned())
                .collect();
            let key = values
                .map(|values| Key::of(values).to_bytes())
                .transpose()?;

            indexes.push((name.clone(), key));
        }

        Ok(Row {
            key: self.key_of(record)?,
            record: record.to_bytes()?,
            indexes,
        })
    }
}

/// Checks that `row` is still that of `key`.
pub(super) fn same_key(key: &[u8], row: &Row) -> std::result::Result<(), DatabaseError> {
    if row.key == key {
        return Ok(());
    }

    Err(
        Error::usage("a change of a record cannot change its key: remove it and put another")
            .into(),
    )
}

pub(super) fn is_name(name: &str) -> bool {
    (1..=MAX_NAME_BYTES).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// SQLite does not tell names apart by upper and lower case.
fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mistake(schema: Schema) -> String {
        schema.into_parts().err().unwrap().message().to_owned()
    }

    #[test]
    fn a_mistake_is_told_with_the_version_that_has_it() {
        let notes = || Schema::new(|first| first.add_table("notes", "id"));

        assert!(notes().into_parts().is_ok());
        assert!(mistake(notes().then(|v| v.add_table("Notes", "id"))).starts_with("version 2"));
        assert!(mistake(notes().then(|v| v.add_index("note", "a", ["a"]))).contains("\"note\""));
        assert!(mistake(notes().then(|v| v.add_index("notes", "a", []))).contains("no field"));
        assert!(mistake(notes().then(|v| v.remove_index("notes", "a"))).contains("\"a\""));
        assert!(mistake(notes().then(|v| v.remove_table("mail"))).contains("\"mail\""));
        assert!(mistake(notes().then(|v| v.change("mail", Ok))).contains("\"mail\""));

        for name in ["", "a b", "a\"b", "ü", &"a".repeat(65)] {
            assert!(mistake(Schema::new(|v| v.add_table(name, "id"))).contains("no name"));
        }
    }

    #[test]
    fn a_record_is_in_the_indexes_that_it_has_all_fields_of() {
        let (_, tables) = Schema::new(|first| {
            first.add_table("notes", "id");
            first.add_index("notes", "by_date", ["date"]);
            first.add_index("notes", "by_folder", ["folder", "date"]);
        })
        .into_parts()
        .unwrap();
        let row = tables["notes"]
            .row(&Record::new().with("id", 1).with("date", 5))
            .unwrap();

        assert_eq!(row.key, Key::from(1).to_bytes().unwrap());
        assert_eq!(
            row.indexes,
            [
                ("by_date".to_owned(), Some(Key::from(5).to_bytes().unwrap())),
                ("by_folder".to_owned(), None),
            ]
        );
        assert!(tables["notes"].row(&Record::new()).is_err());
    }
}
