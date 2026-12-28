//! Input rules. The server always enforces these; the app uses the same code
//! to give quick feedback.
pub const MAX_POST_CHARS: usize = 300;
pub const MAX_NAME_CHARS: usize = 40;
pub const MAX_BIO_CHARS: usize = 160;
pub const MAX_CREDIT_CHARS: usize = 120;
pub const MAX_REPORT_CHARS: usize = 300;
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
        return Err("Handles must be 3 to 20 characters long.");
    }
    if !handle.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
        return Err("Handles can only use letters, numbers and underscores.");
    }
    if !handle.as_bytes()[0].is_ascii_lowercase() {
        return Err("Handles must start with a letter.");
    }
    if RESERVED.contains(&handle.as_str()) {
        return Err("That handle is reserved. Please pick another.");
    }
    Ok(handle)
}

/// Characters that can disguise text: invisible controls and direction overrides.
fn is_deceptive(c: char) -> bool {
    (c.is_control() && c != '\n') || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

fn text(input: &str, max: usize, too_long: &'static str) -> Result<String, &'static str> {
    // Refuse absurd input before doing any work on it.
    if input.len() > max * 8 {
        return Err(too_long);
    }
    let cleaned: String = input.replace("\r\n", "\n").chars().filter(|c| !is_deceptive(*c)).collect();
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

pub fn report_detail(input: &str) -> Result<String, &'static str> {
    text(input, MAX_REPORT_CHARS, "Report details can be up to 300 characters.")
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
        assert_eq!(display_name("A\nB").as_deref(), Ok("A B"));
    }
}
