//! A small reader for PROPFIND answers (`207 Multi-Status`). Namespace prefixes vary
//! between servers (`d:` on Nextcloud, `D:` on Apache, `lp1:` for some live props, none
//! on others), so elements are matched by their local name.

use super::{decode, DavError, Entry};

/// One `<response>` of a multistatus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DavResponse {
    /// The `href` as a decoded absolute path (`/remote.php/dav/files/me/BikeTo/`): a
    /// full URL loses its scheme and host.
    pub path: String,
    /// Verbatim (quotes kept), `None` when absent or empty.
    pub etag: Option<String>,
    pub is_dir: bool,
}

/// Parse a multistatus body. `Err(Parse)` when it isn't one.
pub fn parse_multistatus(xml: &str) -> Result<Vec<DavResponse>, DavError> {
    let mut out = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut text = String::new();
    let mut seen_multistatus = false;
    let mut cur: Option<(Option<String>, Option<String>, bool)> = None;
    let b = xml.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'<' {
            let next = xml[i..].find('<').map_or(b.len(), |n| i + n);
            text.push_str(&xml[i..next]);
            i = next;
            continue;
        }
        let rest = &xml[i..];
        if rest.starts_with("<?") {
            i += rest.find("?>").map_or(rest.len(), |n| n + 2);
            continue;
        }
        if rest.starts_with("<!--") {
            i += rest.find("-->").map_or(rest.len(), |n| n + 3);
            continue;
        }
        if let Some(cdata) = rest.strip_prefix("<![CDATA[") {
            let end = cdata.find("]]>").ok_or_else(|| DavError::Parse("unterminated CDATA".into()))?;
            text.push_str(&cdata[..end]);
            i += 9 + end + 3;
            continue;
        }
        if rest.starts_with("<!") {
            i += rest.find('>').map_or(rest.len(), |n| n + 1);
            continue;
        }
        // a tag: find its end, skipping quoted attribute values
        let mut j = i + 1;
        let mut quote = None;
        while j < b.len() {
            match (quote, b[j]) {
                (None, b'"' | b'\'') => quote = Some(b[j]),
                (Some(q), c) if c == q => quote = None,
                (None, b'>') => break,
                _ => {}
            }
            j += 1;
        }
        if j >= b.len() {
            return Err(DavError::Parse("unterminated tag".into()));
        }
        let inner = &xml[i + 1..j];
        i = j + 1;
        let closing = inner.starts_with('/');
        let self_closing = inner.ends_with('/');
        let name_part = inner.trim_start_matches('/').trim_end_matches('/');
        let qname = name_part.split(|c: char| c.is_whitespace()).next().unwrap_or("");
        let local = qname.rsplit(':').next().unwrap_or(qname).to_ascii_lowercase();
        if closing {
            let value = unescape(text.trim());
            let parent = stack.len().checked_sub(2).and_then(|k| stack.get(k)).map(String::as_str);
            match (local.as_str(), parent, cur.as_mut()) {
                ("href", Some("response"), Some(c)) if c.0.is_none() => c.0 = Some(value),
                ("getetag", _, Some(c)) if !value.is_empty() => c.1 = Some(value),
                ("response", _, Some(_)) => {
                    let (href, etag, is_dir) = cur.take().unwrap_or_default();
                    if let Some(h) = href {
                        out.push(DavResponse { path: href_path(&h), etag, is_dir });
                    }
                }
                _ => {}
            }
            stack.pop();
            text.clear();
            continue;
        }
        text.clear();
        if local == "multistatus" {
            seen_multistatus = true;
        }
        if local == "response" {
            cur = Some((None, None, false));
        }
        if local == "collection" && stack.last().is_some_and(|p| p == "resourcetype")
            && let Some(c) = cur.as_mut()
        {
            c.2 = true;
        }
        if !self_closing {
            stack.push(local);
        }
    }
    if !seen_multistatus {
        return Err(DavError::Parse("not a WebDAV multistatus".into()));
    }
    Ok(out)
}

/// `https://host/a%20b/` → `/a b/`; `/a%20b` → `/a b`.
fn href_path(href: &str) -> String {
    let path = match href.find("://") {
        Some(n) => {
            let after = &href[n + 3..];
            after.find('/').map_or("/", |k| &after[k..])
        }
        None => href,
    };
    decode(path)
}

/// XML entities in text.
fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(n) = rest.find('&') {
        out.push_str(&rest[..n]);
        rest = &rest[n..];
        let Some(end) = rest.find(';') else { break };
        let ent = &rest[1..end];
        let ch = match ent {
            "quot" => Some('"'),
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The children of the collection at `dir_path` (a decoded absolute path) among the
/// responses: the collection itself is left out (found by its path, else the first
/// response, which servers send first), and each child is named by its last segment.
pub(crate) fn children(dir_path: &str, responses: Vec<DavResponse>) -> Vec<Entry> {
    let dir = dir_path.trim_end_matches('/');
    let has_self = responses.iter().any(|r| r.path.trim_end_matches('/') == dir);
    responses
        .into_iter()
        .enumerate()
        .filter(|(i, r)| if has_self { r.path.trim_end_matches('/') != dir } else { *i > 0 })
        .filter_map(|(_, r)| {
            let name = r.path.trim_end_matches('/').rsplit('/').next()?.to_string();
            (!name.is_empty()).then_some(Entry { name, etag: r.etag, is_dir: r.is_dir })
        })
        .collect()
}
