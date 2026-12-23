//! Local backup and restore (D-22, D-45): one zip with the WebDAV layout
//! (`format.json`, `{kind}/{id}.json`, `fit/{id}.fit`). Restore merges (newest wins, the
//! sync's post-pull rules); it never wipes.

use crate::ride::Rides;
use crate::storage::{self, Db};
use crate::sync;
use serde::Serialize;
use std::io::{Read, Write};
use tauri::{AppHandle, Manager};
use velo_core::activity::Activity;
use velo_core::analytics::Day;

type Result<T> = std::result::Result<T, String>;

/// What a restore did.
#[derive(Clone, PartialEq, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    /// Record files read.
    pub records: u32,
    /// Newer than the local copy, and written.
    pub applied: u32,
    /// FIT files added (only when missing locally).
    pub fit: u32,
    /// Duplicates tombstoned and plans deleted by the post-pull rules.
    pub merged: u32,
    pub errors: Vec<String>,
}

/// The backup zip: every record of the synced kinds, tombstones included, and the FIT of
/// every live activity that has one.
pub fn export_zip(db: &Db) -> Result<Vec<u8>> {
    use zip::write::SimpleFileOptions;
    let (records, live) = {
        let conn = db.conn();
        (storage::list_raw(&conn)?, storage::list::<Activity>(&conn)?)
    };
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let e = |e: zip::result::ZipError| e.to_string();
    z.start_file("format.json", opts).map_err(e)?;
    z.write_all(&velo_sync::webdav::format_json()).map_err(|e| e.to_string())?;
    for r in records.iter().filter(|r| sync::known(&r.kind, &r.id)) {
        z.start_file(sync::record_path(&r.kind, &r.id), opts).map_err(e)?;
        z.write_all(r.json.as_bytes()).map_err(|e| e.to_string())?;
    }
    for a in &live {
        if let Ok(bytes) = std::fs::read(storage::fit_path(db.dir(), &a.id)) {
            // FIT files hardly compress; store them
            z.start_file(format!("fit/{}.fit", a.id), SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored))
                .map_err(e)?;
            z.write_all(&bytes).map_err(|e| e.to_string())?;
        }
    }
    Ok(z.finish().map_err(e)?.into_inner())
}

/// An id that is safe as a file name.
fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Merge a backup zip into the database: newest wins per record, missing FIT files are
/// added, then the post-pull rules; the result counts as a local change (a configured
/// WebDAV pushes it).
pub fn restore_zip(db: &Db, rides: &Rides, bytes: &[u8], now_ms: i64) -> Result<RestoreReport> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| "This is not a BikeTo backup (not a zip file)".to_string())?;
    let read = |z: &mut zip::ZipArchive<std::io::Cursor<&[u8]>>, i: usize| -> Result<(String, Vec<u8>)> {
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        let name = f.name().map_err(|e| e.to_string())?.to_string();
        let mut out = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut out).map_err(|e| e.to_string())?;
        Ok((name, out))
    };
    let format = (0..z.len()).find(|&i| z.name_for_index(i).is_some_and(|n| n.is_ok_and(|n| n == "format.json")));
    let Some(fi) = format else { return Err("This is not a BikeTo backup (no format.json)".into()) };
    let (_, fb) = read(&mut z, fi)?;
    match velo_sync::webdav::read_format(&fb) {
        Ok(f) if f > velo_sync::webdav::FORMAT => return Err("This backup was made by a newer BikeTo".into()),
        Ok(_) => {}
        Err(_) => return Err("This is not a BikeTo backup (unreadable format.json)".into()),
    }
    let mut report = RestoreReport::default();
    for i in 0..z.len() {
        let (name, body) = match read(&mut z, i) {
            Ok(x) => x,
            Err(e) => {
                report.errors.push(format!("Entry {i}: {e}"));
                continue;
            }
        };
        if name == "format.json" || name.ends_with('/') {
            continue;
        }
        if let Some(id) = name.strip_prefix("fit/").and_then(|n| n.strip_suffix(".fit")) {
            if !safe_id(id) {
                report.errors.push(format!("{name}: unexpected file name"));
                continue;
            }
            let path = storage::fit_path(db.dir(), id);
            if !path.exists() {
                match storage::write_atomic(&path, &body) {
                    Ok(()) => report.fit += 1,
                    Err(e) => report.errors.push(format!("{name}: {e}")),
                }
            }
            continue;
        }
        let Some((kind, id)) = sync::split_path(&name) else { continue };
        if !sync::known(kind, id) {
            continue;
        }
        report.records += 1;
        match sync::apply_record(db, kind, id, &body) {
            Ok(a) if a.written => {
                report.applied += 1;
            }
            Ok(_) => {}
            Err(e) => report.errors.push(format!("{name}: {e}")),
        }
    }
    // a FIT restored for a tombstoned activity is not kept
    for a in storage::list_all::<Activity>(&db.conn())?.iter().filter(|a| a.deleted) {
        let _ = std::fs::remove_file(storage::fit_path(db.dir(), &a.id));
    }
    if report.applied > 0 {
        report.merged = sync::post_pull(db, now_ms)?;
        crate::settings::load_into(&db.conn(), rides);
    }
    if report.fit > 0 {
        crate::analytics::backfill(db, now_ms);
    }
    if report.applied > 0 || report.fit > 0 {
        storage::note_change();
    }
    Ok(report)
}

/// `biketo-backup-YYYY-MM-DD.zip` (local date).
fn file_name(now_ms: i64, tz: i32) -> String {
    format!("biketo-backup-{}.zip", Day::of_ms(now_ms, tz))
}

/// Save a backup through the save dialog (Android: SAF "create document"). Returns the
/// chosen location, `null` if cancelled.
#[tauri::command]
pub async fn backup_export(app: AppHandle, tz_offset_min: Option<i32>) -> Result<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    use tauri_plugin_fs::{FsExt, OpenOptions};

    let tz = crate::wear::tz(tz_offset_min);
    let app2 = app.clone();
    let bytes = tauri::async_runtime::spawn_blocking(move || export_zip(&app2.state::<Db>())).await.map_err(|e| e.to_string())??;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let dialog = app.dialog().file().set_file_name(file_name(storage::now_ms(), tz));
    #[cfg(target_os = "android")]
    let dialog = dialog.add_filter("Backup", &["application/zip"]);
    #[cfg(not(target_os = "android"))]
    let dialog = dialog.add_filter("BikeTo backup", &["zip"]);
    dialog.save_file(move |p| {
        let _ = tx.send(p);
    });
    let Some(path) = rx.await.map_err(|e| e.to_string())? else { return Ok(None) };
    let shown = path.to_string();
    let mut opts = OpenOptions::new();
    opts.read(false).write(true).create(true).truncate(true);
    let mut f = app.fs().open(path, opts).map_err(|e| format!("cannot open {shown}: {e}"))?;
    f.write_all(&bytes).map_err(|e| e.to_string())?;
    f.sync_all().ok();
    Ok(Some(shown))
}

/// Pick a backup zip and merge it in. `null` if cancelled; refused during a ride.
#[tauri::command]
pub async fn backup_restore(app: AppHandle, tz_offset_min: Option<i32>) -> Result<Option<RestoreReport>> {
    use tauri_plugin_dialog::DialogExt;
    use tauri_plugin_fs::FsExt;

    crate::wear::tz(tz_offset_min);
    if app.state::<Rides>().riding() {
        return Err("Restore waits until the ride is over".into());
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    let dialog = app.dialog().file().set_title("Restore a BikeTo backup");
    #[cfg(target_os = "android")]
    let dialog = dialog.add_filter("Backup", &["application/zip"]);
    #[cfg(not(target_os = "android"))]
    let dialog = dialog.add_filter("BikeTo backup", &["zip"]);
    dialog.pick_file(move |p| {
        let _ = tx.send(p);
    });
    let Some(path) = rx.await.map_err(|e| e.to_string())? else { return Ok(None) };
    let report = tauri::async_runtime::spawn_blocking(move || {
        let bytes = app.fs().read(path).map_err(|e| format!("cannot read the file: {e}"))?;
        restore_zip(&app.state::<Db>(), &app.state::<Rides>(), &bytes, storage::now_ms())
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(Some(report))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_file_name() {
        // 2026-11-21 23:30 UTC is the 22nd at UTC+1
        assert_eq!(file_name(1_795_303_800_000, 0), "biketo-backup-2026-11-21.zip");
        assert_eq!(file_name(1_795_303_800_000, 60), "biketo-backup-2026-11-22.zip");
        assert!(safe_id("01J0ABC") && safe_id("2026-11-21") && !safe_id("../x") && !safe_id("a/b") && !safe_id(""));
    }
}
