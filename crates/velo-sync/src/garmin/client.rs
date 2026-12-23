//! Authenticated calls to `connectapi.garmin.com`.

use super::auth::{enc, refresh_oauth2, Session};
use super::{http, Error, Result, CONNECT_API};
use serde_json::Value;

/// A signed-in Garmin client. It refreshes the OAuth2 bearer when needed; after any call,
/// `session_changed()` tells the caller to store `session` again.
pub struct Client {
    pub session: Session,
    changed: bool,
}

impl Client {
    pub fn new(session: Session) -> Self {
        Client { session, changed: false }
    }

    pub fn session_changed(&self) -> bool {
        self.changed
    }

    /// A valid bearer token, re-exchanged when it expires within 5 minutes.
    async fn bearer(&mut self) -> Result<String> {
        let now = unix_now();
        if self.session.access_token.is_empty() || self.session.expires_at - 300 <= now {
            refresh_oauth2(&mut self.session, now).await?;
            self.changed = true;
        }
        Ok(self.session.access_token.clone())
    }

    async fn send(&mut self, method: reqwest::Method, path: &str, body: Option<&Value>) -> Result<reqwest::Response> {
        let token = self.bearer().await?;
        let mut req = http().request(method, format!("{CONNECT_API}{path}")).bearer_auth(token).header("NK", "NT");
        if let Some(b) = body {
            req = req.json(b);
        }
        check(req.send().await?).await
    }

    pub async fn get_json(&mut self, path: &str) -> Result<Value> {
        let r = self.send(reqwest::Method::GET, path, None).await?;
        let text = r.text().await?;
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&text).map_err(|e| Error::Net(format!("unreadable answer from Garmin: {e}")))
    }

    pub async fn get_bytes(&mut self, path: &str) -> Result<Vec<u8>> {
        let r = self.send(reqwest::Method::GET, path, None).await?;
        Ok(r.bytes().await?.to_vec())
    }

    pub async fn post_json(&mut self, path: &str, body: &Value) -> Result<Value> {
        let r = self.send(reqwest::Method::POST, path, Some(body)).await?;
        Ok(r.json().await.unwrap_or(Value::Null))
    }

    pub async fn put_json(&mut self, path: &str, body: &Value) -> Result<()> {
        self.send(reqwest::Method::PUT, path, Some(body)).await.map(|_| ())
    }

    pub async fn delete(&mut self, path: &str) -> Result<()> {
        self.send(reqwest::Method::DELETE, path, None).await.map(|_| ())
    }

    /// Who is signed in (full name, else display name).
    pub async fn display_name(&mut self) -> Result<String> {
        let v = self.get_json("/userprofile-service/socialProfile").await?;
        Ok(v["fullName"].as_str().or(v["displayName"].as_str()).unwrap_or("Garmin user").to_string())
    }
}

fn expired() -> Error {
    Error::Auth("Garmin sign-in expired, please connect again".into())
}

async fn check(r: reqwest::Response) -> Result<reqwest::Response> {
    let status = r.status().as_u16();
    match status {
        200..=299 => Ok(r),
        401 => Err(expired()),
        _ => {
            let text = r.text().await.unwrap_or_default();
            Err(Error::Http { status, message: text.chars().take(200).collect() })
        }
    }
}

pub(crate) fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Percent-encode a query value.
pub(crate) fn q(s: &str) -> String {
    enc(s)
}
