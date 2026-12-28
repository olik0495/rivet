//! Checks a clip link before posting it, so people find out right away when a
//! link is really a web page.
use rivet_client::ClientError;
use rivet_types::media;

pub async fn check(web: &reqwest::Client, url: &str) -> Result<String, ClientError> {
    let url = media::clip_url(url).map_err(|m| ClientError::new("invalid", m))?;
    let unreachable =
        || ClientError::new("invalid", "That video couldn't be reached. Check that the link opens for everyone.");
    let response = web.get(&url).header("range", "bytes=0-1").send().await.map_err(|_| unreachable())?;
    if !response.status().is_success() {
        return Err(unreachable());
    }
    let kind =
        response.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or_default().to_ascii_lowercase();
    if looks_like_video(&kind) {
        Ok(url)
    } else if kind.starts_with("text/html") {
        Err(ClientError::new(
            "invalid",
            "That link opens a web page, not a video file. Use a direct .mp4 or .webm link.",
        ))
    } else {
        Err(ClientError::new("invalid", "That link isn't an MP4 or WebM video."))
    }
}

fn looks_like_video(kind: &str) -> bool {
    // Plenty of simple file hosts label everything as a generic download.
    ["video/mp4", "video/webm", "application/mp4", "application/octet-stream", "binary/octet-stream"]
        .iter()
        .any(|k| kind.starts_with(k))
}
