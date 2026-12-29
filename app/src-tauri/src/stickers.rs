//! Making, saving and showing stickers. The interface handles them by their
//! reference, `id.key`. Saved copies on this device stay encrypted.
use crate::{Res, State};
use rivet_client::{ClientError, sticker::Sticker};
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

/// Turns a picture from the interface into a sticker in the user's collection.
#[tauri::command]
pub async fn make_sticker(state: tauri::State<'_, State>, data: String) -> Res<String> {
    let key = state.key().await?;
    let picture = sticker::from_data_url(&data).map_err(|m| ClientError::new("invalid", m))?;
    let (made, data) = Sticker::make(&picture)?;
    let new = NewSticker { data, body: made.seal_for_me(&key)? };
    let _: Done = state.api.call(&key, "POST", "/v1/stickers", Some(&new)).await?;
    if state.key().await?.public_key() == key.public_key() {
        state.cache.keep_sticker(&made.id, &new.data);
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
