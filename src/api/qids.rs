//! Cache of X's GraphQL query ids and their feature switches.
//!
//! The id is a content hash that changes with every web build, and each
//! operation also ships its own `features` object, so the client reads both
//! from `fa0311/twitter-openapi` and keeps them: once in memory (with a TTL,
//! because the disk copy can be older than the current build) and once on disk
//! for the next process. A request 404s when its id is stale, which
//! invalidates the cache and allows one refetch.
//!
//! Fallback order for an operation: memory, then the on-disk copy, then a
//! single fetch of the table per process, then the ids and feature sets
//! compiled into the client.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use log::debug;
use parking_lot::Mutex;
use serde_json::{Value, json};

/// How long an installed table stays fresh, i.e. when it is worth fetching
/// again at the next process start. X rotates ids on the order of days.
pub(crate) const MEMORY_TTL_SECS: u64 = 6 * 60 * 60;

/// How long the on-disk copy is trusted; older than this it is ignored and a
/// fetch happens instead.
const DISK_TTL_SECS: u64 = 24 * 60 * 60;

/// Minimum wait after an attempt before an invalidated cache may refetch, so a
/// burst of failing requests cannot turn into a burst of fetches.
const RETRY_SECS: u64 = 60;

/// Seconds since the Unix epoch, or 0 when the clock is before it.
pub(crate) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// The on-disk location: `cache/queryids.json` in the app's data directory.
pub(crate) fn cache_path() -> PathBuf {
    crate::paths::data_path("cache").join("queryids.json")
}

/// In-memory query-id cache with an on-disk copy behind it.
pub(crate) struct QueryIdCache {
    ttl: u64,
    path: Option<PathBuf>,
    state: Mutex<State>,
}

/// What one table provides for the client: ids and feature switches by
/// operation.
#[derive(Debug, Default)]
struct Entries {
    ids: HashMap<String, String>,
    features: HashMap<String, Value>,
}

#[derive(Default)]
struct State {
    entries: Entries,
    /// When the installed table was fetched or read from disk.
    fetched_at: Option<u64>,
    /// When this process last fetched the table (successfully or not).
    attempted_at: Option<u64>,
    /// A 404 or invalid-query error asked for a refetch.
    invalidated: bool,
    /// The on-disk copy has been looked at; it is read at most once.
    disk_read: bool,
}

impl QueryIdCache {
    /// A cache with the given freshness window and optional disk path.
    pub(crate) fn new(ttl: u64, path: Option<PathBuf>) -> Self {
        Self {
            ttl,
            path,
            state: Mutex::new(State::default()),
        }
    }

    /// The known id for an operation, if any.
    pub(crate) fn get(&self, op: &str) -> Option<String> {
        self.state.lock().entries.ids.get(op).cloned()
    }

    /// The feature switches the table carries for an operation, if any.
    pub(crate) fn features(&self, op: &str) -> Option<Value> {
        self.state.lock().entries.features.get(op).cloned()
    }

    /// Whether the installed table is recent enough to skip a fetch.
    pub(crate) fn is_fresh(&self, now: u64) -> bool {
        self.state
            .lock()
            .fetched_at
            .is_some_and(|fetched_at| now.saturating_sub(fetched_at) < self.ttl)
    }

    /// Whether the process may fetch the table now: once per process, and
    /// after an invalidation at most once per retry window.
    pub(crate) fn may_fetch(&self, now: u64) -> bool {
        let state = self.state.lock();
        match state.attempted_at {
            Some(attempted_at) => {
                state.invalidated && now.saturating_sub(attempted_at) >= RETRY_SECS
            }
            None => true,
        }
    }

    /// Installs a fetched table: every operation it lists becomes the current
    /// id and features, the table counts as fresh and the disk copy is
    /// rewritten.
    ///
    /// The id each operation was compiled with wins over the table's, so a
    /// fetched (or tampered) table cannot redirect an operation the build
    /// already knows.
    pub(crate) fn install(&self, table: &Value, now: u64) {
        let mut entries = table_entries(table);
        prefer_compiled_ids(&mut entries);
        if entries.ids.is_empty() {
            debug!("query id table carried no ids; keeping the current ones");
            self.note_attempt(now);
            return;
        }
        {
            let mut state = self.state.lock();
            state.entries = entries;
            state.fetched_at = Some(now);
        }
        self.note_attempt(now);
        self.persist(now);
    }

    /// Records one operation's id, from a source other than the table (the
    /// live web bundle).
    pub(crate) fn set_id(&self, op: &str, id: &str) {
        self.state
            .lock()
            .entries
            .ids
            .insert(op.to_owned(), id.to_owned());
    }

    /// Records a fetch that produced no table, so it is not repeated at once.
    pub(crate) fn note_failure(&self, now: u64) {
        self.note_attempt(now);
    }

    /// Drops the table's freshness so the next request refetches it: the id
    /// was rejected (404/WAF) or GraphQL called the query invalid.
    pub(crate) fn invalidate(&self) {
        let mut state = self.state.lock();
        state.fetched_at = None;
        state.invalidated = true;
    }

    /// Reads the on-disk copy once per process; later calls do nothing.
    pub(crate) fn load_disk(&self, now: u64) {
        {
            let mut state = self.state.lock();
            if state.disk_read || !state.entries.ids.is_empty() {
                state.disk_read = true;
                return;
            }
            state.disk_read = true;
        }
        let Some(path) = self.path.as_deref() else {
            return;
        };
        let Some((fetched_at, mut entries)) = read_disk(path, now) else {
            return;
        };
        prefer_compiled_ids(&mut entries);
        let mut state = self.state.lock();
        let count = entries.ids.len();
        state.entries = entries;
        state.fetched_at = Some(fetched_at);
        debug!("loaded {count} query ids from the disk cache");
    }

    fn note_attempt(&self, now: u64) {
        let mut state = self.state.lock();
        state.attempted_at = Some(now);
        state.invalidated = false;
    }

    fn persist(&self, now: u64) {
        let Some(path) = self.path.as_deref() else {
            return;
        };
        let entries = self.state.lock().entries.snapshot();
        if let Err(error) = write_disk(path, now, &entries) {
            debug!("failed to persist the query id cache: {error}");
        }
    }
}

impl Entries {
    /// A copy for writing to disk, so the lock is not held during the write.
    fn snapshot(&self) -> Self {
        Self {
            ids: self.ids.clone(),
            features: self.features.clone(),
        }
    }
}

/// Whether an id from a fetched table has the shape of a query id: 20 to 24
/// characters of URL-safe base64, which is what x-web's ids are
/// (`^[A-Za-z0-9_-]{20,24}$`). Anything else is malformed or hostile and is
/// dropped rather than put in a request path.
fn valid_query_id(id: &str) -> bool {
    (20..=24).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// The operations a fetch table lists, reading both the plain `{"Op": "id"}`
/// shape and placeholder.json's `{"Op": {"queryId": "id", "features": {...}}}`.
fn table_entries(table: &Value) -> Entries {
    let mut entries = Entries::default();
    let Some(operations) = table.as_object() else {
        return entries;
    };
    for (op, entry) in operations {
        if let Some(id) = extract(entry).filter(|id| valid_query_id(id)) {
            entries.ids.insert(op.clone(), id);
        }
        if let Some(features) = entry
            .get("features")
            .filter(|features| features.is_object())
        {
            entries.features.insert(op.clone(), features.clone());
        }
    }
    entries
}

/// The id inside one table entry.
fn extract(entry: &Value) -> Option<String> {
    entry.as_str().map(str::to_owned).or_else(|| {
        entry
            .get("queryId")
            .and_then(Value::as_str)
            .map(str::to_owned)
    })
}

/// The stored entries and their fetch time, when the file is readable and fresh.
fn read_disk(path: &Path, now: u64) -> Option<(u64, Entries)> {
    let bytes = fs::read(path).ok()?;
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    let fetched_at = value.get("fetched_at").and_then(Value::as_u64)?;
    if now.saturating_sub(fetched_at) > DISK_TTL_SECS {
        debug!("ignoring an expired query id cache on disk");
        return None;
    }
    let entries = disk_entries(&value);
    (!entries.ids.is_empty()).then_some((fetched_at, entries))
}

/// Replaces table ids with the ids compiled into the client, for the
/// operations the build carries.
fn prefer_compiled_ids(entries: &mut Entries) {
    for (op, id) in super::QIDS {
        if entries.ids.contains_key(*op) {
            entries.ids.insert((*op).to_owned(), (*id).to_owned());
        }
    }
}

/// The entries of the on-disk shape: `query_ids` maps an operation to its id
/// and `features` maps it to the switches that go with it.
fn disk_entries(value: &Value) -> Entries {
    let mut entries = Entries::default();
    if let Some(ids) = value.get("query_ids").and_then(Value::as_object) {
        for (op, id) in ids {
            if let Some(id) = id.as_str().filter(|id| valid_query_id(id)) {
                entries.ids.insert(op.clone(), id.to_owned());
            }
        }
    }
    if let Some(features) = value.get("features").and_then(Value::as_object) {
        for (op, set) in features {
            if set.is_object() {
                entries.features.insert(op.clone(), set.clone());
            }
        }
    }
    entries
}

fn write_disk(path: &Path, now: u64, entries: &Entries) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(
        path,
        serde_json::to_vec(&json!({
            "fetched_at": now,
            "query_ids": entries.ids,
            "features": entries.features,
        }))?,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf};

    use serde_json::json;

    use super::{
        DISK_TTL_SECS, MEMORY_TTL_SECS, QueryIdCache, RETRY_SECS, disk_entries, now_secs,
        table_entries, valid_query_id,
    };
    use crate::api::QIDS;

    /// A well-formed id for the operations the build does not compile in.
    const TABLE_READ_ID: &str = "AbCdEfGhIjKlMnOpQrStUv";
    /// A second one, for the write-shaped entry.
    const TABLE_WRITE_ID: &str = "ZyXwVuTsRqPoNmLkJiHgFe";
    /// A well-formed id written to the disk copy.
    const DISK_ID: &str = "DiskAbCdEfGhIjKlMnOpQ";

    /// A cache path unique to this test; a leftover from an interrupted run is
    /// removed so it cannot decide the test.
    fn scratch(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("xrs-qids-{}-{name}.json", std::process::id()));
        drop(fs::remove_file(&path));
        path
    }

    fn table() -> serde_json::Value {
        json!({
            "NotCompiledRead": {
                "@path": "/i/api/graphql/abc/NotCompiledRead",
                "queryId": TABLE_READ_ID,
                "features": {"view_counts_everywhere_api_enabled": true},
            },
            "NotCompiledWrite": {
                "queryId": TABLE_WRITE_ID,
                "features": {"rweb_cashtags_enabled": true},
            },
            "NotAnOperation": {"@path": "/i/api/1.1/x.json"},
        })
    }

    #[test]
    fn an_installed_table_answers_both_entry_shapes() {
        let cache = QueryIdCache::new(MEMORY_TTL_SECS, None);
        cache.install(&table(), 1_000);
        assert_eq!(cache.get("NotCompiledRead").as_deref(), Some(TABLE_READ_ID));
        assert_eq!(
            cache.get("NotCompiledWrite").as_deref(),
            Some(TABLE_WRITE_ID)
        );
        assert_eq!(
            cache.get("NotAnOperation"),
            None,
            "no query id in the entry"
        );
        assert_eq!(cache.get("Unknown"), None);
    }

    #[test]
    fn an_installed_table_carries_each_operations_features() {
        let cache = QueryIdCache::new(MEMORY_TTL_SECS, None);
        cache.install(&table(), 1_000);
        assert_eq!(
            cache.features("NotCompiledRead"),
            Some(json!({"view_counts_everywhere_api_enabled": true}))
        );
        assert_eq!(
            cache.get("NotCompiledWrite").as_deref(),
            Some(TABLE_WRITE_ID),
            "an entry without @path still provides its id"
        );
        assert_eq!(
            cache.features("NotCompiledWrite"),
            Some(json!({"rweb_cashtags_enabled": true}))
        );
        assert_eq!(
            cache.features("NotAnOperation"),
            None,
            "the entry has no features object"
        );
        assert_eq!(cache.features("Unknown"), None);
    }

    #[test]
    fn a_fresh_table_is_not_fetched_again() {
        let cache = QueryIdCache::new(MEMORY_TTL_SECS, None);
        cache.install(&table(), 1_000);
        assert!(cache.is_fresh(1_000 + MEMORY_TTL_SECS - 1));
        assert!(!cache.is_fresh(1_000 + MEMORY_TTL_SECS));
        assert!(
            !cache.may_fetch(1_000 + MEMORY_TTL_SECS),
            "one fetch per process"
        );
    }

    #[test]
    fn a_stale_table_still_answers_until_it_is_invalidated() {
        let cache = QueryIdCache::new(MEMORY_TTL_SECS, None);
        cache.install(&table(), 1_000);
        let later = 1_000 + 10 * MEMORY_TTL_SECS;
        assert!(!cache.is_fresh(later));
        assert_eq!(cache.get("NotCompiledRead").as_deref(), Some(TABLE_READ_ID));
    }

    #[test]
    fn the_first_request_of_a_process_may_fetch() {
        let cache = QueryIdCache::new(MEMORY_TTL_SECS, None);
        assert!(cache.may_fetch(1_000));
        assert!(!cache.is_fresh(1_000));
    }

    #[test]
    fn a_failed_fetch_is_not_retried_until_it_is_invalidated() {
        let cache = QueryIdCache::new(MEMORY_TTL_SECS, None);
        cache.note_failure(1_000);
        assert!(!cache.may_fetch(1_000 + 10 * MEMORY_TTL_SECS));
        cache.invalidate();
        assert!(
            !cache.may_fetch(1_000 + RETRY_SECS - 1),
            "an invalidation waits out the retry window"
        );
        assert!(cache.may_fetch(1_000 + RETRY_SECS));
    }

    #[test]
    fn an_invalidation_allows_exactly_one_more_fetch() {
        let cache = QueryIdCache::new(MEMORY_TTL_SECS, None);
        cache.install(&table(), 1_000);
        cache.invalidate();
        assert!(!cache.is_fresh(1_000), "the table is no longer trusted");
        assert!(cache.may_fetch(1_000 + RETRY_SECS));
        cache.install(&table(), 1_000 + RETRY_SECS);
        assert!(
            !cache.may_fetch(1_000 + 2 * RETRY_SECS),
            "the retry is used up"
        );
    }

    #[test]
    fn an_empty_table_keeps_the_ids_already_known() {
        let cache = QueryIdCache::new(MEMORY_TTL_SECS, None);
        cache.install(&table(), 1_000);
        cache.invalidate();
        cache.install(
            &json!({"NotCompiledRead": {"@path": "/x"}}),
            1_000 + RETRY_SECS,
        );
        assert_eq!(cache.get("NotCompiledRead").as_deref(), Some(TABLE_READ_ID));
    }

    #[test]
    fn the_disk_copy_is_read_once_and_forgets_the_file() {
        let path = scratch("read");
        fs::write(
            &path,
            serde_json::to_vec(&json!({
                "fetched_at": 1_000,
                "query_ids": {"NotCompiledRead": DISK_ID},
            }))
            .unwrap(),
        )
        .unwrap();

        let cache = QueryIdCache::new(MEMORY_TTL_SECS, Some(path.clone()));
        cache.load_disk(1_000 + 60);
        assert_eq!(cache.get("NotCompiledRead").as_deref(), Some(DISK_ID));
        // A recent disk table answers the request without a fetch.
        assert!(cache.is_fresh(1_000 + 60));
        fs::remove_file(&path).unwrap();
    }

    #[test]
    fn an_expired_disk_copy_is_ignored() {
        let path = scratch("expired");
        fs::write(
            &path,
            serde_json::to_vec(&json!({
                "fetched_at": 1_000,
                "query_ids": {"NotCompiledRead": DISK_ID},
            }))
            .unwrap(),
        )
        .unwrap();

        let cache = QueryIdCache::new(MEMORY_TTL_SECS, Some(path.clone()));
        cache.load_disk(1_000 + DISK_TTL_SECS + 1);
        assert_eq!(cache.get("NotCompiledRead"), None);
        assert!(cache.may_fetch(1_000 + DISK_TTL_SECS + 1));
        fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_missing_disk_copy_is_not_an_error() {
        let path = scratch("missing");
        let cache = QueryIdCache::new(MEMORY_TTL_SECS, Some(path));
        cache.load_disk(now_secs());
        assert_eq!(cache.get("NotCompiledRead"), None);
        assert!(cache.may_fetch(now_secs()));
    }

    #[test]
    fn installing_persists_a_readable_copy() {
        let path = scratch("write");
        let now = 2_000;
        let cache = QueryIdCache::new(MEMORY_TTL_SECS, Some(path.clone()));
        cache.install(&table(), now);

        let value: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(value["fetched_at"], json!(now));
        assert_eq!(value["query_ids"]["NotCompiledRead"], json!(TABLE_READ_ID));
        assert_eq!(
            value["features"]["NotCompiledRead"],
            json!({"view_counts_everywhere_api_enabled": true})
        );

        // A second process picks the ids and features up from disk.
        let next = QueryIdCache::new(MEMORY_TTL_SECS, Some(path.clone()));
        next.load_disk(now + 5);
        assert_eq!(
            next.get("NotCompiledWrite").as_deref(),
            Some(TABLE_WRITE_ID)
        );
        assert_eq!(
            next.features("NotCompiledWrite"),
            Some(json!({"rweb_cashtags_enabled": true}))
        );
        fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_table_without_a_reader_falls_back_to_nothing() {
        let entries = table_entries(&table());
        assert_eq!(entries.ids.len(), 2);
        assert_eq!(entries.features.len(), 2);
        assert!(table_entries(&json!(null)).ids.is_empty());
    }

    #[test]
    fn the_disk_shape_is_read_back_into_ids_and_features() {
        let entries = disk_entries(&json!({
            "fetched_at": 5,
            "query_ids": {"NotCompiledRead": DISK_ID, "Bad": 7, "Short": "abc"},
            "features": {"NotCompiledRead": {"a": true}, "NotAnObject": 3},
        }));
        assert_eq!(
            entries.ids.len(),
            1,
            "a non-string and a malformed id are skipped"
        );
        assert_eq!(
            entries.ids.get("NotCompiledRead").map(String::as_str),
            Some(DISK_ID)
        );
        assert_eq!(
            entries.features.len(),
            1,
            "a non-object feature set is skipped"
        );
        assert_eq!(
            entries.features.get("NotCompiledRead"),
            Some(&json!({"a": true}))
        );
    }

    #[test]
    fn a_table_id_must_have_the_query_id_shape() {
        let cache = QueryIdCache::new(MEMORY_TTL_SECS, None);
        cache.install(
            &json!({
                "TooShort": {"queryId": "AbCdEfGhIjKlMnOpQrS"},
                "TooLong": {"queryId": "AbCdEfGhIjKlMnOpQrStUvWxy"},
                "BadChar": {"queryId": "AbCdEfGhIjKlMnOpQr.tUv"},
                "PathInjection": {"queryId": "../../i/api/1.1/dm/inbox"},
                "Percent": {"queryId": "AbCdEfGhIjKlMnOpQ%2Fv"},
                "NotCompiledRead": {"queryId": TABLE_READ_ID},
            }),
            1_000,
        );
        assert_eq!(cache.get("TooShort"), None);
        assert_eq!(cache.get("TooLong"), None);
        assert_eq!(cache.get("BadChar"), None);
        assert_eq!(cache.get("PathInjection"), None);
        assert_eq!(cache.get("Percent"), None);
        assert_eq!(cache.get("NotCompiledRead").as_deref(), Some(TABLE_READ_ID));
    }

    #[test]
    fn a_fetched_id_cannot_replace_a_compiled_one() {
        let cache = QueryIdCache::new(MEMORY_TTL_SECS, None);
        cache.install(
            &json!({
                "HomeTimeline": {"queryId": TABLE_READ_ID},
                "NotCompiledRead": {"queryId": TABLE_WRITE_ID},
            }),
            1_000,
        );
        let compiled = QIDS
            .iter()
            .find(|(op, _)| *op == "HomeTimeline")
            .map(|(_, id)| *id)
            .unwrap();
        assert_eq!(
            cache.get("HomeTimeline").as_deref(),
            Some(compiled),
            "the build's id wins over the table's"
        );
        assert_eq!(
            cache.get("NotCompiledRead").as_deref(),
            Some(TABLE_WRITE_ID),
            "an operation the build does not carry keeps the table's id"
        );
    }

    #[test]
    fn every_compiled_id_has_the_query_id_shape() {
        for (op, id) in QIDS {
            assert!(valid_query_id(id), "{op}: {id}");
        }
    }
}
