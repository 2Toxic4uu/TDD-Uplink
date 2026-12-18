//! In-app updates (ADR 0004): checked once per start, installed only when the player accepts.
use std::sync::Mutex;

use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::{AppStateRef, read_settings};

/// The public repo's fixed pre-release that holds the channel files (release.yml).
const BASE: &str = "https://github.com/2Toxic4uu/TDD-Uplink/releases/download/updater";

#[derive(Default)]
pub struct Pending(Mutex<Option<Update>>);

#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub version: String,
}

/// The player's choice, else the installed build's own channel, so beta testers get
/// updates before any stable release exists.
fn channel(setting: Option<&str>, version: &str) -> &'static str {
    match setting {
        Some("stable") => "stable",
        Some("beta") => "beta",
        _ if version.contains("-beta") => "beta",
        _ => "stable",
    }
}

/// Only two fixed feeds exist; nothing from the page ends up in the URL.
fn feed_url(channel: &str) -> String {
    format!("{BASE}/{channel}.json")
}

/// The newer version on the player's channel, if any. Dev builds never check.
#[tauri::command]
pub async fn update_check(
    app: AppHandle,
    state: AppStateRef<'_>,
    pending: State<'_, Pending>,
) -> Result<Option<Found>, String> {
    if cfg!(debug_assertions) {
        return Ok(None);
    }
    let setting = read_settings(&state.store.lock().expect("store lock")).update_channel;
    let version = app.package_info().version.to_string();
    let url = feed_url(channel(setting.as_deref(), &version))
        .parse()
        .map_err(|e| format!("{e}"))?;
    let update = app
        .updater_builder()
        .endpoints(vec![url])
        .map_err(|e| e.to_string())?
        .build()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())?;
    let found = update.as_ref().map(|u| Found {
        version: u.version.clone(),
    });
    *pending.0.lock().expect("pending lock") = update;
    Ok(found)
}

/// Installs what the last `update_check` found, then restarts into the new version.
#[tauri::command]
pub async fn update_install(app: AppHandle) -> Result<(), String> {
    let update = app
        .state::<Pending>()
        .0
        .lock()
        .expect("pending lock")
        .take()
        .ok_or("No update found.")?;
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| e.to_string())?;
    app.restart()
}

#[cfg(test)]
mod tests {
    use super::{channel, feed_url};

    #[test]
    fn channel_follows_the_setting_else_the_installed_build() {
        assert_eq!(channel(None, "0.2.0"), "stable");
        assert_eq!(channel(None, "0.2.0-beta.3"), "beta");
        assert_eq!(channel(Some("stable"), "0.2.0-beta.3"), "stable");
        assert_eq!(channel(Some("beta"), "0.2.0"), "beta");
        assert_eq!(channel(Some("https://evil.example/x"), "0.2.0"), "stable");
        assert!(feed_url("beta").ends_with("/releases/download/updater/beta.json"));
    }
}
