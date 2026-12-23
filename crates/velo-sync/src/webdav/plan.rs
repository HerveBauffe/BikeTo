//! What to fetch and push, from the local records, the remote listing and the index of
//! the last sync. Pure functions, tested without a network.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// What the last sync knew about one remote file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexEntry {
    /// The file's ETag when it was last fetched or pushed (`None`: the server sent none).
    pub etag: Option<String>,
    /// The record's `updatedAt` then.
    pub updated_at: i64,
}

/// Path (`"activity/01J….json"`) → what the last sync knew.
pub type Index = BTreeMap<String, IndexEntry>;

/// A local record: its remote path and `updatedAt`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalRec {
    pub path: String,
    pub updated_at: i64,
}

/// A remote file: its path and ETag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRec {
    pub path: String,
    pub etag: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecordPlan {
    /// Remote files changed since the last sync (or never seen), sorted.
    pub fetch: Vec<String>,
    /// Local records the server lacks or that changed since the last sync, sorted.
    pub push: Vec<String>,
}

/// - fetch: remote paths whose ETag differs from the index's (or that aren't in it);
/// - push: local paths with no remote file, or with `updatedAt` newer than the index's.
///
/// Call it again after the fetches are applied and indexed to get the pushes.
pub fn plan_records(local: &[LocalRec], remote: &[RemoteRec], index: &Index) -> RecordPlan {
    let fetch: Vec<String> = remote
        .iter()
        .filter(|r| index.get(&r.path).is_none_or(|e| e.etag != r.etag))
        .map(|r| r.path.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let on_server: BTreeSet<&str> = remote.iter().map(|r| r.path.as_str()).collect();
    let push: Vec<String> = local
        .iter()
        .filter(|l| !on_server.contains(l.path.as_str()) || index.get(&l.path).is_none_or(|e| l.updated_at > e.updated_at))
        .map(|l| l.path.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    RecordPlan { fetch, push }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FitPlan {
    /// Activity ids whose local FIT goes up.
    pub push: Vec<String>,
    /// Activity ids whose FIT comes down.
    pub fetch: Vec<String>,
    /// Tombstoned activity ids whose remote FIT is deleted.
    pub delete: Vec<String>,
}

/// - push: live activities with a local file and no remote FIT;
/// - fetch: live activities without a local file whose FIT is on the server;
/// - delete: tombstoned activities whose FIT is still on the server.
///
/// `remote_fit` paths are `fit/{id}.fit`. FIT files don't change once written, so no
/// ETag comparison is needed; the caller adds the one exception (the watch's heart rate, D-42).
pub fn plan_fit(live: &[(String, bool)], dead: &[String], remote_fit: &[RemoteRec]) -> FitPlan {
    let on_server: BTreeSet<&str> = remote_fit
        .iter()
        .filter_map(|r| r.path.strip_prefix("fit/").and_then(|n| n.strip_suffix(".fit")))
        .collect();
    let mut plan = FitPlan::default();
    for (id, has_file) in live {
        match (has_file, on_server.contains(id.as_str())) {
            (true, false) => plan.push.push(id.clone()),
            (false, true) => plan.fetch.push(id.clone()),
            _ => {}
        }
    }
    plan.delete = dead.iter().filter(|id| on_server.contains(id.as_str())).cloned().collect();
    plan.push.sort();
    plan.fetch.sort();
    plan.delete.sort();
    plan
}
