mod activities;
mod analytics;
mod backup;
mod devices;
mod editor;
mod garmin;
mod gateway;
mod insights;
mod library;
mod phone;
mod plan;
#[cfg(test)]
mod plan_sim;
mod recorder;
mod ride;
mod settings;
mod storage;
mod thresholds;
mod sync;
#[cfg(test)]
mod testutil;
mod wear;
mod week;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(
            tauri_plugin_log::Builder::default()
                .level(if cfg!(debug_assertions) { log::LevelFilter::Debug } else { log::LevelFilter::Info })
                .build(),
        )
        .plugin(tauri_plugin_blec::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(phone::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // Local storage (D-22); the stored rider settings feed the ride engine.
            let db = activities::init(app.handle());
            wear::load_tz(db.dir());
            settings::load_into(&db.conn(), &app.state::<ride::Rides>());
            // Seed the threshold history now, before the sync tasks can write a first entry
            // (a non-empty history is never seeded, D-50).
            thresholds::migrate(&db, storage::now_ms(), wear::tz(None));
            library::init(&db);
            app.manage(db);
            // WebDAV push 30 s after the last local change (D-45)
            tauri::async_runtime::spawn(sync::debounce_task(app.handle().clone()));
            Ok(())
        })
        .manage(devices::Devices::default())
        .manage(ride::Rides::default())
        .manage(gateway::Gateway::default())
        .manage(week::Undo::default())
        .manage(analytics::Backfill::default())
        .manage(garmin::GarminSync::default())
        .manage(sync::WebdavSync::default())
        .invoke_handler(tauri::generate_handler![
            devices::ble_scan,
            devices::trainer_connect,
            devices::controller_connect,
            devices::hr_connect,
            devices::devices_restore,
            devices::device_disconnect,
            gateway::gateway_status,
            gateway::gateway_start,
            gateway::gateway_stop,
            gateway::gateway_buttons,
            ride::ride_load_free_ride,
            ride::ride_load_workout,
            ride::ride_load_session,
            ride::ride_command,
            ride::ride_current,
            ride::ride_unload,
            ride::ride_settings_set,
            settings::settings_all,
            settings::rider_set,
            thresholds::hr_zones_set,
            thresholds::hr_zones_preview,
            thresholds::thresholds_list,
            thresholds::threshold_preview,
            thresholds::threshold_save,
            thresholds::threshold_delete,
            settings::preferences_set,
            settings::controls_set,
            settings::training_set,
            settings::storage_info,
            garmin::garmin_status,
            garmin::garmin_disconnect,
            garmin::garmin_login_ticket,
            garmin::garmin_connect_window,
            garmin::garmin_connect_inline,
            garmin::garmin_options_set,
            garmin::garmin_history_import,
            garmin::garmin_gear_list,
            garmin::garmin_gear_set,
            garmin::garmin_readiness,
            garmin::garmin_take_over,
            sync::sync_status,
            sync::sync_configure,
            sync::sync_disconnect,
            sync::sync_stop,
            sync::sync_device_name_set,
            sync::sync_all,
            backup::backup_export,
            backup::backup_restore,
            activities::activity_list,
            activities::activity_get,
            activities::activity_set_rpe,
            activities::activity_delete,
            activities::activity_fit_path,
            activities::activity_export_fit,
            activities::recovery_list,
            activities::recovery_save,
            activities::recovery_discard,
            analytics::analytics_dashboard,
            analytics::analytics_stats,
            analytics::activity_analysis,
            analytics::activity_workout,
            analytics::ride_profiles,
            insights::ride_insight,
            insights::ride_compare,
            insights::power_curve_period,
            insights::block_reviews,
            analytics::activity_import_pick,
            analytics::goals_set,
            ride::recovery_continue,
            library::workout_list,
            library::workout_get,
            library::workout_save,
            library::workout_delete,
            library::workout_delete_many,
            library::workout_duplicate,
            library::workout_set_favorite,
            library::workout_import_zwo,
            library::workout_export_zwo,
            editor::workout_preview,
            editor::workout_indoor_preview,
            editor::workout_generate,
            editor::workout_generate_swap,
            plan::plan_context,
            plan::plan_preview,
            plan::plan_create,
            plan::plan_delete,
            plan::plan_regrid_preview,
            plan::plan_regrid,
            plan::plan_set_events,
            plan::plan_adapt,
            plan::strength_overview,
            plan::plan_rest_policy,
            plan::calendar_range,
            plan::availability_window,
            plan::availability_set,
            week::week_preview,
            week::week_apply,
            week::week_undo,
            week::session_days,
            plan::week_reset,
            plan::today,
            plan::session_move,
            plan::session_reset,
            plan::session_add_group,
            plan::session_skip,
            plan::session_refuse_ride,
            plan::session_count_ride,
            plan::session_ease,
            plan::session_undo_ease,
            plan::session_feedback,
            plan::session_schedule,
            plan::plan_goal_focus,
            plan::session_delete,
            plan::plan_export_zwo,
            plan::activity_ftp_estimate,
            wear::gear_overview,
            wear::bike_save,
            wear::bike_delete,
            wear::bike_backfill_preview,
            wear::bike_backfill,
            wear::component_save,
            wear::component_install,
            wear::component_set_installs,
            wear::component_retire,
            wear::component_replace,
            wear::component_delete,
            wear::maintenance_save,
            wear::maintenance_done,
            wear::maintenance_log_delete,
            wear::maintenance_delete,
            wear::activity_set_bike,
            wear::activity_set_sport,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
