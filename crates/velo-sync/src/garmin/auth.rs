//! Garmin SSO sign-in and the OAuth1 → OAuth2 exchange (adapted from zwo-trainer, MIT).

use super::{http, Error, Result, CONNECT_API};
use base64::Engine;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha1::Sha1;

const SSO_EMBED: &str = "https://sso.garmin.com/sso/embed";
const CONSUMER_URL: &str = "https://thegarth.s3.amazonaws.com/oauth_consumer.json";

/// Everything BikeTo keeps to stay signed in. Stored only on this device (never in the synced
/// records, D-22). The consumer pair is fetched once per sign-in and kept, so a token refresh
/// needs no download.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub consumer_key: String,
    pub consumer_secret: String,
    pub oauth1_token: String,
    pub oauth1_secret: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mfa_token: Option<String>,
    #[serde(default)]
    pub access_token: String,
    /// Unix seconds.
    #[serde(default)]
    pub expires_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
}

/// Garmin's SSO sign-in page in "embed widget" mode (what the mobile app uses).
pub fn signin_url() -> String {
    let q = [
        ("id", "gauth-widget"),
        ("embedWidget", "true"),
        ("gauthHost", SSO_EMBED),
        ("service", SSO_EMBED),
        ("source", SSO_EMBED),
        ("redirectAfterAccountLoginUrl", SSO_EMBED),
        ("redirectAfterAccountCreationUrl", SSO_EMBED),
    ];
    format!("https://sso.garmin.com/sso/signin?{}", q.iter().map(|(k, v)| format!("{k}={}", enc(v))).collect::<Vec<_>>().join("&"))
}

/// Script run in the sign-in webview. On a Garmin page that shows a service ticket, it
/// navigates to `return_to` with `garminTicket=ST-…` appended, where the app picks it up
/// (a sentinel URL intercepted by `on_navigation` on desktop; the app's own page on Android).
/// It does nothing on any other host, so it is safe to run on the app's own pages.
pub fn ticket_script(return_to: &str) -> String {
    let target = serde_json::to_string(return_to).expect("string");
    format!(
        r#"(function () {{
  if (!/(^|\.)garmin\.com$/.test(location.hostname)) return;
  if (window.__biketoTicket) return;
  function grab() {{
    var html = document.documentElement ? document.documentElement.innerHTML : '';
    var m = html.match(/ticket=(ST-[A-Za-z0-9\-._~]+)/) || String(location.href).match(/ticket=(ST-[A-Za-z0-9\-._~]+)/);
    if (!m) return false;
    window.__biketoTicket = true;
    var to = {target};
    location.href = to + (to.indexOf('?') < 0 ? '?' : '&') + 'garminTicket=' + encodeURIComponent(m[1]);
    return true;
  }}
  if (!grab()) {{
    document.addEventListener('DOMContentLoaded', grab);
    var n = 0, t = setInterval(function () {{ if (grab() || ++n > 40) clearInterval(t); }}, 500);
  }}
}})();"#
    )
}

/// The service ticket in a URL (`ticket=ST-…` or `garminTicket=ST-…`), if any.
pub fn ticket_from_url(url: &str) -> Option<String> {
    let i = url.find("icket=ST-")?;
    let t: String = url[i + 6..].chars().take_while(|c| c.is_ascii_alphanumeric() || "-._~%".contains(*c)).collect();
    Some(dec(&t))
}

// ---------------------------------------------------------------- OAuth1 (RFC 5849, HMAC-SHA1)

const RFC3986: percent_encoding::AsciiSet =
    percent_encoding::NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

pub(crate) fn enc(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, &RFC3986).to_string()
}

fn dec(s: &str) -> String {
    percent_encoding::percent_decode_str(s).decode_utf8_lossy().into_owned()
}

/// Build an OAuth1 `Authorization` header. `params` = query + form-body parameters of the request.
pub fn oauth1_header(
    method: &str,
    url: &str,
    params: &[(String, String)],
    consumer: (&str, &str),
    token: Option<(&str, &str)>,
    nonce: &str,
    timestamp: i64,
) -> String {
    let mut oauth: Vec<(String, String)> = vec![
        ("oauth_consumer_key".into(), consumer.0.into()),
        ("oauth_nonce".into(), nonce.into()),
        ("oauth_signature_method".into(), "HMAC-SHA1".into()),
        ("oauth_timestamp".into(), timestamp.to_string()),
        ("oauth_version".into(), "1.0".into()),
    ];
    if let Some((t, _)) = token {
        oauth.push(("oauth_token".into(), t.into()));
    }
    let mut all: Vec<(String, String)> = oauth.iter().chain(params.iter()).map(|(k, v)| (enc(k), enc(v))).collect();
    all.sort();
    let param_str = all.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
    let base = format!("{}&{}&{}", method.to_uppercase(), enc(url), enc(&param_str));
    let key = format!("{}&{}", enc(consumer.1), enc(token.map(|t| t.1).unwrap_or("")));
    let mut mac = Hmac::<Sha1>::new_from_slice(key.as_bytes()).expect("hmac key");
    mac.update(base.as_bytes());
    let sig = base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
    oauth.push(("oauth_signature".into(), sig));
    format!("OAuth {}", oauth.iter().map(|(k, v)| format!("{}=\"{}\"", enc(k), enc(v))).collect::<Vec<_>>().join(", "))
}

fn nonce() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn parse_form(s: &str) -> Vec<(String, String)> {
    s.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (dec(k), dec(v))).collect()
}

async fn fetch_consumer() -> Result<(String, String)> {
    let r = http().get(CONSUMER_URL).send().await?;
    if !r.status().is_success() {
        return Err(Error::Http { status: r.status().as_u16(), message: "consumer key unavailable".into() });
    }
    let v: serde_json::Value = r.json().await?;
    match (v["consumer_key"].as_str(), v["consumer_secret"].as_str()) {
        (Some(k), Some(s)) => Ok((k.to_string(), s.to_string())),
        _ => Err(Error::Net("Garmin consumer key unavailable".into())),
    }
}

/// Ticket → OAuth1 → OAuth2. Returns the session to store.
pub async fn login_with_ticket(ticket: &str, now: i64) -> Result<Session> {
    let (ck, cs) = fetch_consumer().await?;
    let url = format!("{CONNECT_API}/oauth-service/oauth/preauthorized");
    let q = vec![
        ("ticket".to_string(), ticket.to_string()),
        ("login-url".to_string(), SSO_EMBED.to_string()),
        ("accepts-mfa-tokens".to_string(), "true".to_string()),
    ];
    let auth = oauth1_header("GET", &url, &q, (&ck, &cs), None, &nonce(), now);
    let r = http().get(&url).query(&q).header("Authorization", auth).send().await?;
    if !r.status().is_success() {
        return Err(Error::Auth(format!("Garmin sign-in failed ({})", r.status())));
    }
    let f = parse_form(&r.text().await?);
    let get = |k: &str| f.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    let (Some(token), Some(secret)) = (get("oauth_token"), get("oauth_token_secret")) else {
        return Err(Error::Auth("Garmin did not return a token".into()));
    };
    let mut s = Session {
        consumer_key: ck,
        consumer_secret: cs,
        oauth1_token: token,
        oauth1_secret: secret,
        mfa_token: get("mfa_token"),
        ..Session::default()
    };
    refresh_oauth2(&mut s, now).await?;
    Ok(s)
}

/// OAuth1 → fresh OAuth2 bearer.
pub(crate) async fn refresh_oauth2(s: &mut Session, now: i64) -> Result<()> {
    if s.oauth1_token.is_empty() {
        return Err(Error::Auth("Garmin is not connected".into()));
    }
    let url = format!("{CONNECT_API}/oauth-service/oauth/exchange/user/2.0");
    let mut body: Vec<(String, String)> = vec![];
    if let Some(m) = &s.mfa_token {
        body.push(("mfa_token".into(), m.clone()));
    }
    let auth = oauth1_header(
        "POST",
        &url,
        &body,
        (&s.consumer_key, &s.consumer_secret),
        Some((&s.oauth1_token, &s.oauth1_secret)),
        &nonce(),
        now,
    );
    let r = http().post(&url).header("Authorization", auth).form(&body).send().await?;
    match r.status().as_u16() {
        200..=299 => {}
        401 | 403 => return Err(Error::Auth("Garmin sign-in expired, please connect again".into())),
        st => return Err(Error::Http { status: st, message: "token exchange failed".into() }),
    }
    let o: serde_json::Value = r.json().await?;
    let access = o["access_token"].as_str().ok_or_else(|| Error::Auth("Garmin did not return an access token".into()))?;
    s.access_token = access.to_string();
    s.expires_at = now + o["expires_in"].as_i64().unwrap_or(3600);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Public HMAC-SHA1 reference vector (Twitter docs), kept in a fixture as in zwo-trainer.
    #[test]
    fn oauth1_signature_matches_reference() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/oauth1_reference.json");
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let s = |k: &str| v[k].as_str().unwrap().to_string();
        let params: Vec<(String, String)> = serde_json::from_value(v["params"].clone()).unwrap();
        let (ck, cs, t, ts) = (s("consumer_key"), s("consumer_secret"), s("token"), s("token_secret"));
        let h = oauth1_header(&s("method"), &s("url"), &params, (&ck, &cs), Some((&t, &ts)), &s("nonce"), v["timestamp"].as_i64().unwrap());
        assert!(h.contains(&format!("oauth_signature=\"{}\"", s("expected_signature"))));
    }

    #[test]
    fn ticket_extraction() {
        assert_eq!(ticket_from_url("https://biketo.invalid/garmin?garminTicket=ST-0123-abc-cas").as_deref(), Some("ST-0123-abc-cas"));
        assert_eq!(ticket_from_url("https://sso.garmin.com/sso/embed?ticket=ST-9%2D1&x=1").as_deref(), Some("ST-9-1"));
        assert!(ticket_from_url("https://sso.garmin.com/sso/signin").is_none());
    }

    #[test]
    fn signin_url_shape() {
        assert!(signin_url().starts_with("https://sso.garmin.com/sso/signin?id=gauth-widget&embedWidget=true"));
    }

    #[test]
    fn ticket_script_targets_the_return_url_and_only_garmin() {
        let js = ticket_script("http://tauri.localhost/");
        assert!(js.contains("\"http://tauri.localhost/\""));
        assert!(js.contains("garmin\\.com"));
    }

    #[test]
    fn session_round_trips() {
        let s = Session { consumer_key: "k".into(), oauth1_token: "t".into(), expires_at: 5, ..Default::default() };
        let back: Session = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }
}
