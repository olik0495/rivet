//! Profile pictures: small square JPEGs without hidden extras.
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};

/// Width and height in pixels.
pub const SIZE: u16 = 256;
pub const MAX_BYTES: usize = 48 * 1024;
/// The longest a picture can be as base64url.
pub const MAX_TEXT: usize = MAX_BYTES.div_ceil(3) * 4;

const BAD: &str = "That picture can't be used. Please try another one.";
const LARGE: &str = "That picture is too large. Please try another one.";

/// Copies a JPEG without anything that isn't needed to draw it. Photos can
/// carry the place they were taken, and other data can hide in one too.
/// Refuses pictures of another size, which could claim to be enormous.
pub fn clean(jpeg: &[u8]) -> Result<Vec<u8>, &'static str> {
    if jpeg.len() > MAX_BYTES {
        return Err(LARGE);
    }
    walk(jpeg).ok_or(BAD)
}

fn walk(jpeg: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(jpeg.len());
    out.extend_from_slice(jpeg.strip_prefix(&[0xFF, 0xD8]).map(|_| &jpeg[..2])?);
    let (mut at, mut sized, mut drawn) = (2, false, false);
    loop {
        if *jpeg.get(at)? != 0xFF {
            return None;
        }
        let marker = *jpeg.get(at + 1)?;
        if marker == 0xD9 {
            out.extend_from_slice(&[0xFF, 0xD9]);
            return (sized && drawn).then_some(out);
        }
        let length = usize::from(u16::from_be_bytes([*jpeg.get(at + 2)?, *jpeg.get(at + 3)?]));
        let end = at + 2 + length;
        let content = jpeg.get(at + 4..end)?;
        let keep = match marker {
            // The picture's size and kind, exactly once.
            0xC0..=0xC2 => {
                let [_, h1, h2, w1, w2, colours, ..] = *content else { return None };
                let size = (u16::from_be_bytes([w1, w2]), u16::from_be_bytes([h1, h2]));
                if sized || size != (SIZE, SIZE) || !matches!(colours, 1 | 3) {
                    return None;
                }
                sized = true;
                true
            }
            // Tables, the JFIF header and Adobe's note about colours.
            0xC4 | 0xDB | 0xDD | 0xDA | 0xE0 | 0xEE => true,
            // Camera details, colour profiles, comments.
            0xE1..=0xEF | 0xFE => false,
            _ => return None,
        };
        if keep {
            out.extend_from_slice(&jpeg[at..end]);
        }
        at = end;
        if marker == 0xDA {
            // The pixels run until the next marker that isn't part of them.
            if !sized {
                return None;
            }
            drawn = true;
            while !(*jpeg.get(at)? == 0xFF && !matches!(*jpeg.get(at + 1)?, 0x00 | 0xD0..=0xD7)) {
                at += 1;
            }
            out.extend_from_slice(&jpeg[end..at]);
        }
    }
}

/// Checks a picture the way it is sent and stored. It has to be clean already.
pub fn check(text: &str) -> Result<(), &'static str> {
    if text.len() > MAX_TEXT {
        return Err(LARGE);
    }
    let bytes = URL_SAFE_NO_PAD.decode(text).map_err(|_| BAD)?;
    if clean(&bytes)? == bytes { Ok(()) } else { Err(BAD) }
}

pub fn encode(jpeg: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(jpeg)
}

const PREFIX: &str = "data:image/jpeg;base64,";

/// Reads and cleans a picture the interface made.
pub fn from_data_url(url: &str) -> Result<Vec<u8>, &'static str> {
    if url.len() > PREFIX.len() + MAX_TEXT + 4 {
        return Err(LARGE);
    }
    clean(&url.strip_prefix(PREFIX).and_then(|text| STANDARD.decode(text).ok()).ok_or(BAD)?)
}

/// Checks a picture and turns it into something the interface can draw.
pub fn to_data_url(text: &str) -> Result<String, &'static str> {
    check(text)?;
    Ok(format!("{PREFIX}{}", STANDARD.encode(URL_SAFE_NO_PAD.decode(text).map_err(|_| BAD)?)))
}

/// The smallest thing that passes as a picture. For tests.
#[doc(hidden)]
pub fn sample(shade: u8) -> Vec<u8> {
    let [h, w] = [SIZE.to_be_bytes(); 2];
    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8, h[0], h[1], w[0], w[1], 1, 1, 0x11, 0];
    jpeg.extend_from_slice(&[0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0, shade, 0xFF, 0x00, 0xFF, 0xD0, 7, 0xFF, 0xD9]);
    jpeg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_picture_and_drops_the_rest() {
        let plain = sample(1);
        assert_eq!(clean(&plain).as_deref(), Ok(plain.as_slice()));
        assert!(check(&encode(&plain)).is_ok());

        let url = to_data_url(&encode(&plain)).unwrap_or_default();
        assert_eq!(from_data_url(&url).as_deref(), Ok(plain.as_slice()));
        assert!(from_data_url(&url.replace("jpeg", "svg+xml")).is_err());

        let mut place = plain.clone();
        place.splice(2..2, *b"\xFF\xE1\x00\x08GPS 12\xFF\xFE\x00\x04hi");
        place.extend_from_slice(b"PK hidden file");
        assert_eq!(clean(&place).as_deref(), Ok(plain.as_slice()));
        assert!(check(&encode(&place)).is_err(), "the server wants it clean");
    }

    #[test]
    fn refuses_everything_else() {
        let good = sample(1);
        for n in 0..good.len() {
            assert!(clean(&good[..n]).is_err(), "cut off after {n} bytes");
        }
        let mut huge = good.clone();
        huge[7..11].copy_from_slice(&[0xFF; 4]);
        assert!(clean(&huge).is_err());
        let mut twice = good.clone();
        twice.splice(2..2, good[2..15].iter().copied());
        assert!(clean(&twice).is_err());
        for bad in [&b"<svg onload=alert(1)>"[..], b"\x89PNG\r\n\x1a\n", b"GIF89a", b""] {
            assert!(clean(bad).is_err());
        }
        assert_eq!(clean(&vec![0; MAX_BYTES + 1]), Err(LARGE));
        assert!(check("not base64!").is_err());
        assert!(check(&"A".repeat(MAX_TEXT + 1)).is_err());
    }
}
