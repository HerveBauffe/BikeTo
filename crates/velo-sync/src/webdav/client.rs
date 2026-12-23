//! [`RemoteStore`] over HTTP: Basic auth, rustls (as the Garmin client), 30 s timeouts,
//! at most 4 requests in flight.

use super::propfind::{children, parse_multistatus};
use super::{decode, join, Cond, DavError, Entry, RemoteStore};
use reqwest::{Method, StatusCode};

const PROPFIND_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:"><d:prop><d:getetag/><d:resourcetype/></d:prop></d:propfind>"#;

/// A WebDAV folder at `base` (a URL ending with `/`).
pub struct Client {
    base: String,
    user: String,
    password: String,
    http: reqwest::Client,
    slots: tokio::sync::Semaphore,
}

/// Whether the server of `url` answers at a local address. `false` when its name is unknown.
pub async fn on_local_network(url: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(&super::normalize_url(url)) else { return false };
    let Some(host) = url.host_str() else { return false };
    let host = host.trim_matches(['[', ']']);
    match tokio::net::lookup_host((host, url.port_or_known_default().unwrap_or(443))).await {
        Ok(mut found) => found.any(|a| super::is_local(a.ip())),
        Err(_) => false,
    }
}

fn http() -> reqwest::Client {
    use std::sync::OnceLock;
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .tls_backend_preconfigured(crate::tls_config())
                .timeout(std::time::Duration::from_secs(30))
                .connect_timeout(std::time::Duration::from_secs(15))
                .user_agent(concat!("BikeTo/", env!("CARGO_PKG_VERSION")))
                .build()
                .expect("http client")
        })
        .clone()
}

impl Client {
    pub fn new(base: &str, user: &str, password: &str) -> Self {
        Client {
            base: if base.ends_with('/') { base.to_string() } else { format!("{base}/") },
            user: user.to_string(),
            password: password.to_string(),
            http: http(),
            slots: tokio::sync::Semaphore::new(4),
        }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    /// The same server and credentials at another base.
    pub fn at(&self, base: &str) -> Client {
        Client::new(base, &self.user, &self.password)
    }

    async fn send(&self, method: Method, url: String, build: impl FnOnce(reqwest::RequestBuilder) -> reqwest::RequestBuilder) -> Result<reqwest::Response, DavError> {
        let _slot = self.slots.acquire().await.map_err(|e| DavError::Network(e.to_string()))?;
        let req = self.http.request(method, url).basic_auth(&self.user, Some(&self.password));
        build(req).send().await.map_err(net)
    }
}

fn net(e: reqwest::Error) -> DavError {
    let mut m = e.to_string();
    let mut src = std::error::Error::source(&e);
    while let Some(s) = src {
        m = format!("{m}: {s}");
        src = s.source();
    }
    DavError::Network(m)
}

/// Map an error status; `Ok` for 2xx.
async fn check(r: reqwest::Response) -> Result<reqwest::Response, DavError> {
    let s = r.status();
    if s.is_success() {
        return Ok(r);
    }
    Err(match s.as_u16() {
        401 | 403 => DavError::Auth,
        404 => DavError::NotFound,
        412 => DavError::Precondition,
        423 => DavError::Locked(super::locked_path(&r.text().await.unwrap_or_default())),
        code => {
            let text = r.text().await.unwrap_or_default();
            DavError::Http(code, text.chars().take(200).collect())
        }
    })
}

fn etag_of(r: &reqwest::Response) -> Option<String> {
    let h = r.headers();
    h.get("etag").or_else(|| h.get("oc-etag")).and_then(|v| v.to_str().ok()).map(str::to_string)
}

/// The decoded path part of a URL.
fn url_path(url: &str) -> String {
    let after = url.split_once("://").map_or(url, |(_, a)| a);
    decode(after.find('/').map_or("/", |k| &after[k..]))
}

impl RemoteStore for Client {
    async fn list(&self, dir: &str) -> Result<Vec<Entry>, DavError> {
        let url = join(&self.base, dir, true);
        let method = Method::from_bytes(b"PROPFIND").expect("method");
        let r = self
            .send(method, url.clone(), |b| {
                b.header("Depth", "1").header("Content-Type", "application/xml; charset=utf-8").body(PROPFIND_BODY)
            })
            .await?;
        let r = check(r).await?;
        if r.status() != StatusCode::MULTI_STATUS {
            return Err(DavError::Parse(format!("PROPFIND answered {}", r.status().as_u16())));
        }
        let text = r.text().await.map_err(net)?;
        Ok(children(&url_path(&url), parse_multistatus(&text)?))
    }

    async fn get(&self, path: &str) -> Result<(Vec<u8>, Option<String>), DavError> {
        let r = check(self.send(Method::GET, join(&self.base, path, false), |b| b).await?).await?;
        let etag = etag_of(&r);
        Ok((r.bytes().await.map_err(net)?.to_vec(), etag))
    }

    async fn put(&self, path: &str, body: Vec<u8>, cond: Cond) -> Result<Option<String>, DavError> {
        let ctype = if path.ends_with(".json") { "application/json" } else { "application/octet-stream" };
        let r = self
            .send(Method::PUT, join(&self.base, path, false), |b| {
                let b = b.header("Content-Type", ctype).body(body);
                match cond {
                    Cond::None => b,
                    Cond::IfMatch(e) => b.header("If-Match", e),
                    Cond::IfNoneMatch => b.header("If-None-Match", "*"),
                }
            })
            .await?;
        let r = check(r).await?;
        Ok(etag_of(&r))
    }

    async fn mkcol(&self, dir: &str) -> Result<(), DavError> {
        let method = Method::from_bytes(b"MKCOL").expect("method");
        match check(self.send(method, join(&self.base, dir, true), |b| b).await?).await {
            Ok(_) | Err(DavError::Http(405, _)) => Ok(()),
            Err(e) => Err(e),
        }
    }

    async fn delete(&self, path: &str) -> Result<(), DavError> {
        match check(self.send(Method::DELETE, join(&self.base, path, false), |b| b).await?).await {
            Ok(_) | Err(DavError::NotFound) => Ok(()),
            Err(e) => Err(e),
        }
    }
}
