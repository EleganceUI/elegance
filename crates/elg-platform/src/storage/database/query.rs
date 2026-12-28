//! Which records are meant.

use super::schema::Table;
use super::{DatabaseError, Key, Scan};
use elg_core::Error;
use std::ops::{Bound, RangeBounds};

/// Records of a table: all of them or those in a range, in the order of the key of the table or of an index.
///
/// ```
/// # use elg_platform::storage::database::Query;
/// // The ten latest notes of a folder, by an index of the folder and the date.
/// let latest = Query::by("by_folder").at("inbox").descending().limit(10);
/// // Those of a time, by an index of the date.
/// let march = Query::by("by_date").range(1_772_323_200..1_775_001_600);
/// ```
#[derive(Debug, Clone)]
pub struct Query {
    index: Option<String>,
    from: Bound<Key>,
    to: Bound<Key>,
    descending: bool,
    limit: Option<u32>,
}

impl Query {
    /// All records, by the key of the table.
    pub fn all() -> Self {
        Self {
            index: None,
            from: Bound::Unbounded,
            to: Bound::Unbounded,
            descending: false,
            limit: None,
        }
    }

    /// All records that `index` has, by it. Those that it has the same values of are by the key of the table.
    pub fn by(index: &str) -> Self {
        Self {
            index: Some(index.to_owned()),
            ..Self::all()
        }
    }

    /// Those with this key. Of an index with several fields it can be the first of them alone.
    pub fn at(self, key: impl Into<Key>) -> Self {
        let key = key.into();

        Self {
            from: Bound::Included(key.clone()),
            to: Bound::Included(key),
            ..self
        }
    }

    /// Those with a key in `range`, in place of an earlier one. A key of the first fields of an index alone stands for
    /// all that begin with it: `..="b"` has them, and `.."b"` has not.
    pub fn range<K: Into<Key> + Clone>(self, range: impl RangeBounds<K>) -> Self {
        let bound = |bound: Bound<&K>| bound.map(|key| key.clone().into());

        Self {
            from: bound(range.start_bound()),
            to: bound(range.end_bound()),
            ..self
        }
    }

    /// The last of them first.
    pub fn descending(self) -> Self {
        Self {
            descending: true,
            ..self
        }
    }

    /// At most `limit` of them, the first in the order of the query.
    pub fn limit(self, limit: u32) -> Self {
        Self {
            limit: Some(limit),
            ..self
        }
    }

    pub(super) fn most(&self) -> Option<u32> {
        self.limit
    }

    /// What a backend is asked for, or none where no key can be in the range.
    pub(super) fn into_scan(
        self,
        name: &str,
        table: &Table,
    ) -> Result<Option<Scan>, DatabaseError> {
        if let Some(index) = &self.index
            && !table.has_index(index)
        {
            return Err(Error::usage(format!("{name:?} has no index {index:?}")).into());
        }

        let from = match self.from {
            Bound::Unbounded => None,
            Bound::Included(key) => Some(key.to_bytes()?),
            Bound::Excluded(key) => Some(key.end_to_bytes()?),
        };
        let to = match self.to {
            Bound::Unbounded => None,
            Bound::Included(key) => Some(key.end_to_bytes()?),
            Bound::Excluded(key) => Some(key.to_bytes()?),
        };
        let nothing =
            self.limit == Some(0) || matches!((&from, &to), (Some(from), Some(to)) if from >= to);

        Ok((!nothing).then(|| Scan {
            table: name.to_owned(),
            index: self.index,
            from,
            to,
            descending: self.descending,
            limit: self.limit,
        }))
    }
}
