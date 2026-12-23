//! Storage-backed commands: rider settings, saved activities, FIT export and the
//! recovery of unfinished rides.

use crate::recorder::{self, Recorded};
use crate::storage::{self, Db, PendingRide};
use tauri::{AppHandle, Manager, State};
use crate::plan::blocking;
use velo_core::activity::Activity;

/// Open the database in the app data dir (falls back to memory so the app still runs).
pub fn init(app: &AppHandle) -> Db {
    let dir = app.path().app_data_dir().unwrap_or_else(|_| std::env::temp_dir().join("biketo"));
    let opened = std::fs::create_dir_all(&dir)
        .map_err(|e| e.to_string())
        .and_then(|_| storage::open(&dir.join("biketo.db")).map_err(|e| e.to_string()));
    let conn = match opened {
        Ok(c) => c,
        Err(e) => {
            log::error!("cannot open the database in {}: {e}; using memory", dir.display());
            storage::open_in_memory().expect("in-memory SQLite")
        }
    };
    Db::new(conn, dir)
}

/// Saved activities (no tombstones), newest first.
#[tauri::command]
pub async fn activity_list(app: AppHandle) -> Result<Vec<Activity>, String> {
    blocking(app, move |db| storage::list(&db.conn())).await
}

#[tauri::command]
pub async fn activity_get(app: AppHandle, id: String) -> Result<Activity, String> {
    blocking(app, move |db| {
        storage::get::<Activity>(&db.conn(), &id)?
            .filter(|a| !a.deleted)
            .ok_or_else(|| "Activity not found".into())
    })
    .await
}

/// Set (`1..=10`) or clear (`null`) the RPE (D-23).
#[tauri::command]
pub async fn activity_set_rpe(app: AppHandle, id: String, rpe: Option<u8>) -> Result<Activity, String> {
    blocking(app, move |db| {
        let conn = db.conn();
        let mut a = storage::get::<Activity>(&conn, &id)?.ok_or("Activity not found")?;
        a.set_rpe(rpe, storage::stamp(&conn, "activity", &id, storage::now_ms())).map_err(|e| e.to_string())?;
        storage::put(&conn, &a)?;
        Ok(a)
    })
    .await
}

/// Delete: tombstone the record (D-09) and remove the local FIT file.
#[tauri::command]
pub async fn activity_delete(app: AppHandle, id: String) -> Result<(), String> {
    blocking(app, move |db| {
        let conn = db.conn();
        let mut a = storage::get::<Activity>(&conn, &id)?.ok_or("Activity not found")?;
        a.delete(storage::stamp(&conn, "activity", &id, storage::now_ms()));
        storage::put(&conn, &a)?;
        let _ = std::fs::remove_file(storage::fit_path(db.dir(), &id));
        Ok(())
    })
    .await
}

/// Path of the activity's FIT file in the app data dir.
#[tauri::command]
pub fn activity_fit_path(db: State<'_, Db>, id: String) -> Result<String, String> {
    let p = storage::fit_path(db.dir(), &id);
    if !p.exists() {
        return Err("No FIT file for this activity".into());
    }
    Ok(p.to_string_lossy().into_owned())
}

/// Suggested export file name: `2026-11-21_1805_SST_3x10.fit` (UTC date of the start).
pub fn export_file_name(a: &Activity) -> String {
    let secs = a.start_time.div_euclid(1000);
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let tod = secs.rem_euclid(86_400);
    let name: String = a
        .name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' })
        .collect::<String>()
        .split('_')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("_");
    let name = if name.is_empty() { "ride".to_string() } else { name.chars().take(40).collect() };
    format!("{y:04}-{m:02}-{d:02}_{:02}{:02}_{name}.fit", tod / 3600, tod % 3600 / 60)
}

/// Days since 1970-01-01 → (year, month, day), proleptic Gregorian (H. Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Ask where to save the FIT file (desktop: save dialog; Android: the system
/// "create document" picker, SAF) and copy it there. Returns the chosen location, or
/// `null` when cancelled.
#[tauri::command]
pub async fn activity_export_fit(app: AppHandle, id: String) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    use tauri_plugin_fs::{FsExt, OpenOptions};
    use std::io::Write;

    let (bytes, file_name) = {
        let db = app.state::<Db>();
        let a = storage::get::<Activity>(&db.conn(), &id)?.ok_or("Activity not found")?;
        let bytes = std::fs::read(storage::fit_path(db.dir(), &id)).map_err(|e| format!("FIT file missing: {e}"))?;
        (bytes, export_file_name(&a))
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    let dialog = app.dialog().file().set_file_name(&file_name);
    // Android maps filters to MIME types; ".fit" has none, so ask for a generic binary.
    #[cfg(target_os = "android")]
    let dialog = dialog.add_filter("FIT", &["application/octet-stream"]);
    #[cfg(not(target_os = "android"))]
    let dialog = dialog.add_filter("FIT activity", &["fit"]);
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

/// Unfinished rides left by a crash (the ride in progress, if any, excluded).
#[tauri::command]
pub async fn recovery_list(app: AppHandle) -> Result<Vec<PendingRide>, String> {
    blocking(app, move |db| {
        Ok(storage::journal_pending(&db.conn())?
            .into_iter()
            .filter(|p| !recorder::is_live(&p.ride_id))
            .collect())
    })
    .await
}

/// Save an unfinished ride as an activity (too-short rides are dropped: `activity` null).
#[tauri::command]
pub async fn recovery_save(app: AppHandle, ride_id: String) -> Result<Recorded, String> {
    blocking(app, move |db| {
        if recorder::is_live(&ride_id) {
            return Err("This ride is still in progress".into());
        }
        let mut conn = db.conn();
        let meta = storage::journal_meta(&conn, &ride_id)?.ok_or("Unfinished ride not found")?;
        let samples = storage::journal_samples(&conn, &ride_id)?;
        let now = storage::now_ms();
        Ok(match recorder::finalize(&mut conn, db.dir(), &meta, &samples, now)? {
            Some(a) => Recorded::saved(&conn, a, now),
            None => Recorded::not_saved(recorder::too_short_note()),
        })
    })
    .await
}

#[tauri::command]
pub async fn recovery_discard(app: AppHandle, ride_id: String) -> Result<(), String> {
    blocking(app, move |db| {
        if recorder::is_live(&ride_id) {
            return Err("This ride is still in progress".into());
        }
        storage::journal_clear(&db.conn(), &ride_id)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{activity, NOW};
    use velo_core::activity::{Source, Sport};

    #[test]
    fn civil_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        assert_eq!(civil_from_days(20_513), (2026, 3, 1));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
    }

    #[test]
    fn export_names() {
        let mut a = activity("x", Sport::IndoorCycling, Source::App, NOW);
        a.name = "SST 3×10 / hard!".into();
        assert_eq!(export_file_name(&a), "2026-11-21_1805_SST_3_10_hard.fit");
        a.name = "  ".into();
        assert_eq!(export_file_name(&a), "2026-11-21_1805_ride.fit");
    }
}
