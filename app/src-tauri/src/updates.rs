//! Update checks. Desktop installs signed updates itself; Android only links to
//! the new APK, because an app outside the Play Store can't replace itself.
use rivet_client::ClientError;
use serde::Serialize;
use serde_json::Value;

pub const REPO: &str = env!("RIVET_BUILD_REPO");

#[derive(Debug, Clone, Serialize)]
pub struct Update {
    pub version: String,
    pub notes: String,
    /// Where to get it by hand. Empty when the app can install it itself.
    pub url: Option<String>,
}

pub fn releases_page() -> String {
    format!("https://github.com/{REPO}/releases/latest")
}

/// Reads GitHub's "latest release" answer. The APK link must belong to this
/// repo; anything else falls back to the releases page.
#[cfg_attr(not(any(target_os = "android", test)), allow(dead_code))]
pub fn newer_release(release: &Value, current: &str) -> Option<Update> {
    let version = release["tag_name"].as_str()?.trim_start_matches('v').to_owned();
    if semver::Version::parse(&version).ok()? <= semver::Version::parse(current).ok()? {
        return None;
    }
    let ours = format!("https://github.com/{REPO}/releases/download/");
    let apk = release["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| a["browser_download_url"].as_str())
        .find(|u| u.ends_with(".apk") && u.starts_with(&ours));
    Some(Update {
        version,
        notes: release["body"].as_str().unwrap_or_default().chars().take(1000).collect(),
        url: Some(apk.map_or_else(releases_page, str::to_owned)),
    })
}

#[cfg(desktop)]
pub async fn check(app: &tauri::AppHandle, _force: bool) -> Result<Option<Update>, ClientError> {
    use tauri_plugin_updater::UpdaterExt;
    let failed = |e: tauri_plugin_updater::Error| {
        eprintln!("update check: {e}");
        ClientError::new("update", "Rivet couldn't check for updates right now.")
    };
    let found = match app.updater().map_err(failed)?.check().await {
        // The newest version isn't out for this kind of computer yet.
        Err(tauri_plugin_updater::Error::TargetNotFound(_) | tauri_plugin_updater::Error::TargetsNotFound(_)) => None,
        found => found.map_err(failed)?,
    };
    Ok(found.map(|u| Update { version: u.version, notes: u.body.unwrap_or_default(), url: None }))
}

#[cfg(desktop)]
pub async fn install(app: tauri::AppHandle) -> Result<(), ClientError> {
    use tauri_plugin_updater::UpdaterExt;
    let failed = |e: tauri_plugin_updater::Error| {
        eprintln!("update: {e}");
        ClientError::new("update", "The update couldn't be installed. You can download it from the releases page.")
    };
    if let Some(update) = app.updater().map_err(failed)?.check().await.map_err(failed)? {
        update.download_and_install(|_, _| {}, || {}).await.map_err(failed)?;
        app.restart();
    }
    Ok(())
}

#[cfg(mobile)]
pub async fn check(app: &tauri::AppHandle, force: bool) -> Result<Option<Update>, ClientError> {
    use tauri::Manager;
    const KEY: &str = "github:latest";
    const KEEP_SECONDS: i64 = 6 * 3600;
    let state = app.state::<crate::State>();
    let current = app.package_info().version.to_string();
    let saved = state.cache.get(KEY);
    let parse = |text: &str| serde_json::from_str(text).ok().and_then(|v: Value| newer_release(&v, &current));
    if let Some((text, at)) = &saved
        && !force
        && state.api.now() - at < KEEP_SECONDS
    {
        return Ok(parse(text));
    }
    let failed = || ClientError::new("update", "Rivet couldn't check for updates right now.");
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let response = state.web.get(url).header("accept", "application/vnd.github+json").send().await;
    match response {
        // No release yet.
        Ok(r) if r.status().as_u16() == 404 => Ok(None),
        Ok(r) if r.status().is_success() => {
            let text = r.text().await.map_err(|_| failed())?;
            state.cache.put(KEY, &text);
            Ok(parse(&text))
        }
        _ => saved.map(|(text, _)| parse(&text)).ok_or_else(failed),
    }
}

#[cfg(mobile)]
pub async fn install(_app: tauri::AppHandle) -> Result<(), ClientError> {
    Err(ClientError::new("update", "Please download the new version from the releases page."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn picks_our_apk_and_falls_back() {
        let ours = format!("https://github.com/{REPO}/releases/download/v0.2.0/rivet.apk");
        let release =
            |tag: &str, url: &str| json!({ "tag_name": tag, "body": "n", "assets": [{ "browser_download_url": url }] });
        let link = |r: &Value| newer_release(r, "0.1.0").and_then(|u| u.url);
        assert_eq!(link(&release("v0.2.0", &ours)), Some(ours.clone()));
        assert_eq!(link(&release("v0.2.0", "https://evil.example/rivet.apk")), Some(releases_page()));
        assert_eq!(link(&release("v0.2.0", "https://github.com/x/y.zip")), Some(releases_page()));
        assert!(newer_release(&release("v0.1.0", &ours), "0.1.0").is_none());
        assert!(newer_release(&release("v0.0.9", &ours), "0.1.0").is_none());
        assert!(newer_release(&json!({}), "0.1.0").is_none());
    }
}
