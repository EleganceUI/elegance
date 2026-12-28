//! Values that are kept in memory: those of the session on a desktop, and those of a test.

use super::{AppId, KeyValues, Value};
use elg_core::Result;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard};

/// The values of apps, for as long as this is there. Nothing is written anywhere.
#[derive(Default)]
pub struct MemoryValues {
    apps: Mutex<HashMap<AppId, BTreeMap<String, Value>>>,
}

impl MemoryValues {
    /// Forgets the values of every app.
    pub fn forget_all(&self) {
        self.lock().clear();
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<AppId, BTreeMap<String, Value>>> {
        self.apps.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl KeyValues for MemoryValues {
    fn get(&self, app: &AppId, key: &str) -> Result<Option<Value>> {
        let apps = self.lock();

        Ok(apps.get(app).and_then(|values| values.get(key)).cloned())
    }

    fn set(&self, app: &AppId, key: &str, value: &Value) -> Result<()> {
        self.lock()
            .entry(app.clone())
            .or_default()
            .insert(key.to_owned(), value.clone());

        Ok(())
    }

    fn remove(&self, app: &AppId, key: &str) -> Result<()> {
        if let Some(values) = self.lock().get_mut(app) {
            values.remove(key);
        }

        Ok(())
    }

    fn keys(&self, app: &AppId) -> Result<Vec<String>> {
        let apps = self.lock();

        Ok(apps
            .get(app)
            .map(|values| values.keys().cloned().collect())
            .unwrap_or_default())
    }

    fn clear(&self, app: &AppId) -> Result<()> {
        self.lock().remove(app);

        Ok(())
    }
}
