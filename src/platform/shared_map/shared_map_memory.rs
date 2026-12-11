//! A `HashMap` that lives in this process and can be shared across tasks.
//!
//! The in-process counterpart to the Redis backend, with the same surface and
//! the same semantics wherever they can be had without a server. Entries are
//! held as the same JSON bytes Redis would store, so a value written here reads
//! back exactly as it would there — including a mistyped read being an error
//! rather than a miss.
//!
//! What "shared" means is the one thing that necessarily narrows: two handles
//! opened on the same name see the same map, but only within one process.
//! Nothing outside it can see the entries, and nothing outside it can be woken
//! by [`publish`]. Use this where a single process owns the state — tests,
//! local runs, single-node deployments — and the Redis backend where it does not.
//!
//! [`publish`]: SharedMap::publish

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::Weak;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use anyhow::Result;
use parking_lot::Mutex;
use parking_lot::RwLock;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::mpsc::unbounded_channel;

use super::MemorySubscriber;
use super::codec::decode;
use super::codec::encode;

/// Every live map in this process, by name.
///
/// This is what makes two handles on one name the same map, the way two Redis
/// clients on one hash name are. The references are weak so a map lasts exactly
/// as long as the handles to it, rather than until the process ends.
static MAPS: LazyLock<Mutex<HashMap<String, Weak<MapState>>>> =
  LazyLock::new(|| Mutex::new(HashMap::new()));

/// Every local listener on one topic, keyed by subscriber id.
type Listeners = HashMap<u64, UnboundedSender<Vec<u8>>>;

/// The map itself, plus its topics: the part every handle shares.
pub(super) struct MapState {
  name: String,
  entries: RwLock<HashMap<String, Vec<u8>>>,
  topics: Mutex<HashMap<String, Listeners>>,
  next_id: AtomicU64,
}

impl Drop for MapState {
  fn drop(&mut self) {
    let mut maps = MAPS.lock();

    // Only if the registry still points at *this* map. Between the last
    // handle dropping and this running, another `open` on the same name can
    // have found the weak reference dead and put a fresh map in its place;
    // that one is alive and must not be evicted.
    if maps
      .get(&self.name)
      .is_some_and(|it| it.strong_count() == 0)
    {
      maps.remove(&self.name);
    }
  }
}

/// A map shared between the tasks of one process.
///
/// Cloning is cheap: clones share one map, so a single instance can sit in
/// application state and be used from many tasks at once.
#[derive(Clone)]
pub struct SharedMap {
  state: Arc<MapState>,
}

#[expect(
  clippy::unused_async,
  clippy::unused_async_trait_impl,
  reason = "same async surface as the Redis backend"
)]
impl SharedMap {
  /// Open the map called `name` in this process.
  ///
  /// The map does not need to exist; opening a name that nothing else holds
  /// creates an empty map, and opening one that is already open joins it.
  /// A map lives as long as the handles to it: once the last one is dropped
  /// the entries are gone, and opening the name again starts over.
  pub async fn open(name: impl Into<String>) -> Result<Self> {
    let name = name.into();
    let mut maps = MAPS.lock();

    if let Some(state) = maps.get(&name).and_then(Weak::upgrade) {
      return Ok(Self { state });
    }

    let state = Arc::new(MapState {
      name: name.clone(),
      entries: RwLock::new(HashMap::new()),
      topics: Mutex::new(HashMap::new()),
      next_id: AtomicU64::new(0),
    });

    maps.insert(name, Arc::downgrade(&state));
    Ok(Self { state })
  }

  /// The name this map is stored under.
  #[cfg_attr(not(test), expect(dead_code, reason = "no caller outside tests yet"))]
  pub fn name(&self) -> &str {
    &self.state.name
  }

  /// Store `value` under `key`, replacing any existing entry.
  pub async fn insert<V>(
    &self,
    key: &str,
    value: &V,
  ) -> Result<()>
  where
    V: Serialize + ?Sized,
  {
    let payload = encode(key, value)?;
    self.state.entries.write().insert(key.to_owned(), payload);
    Ok(())
  }

  /// Store `value` only if `key` is absent. Returns whether it was written.
  ///
  /// Useful for claiming ownership of an entry: exactly one of several tasks
  /// racing to insert the same key gets `true`.
  #[cfg_attr(not(test), expect(dead_code, reason = "no caller outside tests yet"))]
  pub async fn insert_if_absent<V>(
    &self,
    key: &str,
    value: &V,
  ) -> Result<bool>
  where
    V: Serialize + ?Sized,
  {
    let payload = encode(key, value)?;
    let mut entries = self.state.entries.write();

    if entries.contains_key(key) {
      return Ok(false);
    }

    entries.insert(key.to_owned(), payload);
    Ok(true)
  }

  /// Fetch and decode the entry at `key`, or `None` if it is absent.
  ///
  /// A stored value that does not decode into `V` is an error rather than a
  /// miss, so a type mismatch surfaces instead of looking like an empty slot.
  pub async fn get<V: DeserializeOwned>(
    &self,
    key: &str,
  ) -> Result<Option<V>> {
    self
      .state
      .entries
      .read()
      .get(key)
      .map(|bytes| decode(key, bytes))
      .transpose()
  }

  /// Read the entry at `key`, apply `f`, and write the result back, without
  /// losing a concurrent write from another task.
  ///
  /// `f` receives `None` when the key is absent, and must return the value to
  /// store. Keep it free of side effects: it runs while the map is locked, so
  /// the read and the write cannot be interleaved with anyone else's.
  ///
  /// Unlike the Redis backend this needs no retry loop, and so `f` is called
  /// exactly once. There the read and the write are separate round-trips that
  /// another process can slip between, and the compare-and-swap that closes
  /// that gap is what can fail; here they are one critical section.
  ///
  /// ```ignore
  /// map.update("hits", |current: Option<u64>| current.unwrap_or(0) + 1).await?;
  /// ```
  pub async fn update<V, F>(
    &self,
    key: &str,
    mut f: F,
  ) -> Result<()>
  where
    V: Serialize + DeserializeOwned,
    F: FnMut(Option<V>) -> V,
  {
    let mut entries = self.state.entries.write();

    let current = entries
      .get(key)
      .map(|bytes| decode(key, bytes))
      .transpose()?;

    let next = f(current);

    // Encode before writing, so a value that cannot be serialized leaves
    // the entry as it was rather than half-applying the update.
    let payload = encode(key, &next)?;
    entries.insert(key.to_owned(), payload);

    Ok(())
  }

  /// Remove `key`. Returns whether it was there.
  pub async fn remove(
    &self,
    key: &str,
  ) -> Result<bool> {
    Ok(self.state.entries.write().remove(key).is_some())
  }

  /// Whether `key` has an entry. Cheaper than `get` when the value is unused.
  #[cfg_attr(not(test), expect(dead_code, reason = "no caller outside tests yet"))]
  pub async fn contains_key(
    &self,
    key: &str,
  ) -> Result<bool> {
    Ok(self.state.entries.read().contains_key(key))
  }

  /// Remove every entry.
  #[cfg_attr(not(test), expect(dead_code, reason = "no caller outside tests yet"))]
  pub async fn clear(&self) -> Result<()> {
    self.state.entries.write().clear();
    Ok(())
  }

  /// Send `message` to every subscriber of `topic` on this map.
  ///
  /// Returns how many subscribers it reached; `0` means nobody was listening.
  /// Delivery is fire-and-forget: the message is not stored, not replayed,
  /// and a subscriber that arrives afterwards will never see it. Pair it with
  /// the map itself when a late joiner has to catch up.
  pub async fn publish<M>(
    &self,
    topic: &str,
    message: &M,
  ) -> Result<usize>
  where
    M: Serialize + ?Sized,
  {
    let payload = encode(topic, message)?;
    let mut topics = self.state.topics.lock();

    let Some(listeners) = topics.get_mut(topic) else {
      return Ok(0);
    };

    // A listener whose subscriber has been dropped is pruned here rather
    // than counted, so the reported figure is who actually received it.
    listeners.retain(|_, tx| tx.send(payload.clone()).is_ok());
    let received = listeners.len();

    if received == 0 {
      topics.remove(topic);
    }

    Ok(received)
  }

  /// Receive messages published to `topic`, by this task or any other.
  ///
  /// The subscription is live by the time this returns, so a `publish` that
  /// happens after it will be delivered — including one from this handle,
  /// since a publisher's own subscribers are not skipped. Drop the
  /// [`MemorySubscriber`] to unsubscribe.
  pub async fn subscribe<M: DeserializeOwned>(
    &self,
    topic: &str,
  ) -> Result<MemorySubscriber<M>> {
    let id = self.state.next_id.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = unbounded_channel();

    self
      .state
      .topics
      .lock()
      .entry(topic.to_owned())
      .or_default()
      .insert(id, tx);

    Ok(MemorySubscriber::new(
      Arc::downgrade(&self.state),
      topic.to_owned(),
      id,
      rx,
    ))
  }
}

impl MapState {
  /// Forget one listener, and the topic with it once it has none left.
  pub(super) fn unsubscribe(
    &self,
    topic: &str,
    id: u64,
  ) {
    let mut topics = self.topics.lock();

    let Some(listeners) = topics.get_mut(topic) else {
      return;
    };

    listeners.remove(&id);
    if listeners.is_empty() {
      topics.remove(topic);
    }
  }
}
