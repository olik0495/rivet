//! Making, saving and showing stickers. The interface handles them by their
//! reference, `id.key`. Saved copies on this device stay encrypted.
use crate::{Res, State};
use base64::{Engine, engine::general_purpose::STANDARD};
use rivet_client::{ClientError, Keypair, sticker::Sticker};
use rivet_types::{
    api::{Done, NewSticker, SaveSticker, StickerData},
    sticker,
};

fn parse(reference: &str) -> Res<Sticker> {
    Sticker::parse(reference).ok_or_else(|| ClientError::new("invalid", "That sticker can't be used."))
}

/// A sticker the interface can draw, or nothing when it's gone.
#[tauri::command]
pub async fn sticker(state: tauri::State<'_, State>, reference: String) -> Res<Option<String>> {
    let wanted = parse(&reference)?;
    // Checked here, because the server can't see what's inside.
    let draw = |data: &str| wanted.open(data).and_then(|picture| sticker::to_data_url(&picture).ok());
    if let Some(saved) = state.cache.sticker(&wanted.id) {
        return Ok(draw(&saved));
    }
    let key = state.key().await?;
    let data = match state.api.get::<StickerData>(&key, &format!("/v1/stickers/{}", wanted.id)).await {
        Ok(found) => found.data,
        Err(e) if e.code == "not_found" => return Ok(None),
        Err(e) => return Err(e),
    };
    let drawable = draw(&data);
    if drawable.is_some() && state.key().await?.public_key() == key.public_key() {
        state.cache.keep_sticker(&wanted.id, &data);
    }
    Ok(drawable)
}

/// The unused part of a day in which the server keeps a sticker nobody has.
const FRESH: i64 = 20 * 3600;

/// The same picture, sent before. The server may have cleaned it up since.
async fn made_before(state: &State, key: &Keypair, hash: &str) -> Option<Sticker> {
    let (body, age) = state.cache.made(hash)?;
    let made = Sticker::from_collection(key, &body)?;
    if age > FRESH {
        state.api.get::<StickerData>(key, &format!("/v1/stickers/{}", made.id)).await.ok()?;
    }
    Some(made)
}

/// Turns a picture from the interface into a sticker, and puts it into the
/// user's collection if they want that.
#[tauri::command]
pub async fn make_sticker(state: tauri::State<'_, State>, data: String, save: bool) -> Res<String> {
    let key = state.key().await?;
    let hash = sticker::id_of(&data);
    if !save && let Some(made) = made_before(&state, &key, &hash).await {
        return Ok(made.to_string());
    }
    let picture = sticker::from_data_url(&data).map_err(|m| ClientError::new("invalid", m))?;
    let (made, data) = Sticker::make(&picture)?;
    let body = made.seal_for_me(&key)?;
    let new = NewSticker { data, body: save.then(|| body.clone()) };
    let _: Done = state.api.call(&key, "POST", "/v1/stickers", Some(&new)).await?;
    if state.key().await?.public_key() == key.public_key() {
        state.cache.keep_sticker(&made.id, &new.data);
        state.cache.keep_made(&hash, &body);
    }
    Ok(made.to_string())
}

#[tauri::command]
pub async fn save_sticker(state: tauri::State<'_, State>, reference: String) -> Res<()> {
    let key = state.key().await?;
    let wanted = parse(&reference)?;
    let path = format!("/v1/stickers/{}/saved", wanted.id);
    let _: Done = state.api.call(&key, "PUT", &path, Some(&SaveSticker { body: wanted.seal_for_me(&key)? })).await?;
    Ok(())
}

#[tauri::command]
pub async fn remove_sticker(state: tauri::State<'_, State>, reference: String) -> Res<()> {
    let key = state.key().await?;
    let path = format!("/v1/stickers/{}/saved", parse(&reference)?.id);
    let _: Done = state.api.call::<Done>(&key, "DELETE", &path, None::<&()>).await?;
    Ok(())
}

/// Finds what a photo is about. Gives how much of each pixel to keep, or
/// nothing when no part of it stands out.
#[tauri::command]
pub async fn cut_out(rgb: String, width: usize, height: usize) -> Res<Option<String>> {
    let failed = |_| ClientError::new("invalid", "This picture can't be cut out automatically.");
    let photo = STANDARD.decode(rgb).map_err(|_| failed(String::new()))?;
    let found = tauri::async_runtime::spawn_blocking(move || rivet_cutout::subject(&photo, width, height))
        .await
        .map_err(|e| failed(e.to_string()))?
        .map_err(failed)?;
    Ok(found.map(|mask| STANDARD.encode(mask)))
}
