//! The phone's side of a ride: a foreground service that keeps it running with the screen off,
//! its notification, and the sounds. `velo_core::alerts` decides, `RidePlugin.kt` performs.
//! It also asks for access to the local network, and does the same for the gateway (D-67). Everywhere but Android this does nothing.

use tauri::plugin::TauriPlugin;
use tauri::AppHandle;
use velo_core::alerts::{Notice, Sound};

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub enum Msg {
    Start { name: String, keep_screen_on: bool },
    Update(Notice),
    Sound(Sound),
    Stop,
    /// The gateway runs: the same service, with a Stop button; and its services on the network.
    ShareStart { name: String, services: Vec<Service> },
    ShareStop,
    /// Keep the screen on, or no longer (not during a ride, which has its own setting).
    KeepAwake(bool),
}

/// A service to announce on the network (DNS-SD).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(serde::Serialize, Clone, Debug)]
pub struct Service {
    pub name: String,
    /// Such as `_openbikecontrol._tcp`.
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub port: u16,
    pub txt: std::collections::BTreeMap<&'static str, String>,
}

#[cfg(target_os = "android")]
mod android {
    use super::Msg;
    use tauri::ipc::Channel;
    use tauri::plugin::PluginHandle;
    use tauri::{AppHandle, Manager, Wry};
    use tokio::sync::mpsc;

    pub struct Phone(pub mpsc::UnboundedSender<Msg>, pub PluginHandle<Wry>);

    #[derive(serde::Deserialize)]
    struct Answer {
        granted: bool,
    }

    /// The question waits for the app to be on screen: after a minute it counts as a no.
    pub async fn local_network(app: &AppHandle) -> bool {
        let Some(plugin) = app.try_state::<Phone>().map(|p| p.1.clone()) else { return true };
        let ask = plugin.run_mobile_plugin_async::<Answer>("localNetwork", ());
        match tokio::time::timeout(std::time::Duration::from_secs(60), ask).await {
            Ok(Ok(a)) => a.granted,
            Ok(Err(e)) => {
                log::warn!("local network permission: {e}");
                true
            }
            Err(_) => false,
        }
    }

    /// Performs the messages one after the other, so they keep their order without the ride
    /// ever waiting for the phone.
    pub async fn run(app: AppHandle, plugin: PluginHandle<Wry>, mut rx: mpsc::UnboundedReceiver<Msg>) {
        while let Some(m) = rx.recv().await {
            let r = match m {
                Msg::Start { name, keep_screen_on } => {
                    let app = app.clone();
                    let toggle = Channel::<serde_json::Value>::new(move |_| {
                        crate::ride::toggle_pause(&app);
                        Ok(())
                    });
                    let args = serde_json::json!({ "name": name, "keepScreenOn": keep_screen_on, "toggle": toggle });
                    plugin.run_mobile_plugin_async::<serde_json::Value>("start", args).await
                }
                Msg::Update(n) => plugin.run_mobile_plugin_async("update", n).await,
                Msg::Sound(s) => plugin.run_mobile_plugin_async("sound", serde_json::json!({ "sound": s })).await,
                Msg::KeepAwake(on) => plugin.run_mobile_plugin_async("keepAwake", serde_json::json!({ "on": on })).await,
                Msg::ShareStart { name, services } => {
                    let app = app.clone();
                    let stop = Channel::<serde_json::Value>::new(move |_| {
                        crate::gateway::stop(&app);
                        Ok(())
                    });
                    let args = serde_json::json!({ "name": name, "services": services, "stop": stop });
                    plugin.run_mobile_plugin_async::<serde_json::Value>("shareStart", args).await
                }
                Msg::ShareStop => plugin.run_mobile_plugin_async("shareStop", ()).await,
                Msg::Stop => plugin.run_mobile_plugin_async("stop", ()).await,
            };
            if let Err(e) = r {
                log::warn!("phone: {e}");
            }
        }
    }

    pub fn send(app: &AppHandle, m: Msg) {
        if let Some(p) = app.try_state::<Phone>() {
            let _ = p.0.send(m);
        }
    }
}

pub fn init() -> TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("ride-phone")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            {
                use tauri::Manager;
                let plugin = _api.register_android_plugin("com.biketo.app", "RidePlugin")?;
                let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
                _app.manage(android::Phone(tx, plugin.clone()));
                tauri::async_runtime::spawn(android::run(_app.clone(), plugin, rx));
            }
            Ok(())
        })
        .build()
}

/// Whether the app may reach the local network (Android 17 asks the rider, once or twice).
pub async fn local_network(app: &AppHandle) -> bool {
    #[cfg(target_os = "android")]
    return android::local_network(app).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        true
    }
}

pub fn send(app: &AppHandle, m: Msg) {
    #[cfg(target_os = "android")]
    android::send(app, m);
    #[cfg(not(target_os = "android"))]
    let _ = (app, m);
}
