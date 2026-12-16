use std::collections::BTreeMap;
use std::sync::Arc;

use parking_lot::Mutex;
use sqlx::AnyPool;

/// Items a session (one run of a workflow) reads and writes, in memory. Clones share the same items, so a script's bindings and
/// the run see one store.
#[derive(Clone, Debug, Default)]
pub struct SessionStorage(Arc<Mutex<BTreeMap<String, String>>>);

impl SessionStorage {
  /// The value saved under `key`, if any.
  pub fn get_item(
    &self,
    key: &str,
  ) -> Option<String> {
    self.0.lock().get(key).cloned()
  }

  /// Saves `value` under `key`, replacing what was there.
  pub fn set_item(
    &self,
    key: String,
    value: String,
  ) {
    self.0.lock().insert(key, value);
  }

  /// Removes what is saved under `key`.
  pub fn remove_item(
    &self,
    key: &str,
  ) {
    self.0.lock().remove(key);
  }

  /// Removes every item.
  pub fn clear(&self) {
    self.0.lock().clear();
  }
}

/// A workflow's items, kept in the database. Every read and write goes to the database, so runs of
/// the workflow see each other's writes.
#[derive(Clone, Debug)]
pub struct LocalStorage {
  pub(super) db: AnyPool,
  pub(super) workflow_id: String,
}

impl LocalStorage {
  /// The items of workflow `workflow_id` in `db`.
  #[must_use]
  pub fn new(
    db: AnyPool,
    workflow_id: String,
  ) -> Self {
    Self { db, workflow_id }
  }
}
