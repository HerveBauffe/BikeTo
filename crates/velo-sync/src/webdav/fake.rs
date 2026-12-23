//! An in-memory WebDAV folder for tests: files with generated ETags, collections, the
//! `If-Match` / `If-None-Match` conditions, and hooks to fail calls or to simulate a
//! concurrent writer.

use super::{Cond, DavError, Entry, RemoteStore};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard};

#[derive(Default, Debug)]
pub struct State {
    /// Path → (body, ETag).
    pub files: BTreeMap<String, (Vec<u8>, String)>,
    /// Collections (the root `""` always exists).
    pub dirs: BTreeSet<String>,
    pub next_etag: u64,
    /// Method name (`"list"`, `"get"`, `"put"`, `"mkcol"`, `"delete"`) → error for every call.
    pub fail: BTreeMap<&'static str, DavError>,
    /// Path → error for calls on that path only.
    pub fail_path: BTreeMap<String, DavError>,
    /// Path → a body another device writes just before our next PUT of that path.
    pub interfere: BTreeMap<String, Vec<u8>>,
    /// Path → how many more PUTs of it answer 423.
    pub locked: BTreeMap<String, u32>,
    /// PUT answers carry no ETag (some servers).
    pub no_etag_on_put: bool,
    /// Calls, in order (`"put activity/a.json"`).
    pub calls: Vec<String>,
}

#[derive(Default, Debug)]
pub struct FakeStore {
    state: Mutex<State>,
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(p, _)| p)
}

fn norm(p: &str) -> String {
    p.trim_matches('/').to_string()
}

impl State {
    fn etag(&mut self) -> String {
        self.next_etag += 1;
        format!("\"e{}\"", self.next_etag)
    }

    fn call(&mut self, name: &'static str, path: &str) -> Result<(), DavError> {
        self.calls.push(format!("{name} {path}"));
        if let Some(e) = self.fail.get(name).or_else(|| self.fail_path.get(path)) {
            return Err(e.clone());
        }
        Ok(())
    }

    fn is_dir(&self, p: &str) -> bool {
        p.is_empty() || self.dirs.contains(p)
    }

    fn write(&mut self, path: &str, body: Vec<u8>) -> String {
        let e = self.etag();
        self.files.insert(path.to_string(), (body, e.clone()));
        e
    }
}

impl FakeStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A file's body, if any.
    pub fn file(&self, path: &str) -> Option<Vec<u8>> {
        self.state().files.get(path).map(|(b, _)| b.clone())
    }

    /// Paths of the files under `dir/`.
    pub fn files_in(&self, dir: &str) -> Vec<String> {
        let prefix = format!("{}/", norm(dir));
        self.state().files.keys().filter(|k| k.starts_with(&prefix)).cloned().collect()
    }

    /// Write a file directly (another device), creating its parents.
    pub fn insert(&self, path: &str, body: Vec<u8>) -> String {
        let mut s = self.state();
        let mut p = parent(path);
        while !p.is_empty() {
            s.dirs.insert(p.to_string());
            p = parent(p);
        }
        s.write(path, body)
    }
}

impl RemoteStore for FakeStore {
    async fn list(&self, dir: &str) -> Result<Vec<Entry>, DavError> {
        let dir = norm(dir);
        let mut s = self.state();
        s.call("list", &dir)?;
        if !s.is_dir(&dir) {
            return Err(DavError::NotFound);
        }
        let under = |p: &str| parent(p) == dir && !p.is_empty();
        let mut out: Vec<Entry> = s
            .dirs
            .iter()
            .filter(|d| under(d))
            .map(|d| Entry { name: d.rsplit('/').next().unwrap_or(d).to_string(), etag: None, is_dir: true })
            .collect();
        out.extend(s.files.iter().filter(|(p, _)| under(p)).map(|(p, (_, e))| Entry {
            name: p.rsplit('/').next().unwrap_or(p).to_string(),
            etag: Some(e.clone()),
            is_dir: false,
        }));
        Ok(out)
    }

    async fn get(&self, path: &str) -> Result<(Vec<u8>, Option<String>), DavError> {
        let mut s = self.state();
        s.call("get", path)?;
        s.files.get(path).map(|(b, e)| (b.clone(), Some(e.clone()))).ok_or(DavError::NotFound)
    }

    async fn put(&self, path: &str, body: Vec<u8>, cond: Cond) -> Result<Option<String>, DavError> {
        let mut s = self.state();
        s.call("put", path)?;
        if let Some(n) = s.locked.get_mut(path).filter(|n| **n > 0) {
            *n -= 1;
            return Err(DavError::Locked(path.into()));
        }
        if let Some(other) = s.interfere.remove(path) {
            s.write(path, other);
        }
        if !s.is_dir(parent(path)) {
            return Err(DavError::Http(409, "parent collection missing".into()));
        }
        let current = s.files.get(path).map(|(_, e)| e.clone());
        let ok = match (&cond, &current) {
            (Cond::None, _) => true,
            (Cond::IfNoneMatch, c) => c.is_none(),
            (Cond::IfMatch(want), Some(have)) => want == have,
            (Cond::IfMatch(_), None) => false,
        };
        if !ok {
            return Err(DavError::Precondition);
        }
        let e = s.write(path, body);
        Ok((!s.no_etag_on_put).then_some(e))
    }

    async fn mkcol(&self, dir: &str) -> Result<(), DavError> {
        let dir = norm(dir);
        let mut s = self.state();
        s.call("mkcol", &dir)?;
        if !s.is_dir(parent(&dir)) {
            return Err(DavError::Http(409, "parent collection missing".into()));
        }
        if !dir.is_empty() {
            s.dirs.insert(dir);
        }
        Ok(())
    }

    async fn delete(&self, path: &str) -> Result<(), DavError> {
        let path = norm(path);
        let mut s = self.state();
        s.call("delete", &path)?;
        s.files.remove(&path);
        let prefix = format!("{path}/");
        s.files.retain(|k, _| !k.starts_with(&prefix));
        s.dirs.retain(|d| d != &path && !d.starts_with(&prefix));
        Ok(())
    }
}
