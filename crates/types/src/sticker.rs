//! Stickers: small pictures with see-through parts. The server only sees them
//! encrypted, so everything here is checked by the apps, also on arrival.
use crate::signing;
use base64::{Engine, engine::general_purpose::STANDARD};

/// The longest side in pixels.
pub const MAX_SIDE: u32 = 512;
pub const MAX_BYTES: usize = 64 * 1024;
/// The longest an encrypted sticker can be as base64url: a nonce and a tag come with it.
pub const MAX_TEXT: usize = (MAX_BYTES + 40).div_ceil(3) * 4;
/// A sticker's id is this many bytes of the SHA-256 of its encrypted form.
const ID_BYTES: usize = 16;

const BAD: &str = "That sticker can't be used. Please try another picture.";
const LARGE: &str = "That sticker is too large. Please try another picture.";

pub fn id_of(data: &str) -> String {
    signing::encode(&signing::sha256(data.as_bytes())[..ID_BYTES])
}

pub fn is_id(text: &str) -> bool {
    signing::decode::<ID_BYTES>(text).is_some_and(|bytes| signing::encode(&bytes) == text)
}

/// All the server can check about an encrypted sticker.
pub fn check_sealed(data: &str) -> Result<(), &'static str> {
    if data.len() > MAX_TEXT {
        return Err(LARGE);
    }
    let plain = data.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if plain && data.len() > 80 && data.len() % 4 != 1 { Ok(()) } else { Err(BAD) }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Webp,
    Png,
}

/// Copies a WebP or PNG without anything that isn't needed to draw it. Refuses
/// moving pictures and ones that are, or claim to be, very large.
pub fn clean(bytes: &[u8]) -> Result<Vec<u8>, &'static str> {
    if bytes.len() > MAX_BYTES {
        return Err(LARGE);
    }
    match kind(bytes) {
        Some(Kind::Webp) => webp(bytes),
        Some(Kind::Png) => png(bytes),
        None => None,
    }
    .ok_or(BAD)
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

fn kind(bytes: &[u8]) -> Option<Kind> {
    if bytes.starts_with(PNG) {
        Some(Kind::Png)
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(Kind::Webp)
    } else {
        None
    }
}

fn fits(w: u32, h: u32) -> Option<()> {
    ((1..=MAX_SIDE).contains(&w) && (1..=MAX_SIDE).contains(&h)).then_some(())
}

fn png(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = PNG.to_vec();
    let (mut at, mut drawn) = (PNG.len(), false);
    loop {
        let length = u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize;
        let name = bytes.get(at + 4..at + 8)?;
        let end = at.checked_add(12)?.checked_add(length)?;
        let whole = bytes.get(at..end)?;
        let content = &whole[8..length + 8];
        let first = at == PNG.len();
        if first != (name == b"IHDR") {
            return None;
        }
        match name {
            b"IHDR" => {
                let side = |from: usize| Some(u32::from_be_bytes(content.get(from..from + 4)?.try_into().ok()?));
                fits(side(0)?, side(4)?)?;
            }
            b"PLTE" | b"tRNS" => {}
            b"IDAT" => drawn = true,
            b"IEND" => {
                out.extend_from_slice(whole);
                return (drawn && length == 0).then_some(out);
            }
            // Capital first letter: needed to draw it, but unknown here.
            _ if name[0].is_ascii_uppercase() => return None,
            // Text, dates, colour profiles, animation.
            _ => {
                at = end;
                continue;
            }
        }
        out.extend_from_slice(whole);
        at = end;
    }
}

fn u24(bytes: &[u8]) -> Option<u32> {
    let [a, b, c] = *bytes else { return None };
    Some(u32::from_le_bytes([a, b, c, 0]))
}

fn webp(bytes: &[u8]) -> Option<Vec<u8>> {
    const ALPHA: u8 = 0x10;
    const MOVES: u8 = 0x02;
    let size = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
    let bytes = bytes.get(..size.checked_add(8)?)?;
    let mut out = b"RIFF\0\0\0\0WEBP".to_vec();
    let (mut at, mut drawn, mut see_through, mut canvas) = (12, false, false, None);
    while at < bytes.len() {
        let name = bytes.get(at..at + 4)?;
        let length = u32::from_le_bytes(bytes.get(at + 4..at + 8)?.try_into().ok()?) as usize;
        let content = bytes.get(at + 8..at.checked_add(8)?.checked_add(length)?)?;
        let mut content = content.to_vec();
        let keep = match name {
            b"VP8X" if at == 12 && length == 10 => {
                if content[0] & MOVES != 0 {
                    return None;
                }
                content[0] &= ALPHA; // nothing else is kept
                content[1..4].fill(0);
                let size = (u24(&content[4..7])? + 1, u24(&content[7..10])? + 1);
                fits(size.0, size.1)?;
                canvas = Some(size);
                true
            }
            b"ALPH" if canvas.is_some() && !see_through && !drawn => {
                see_through = true;
                true
            }
            b"VP8 " | b"VP8L" if !drawn => {
                let size = if name == b"VP8 " {
                    let head = content.get(..10)?;
                    let side = |i: usize| u32::from(u16::from_le_bytes([head[i], head[i + 1]]) & 0x3FFF);
                    (head[3..6] == [0x9D, 0x01, 0x2A]).then(|| (side(6), side(8)))?
                } else {
                    let head = u32::from_le_bytes(content.get(1..5)?.try_into().ok()?);
                    (content[0] == 0x2F && !see_through)
                        .then_some(((head & 0x3FFF) + 1, ((head >> 14) & 0x3FFF) + 1))?
                };
                fits(size.0, size.1)?;
                if canvas.is_some_and(|c| c != size) {
                    return None;
                }
                drawn = true;
                true
            }
            b"EXIF" | b"XMP " | b"ICCP" => false,
            _ => return None,
        };
        if keep {
            out.extend_from_slice(name);
            out.extend_from_slice(&(length as u32).to_le_bytes());
            out.extend_from_slice(&content);
            if length % 2 == 1 {
                out.push(0);
            }
        }
        at += 8 + length + length % 2;
    }
    let size = (out.len() as u32 - 8).to_le_bytes();
    out[4..8].copy_from_slice(&size);
    drawn.then_some(out)
}

const WEBP_URL: &str = "data:image/webp;base64,";
const PNG_URL: &str = "data:image/png;base64,";

/// Reads and cleans a sticker the interface made.
pub fn from_data_url(url: &str) -> Result<Vec<u8>, &'static str> {
    if url.len() > WEBP_URL.len() + MAX_TEXT {
        return Err(LARGE);
    }
    let text = url.strip_prefix(WEBP_URL).or_else(|| url.strip_prefix(PNG_URL)).ok_or(BAD)?;
    clean(&STANDARD.decode(text).map_err(|_| BAD)?)
}

/// Checks a sticker and turns it into something the interface can draw.
pub fn to_data_url(bytes: &[u8]) -> Result<String, &'static str> {
    let clean = clean(bytes)?;
    let prefix = if kind(&clean) == Some(Kind::Png) { PNG_URL } else { WEBP_URL };
    Ok(format!("{prefix}{}", STANDARD.encode(clean)))
}

/// A sticker with nothing in it but a size. For tests.
#[doc(hidden)]
pub fn sample(shade: u8) -> Vec<u8> {
    let side = 95u32; // 96 pixels
    let mut content = vec![0x2F];
    content.extend_from_slice(&(side | side << 14).to_le_bytes());
    content.extend_from_slice(&[shade; 41]);
    let mut out = b"RIFF\0\0\0\0WEBPVP8L".to_vec();
    out.extend_from_slice(&(content.len() as u32).to_le_bytes());
    out.extend_from_slice(&content);
    let size = (out.len() as u32 - 8).to_le_bytes();
    out[4..8].copy_from_slice(&size);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(name: &[u8; 4], content: &[u8]) -> Vec<u8> {
        let mut out = name.to_vec();
        out.extend_from_slice(&(content.len() as u32).to_le_bytes());
        out.extend_from_slice(content);
        out.resize(out.len().next_multiple_of(2), 0);
        out
    }

    fn webp_of(chunks: &[Vec<u8>]) -> Vec<u8> {
        let body = chunks.concat();
        [b"RIFF".as_slice(), &(body.len() as u32 + 4).to_le_bytes(), b"WEBP", &body].concat()
    }

    fn png_of(side: u32, extra: &[u8]) -> Vec<u8> {
        let part =
            |name: &[u8], content: &[u8]| [&(content.len() as u32).to_be_bytes(), name, content, &[0; 4]].concat();
        let head = [side.to_be_bytes().as_slice(), &side.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
        [PNG, &part(b"IHDR", &head), extra, &part(b"IDAT", b"pixels"), &part(b"IEND", b"")].concat()
    }

    /// 96 by 96, in the kind of file browsers make for see-through pictures.
    fn layered(flags: u8, extra: &[Vec<u8>]) -> Vec<u8> {
        let mut head = vec![flags, 0, 0, 0, 95, 0, 0, 95, 0, 0];
        head.truncate(10);
        let mut chunks = vec![chunk(b"VP8X", &head)];
        chunks.extend_from_slice(extra);
        chunks.push(chunk(b"ALPH", b"see-through"));
        chunks.push(chunk(b"VP8 ", &[0, 0, 0, 0x9D, 0x01, 0x2A, 96, 0, 96, 0, 1, 2, 3]));
        webp_of(&chunks)
    }

    #[test]
    fn keeps_the_picture_and_drops_the_rest() {
        assert_eq!(clean(&sample(1)).as_deref(), Ok(sample(1).as_slice()));
        assert_eq!(clean(&layered(0x10, &[])).as_deref(), Ok(layered(0x10, &[]).as_slice()));
        let place = layered(0x3C, &[chunk(b"ICCP", b"profile"), chunk(b"EXIF", b"GPS 12")]);
        assert_eq!(clean(&place).as_deref(), Ok(layered(0x10, &[]).as_slice()));
        let hidden = [layered(0x10, &[]), b"PK hidden file".to_vec()].concat();
        assert_eq!(clean(&hidden).as_deref(), Ok(layered(0x10, &[]).as_slice()));

        let note = [&6u32.to_be_bytes(), b"tEXt".as_slice(), b"GPS 12", &[0; 4]].concat();
        assert_eq!(clean(&png_of(96, &note)).as_deref(), Ok(png_of(96, b"").as_slice()));

        for picture in [sample(1), png_of(96, b"")] {
            let url = to_data_url(&picture).unwrap_or_default();
            assert_eq!(from_data_url(&url).as_deref(), Ok(picture.as_slice()));
            assert!(from_data_url(&url.replace("webp", "svg+xml").replace("png", "svg+xml")).is_err());
        }
    }

    #[test]
    fn refuses_everything_else() {
        for good in [sample(1), layered(0x10, &[]), png_of(96, b"")] {
            for n in 0..good.len() {
                assert!(clean(&good[..n]).is_err(), "cut off after {n} bytes");
            }
        }
        assert!(clean(&layered(0x12, &[])).is_err(), "moving");
        assert!(clean(&layered(0x10, &[chunk(b"ANIM", b"123456")])).is_err(), "moving");
        for side in [0, MAX_SIDE + 1, u32::MAX] {
            assert!(clean(&png_of(side, b"")).is_err());
        }
        let wide = chunk(b"VP8 ", &[0, 0, 0, 0x9D, 0x01, 0x2A, 0xFF, 0x3F, 96, 0]);
        assert!(clean(&webp_of(&[wide])).is_err());
        for bad in [&b"<svg onload=alert(1)>"[..], b"GIF89a", b"\xFF\xD8\xFF", b""] {
            assert!(clean(bad).is_err());
        }
        assert_eq!(clean(&vec![0; MAX_BYTES + 1]), Err(LARGE));
    }

    #[test]
    fn ids_and_sealed_stickers() {
        let data = "A".repeat(120);
        assert!(check_sealed(&data).is_ok() && is_id(&id_of(&data)));
        assert_ne!(id_of(&data), id_of(&"B".repeat(120)));
        for bad in ["", "short", &"A".repeat(MAX_TEXT + 1), &"A/".repeat(60), &"é".repeat(60)] {
            assert!(check_sealed(bad).is_err());
        }
        for bad in ["", "../me", &"A".repeat(21), &"A".repeat(23), "AAAAAAAAAAAAAAAAAAAAA/"] {
            assert!(!is_id(bad), "{bad}");
        }
    }
}
