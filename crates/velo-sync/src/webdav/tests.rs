//! PROPFIND parsing, URLs, planning, and the client protocol against `FakeStore`.

use super::fake::FakeStore;
use super::propfind::children;
use super::*;

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
}

fn names(entries: &[Entry]) -> Vec<&str> {
    entries.iter().map(|e| e.name.as_str()).collect()
}

// ---------------------------------------------------------------------------
// PROPFIND

const NEXTCLOUD: &str = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:" xmlns:s="http://sabredav.org/ns" xmlns:oc="http://owncloud.org/ns" xmlns:nc="http://nextcloud.org/ns">
 <d:response>
  <d:href>/remote.php/dav/files/me%40mail.com/BikeTo/</d:href>
  <d:propstat><d:prop><d:getetag>&quot;6745a1b2c3&quot;</d:getetag><d:resourcetype><d:collection/></d:resourcetype></d:prop>
   <d:status>HTTP/1.1 200 OK</d:status></d:propstat>
 </d:response>
 <d:response>
  <d:href>/remote.php/dav/files/me%40mail.com/BikeTo/activity/</d:href>
  <d:propstat><d:prop><d:getetag>&quot;6745a1b2c4&quot;</d:getetag><d:resourcetype><d:collection/></d:resourcetype></d:prop>
   <d:status>HTTP/1.1 200 OK</d:status></d:propstat>
 </d:response>
 <d:response>
  <d:href>/remote.php/dav/files/me%40mail.com/BikeTo/format.json</d:href>
  <d:propstat><d:prop><d:getetag>&quot;0f1e2d&quot;</d:getetag><d:resourcetype/></d:prop>
   <d:status>HTTP/1.1 200 OK</d:status></d:propstat>
 </d:response>
</d:multistatus>"#;

const APACHE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:" xmlns:ns0="DAV:">
<D:response xmlns:lp1="DAV:" xmlns:lp2="http://apache.org/dav/props/">
<D:href>http://dav.example.com/sync/BikeTo/activity/</D:href>
<D:propstat>
<D:prop>
<lp1:resourcetype><D:collection/></lp1:resourcetype>
<lp1:getetag>"1000-5f2a"</lp1:getetag>
</D:prop>
<D:status>HTTP/1.1 200 OK</D:status>
</D:propstat>
</D:response>
<D:response xmlns:lp1="DAV:" xmlns:lp2="http://apache.org/dav/props/">
<D:href>http://dav.example.com/sync/BikeTo/activity/01J0AAA.json</D:href>
<D:propstat>
<D:prop>
<lp1:resourcetype/>
<lp1:getetag>W/"2a-5f2b"</lp1:getetag>
</D:prop>
<D:status>HTTP/1.1 200 OK</D:status>
</D:propstat>
</D:response>
<D:response>
<D:href>/sync/BikeTo/activity/my%20ride.json</D:href>
<D:propstat><D:prop><lp1:getetag xmlns:lp1="DAV:"/></D:prop><D:status>HTTP/1.1 404 Not Found</D:status></D:propstat>
<D:propstat><D:prop><D:resourcetype/></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>
</D:response>
</D:multistatus>"#;

const NO_PREFIX: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<multistatus xmlns="DAV:">
  <response><href>/BikeTo/</href><propstat><prop><resourcetype><collection></collection></resourcetype><getetag></getetag></prop><status>HTTP/1.1 200 OK</status></propstat></response>
  <response><href>/BikeTo/fit/</href><propstat><prop><resourcetype><collection/></resourcetype></prop><status>HTTP/1.1 200 OK</status></propstat></response>
  <response><href>/BikeTo/a.fit</href><propstat><prop><resourcetype></resourcetype><getetag>"17a0b-12"</getetag></prop><status>HTTP/1.1 200 OK</status></propstat></response>
</multistatus>"#;

#[test]
fn nextcloud_multistatus() {
    let r = parse_multistatus(NEXTCLOUD).unwrap();
    assert_eq!(r.len(), 3);
    assert_eq!(r[0].path, "/remote.php/dav/files/me@mail.com/BikeTo/");
    assert!(r[0].is_dir && r[1].is_dir && !r[2].is_dir);
    assert_eq!(r[2].etag.as_deref(), Some("\"0f1e2d\""), "quotes kept, entities decoded");
    let kids = children("/remote.php/dav/files/me@mail.com/BikeTo/", r);
    assert_eq!(
        kids,
        vec![
            Entry { name: "activity".into(), etag: Some("\"6745a1b2c4\"".into()), is_dir: true },
            Entry { name: "format.json".into(), etag: Some("\"0f1e2d\"".into()), is_dir: false },
        ]
    );
}

#[test]
fn apache_multistatus() {
    let r = parse_multistatus(APACHE).unwrap();
    assert_eq!(r.len(), 3);
    assert_eq!(r[0].path, "/sync/BikeTo/activity/", "scheme and host dropped");
    assert_eq!(r[1].etag.as_deref(), Some("W/\"2a-5f2b\""), "weak etag verbatim");
    assert_eq!((r[2].path.as_str(), r[2].etag.as_deref(), r[2].is_dir), ("/sync/BikeTo/activity/my ride.json", None, false));
    let kids = children("/sync/BikeTo/activity", r);
    assert_eq!(names(&kids), ["01J0AAA.json", "my ride.json"]);
}

#[test]
fn unprefixed_multistatus() {
    let r = parse_multistatus(NO_PREFIX).unwrap();
    assert_eq!(r[0].etag, None, "empty etag is none");
    assert!(r[0].is_dir && r[1].is_dir);
    let kids = children("/BikeTo", r);
    assert_eq!(kids.len(), 2);
    assert_eq!((kids[1].name.as_str(), kids[1].etag.as_deref()), ("a.fit", Some("\"17a0b-12\"")));
}

#[test]
fn children_without_self_entry_skip_the_first() {
    // a server whose hrefs don't match the requested path exactly (proxy prefix)
    let r = parse_multistatus(NO_PREFIX).unwrap();
    let kids = children("/proxy/BikeTo", r);
    assert_eq!(names(&kids), ["fit", "a.fit"]);
}

#[test]
fn not_a_multistatus() {
    assert!(matches!(parse_multistatus("<html><body>Login</body></html>"), Err(DavError::Parse(_))));
    assert!(matches!(parse_multistatus("{\"ok\":true}"), Err(DavError::Parse(_))));
    assert!(matches!(parse_multistatus("<d:multistatus xmlns:d=\"DAV:\"><d:response"), Err(DavError::Parse(_))));
    assert_eq!(parse_multistatus("<d:multistatus xmlns:d=\"DAV:\"/>").unwrap(), vec![]);
}

// ---------------------------------------------------------------------------
// URLs

#[test]
fn local_addresses() {
    let local = |s: &str| is_local(s.parse().unwrap());
    for ip in ["192.168.178.12", "10.0.0.1", "172.16.4.2", "169.254.1.1", "100.64.0.1", "fd2c:7b06::1", "fe80::1", "::ffff:192.168.1.2"] {
        assert!(local(ip), "{ip}");
    }
    for ip in ["1.1.1.1", "172.32.0.1", "100.128.0.1", "2a02:a000::1", "127.0.0.1"] {
        assert!(!local(ip), "{ip}");
    }
}

#[test]
fn servers_on_the_local_network() {
    assert!(block_on(on_local_network("192.168.178.12")));
    assert!(block_on(on_local_network("http://[fd00::1]:8080/dav")));
    assert!(!block_on(on_local_network("https://1.1.1.1/remote.php/")));
    assert!(!block_on(on_local_network("not a url")));
}

#[test]
fn dav_roots() {
    assert_eq!(dav_root("https://cloud.example.com", "me"), "https://cloud.example.com/remote.php/dav/files/me/");
    assert_eq!(dav_root(" cloud.example.com/ ", "me@mail.com"), "https://cloud.example.com/remote.php/dav/files/me%40mail.com/");
    assert_eq!(dav_root("https://c.example.com/nc/", "a b"), "https://c.example.com/nc/remote.php/dav/files/a%20b/");
    assert_eq!(
        dav_root("https://c.example.com/remote.php/dav/files/me", "other"),
        "https://c.example.com/remote.php/dav/files/me/",
        "a full DAV URL is used as is"
    );
    assert_eq!(dav_root("https://c.example.com/remote.php/webdav/", "x"), "https://c.example.com/remote.php/webdav/");
    assert_eq!(plain_root("http://localhost:8080"), "http://localhost:8080/");
}

#[test]
fn joins_encode_segments() {
    assert_eq!(join("https://h/r/", "", true), "https://h/r/");
    assert_eq!(join("https://h/r", "activity", true), "https://h/r/activity/");
    assert_eq!(join("https://h/r/", "settings/garminOwner.json", false), "https://h/r/settings/garminOwner.json");
    assert_eq!(join("https://h/r/", "My Folder/a#b.json", false), "https://h/r/My%20Folder/a%23b.json");
    assert_eq!(decode("a%20b%40c"), "a b@c");
}

#[test]
fn format_files() {
    assert_eq!(read_format(&format_json()), Ok(1));
    assert_eq!(read_format(br#"{"format": 2, "app": "BikeTo"}"#), Ok(2));
    assert!(read_format(b"nope").is_err());
    assert!(read_format(b"{}").is_err());
}

// ---------------------------------------------------------------------------
// Planning

fn l(path: &str, updated_at: i64) -> LocalRec {
    LocalRec { path: path.into(), updated_at }
}

fn r(path: &str, etag: &str) -> RemoteRec {
    RemoteRec { path: path.into(), etag: Some(etag.into()) }
}

fn ix(entries: &[(&str, Option<&str>, i64)]) -> Index {
    entries.iter().map(|(p, e, u)| (p.to_string(), IndexEntry { etag: e.map(str::to_string), updated_at: *u })).collect()
}

#[test]
fn first_sync_fetches_everything_and_pushes_what_the_server_lacks() {
    let local = [l("activity/a.json", 5), l("activity/b.json", 5)];
    let remote = [r("activity/b.json", "\"1\""), r("plan/p.json", "\"2\"")];
    let p = plan_records(&local, &remote, &Index::new());
    assert_eq!(p.fetch, ["activity/b.json", "plan/p.json"]);
    assert_eq!(p.push, ["activity/a.json", "activity/b.json"], "b not in the index yet");
    // after the fetch b is indexed with the remote record's updatedAt
    let p = plan_records(&local, &remote, &ix(&[("activity/b.json", Some("\"1\""), 5), ("plan/p.json", Some("\"2\""), 3)]));
    assert_eq!(p.fetch, Vec::<String>::new());
    assert_eq!(p.push, ["activity/a.json"]);
}

#[test]
fn only_changes_move() {
    let index = ix(&[("a.json", Some("\"1\""), 10), ("b.json", Some("\"2\""), 10), ("c.json", None, 10)]);
    let local = [l("a.json", 10), l("b.json", 11), l("c.json", 10)];
    let remote = [r("a.json", "\"1\""), r("b.json", "\"2\""), r("c.json", "\"9\"")];
    let p = plan_records(&local, &remote, &index);
    assert_eq!(p.fetch, ["c.json"], "a null etag (none on PUT) is refetched once");
    assert_eq!(p.push, ["b.json"]);
    // a file deleted on the server goes up again
    let p = plan_records(&local, &remote[..2], &index);
    assert_eq!(p.push, ["b.json", "c.json"]);
    // a remote change is fetched even when the local record changed too
    let p = plan_records(&local, &[r("b.json", "\"3\"")], &index);
    assert_eq!(p.fetch, ["b.json"]);
}

#[test]
fn fit_plan() {
    let live = [("a".to_string(), true), ("b".to_string(), false), ("c".to_string(), true), ("d".to_string(), false)];
    let dead = ["x".to_string(), "y".to_string()];
    let remote = [r("fit/b.fit", "\"1\""), r("fit/c.fit", "\"2\""), r("fit/x.fit", "\"3\""), r("fit/other.txt", "\"4\"")];
    let p = plan_fit(&live, &dead, &remote);
    assert_eq!(p.push, ["a"]);
    assert_eq!(p.fetch, ["b"]);
    assert_eq!(p.delete, ["x"]);
}

// ---------------------------------------------------------------------------
// The protocol against the fake store

/// What the sync tests count on. Its concurrent writer, lock and failure hooks are used there.
#[test]
fn fake_store_protocol() {
    block_on(async {
        let s = FakeStore::new();
        let file = "BikeTo/a.json";
        let put = |body: &[u8], cond| s.put(file, body.to_vec(), cond);
        assert_eq!(s.list("BikeTo").await, Err(DavError::NotFound));
        assert!(matches!(put(b"1", Cond::IfNoneMatch).await, Err(DavError::Http(409, _))), "no parent");
        assert!(matches!(s.mkcol("a/b").await, Err(DavError::Http(409, _))), "no parent");
        s.mkcol("BikeTo").await.unwrap();
        s.mkcol("BikeTo").await.unwrap(); // exists: fine

        // create once, then only overwrite the version we know
        let e1 = put(b"1", Cond::IfNoneMatch).await.unwrap().unwrap();
        assert_eq!(put(b"x", Cond::IfNoneMatch).await, Err(DavError::Precondition));
        let e2 = put(b"2", Cond::IfMatch(e1.clone())).await.unwrap().unwrap();
        assert_ne!(e1, e2);
        assert_eq!(put(b"3", Cond::IfMatch(e1)).await, Err(DavError::Precondition), "stale etag");
        assert_eq!(s.get(file).await, Ok((b"2".to_vec(), Some(e2.clone()))));
        s.mkcol("BikeTo/activity").await.unwrap();
        assert_eq!(
            s.list("BikeTo").await.unwrap(),
            [
                Entry { name: "activity".into(), etag: None, is_dir: true },
                Entry { name: "a.json".into(), etag: Some(e2), is_dir: false },
            ]
        );

        // servers that send no etag on PUT
        s.state().no_etag_on_put = true;
        assert_eq!(put(b"4", Cond::None).await, Ok(None));

        s.delete("BikeTo/nope.json").await.unwrap(); // gone: fine
        s.delete(file).await.unwrap();
        assert_eq!(s.get(file).await, Err(DavError::NotFound));
        s.delete("BikeTo").await.unwrap();
        assert_eq!(s.list("BikeTo").await, Err(DavError::NotFound));
    });
}

/// Against a real server: `BIKETO_DAV_URL`, `BIKETO_DAV_USER`, `BIKETO_DAV_PASS`
/// (Nextcloud, or `rclone serve webdav`). Uses and deletes `BikeTo-test-{random}`.
#[test]
#[ignore]
fn real_server_round_trip() {
    let (Ok(url), Ok(user), Ok(pass)) = (std::env::var("BIKETO_DAV_URL"), std::env::var("BIKETO_DAV_USER"), std::env::var("BIKETO_DAV_PASS")) else {
        panic!("set BIKETO_DAV_URL, BIKETO_DAV_USER and BIKETO_DAV_PASS");
    };
    block_on(async {
        let mut c = Client::new(&dav_root(&url, &user), &user, &pass);
        if matches!(c.list("").await, Err(DavError::NotFound) | Err(DavError::Parse(_))) {
            c = c.at(&plain_root(&url));
        }
        c.list("").await.expect("DAV root");
        let folder = format!("BikeTo-test-{}", uuid::Uuid::new_v4().simple());
        c.mkcol(&folder).await.unwrap();
        let root = c.at(&join(c.base(), &folder, true));
        let result = async {
            root.mkcol("activity").await?;
            let e1 = root.put("format.json", format_json(), Cond::IfNoneMatch).await?;
            assert_eq!(root.put("format.json", format_json(), Cond::IfNoneMatch).await, Err(DavError::Precondition));
            let listed = root.list("").await?;
            let f = listed.iter().find(|e| e.name == "format.json").expect("format.json listed");
            if let Some(e1) = &e1 {
                assert_eq!(f.etag.as_ref(), Some(e1), "PUT and PROPFIND etags agree");
            }
            let etag = f.etag.clone().expect("etag");
            assert!(listed.iter().any(|e| e.name == "activity" && e.is_dir));
            root.put("activity/a b.json", b"{}".to_vec(), Cond::IfNoneMatch).await?;
            let kids = root.list("activity").await?;
            assert_eq!(names(&kids), ["a b.json"]);
            root.put("format.json", format_json(), Cond::IfMatch(etag.clone())).await?;
            assert_eq!(root.put("format.json", format_json(), Cond::IfMatch(etag)).await, Err(DavError::Precondition));
            assert_eq!(root.get("nope.json").await.map(|_| ()), Err(DavError::NotFound));
            let (body, _) = root.get("activity/a b.json").await?;
            assert_eq!(body, b"{}");
            root.delete("activity/a b.json").await?;
            root.delete("nope.json").await?;
            Ok::<(), DavError>(())
        }
        .await;
        c.delete(&folder).await.unwrap();
        result.unwrap();
    });
}

#[test]
fn a_locked_file_is_named() {
    let body = r#"<?xml version="1.0" encoding="utf-8"?>
<d:error xmlns:d="DAV:" xmlns:s="http://sabredav.org/ns">
  <s:exception>Sabre\DAV\Exception\Locked</s:exception>
  <s:message/>
  <d:lock-token-submitted>
    <d:href>files/me/My%20BikeTo/threshold/a.json</d:href>
  </d:lock-token-submitted>
</d:error>"#;
    assert_eq!(locked_path(body), "files/me/My BikeTo/threshold/a.json");
    assert_eq!(locked_path("<html>locked</html>"), "");
    let m = DavError::Locked(locked_path(body)).to_string();
    assert!(m.contains("threshold/a.json is locked on the server") && m.contains("unlock it in Nextcloud"), "{m}");
    assert!(!m.contains("files/me"), "{m}");
    assert!(DavError::Locked(String::new()).to_string().starts_with("locked on the server"));
}
