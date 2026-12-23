//! WebDAV sync (D-09, D-22, D-45): one JSON file per record, FIT files beside them.
//!
//! This module holds the I/O-free parts (PROPFIND parsing, the DAV root of a URL, the
//! fetch/push planning) and the remote store as a trait, [`RemoteStore`]: [`Client`]
//! talks to a real server (Nextcloud, Apache, `rclone serve webdav`), tests use
//! `fake::FakeStore` (feature `test-util`). The sync run itself, which reads and writes
//! the database, lives in the app (`src-tauri/src/sync.rs`).
//!
//! Paths given to a [`RemoteStore`] are relative to the store's base URL and not
//! encoded (`"activity/01J….json"`); the client percent-encodes each segment.

mod client;
mod plan;
mod propfind;
#[cfg(any(test, feature = "test-util"))]
pub mod fake;

pub use client::{on_local_network, Client};
pub use plan::{plan_fit, plan_records, FitPlan, Index, IndexEntry, LocalRec, RecordPlan, RemoteRec};
pub use propfind::{parse_multistatus, DavResponse};

use std::fmt;
use std::future::Future;

/// The remote layout version written in `format.json`.
pub const FORMAT: u32 = 1;
/// The default folder under the DAV root.
pub const DEFAULT_FOLDER: &str = "BikeTo";

/// Why a WebDAV call failed.
#[derive(Debug, Clone, PartialEq)]
pub enum DavError {
    /// 401/403: wrong user or app password.
    Auth,
    /// 404.
    NotFound,
    /// 412: the `If-Match` / `If-None-Match` condition failed (a concurrent writer).
    Precondition,
    /// 423: something on the server locks this file or folder (named when the server says).
    Locked(String),
    /// Any other error status, with a short body.
    Http(u16, String),
    /// No network, DNS, TLS or timeout.
    Network(String),
    /// An answer we could not read (not a multistatus).
    Parse(String),
}

impl fmt::Display for DavError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DavError::Auth => write!(f, "Wrong user or app password"),
            DavError::NotFound => write!(f, "Not found"),
            DavError::Precondition => write!(f, "Changed on the server meanwhile"),
            DavError::Locked(p) => {
                // the last two parts name the file; what comes before is the rider's account
                let mut name: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).rev().take(2).collect();
                name.reverse();
                let what = if name.is_empty() { String::new() } else { format!("{} is ", name.join("/")) };
                write!(f, "{what}locked on the server. Close it if it is open there, or unlock it in Nextcloud. The next sync tries again.")
            }
            DavError::Http(s, m) if m.is_empty() => write!(f, "Server error ({s})"),
            DavError::Http(s, m) => write!(f, "Server error ({s}): {m}"),
            DavError::Network(m) => write!(f, "Network error: {m}"),
            DavError::Parse(m) => write!(f, "Unreadable server answer: {m}"),
        }
    }
}

impl std::error::Error for DavError {}

/// What a 423 answer says is locked, or empty.
pub(crate) fn locked_path(body: &str) -> String {
    let inner = || {
        let (_, rest) = body.split_once("lock-token-submitted")?;
        let (_, rest) = rest.split_once("href>")?;
        rest.split_once('<').map(|(href, _)| decode(href.trim()))
    };
    inner().unwrap_or_default()
}

/// A PUT condition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cond {
    None,
    /// `If-Match: <etag>`: only overwrite the version we know.
    IfMatch(String),
    /// `If-None-Match: *`: only create.
    IfNoneMatch,
}

/// One child of a listed collection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The last path segment, decoded (`"01J….json"`, `"activity"`).
    pub name: String,
    /// Verbatim, quotes included.
    pub etag: Option<String>,
    pub is_dir: bool,
}

/// A WebDAV folder as the sync sees it.
pub trait RemoteStore: Send + Sync {
    /// The children of `dir` (PROPFIND, Depth 1); `Err(NotFound)` when it doesn't exist.
    fn list(&self, dir: &str) -> impl Future<Output = Result<Vec<Entry>, DavError>> + Send;
    /// The body and the ETag header, if any.
    fn get(&self, path: &str) -> impl Future<Output = Result<(Vec<u8>, Option<String>), DavError>> + Send;
    /// Write a file; returns the new ETag when the server sends one.
    fn put(&self, path: &str, body: Vec<u8>, cond: Cond) -> impl Future<Output = Result<Option<String>, DavError>> + Send;
    /// Create a collection; one that exists already is fine.
    fn mkcol(&self, dir: &str) -> impl Future<Output = Result<(), DavError>> + Send;
    /// Delete a file; one already gone is fine.
    fn delete(&self, path: &str) -> impl Future<Output = Result<(), DavError>> + Send;
}

/// The DAV root for what the rider typed (D-45): a URL containing `/remote.php/` as is,
/// else Nextcloud's `{url}/remote.php/dav/files/{user}/`. Always ends with `/`. (When the
/// Nextcloud form answers 404, the app falls back to [`plain_root`].)
pub fn dav_root(url: &str, user: &str) -> String {
    let url = normalize_url(url);
    if url.contains("/remote.php/") {
        return with_slash(&url);
    }
    format!("{}/remote.php/dav/files/{}/", url.trim_end_matches('/'), encode_segment(user))
}

/// The URL as a plain WebDAV root (`rclone serve webdav`, Apache): itself, with a `/`.
pub fn plain_root(url: &str) -> String {
    with_slash(&normalize_url(url))
}

/// Trim, and add `https://` when no scheme was typed.
pub fn normalize_url(url: &str) -> String {
    let url = url.trim();
    if url.contains("://") { url.to_string() } else { format!("https://{url}") }
}

/// An address Android 17 counts as the local network: private, link-local or carrier-shared.
pub(crate) fn is_local(ip: std::net::IpAddr) -> bool {
    match ip.to_canonical() {
        std::net::IpAddr::V4(a) => {
            let [x, y, ..] = a.octets();
            a.is_private() || a.is_link_local() || (x == 100 && (64..128).contains(&y))
        }
        std::net::IpAddr::V6(a) => a.is_unique_local() || a.is_unicast_link_local(),
    }
}

fn with_slash(s: &str) -> String {
    if s.ends_with('/') { s.to_string() } else { format!("{s}/") }
}

/// `base` + the encoded segments of `path` (+ a trailing `/` when `dir`).
pub fn join(base: &str, path: &str, dir: bool) -> String {
    let mut out = with_slash(base);
    let segs: Vec<String> = path.split('/').filter(|s| !s.is_empty()).map(encode_segment).collect();
    out.push_str(&segs.join("/"));
    if dir && !segs.is_empty() {
        out.push('/');
    }
    out
}

/// Percent-encode one path segment (RFC 3986 unreserved characters stay).
pub fn encode_segment(s: &str) -> String {
    use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
    const SEG: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');
    utf8_percent_encode(s, SEG).to_string()
}

/// Decode `%xx` escapes (invalid UTF-8 is replaced).
pub fn decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s).decode_utf8_lossy().into_owned()
}

/// `{"format": 1, "app": "BikeTo"}`.
pub fn format_json() -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "format": FORMAT, "app": "BikeTo" })).expect("json")
}

/// The `format` of a `format.json` body.
pub fn read_format(bytes: &[u8]) -> Result<u32, String> {
    let v: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| "format.json is unreadable".to_string())?;
    v["format"].as_u64().map(|f| f as u32).ok_or_else(|| "format.json is unreadable".to_string())
}

#[cfg(test)]
mod tests;
