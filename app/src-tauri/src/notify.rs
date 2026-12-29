//! Notifications outside the window. They say who wrote, never what: chats are
//! encrypted, and the system keeps notifications in plain text.
//!
//! A computer shows them while Rivet runs in the background. A phone stops
//! background apps, so `NewsJob.kt` asks the server every quarter of an hour.
use crate::Res;
use tauri::{AppHandle, Manager};

#[cfg(desktop)]
mod system {
    use super::*;
    use notify_rust::NotificationResponse;

    pub async fn set(_app: &AppHandle, on: bool, _ask: bool) -> Res<bool> {
        Ok(on)
    }

    pub async fn forget(_app: &AppHandle) {}

    /// Automated tests read what would have been shown from a file.
    fn for_test(name: &str) -> bool {
        use std::io::Write;
        let Some(path) = std::env::var_os("RIVET_TEST_NOTIFY").filter(|_| cfg!(debug_assertions)) else { return false };
        let file = std::fs::OpenOptions::new().create(true).append(true).open(path);
        file.and_then(|mut f| writeln!(f, "{name}")).is_ok()
    }

    pub async fn show(app: AppHandle, name: String) -> bool {
        if for_test(&name) {
            return false;
        }
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
        }
        #[cfg(windows)]
        let sender = app.config().identifier.clone();
        // Waits until the notification is clicked or goes away.
        let shown = tauri::async_runtime::spawn_blocking(move || {
            let mut note = notify_rust::Notification::new();
            note.appname("Rivet").summary(&name).body("Sent you a message.");
            // Windows only accepts names of installed apps.
            #[cfg(windows)]
            if !cfg!(debug_assertions) {
                note.app_id(&sender);
            }
            #[cfg(target_os = "linux")]
            note.action("default", "Open");
            let mut clicked = false;
            let shown = note.show().map_err(|e| e.to_string())?;
            let listen = |answer: &NotificationResponse| {
                clicked = matches!(answer, NotificationResponse::Default | NotificationResponse::Action(_));
            };
            shown.wait_for_response(listen).map_err(|e| e.to_string())?;
            Ok::<_, String>(clicked)
        });
        match shown.await {
            Ok(Ok(true)) => {
                come_forward(&app);
                true
            }
            Ok(Err(error)) => {
                eprintln!("notification: {error}");
                false
            }
            _ => false,
        }
    }

    /// Brings the window back from behind others, or from the taskbar.
    pub fn come_forward(app: &AppHandle) {
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
    }
}

#[cfg(target_os = "android")]
mod system {
    use super::*;
    use crate::State;
    use rivet_client::{ApiClient, ClientError};
    use rivet_types::api::{Done, NotifyToken};
    use serde::Deserialize;
    use serde_json::json;
    use std::time::Duration;
    use tauri::{Wry, plugin::PluginHandle};

    /// `PhonePlugin.kt`.
    pub struct Phone(pub PluginHandle<Wry>);

    #[derive(Deserialize)]
    struct Status {
        allowed: bool,
        /// Whose messages the phone looks for now.
        owner: Option<String>,
        token: Option<String>,
    }

    async fn ask_phone(app: &AppHandle, command: &str, about: serde_json::Value) -> Res<Status> {
        app.state::<Phone>().0.run_mobile_plugin_async(command, about).await.map_err(|e| {
            eprintln!("notifications: {e}");
            ClientError::new("notify", "Notifications couldn't be changed on this phone.")
        })
    }

    pub async fn set(app: &AppHandle, on: bool, ask: bool) -> Res<bool> {
        let state = app.state::<State>();
        let key = state.key().await?;
        let now = ask_phone(app, if on && ask { "ask" } else { "status" }, json!({})).await?;
        if !on || !now.allowed {
            forget(app).await;
            return Ok(false);
        }
        if now.owner.as_deref() != Some(&key.public_key()) {
            let token = ApiClient::nonce_of::<32>()?;
            let _: Done =
                state.api.call(&key, "PUT", "/v1/me/notify", Some(&NotifyToken { token: token.clone() })).await?;
            // Someone who logged out meanwhile must not hear about messages any more.
            if state.key().await.map(|k| k.public_key()).ok() != Some(key.public_key()) {
                let _ = state.api.call::<Done>(&key, "DELETE", "/v1/me/notify", Some(&NotifyToken { token })).await;
                return Ok(false);
            }
            let url = state.api.address("/v1/news")?;
            ask_phone(app, "watch", json!({ "url": url, "token": token, "owner": key.public_key() })).await?;
        }
        Ok(true)
    }

    /// Stops looking for messages, and tells the server if it can be reached.
    pub async fn forget(app: &AppHandle) {
        let Ok(Status { token: Some(token), .. }) = ask_phone(app, "stop", json!({})).await else { return };
        let state = app.state::<State>();
        if let Ok(key) = state.key().await {
            let token = NotifyToken { token };
            let tell = state.api.call::<Done>(&key, "DELETE", "/v1/me/notify", Some(&token));
            let _ = tokio::time::timeout(Duration::from_secs(4), tell).await;
        }
    }

    pub async fn show(_app: AppHandle, _name: String) -> bool {
        false
    }

    pub fn plugin() -> tauri::plugin::TauriPlugin<Wry> {
        tauri::plugin::Builder::new("phone")
            .setup(|app, api| {
                app.manage(Phone(api.register_android_plugin("io.github.olik0495.rivet", "PhonePlugin")?));
                Ok(())
            })
            .build()
    }
}

#[cfg(desktop)]
pub use system::come_forward;
#[cfg(target_os = "android")]
pub use system::plugin;

/// Called before logging out.
pub async fn forget(app: &AppHandle) {
    system::forget(app).await;
}

/// Switches notifications on or off for this device. Returns whether they are
/// on now: a phone can refuse. `ask` allows Android to show its question.
#[tauri::command]
pub async fn set_notifications(app: AppHandle, on: bool, ask: bool) -> Res<bool> {
    system::set(&app, on, ask).await
}

/// Tells the user outside the window that someone wrote. Answers whether they
/// clicked it, once it's gone.
#[tauri::command]
pub async fn notify(app: AppHandle, name: String) -> Res<bool> {
    let name = rivet_types::validate::display_name(&name).unwrap_or_else(|_| "Rivet".into());
    Ok(system::show(app, name).await)
}
