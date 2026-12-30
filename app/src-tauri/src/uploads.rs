//! Photos and videos on their way out. The interface hands a file over in
//! pieces, and it stays in memory here until its post is up.
use crate::{Res, State};
use base64::{Engine, engine::general_purpose::STANDARD};
use rivet_client::{ClientError, upload::File};
use rivet_types::{
    api::{Done, NewBanner, NewPhoto, NewPost, NewStory, NewVideo},
    upload::{FileKind, MAX_VIDEO_BYTES},
};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
};
use tauri::ipc::Channel;

/// A post has at most four photos, or a video and its cover.
const MAX_FILES: usize = 6;

#[derive(Default, Clone)]
pub struct Files(Arc<Mutex<HashMap<u32, Vec<u8>>>>);

impl Files {
    fn all(&self) -> MutexGuard<'_, HashMap<u32, Vec<u8>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn get(&self, id: u32, kind: FileKind) -> Res<File> {
        // The video can be large, so its memory is used once, by the upload.
        let data = self.all().get(&id).cloned();
        File::new(kind, data.ok_or_else(|| ClientError::new("invalid", "That file is gone. Please add it again."))?)
    }

    pub fn clear(&self) {
        self.all().clear();
    }
}

/// Adds the next piece of a file. The interface picks the number.
#[tauri::command]
pub fn file_add(state: tauri::State<'_, State>, id: u32, piece: String) -> Res<()> {
    let piece = STANDARD.decode(piece).map_err(|_| ClientError::new("invalid", "That file couldn't be read."))?;
    let mut files = state.files.all();
    if files.len() >= MAX_FILES && !files.contains_key(&id) {
        return Err(ClientError::new("invalid", "That's too many files at once."));
    }
    let file = files.entry(id).or_default();
    if file.len() + piece.len() > MAX_VIDEO_BYTES as usize {
        files.remove(&id);
        return Err(ClientError::new("invalid", "Videos can be up to 60 MB."));
    }
    file.extend(piece);
    Ok(())
}

/// Forgets files, and stops an upload that's using one of them.
#[tauri::command]
pub fn file_drop(state: tauri::State<'_, State>, ids: Vec<u32>) {
    state.files.all().retain(|id, _| !ids.contains(id));
}

async fn send(state: &State, wanted: &[(u32, FileKind)], progress: Channel<f64>) -> Res<Vec<String>> {
    let key = state.key().await?;
    let files = wanted.iter().map(|(id, kind)| state.files.get(*id, *kind)).collect::<Res<Vec<File>>>()?;
    let total = files.iter().map(File::size).sum::<usize>().max(1);
    let (done, told) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (waiting, ids) = (state.files.clone(), wanted.iter().map(|(id, _)| *id).collect::<Vec<_>>());
    let sent = move |bytes: usize| {
        let now = done.fetch_add(bytes, Ordering::Relaxed) + bytes;
        // One message for every hundredth is plenty.
        let part = now * 100 / total;
        if told.swap(part, Ordering::Relaxed) != part {
            let _ = progress.send(now as f64 / total as f64);
        }
        let files = waiting.all();
        ids.iter().all(|id| files.contains_key(id))
    };
    state.api.upload(&key, &files, sent).await
}

#[derive(Deserialize)]
pub struct Shared {
    id: u32,
    width: u32,
    height: u32,
}

#[derive(Deserialize)]
pub struct SharedVideo {
    id: u32,
    cover: Option<u32>,
}

/// Uploads the photos or the video, and then posts them.
#[tauri::command]
pub async fn share(
    state: tauri::State<'_, State>,
    mut post: NewPost,
    photos: Vec<Shared>,
    video: Option<SharedVideo>,
    progress: Channel<f64>,
) -> Res<Value> {
    let mut wanted: Vec<_> = photos.iter().map(|p| (p.id, FileKind::Photo)).collect();
    if let Some(video) = &video {
        wanted.push((video.id, FileKind::Video));
        wanted.extend(video.cover.map(|id| (id, FileKind::Cover)));
    }
    let mut ids = send(&state, &wanted, progress).await?.into_iter();
    post.photos = photos
        .iter()
        .zip(ids.by_ref())
        .map(|(p, id)| NewPhoto { id, width: p.width.clamp(1, 10_000), height: p.height.clamp(1, 10_000) })
        .collect();
    post.video = video.and_then(|_| Some(NewVideo { id: ids.next()?, cover: ids.next() }));
    let key = state.key().await?;
    let answer = state.api.call(&key, "POST", "/v1/posts", Some(&post)).await?;
    state.files.all().retain(|id, _| !wanted.iter().any(|(used, _)| used == id));
    Ok(answer)
}

/// Uploads one photo, or a video with its cover, and shows it as a story.
#[tauri::command]
pub async fn share_story(
    state: tauri::State<'_, State>,
    photo: Option<u32>,
    video: Option<SharedVideo>,
    text: String,
    place: u8,
    progress: Channel<f64>,
) -> Res<()> {
    let mut wanted: Vec<_> = photo.iter().map(|id| (*id, FileKind::Photo)).collect();
    if let Some(video) = &video {
        wanted.push((video.id, FileKind::Video));
        wanted.extend(video.cover.map(|id| (id, FileKind::Cover)));
    }
    let mut ids = send(&state, &wanted, progress).await?.into_iter();
    let photo = photo.and_then(|_| ids.next());
    let video = video.and_then(|_| Some(NewVideo { id: ids.next()?, cover: ids.next() }));
    let key = state.key().await?;
    let _: Done = state.api.call(&key, "POST", "/v1/stories", Some(&NewStory { photo, video, text, place })).await?;
    state.files.all().retain(|id, _| !wanted.iter().any(|(used, _)| used == id));
    Ok(())
}

/// Uploads a picture and puts it on top of the user's profile.
#[tauri::command]
pub async fn upload_banner(state: tauri::State<'_, State>, id: u32, progress: Channel<f64>) -> Res<()> {
    let name = send(&state, &[(id, FileKind::Banner)], progress).await?.remove(0);
    let key = state.key().await?;
    let _: Done = state.api.call(&key, "PUT", "/v1/me/banner", Some(&NewBanner::Upload(name))).await?;
    state.files.all().remove(&id);
    Ok(())
}
