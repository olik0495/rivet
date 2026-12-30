//! The app's core: keys, signing, API calls, the offline cache and updates. The
//! interface in `app/src` only draws what these commands return.
mod cache;
mod chats;
mod clips;
mod live;
mod notify;
mod pictures;
mod requests;
mod stickers;
mod updates;
mod uploads;
mod vault;

use cache::Cache;
use requests::{Read, Write};
use rivet_client::{ApiClient, ClientError, Keypair, keyfile, password};
use rivet_types::{
    api::{DeleteAccount, Done, Me, NewUsername, Signup},
    validate,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_fs::FsExt;
use tauri_plugin_opener::OpenerExt;
use tokio::sync::RwLock;
use vault::Vault;

type Res<T> = Result<T, ClientError>;

pub struct State {
    api: ApiClient,
    web: reqwest::Client,
    key: RwLock<Option<Keypair>>,
    cache: Cache,
    vault: Vault,
    line: live::Line,
    peers: chats::Peers,
    files: uploads::Files,
}

impl State {
    async fn key(&self) -> Res<Keypair> {
        self.key.read().await.clone().ok_or_else(|| ClientError::new("logged_out", "Please log in."))
    }
}

/// Key storage can block on a system prompt, so it stays off the async threads.
async fn in_vault<T: Send + 'static>(app: &AppHandle, work: impl FnOnce(&Vault) -> Res<T> + Send + 'static) -> Res<T> {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || work(&app.state::<State>().vault))
        .await
        .map_err(|_| ClientError::new("keychain", "Key storage stopped unexpectedly."))?
}

#[derive(Serialize)]
struct Info {
    version: String,
    debug: bool,
    mobile: bool,
    server: String,
    repo_url: String,
    releases_url: String,
}

#[tauri::command]
fn info(app: AppHandle, state: tauri::State<'_, State>) -> Info {
    Info {
        version: app.package_info().version.to_string(),
        debug: cfg!(debug_assertions),
        mobile: cfg!(mobile),
        server: state.api.host().to_owned(),
        repo_url: format!("https://github.com/{}", updates::REPO),
        releases_url: updates::releases_page(),
    }
}

/// An answer, plus why it is a saved copy when it is one.
#[derive(Serialize)]
struct Loaded {
    data: Value,
    stale: Option<ClientError>,
    saved_at: Option<i64>,
}

fn load_saved(state: &State, key: &str, error: ClientError) -> Res<Loaded> {
    if !error.is_temporary() {
        return Err(error);
    }
    let saved = state.cache.get(key).and_then(|(text, at)| Some((serde_json::from_str(&text).ok()?, at)));
    match saved {
        Some((data, at)) => Ok(Loaded { data, stale: Some(error), saved_at: Some(at) }),
        None => Err(error),
    }
}

fn fresh(state: &State, key: Option<&str>, data: Value) -> Loaded {
    if let Some(key) = key {
        state.cache.put(key, &data.to_string());
    }
    Loaded { data, stale: None, saved_at: None }
}

/// Keeps the saved account in step with a change, for the next start without a connection.
fn update_saved(state: &State, change: &Value) {
    let saved = state.cache.get("me").and_then(|(text, _)| serde_json::from_str::<Value>(&text).ok());
    if let (Some(Value::Object(mut me)), Some(change)) = (saved, change.as_object()) {
        me.extend(change.clone());
        state.cache.put("me", &Value::Object(me).to_string());
    }
}

fn to_value(me: &Me) -> Res<Value> {
    serde_json::to_value(me).map_err(|_| ClientError::new("bad_response", "The server sent something unexpected."))
}

/// Opens the saved account, if there is one.
#[tauri::command]
async fn resume(app: AppHandle) -> Res<Option<Loaded>> {
    let state = app.state::<State>();
    let Some(key) = in_vault(&app, Vault::load).await? else { return Ok(None) };
    let loaded = match state.api.login(&key).await {
        Ok(me) => fresh(&state, Some("me"), to_value(&me)?),
        // The key stays stored: only logging out removes it.
        Err(e) if e.code == "no_account" => return Ok(None),
        Err(e) => load_saved(&state, "me", e)?,
    };
    *state.key.write().await = Some(key);
    Ok(Some(loaded))
}

#[tauri::command]
async fn signup(app: AppHandle, username: String, password: String) -> Res<Loaded> {
    let state = app.state::<State>();
    let handle = validate::handle(&username).map_err(|m| ClientError::new("invalid", m))?;
    password::check_new(&handle, &password)?;
    // Save the key before the account exists. If the connection drops halfway,
    // the next try uses the same key instead of losing the account.
    let key = match in_vault(&app, Vault::load).await? {
        Some(key) => key,
        None => {
            let key =
                Keypair::generate().map_err(|_| ClientError::new("config", "This device has no secure randomness."))?;
            let copy = key.clone();
            in_vault(&app, move |v| v.save(&copy)).await?;
            key
        }
    };
    let lock = rivet_client::derive(&handle, &password).await?.lock(&key)?;
    // The name shown on posts starts out as the username, as it was typed.
    let display_name = username.trim().trim_start_matches('@').to_owned();
    let new = Signup { handle: handle.clone(), display_name, password: Some(lock) };
    let me: Me = match state.api.call(&key, "POST", "/v1/signup", Some(&new)).await {
        // An earlier try got through, but its answer was lost.
        Err(e) if e.code == "key_in_use" || e.code == "handle_taken" => match state.api.login(&key).await {
            Ok(me) if e.code == "key_in_use" || me.handle == handle => {
                save_password(&state, &key, me, &password).await?
            }
            _ => return Err(e),
        },
        other => other?,
    };
    state.cache.clear();
    *state.key.write().await = Some(key);
    Ok(fresh(&state, Some("me"), to_value(&me)?))
}

async fn save_password(state: &State, key: &Keypair, mut me: Me, password: &str) -> Res<Me> {
    let lock = rivet_client::derive(&me.handle, password).await?.lock(key)?;
    let _: Done = state.api.call(key, "PUT", "/v1/me/password", Some(&lock)).await?;
    me.has_password = true;
    Ok(me)
}

/// Sets or changes the password. Being logged in is enough, so someone who
/// forgot it can still pick a new one on a device they use.
#[tauri::command]
async fn set_password(app: AppHandle, password: String) -> Res<Loaded> {
    let state = app.state::<State>();
    let key = state.key().await?;
    let me: Me = state.api.get(&key, "/v1/me").await?;
    password::check_new(&me.handle, &password)?;
    let me = save_password(&state, &key, me, &password).await?;
    Ok(fresh(&state, Some("me"), to_value(&me)?))
}

/// Agrees to the username a moderator suggested. The password is checked first:
/// it gets tied to the new name, and a typo would lock the account.
#[tauri::command]
async fn accept_username(app: AppHandle, username: String, password: String) -> Res<Loaded> {
    let state = app.state::<State>();
    let key = state.key().await?;
    let me: Me = state.api.get(&key, "/v1/me").await?;
    let username = validate::handle(&username).map_err(|m| ClientError::new("invalid", m))?;
    // An earlier try got through, but its answer was lost.
    if me.handle == username {
        return Ok(fresh(&state, Some("me"), to_value(&me)?));
    }
    let lock = if me.has_password {
        let wrong = || ClientError::new("wrong_password", "That isn't your password.");
        let found = state.api.key_from_password(&me.handle, &password).await;
        let same = found.map_err(|e| if e.code == "wrong_password" { wrong() } else { e })?;
        if same.public_key() != key.public_key() {
            return Err(wrong());
        }
        password::check_new(&username, &password)?;
        Some(rivet_client::derive(&username, &password).await?.lock(&key)?)
    } else {
        None
    };
    let new = NewUsername { username, password: lock };
    let me: Me = state.api.call(&key, "PUT", "/v1/me/username", Some(&new)).await?;
    Ok(fresh(&state, Some("me"), to_value(&me)?))
}

#[tauri::command]
async fn login(app: AppHandle, username: String, password: String) -> Res<Loaded> {
    let key = app.state::<State>().api.key_from_password(&username, &password).await?;
    adopt(&app, key).await
}

async fn adopt(app: &AppHandle, key: Keypair) -> Res<Loaded> {
    let state = app.state::<State>();
    let me = state.api.login(&key).await?;
    let copy = key.clone();
    in_vault(app, move |v| v.save(&copy)).await?;
    state.cache.clear();
    *state.key.write().await = Some(key);
    Ok(fresh(&state, Some("me"), to_value(&me)?))
}

#[tauri::command]
async fn import_key(app: AppHandle, backup: String, passphrase: String) -> Res<Loaded> {
    let key = tauri::async_runtime::spawn_blocking(move || keyfile::import(&backup, &passphrase))
        .await
        .map_err(|_| ClientError::new("backup", "The backup couldn't be read."))?
        .map_err(|e| ClientError::new("backup", &e.to_string()))?;
    adopt(&app, key).await
}

/// Automated tests can't click through the system's file window, so debug
/// builds accept a fixed path instead.
fn test_backup() -> Option<tauri_plugin_fs::FilePath> {
    if !cfg!(debug_assertions) {
        return None;
    }
    std::env::var_os("RIVET_TEST_BACKUP").map(|p| std::path::PathBuf::from(p).into())
}

/// Lets the user pick a backup file and returns its text.
#[tauri::command]
async fn pick_backup(app: AppHandle) -> Res<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = test_backup().or_else(|| app.dialog().file().blocking_pick_file()) else { return Ok(None) };
        app.fs().read_to_string(path).map(Some).map_err(|_| ClientError::new("backup", "That file couldn't be read."))
    })
    .await
    .map_err(|_| ClientError::new("backup", "That file couldn't be read."))?
}

/// Encrypts the key and lets the user choose where to save it. Returns false
/// when they cancel.
#[tauri::command]
async fn export_key(app: AppHandle, handle: String, passphrase: String) -> Res<bool> {
    let key = app.state::<State>().key().await?;
    tauri::async_runtime::spawn_blocking(move || {
        let text =
            keyfile::export(&key, &handle, &passphrase).map_err(|e| ClientError::new("backup", &e.to_string()))?;
        let name = format!("rivet-key-{handle}.json");
        let Some(path) = test_backup().or_else(|| app.dialog().file().set_file_name(name).blocking_save_file()) else {
            return Ok(false);
        };
        let failed = |_| ClientError::new("backup", "The backup couldn't be saved there.");
        let mut options = tauri_plugin_fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        let mut file = app.fs().open(path, options).map_err(failed)?;
        std::io::Write::write_all(&mut file, text.as_bytes()).and_then(|()| file.sync_all()).map_err(failed)?;
        Ok(true)
    })
    .await
    .map_err(|_| ClientError::new("backup", "The backup couldn't be created."))?
}

#[tauri::command]
async fn logout(app: AppHandle) -> Res<()> {
    let state = app.state::<State>();
    notify::forget(&app).await;
    in_vault(&app, Vault::delete).await?;
    state.line.stop().await;
    state.peers.clear();
    state.files.clear();
    *state.key.write().await = None;
    state.cache.clear();
    Ok(())
}

#[tauri::command]
async fn delete_account(app: AppHandle, confirm_handle: String) -> Res<()> {
    let state = app.state::<State>();
    let key = state.key().await?;
    let _: Done = state.api.call(&key, "DELETE", "/v1/me", Some(&DeleteAccount { confirm_handle })).await?;
    logout(app.clone()).await
}

#[tauri::command]
async fn read(state: tauri::State<'_, State>, request: Read) -> Res<Loaded> {
    let key = state.key().await?;
    let path = request.path();
    let answer = state.api.get::<Value>(&key, &path).await;
    // After logging out, a slow answer must not end up in the next account's saved pages.
    if state.key().await?.public_key() != key.public_key() {
        return Err(ClientError::new("logged_out", "Please log in."));
    }
    let mut loaded = match answer {
        Ok(data) => fresh(&state, request.is_cacheable().then_some(&path), data),
        Err(e) if request.is_cacheable() => load_saved(&state, &path, e)?,
        Err(e) => return Err(e),
    };
    chats::read_answer(&state, &key, &request, &mut loaded.data);
    Ok(loaded)
}

/// What was saved the last time, so that a screen has something to show while
/// the real answer is on its way.
#[tauri::command]
async fn saved(state: tauri::State<'_, State>, request: Read) -> Res<Option<Loaded>> {
    let key = state.key().await?;
    if !request.is_cacheable() {
        return Ok(None);
    }
    let Some((text, saved_at)) = state.cache.get(&request.path()) else { return Ok(None) };
    let Ok(mut data) = serde_json::from_str(&text) else { return Ok(None) };
    chats::read_answer(&state, &key, &request, &mut data);
    Ok(Some(Loaded { data, stale: None, saved_at: Some(saved_at) }))
}

#[tauri::command]
async fn write(state: tauri::State<'_, State>, request: Write) -> Res<Value> {
    let key = state.key().await?;
    let (method, path, body) = request.parts().map_err(|_| ClientError::new("invalid", "Invalid request."))?;
    let answer: Value = state.api.call(&key, method, &path, body.as_ref()).await?;
    if state.key().await?.public_key() == key.public_key() {
        match &request {
            Write::EditProfile { .. } => update_saved(&state, &answer),
            Write::ShowOnline { on } => update_saved(&state, &json!({ "show_online": on })),
            Write::ShowFollowing { on } => update_saved(&state, &json!({ "show_following": on })),
            Write::RemovePicture => update_saved(&state, &json!({ "picture": null })),
            Write::DeclineUsername => update_saved(&state, &json!({ "rename_to": null })),
            _ => {}
        }
    }
    Ok(answer)
}

#[tauri::command]
async fn check_clip(state: tauri::State<'_, State>, url: String) -> Res<String> {
    clips::check(&state.web, &url).await
}

#[tauri::command]
async fn check_update(app: AppHandle, force: bool) -> Res<Option<updates::Update>> {
    updates::check(&app, force).await
}

#[tauri::command]
async fn install_update(app: AppHandle) -> Res<()> {
    updates::install(app).await
}

/// "https://bank.example@evil.example" really opens evil.example.
fn is_plain_link(url: &url::Url) -> bool {
    url.scheme() == "https" && url.username().is_empty() && url.password().is_none()
}

/// The window only ever shows Rivet itself. Other pages open in the browser.
fn is_own_page(url: &url::Url) -> bool {
    match (url.scheme(), url.host_str()) {
        ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost")) => true,
        ("http", Some("localhost")) => cfg!(dev) && url.port() == Some(1420),
        ("about", None) => url.path() == "blank",
        _ => false,
    }
}

/// Opens a web link in the user's browser. Only https links are allowed.
#[tauri::command]
fn open_link(app: AppHandle, url: String) -> Res<()> {
    let bad = || ClientError::new("invalid", "That link can't be opened.");
    let url = url::Url::parse(&url).ok().filter(is_plain_link).ok_or_else(bad)?;
    app.opener().open_url(url.as_str(), None::<&str>).map_err(|_| bad())
}

/// Logs in as one of the public demo accounts. Not part of release builds.
#[cfg(debug_assertions)]
#[tauri::command]
async fn demo_login(app: AppHandle, account: u8) -> Res<Loaded> {
    adopt(&app, Keypair::from_seed(&[account.clamp(1, 3); 32])).await
}

fn api_address() -> String {
    let built_in = env!("RIVET_BUILD_API");
    if cfg!(debug_assertions) {
        let local = if cfg!(target_os = "android") { "http://10.0.2.2:8787" } else { "http://127.0.0.1:8787" };
        // Set while running (desktop) or while building (a phone has no way to).
        let set = std::env::var("RIVET_API_URL").ok().or_else(|| option_env!("RIVET_API_URL").map(str::to_owned));
        return set.unwrap_or_else(|| local.into());
    }
    built_in.into()
}

fn web_client() -> reqwest::Result<reqwest::Client> {
    rivet_client::http_builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::limited(5))
        .timeout(Duration::from_secs(12))
        .build()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // A second copy would tell about every message twice. Tests run two on purpose.
    #[cfg(desktop)]
    let builder = if cfg!(debug_assertions) {
        builder
    } else {
        builder.plugin(tauri_plugin_single_instance::init(|app, _, _| notify::come_forward(app)))
    };
    let builder = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri::plugin::Builder::<tauri::Wry>::new("own-pages").on_navigation(|_, url| is_own_page(url)).build())
        .setup(|app| {
            #[cfg(desktop)]
            app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
            // Lets two debug copies run side by side with separate accounts.
            let profile =
                if cfg!(debug_assertions) { std::env::var("RIVET_PROFILE").unwrap_or_default() } else { String::new() };
            let data = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data)?;
            app.manage(State {
                api: ApiClient::new(&api_address(), cfg!(debug_assertions))?,
                web: web_client()?,
                key: RwLock::new(None),
                cache: Cache::open(&data.join(format!("cache{profile}.db")))?,
                vault: Vault::new(&profile),
                line: live::Line::default(),
                peers: chats::Peers::default(),
                files: uploads::Files::default(),
            });
            Ok(())
        });
    #[cfg(target_os = "android")]
    let builder = builder.plugin(notify::plugin());
    #[cfg(debug_assertions)]
    let builder = builder.invoke_handler(tauri::generate_handler![
        info,
        resume,
        signup,
        login,
        set_password,
        accept_username,
        import_key,
        pick_backup,
        export_key,
        logout,
        delete_account,
        read,
        saved,
        write,
        chats::send_message,
        live::live_start,
        live::live_stop,
        live::typing,
        notify::notify,
        notify::set_notifications,
        pictures::picture,
        pictures::set_picture,
        stickers::sticker,
        stickers::make_sticker,
        stickers::cut_out,
        stickers::save_sticker,
        stickers::remove_sticker,
        uploads::file_add,
        uploads::file_drop,
        uploads::share,
        uploads::share_story,
        uploads::upload_banner,
        check_clip,
        check_update,
        install_update,
        open_link,
        demo_login
    ]);
    #[cfg(not(debug_assertions))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        info,
        resume,
        signup,
        login,
        set_password,
        accept_username,
        import_key,
        pick_backup,
        export_key,
        logout,
        delete_account,
        read,
        saved,
        write,
        chats::send_message,
        live::live_start,
        live::live_stop,
        live::typing,
        notify::notify,
        notify::set_notifications,
        pictures::picture,
        pictures::set_picture,
        stickers::sticker,
        stickers::make_sticker,
        stickers::cut_out,
        stickers::save_sticker,
        stickers::remove_sticker,
        uploads::file_add,
        uploads::file_drop,
        uploads::share,
        uploads::share_story,
        uploads::upload_banner,
        check_clip,
        check_update,
        install_update,
        open_link
    ]);
    if let Err(error) = builder.run(tauri::generate_context!()) {
        eprintln!("Rivet couldn't start: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> url::Url {
        url::Url::parse(text).unwrap_or_else(|e| panic!("{text}: {e}"))
    }

    #[test]
    fn only_honest_https_links_open() {
        assert!(is_plain_link(&url("https://example.org/a?b#c")));
        for bad in
            ["http://example.org", "file:///c:/x.exe", "https://bank.example@evil.example/", "javascript:alert(1)"]
        {
            assert!(!is_plain_link(&url(bad)), "{bad}");
        }
    }

    #[test]
    fn the_window_stays_on_rivet() {
        assert!(is_own_page(&url("tauri://localhost/index.html#/home")));
        assert!(is_own_page(&url("http://tauri.localhost/#/home")));
        for bad in
            ["https://example.org", "http://tauri.localhost.evil.example/", "data:text/html,hi", "file:///c:/x.html"]
        {
            assert!(!is_own_page(&url(bad)), "{bad}");
        }
    }
}
