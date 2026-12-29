//! Photos and videos people upload: what's allowed, and taking out what
//! shouldn't be shared, such as where a video was recorded.
use serde::{Deserialize, Serialize};

pub const MAX_PHOTOS: usize = 4;
pub const MAX_PHOTO_BYTES: i64 = 3_000_000;
pub const MAX_VIDEO_BYTES: i64 = 60_000_000;
/// How much of a file is needed to tell what it is.
pub const HEAD_BYTES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Photo,
    Video,
    /// The still picture shown until a video plays.
    Cover,
    /// The wide picture on top of a profile.
    Banner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Webp,
    Jpeg,
    Mp4,
    Webm,
}

impl Format {
    /// Looks at the first bytes of a file.
    pub fn of(head: &[u8]) -> Option<Self> {
        if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Some(Self::Jpeg)
        } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
            Some(Self::Webp)
        } else if head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
            Some(Self::Webm)
        } else if head.get(4..8) == Some(b"ftyp") && head.get(8..12) != Some(b"qt  ") {
            Some(Self::Mp4)
        } else {
            None
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Webp => "webp",
            Self::Jpeg => "jpg",
            Self::Mp4 => "mp4",
            Self::Webm => "webm",
        }
    }

    pub fn content_type(self) -> &'static str {
        match self {
            Self::Webp => "image/webp",
            Self::Jpeg => "image/jpeg",
            Self::Mp4 => "video/mp4",
            Self::Webm => "video/webm",
        }
    }
}

pub fn check(kind: FileKind, format: Format, size: i64) -> Result<(), &'static str> {
    let (max, too_large) = match kind {
        FileKind::Video => (MAX_VIDEO_BYTES, "Videos can be up to 60 MB."),
        _ => (MAX_PHOTO_BYTES, "That photo is too large."),
    };
    if (kind == FileKind::Video) == matches!(format, Format::Jpeg | Format::Webp) {
        return Err("Photos need to be WebP or JPEG files, and videos MP4 or WebM.");
    }
    match size {
        1.. if size <= max => Ok(()),
        ..=0 => Err("That file is empty."),
        _ => Err(too_large),
    }
}

/// Phones write where a video was recorded into its description. This renames
/// those parts to `free`, which every player skips. Nothing moves, so the
/// video itself stays exactly as it was.
pub fn remove_descriptions(mp4: &mut [u8]) -> Result<(), &'static str> {
    clean(mp4, 0)
}

fn clean(area: &mut [u8], depth: u8) -> Result<(), &'static str> {
    const DAMAGED: &str = "That video file is damaged.";
    let mut at = 0;
    while at < area.len() {
        let head: [u8; 8] = area.get(at..at + 8).and_then(|h| h.try_into().ok()).ok_or(DAMAGED)?;
        let [a, b, c, d, name @ ..] = head;
        let (header, size) = match u32::from_be_bytes([a, b, c, d]) {
            0 => (8, area.len() - at), // the last part runs to the end
            1 => {
                let long: [u8; 8] = area.get(at + 8..at + 16).and_then(|h| h.try_into().ok()).ok_or(DAMAGED)?;
                (16, usize::try_from(u64::from_be_bytes(long)).map_err(|_| DAMAGED)?)
            }
            n => (8, n as usize),
        };
        let end = at.checked_add(size).filter(|end| size >= header && *end <= area.len()).ok_or(DAMAGED)?;
        match &name {
            b"udta" | b"meta" | b"uuid" => {
                area[at + 4..at + 8].copy_from_slice(b"free");
                area[at + header..end].fill(0);
            }
            b"moov" | b"trak" | b"mdia" if depth < 3 => clean(&mut area[at + header..end], depth + 1)?,
            // Action cameras keep the place in a track of its own.
            b"hdlr"
                if depth == 3 && !matches!(area.get(at + header + 8..at + header + 12), Some(b"vide" | b"soun")) =>
            {
                return Err(
                    "This video holds extra data, such as where it was recorded, that Rivet can't take out on \
                            this device. Try another video.",
                );
            }
            _ => {}
        }
        at = end;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(name: &[u8; 4], inside: &[u8]) -> Vec<u8> {
        [&(inside.len() as u32 + 8).to_be_bytes()[..], name, inside].concat()
    }

    #[test]
    fn formats_are_recognised_by_content() {
        assert_eq!(Format::of(&[0xFF, 0xD8, 0xFF, 0xE0]), Some(Format::Jpeg));
        assert_eq!(Format::of(b"RIFF\x10\0\0\0WEBPVP8 "), Some(Format::Webp));
        assert_eq!(Format::of(b"RIFF\x10\0\0\0WAVEfmt "), None);
        assert_eq!(Format::of(&part(b"ftyp", b"isom0000")), Some(Format::Mp4));
        assert_eq!(Format::of(&part(b"ftyp", b"qt  0000")), None);
        assert_eq!(Format::of(&[0x1A, 0x45, 0xDF, 0xA3, 1]), Some(Format::Webm));
        for bad in [&b"<html>"[..], b"", b"\x89PNG", b"GIF89a"] {
            assert_eq!(Format::of(bad), None);
        }
    }

    #[test]
    fn sizes_and_kinds_are_checked() {
        assert!(check(FileKind::Photo, Format::Jpeg, 1).is_ok());
        assert!(check(FileKind::Video, Format::Webm, MAX_VIDEO_BYTES).is_ok());
        assert!(check(FileKind::Video, Format::Mp4, MAX_VIDEO_BYTES + 1).is_err());
        assert!(check(FileKind::Cover, Format::Jpeg, MAX_PHOTO_BYTES + 1).is_err());
        assert!(check(FileKind::Photo, Format::Jpeg, 0).is_err());
        assert!(check(FileKind::Photo, Format::Mp4, 10).is_err());
        assert!(check(FileKind::Banner, Format::Webp, 1).is_ok());
        assert!(check(FileKind::Video, Format::Jpeg, 10).is_err());
        assert!(check(FileKind::Video, Format::Webp, 10).is_err());
    }

    #[test]
    fn the_place_of_recording_is_removed() {
        let place = b"+52.3702+004.8952/";
        let track = part(b"trak", &[part(b"tkhd", b"keep"), part(b"meta", place)].concat());
        let movie = part(b"moov", &[part(b"mvhd", b"keep"), part(b"udta", place), track].concat());
        let mut file =
            [part(b"ftyp", b"isom0000"), movie, part(b"uuid", place), part(b"mdat", b"udta pixels")].concat();
        let before = file.len();
        remove_descriptions(&mut file).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(file.len(), before);
        assert!(!file.windows(place.len()).any(|w| w == place));
        assert_eq!(file.windows(4).filter(|w| w == b"keep").count(), 2);
        assert_eq!(file.windows(11).filter(|w| w == b"udta pixels").count(), 1);
    }

    #[test]
    fn only_pictures_and_sound_are_accepted() {
        let film = |kind: &[u8; 4]| {
            let handler = part(b"hdlr", &[&[0; 8][..], kind, &[0; 13]].concat());
            let track = part(b"trak", &part(b"mdia", &handler));
            [part(b"ftyp", b"isom0000"), part(b"moov", &track)].concat()
        };
        assert!(remove_descriptions(&mut film(b"vide")).is_ok());
        assert!(remove_descriptions(&mut film(b"soun")).is_ok());
        assert!(remove_descriptions(&mut film(b"meta")).is_err());
    }

    #[test]
    fn damaged_files_are_refused_without_a_crash() {
        let good = part(b"moov", &part(b"udta", b"abcdefgh"));
        for cut in 1..good.len() {
            assert!(remove_descriptions(&mut good[..cut].to_vec()).is_err(), "{cut}");
        }
        for size in [[0, 0, 0, 7], [0xFF; 4]] {
            assert!(remove_descriptions(&mut [&size[..], b"moov", &[0; 9]].concat()).is_err());
        }
        assert!(remove_descriptions(&mut [&[0, 0, 0, 1][..], b"mdat", &[0xFF; 8]].concat()).is_err());
    }
}
