//! Profile pictures. Each id always means the same picture, so one that was
//! fetched before never has to be fetched again.
use crate::{Res, State};
use rivet_client::ClientError;
use rivet_types::{
    api::{Picture, PictureId},
    picture,
};

/// A picture the interface can draw, or nothing when it's gone or hidden.
#[tauri::command]
pub async fn picture(state: tauri::State<'_, State>, id: i64) -> Res<Option<String>> {
    if let Some(saved) = state.cache.picture(id) {
        return Ok(picture::to_data_url(&saved).ok());
    }
    let key = state.key().await?;
    let jpeg = match state.api.get::<Picture>(&key, &format!("/v1/pictures/{id}")).await {
        Ok(found) => found.jpeg,
        Err(e) if e.code == "not_found" => return Ok(None),
        Err(e) => return Err(e),
    };
    // Checked here as well: what reaches the screen shouldn't depend on the server alone.
    let Ok(drawable) = picture::to_data_url(&jpeg) else { return Ok(None) };
    if state.key().await?.public_key() == key.public_key() {
        state.cache.keep_picture(id, &jpeg);
    }
    Ok(Some(drawable))
}

/// Sends a new profile picture and returns its id. Everything that isn't needed
/// to draw it, such as where a photo was taken, is left out.
#[tauri::command]
pub async fn set_picture(state: tauri::State<'_, State>, data: String) -> Res<i64> {
    let key = state.key().await?;
    let clean = picture::from_data_url(&data).map_err(|m| ClientError::new("invalid", m))?;
    let jpeg = picture::encode(&clean);
    let PictureId { picture } =
        state.api.call(&key, "PUT", "/v1/me/picture", Some(&Picture { jpeg: jpeg.clone() })).await?;
    state.cache.keep_picture(picture, &jpeg);
    crate::update_saved(&state, &serde_json::json!({ "picture": picture }));
    Ok(picture)
}
