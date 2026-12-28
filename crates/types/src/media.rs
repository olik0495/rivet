//! Which links may be used as clips. Only direct HTTPS MP4 or WebM files.
use url::{Host, Url};

const MAX_URL: usize = 1000;
const WEB_PAGES: &[&str] = &[
    "youtube.com",
    "youtu.be",
    "tiktok.com",
    "instagram.com",
    "facebook.com",
    "fb.watch",
    "x.com",
    "twitter.com",
    "vimeo.com",
    "dailymotion.com",
    "twitch.tv",
    "reddit.com",
    "snapchat.com",
    "bilibili.com",
];

fn safe_https(input: &str) -> Result<Url, &'static str> {
    let input = input.trim();
    if input.len() > MAX_URL {
        return Err("That link is too long.");
    }
    let url = Url::parse(input).map_err(|_| "That doesn't look like a web link.")?;
    if url.scheme() != "https" {
        return Err("Links must start with https://");
    }
    if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return Err("Links can't contain a login or a custom port.");
    }
    match url.host() {
        Some(Host::Domain(d))
            if d.contains('.')
                && !d.ends_with('.')
                && ![".local", ".localhost", ".internal", ".home.arpa"].iter().any(|s| d.ends_with(s)) =>
        {
            Ok(url)
        }
        _ => Err("Links must point to a public website."),
    }
}

fn is_site(host: &str, site: &str) -> bool {
    host == site || host.strip_suffix(site).is_some_and(|rest| rest.ends_with('.'))
}

pub fn clip_url(input: &str) -> Result<String, &'static str> {
    let mut url = safe_https(input)?;
    let host = url.host_str().unwrap_or_default();
    if WEB_PAGES.iter().any(|site| is_site(host, site)) {
        return Err(
            "That's a link to a web page, not a video file. Rivet needs a direct link that ends in .mp4 or .webm.",
        );
    }
    let path = url.path().to_ascii_lowercase();
    if !(path.ends_with(".mp4") || path.ends_with(".webm")) {
        return Err("Clips need a direct link to a video file, ending in .mp4 or .webm.");
    }
    url.set_fragment(None);
    Ok(url.into())
}

pub fn poster_url(input: &str) -> Result<String, &'static str> {
    let mut url = safe_https(input)?;
    let path = url.path().to_ascii_lowercase();
    if ![".jpg", ".jpeg", ".png", ".webp"].iter().any(|ext| path.ends_with(ext)) {
        return Err("Cover images need a direct link ending in .jpg, .png or .webp.");
    }
    url.set_fragment(None);
    Ok(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_direct_files() {
        assert_eq!(
            clip_url(" https://cdn.example.org/a/B.MP4?x=1#t=3 ").as_deref(),
            Ok("https://cdn.example.org/a/B.MP4?x=1")
        );
        assert!(clip_url("https://example.org/v.webm").is_ok());
        assert!(poster_url("https://example.org/v.jpg").is_ok());
    }

    #[test]
    fn rejects_everything_else() {
        for bad in [
            "http://example.org/v.mp4",
            "https://example.org/watch?v=v.mp4",
            "https://www.youtube.com/watch?v=abc",
            "https://www.tiktok.com/@a/video/1.mp4",
            "https://m.youtube.com/a.mp4",
            "https://127.0.0.1/v.mp4",
            "https://[::1]/v.mp4",
            "https://localhost/v.mp4",
            "https://nas.local/v.mp4",
            "https://u:p@example.org/v.mp4",
            "https://example.org:8443/v.mp4",
            "javascript:alert(1)",
            "data:video/mp4;base64,AA",
            "file:///c:/v.mp4",
            "",
        ] {
            assert!(clip_url(bad).is_err(), "{bad} should be rejected");
        }
        assert!(clip_url("https://notyoutube.com/v.mp4").is_ok(), "only the real site is blocked");
        assert!(poster_url("https://example.org/v.svg").is_err());
    }
}
