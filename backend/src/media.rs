//! Where clip files live. Version 0.1 only links to files hosted elsewhere; an
//! upload host can be added later as another [`MediaStorage`].
use crate::error::Res;
use rivet_types::media;

pub struct ClipSource<'a> {
    pub url: &'a str,
    pub poster: Option<&'a str>,
}

pub struct StoredClip {
    pub url: String,
    pub poster: Option<String>,
}

pub trait MediaStorage {
    /// Checks a clip and returns the addresses to save with the post.
    fn accept(&self, source: &ClipSource) -> Res<StoredClip>;
}

pub struct ExternalLinks;

impl MediaStorage for ExternalLinks {
    fn accept(&self, source: &ClipSource) -> Res<StoredClip> {
        let poster = source.poster.map(str::trim).filter(|p| !p.is_empty()).map(media::poster_url).transpose()?;
        Ok(StoredClip { url: media::clip_url(source.url)?, poster })
    }
}
