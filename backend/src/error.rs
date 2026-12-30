use rivet_types::api::ErrorBody;
use worker::Response;

/// An error that is safe to send to a client.
#[derive(Debug)]
pub struct ApiError {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

pub type Res<T> = Result<T, ApiError>;

impl ApiError {
    pub fn new(status: u16, code: &'static str, message: impl Into<String>) -> Self {
        Self { status, code, message: message.into() }
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(400, "invalid", message)
    }
    pub fn unauthorized(message: &str) -> Self {
        Self::new(401, "unauthorized", message)
    }
    pub fn forbidden(message: &str) -> Self {
        Self::new(403, "forbidden", message)
    }
    pub fn not_found() -> Self {
        Self::new(404, "not_found", "That isn't here.")
    }
    pub fn unavailable() -> Self {
        Self::new(404, "unavailable", "This post is unavailable.")
    }
    pub fn internal(detail: &str) -> Self {
        worker::console_error!("internal error: {detail}");
        Self::new(500, "internal", "Something went wrong on our side. Please try again.")
    }

    pub fn into_response(self) -> worker::Result<Response> {
        let body = ErrorBody { code: self.code.into(), message: self.message };
        Ok(Response::from_json(&body)?.with_status(self.status))
    }
}

impl From<&'static str> for ApiError {
    fn from(message: &'static str) -> Self {
        Self::invalid(message)
    }
}

/// Database failures that have a meaning for the user are translated here.
impl From<worker::Error> for ApiError {
    fn from(error: worker::Error) -> Self {
        let text = error.to_string();
        let has = |needle: &str| text.contains(needle);
        if has("rivet:rate_limited") {
            Self::new(429, "rate_limited", "You're doing that a lot. Please wait a little and try again.")
        } else if has("rivet:signup_limited") {
            Self::new(429, "signup_limited", "Too many new accounts today. Please try again tomorrow.")
        } else if has("rivet:login_limited") {
            Self::new(429, "login_limited", "Too many login attempts today. Please try again tomorrow.")
        } else if has("rivet:storage_full") {
            Self::new(507, "storage_full", "Rivet's storage is full, so photos and videos can't be added right now.")
        } else if has("rivet:own_storage_full") {
            Self::new(
                507,
                "storage_full",
                "You've used all your storage. Delete some posts with videos or photos first.",
            )
        } else if has("rivet:uploads_waiting") {
            Self::new(
                429,
                "uploads_waiting",
                "Too many of your uploads didn't finish. Please try again in a few hours.",
            )
        } else if has("rivet:uploads_limited") {
            Self::new(429, "uploads_limited", "You've uploaded a lot today. Please try again tomorrow.")
        } else if has("rivet:stories_limited") {
            Self::new(429, "stories_limited", "You've posted a lot of stories today. Please try again tomorrow.")
        } else if has("rivet:upload_used") {
            Self::new(409, "upload_missing", "That file was already used. Please add it again.")
        } else if has("nonces.") {
            Self::new(401, "replayed", "This request was already used.")
        } else if has("users.handle") {
            Self::new(409, "handle_taken", "That username is already taken.")
        } else if has("users.public_key") {
            Self::new(409, "key_in_use", "This key already has an account. Log in instead.")
        } else if has("daily row") || has("free tier") {
            Self::new(503, "daily_limit", "Rivet has reached today's free limit. It resets at midnight UTC.")
        } else {
            Self::internal(&text)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn database_errors_become_clear_answers() {
        for (text, code) in [
            ("D1_ERROR: rivet:rate_limited: SQLITE_CONSTRAINT", "rate_limited"),
            ("D1_ERROR: rivet:login_limited: SQLITE_CONSTRAINT", "login_limited"),
            ("D1_ERROR: rivet:own_storage_full: SQLITE_CONSTRAINT", "storage_full"),
            ("D1_ERROR: rivet:uploads_limited: SQLITE_CONSTRAINT", "uploads_limited"),
            ("D1_ERROR: rivet:uploads_waiting: SQLITE_CONSTRAINT", "uploads_waiting"),
            ("D1_ERROR: UNIQUE constraint failed: nonces.user_id, nonces.ts, nonces.nonce", "replayed"),
            ("D1_ERROR: UNIQUE constraint failed: users.handle", "handle_taken"),
            ("Your account has exceeded D1's free tier daily row read limit.", "daily_limit"),
            ("Your account has exceeded D1's free tier daily row write limit.", "daily_limit"),
        ] {
            assert_eq!(ApiError::from(worker::Error::RustError(text.into())).code, code, "{text}");
        }
    }
}
