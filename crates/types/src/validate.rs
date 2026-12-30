//! Input rules. The server always enforces these; the app uses the same code
//! to give quick feedback.
pub const MAX_POST_CHARS: usize = 300;
pub const MAX_NAME_CHARS: usize = 40;
pub const MAX_BIO_CHARS: usize = 160;
pub const MAX_CREDIT_CHARS: usize = 120;
pub const MAX_REPORT_CHARS: usize = 300;
/// Counted before encryption, so only the app can check it.
pub const MAX_MESSAGE_CHARS: usize = 1000;
pub const MIN_HANDLE: usize = 3;
pub const MAX_HANDLE: usize = 20;

const RESERVED: &[&str] = &[
    "admin",
    "administrator",
    "moderator",
    "mod",
    "official",
    "rivet",
    "root",
    "security",
    "staff",
    "support",
    "system",
    "help",
    "me",
    "everyone",
    "deleted",
    "unavailable",
];

pub fn handle(input: &str) -> Result<String, &'static str> {
    let handle = input.trim().trim_start_matches('@').to_ascii_lowercase();
    if !(MIN_HANDLE..=MAX_HANDLE).contains(&handle.len()) {
        return Err("Usernames must be 3 to 20 characters long.");
    }
    if !handle.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
        return Err("Usernames can only use letters, numbers and underscores.");
    }
    if !handle.as_bytes()[0].is_ascii_lowercase() {
        return Err("Usernames must start with a letter.");
    }
    if RESERVED.contains(&handle.as_str()) {
        return Err("That username is reserved. Please pick another.");
    }
    Ok(handle)
}

/// Characters that can disguise text: invisible controls and direction overrides.
fn is_deceptive(c: char) -> bool {
    (c.is_control() && c != '\n')
        || matches!(c, '\u{61C}' | '\u{200B}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

/// Characters that are allowed inside text but show nothing on their own.
fn is_blank(c: char) -> bool {
    c.is_whitespace()
        || matches!(c, '\u{AD}' | '\u{34F}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}' | '\u{180B}'..='\u{180F}'
            | '\u{200C}'..='\u{200F}' | '\u{2800}' | '\u{3164}' | '\u{FE00}'..='\u{FE0F}' | '\u{FFA0}' | '\u{E0000}'..='\u{E0FFF}')
}

fn text(input: &str, max: usize, too_long: &'static str) -> Result<String, &'static str> {
    // Refuse absurd input before doing any work on it.
    if input.len() > max * 8 {
        return Err(too_long);
    }
    let cleaned: String = input.replace("\r\n", "\n").chars().filter(|c| !is_deceptive(*c)).collect();
    if cleaned.chars().all(is_blank) {
        return Ok(String::new());
    }
    let mut out = cleaned.trim().to_owned();
    while out.contains("\n\n\n") {
        out = out.replace("\n\n\n", "\n\n");
    }
    if out.chars().count() > max { Err(too_long) } else { Ok(out) }
}

pub fn post_body(input: &str) -> Result<String, &'static str> {
    text(input, MAX_POST_CHARS, "Posts can be up to 300 characters.")
}

pub fn display_name(input: &str) -> Result<String, &'static str> {
    let name = text(input, MAX_NAME_CHARS, "Names can be up to 40 characters.")?.replace('\n', " ");
    if name.is_empty() { Err("Please enter a name.") } else { Ok(name) }
}

pub fn bio(input: &str) -> Result<String, &'static str> {
    text(input, MAX_BIO_CHARS, "Bios can be up to 160 characters.")
}

pub fn credit(input: &str) -> Result<String, &'static str> {
    Ok(text(input, MAX_CREDIT_CHARS, "Credits can be up to 120 characters.")?.replace('\n', " "))
}

/// The words on a story.
pub fn story_text(input: &str) -> Result<String, &'static str> {
    text(input, MAX_CREDIT_CHARS, "The text on a story can be up to 120 characters.")
}

pub fn report_detail(input: &str) -> Result<String, &'static str> {
    text(input, MAX_REPORT_CHARS, "Report details can be up to 300 characters.")
}

/// What the sender's device encrypts. The server never sees this text.
pub fn message(input: &str) -> Result<String, &'static str> {
    let body = text(input, MAX_MESSAGE_CHARS, "Messages can be up to 1,000 characters.")?;
    if body.is_empty() { Err("Write something first.") } else { Ok(body) }
}

/// Whether this could be an encrypted message: base64url of a 24-byte nonce,
/// a 16-byte tag and 1 to 4,000 bytes of text.
pub fn sealed_message(body: &str) -> bool {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    body.len() <= 6000 && URL_SAFE_NO_PAD.decode(body).is_ok_and(|bytes| (41..=4040).contains(&bytes.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles() {
        assert_eq!(handle(" @Ada_99 ").as_deref(), Ok("ada_99"));
        for bad in ["ab", "a".repeat(21).as_str(), "9lives", "_x_y", "zażółć", "a b c", "admin", "a-b-c", ""] {
            assert!(handle(bad).is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn posts_count_characters_not_bytes() {
        assert!(post_body(&"ż".repeat(300)).is_ok());
        assert!(post_body(&"ż".repeat(301)).is_err());
        assert!(post_body(&"a".repeat(1_000_000)).is_err());
    }

    #[test]
    fn text_is_cleaned() {
        assert_eq!(post_body("  a\r\n\n\n\n\nb\u{202E}\u{0} ").as_deref(), Ok("a\n\nb"));
        assert!(display_name(" \n ").is_err());
        for invisible in ["\u{200B}", "\u{3164}", "\u{2800}\u{200D}", "\u{E0041}"] {
            assert!(display_name(invisible).is_err(), "a name must be visible");
            assert_eq!(post_body(invisible).as_deref(), Ok(""));
        }
        assert_eq!(display_name("Ada 👩\u{200D}💻").as_deref(), Ok("Ada 👩\u{200D}💻"));
        assert_eq!(display_name("A\nB").as_deref(), Ok("A B"));
    }
}
