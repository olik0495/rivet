-- Profile pictures. The app makes them small (256 by 256 pixels, at most 48 KB)
-- before sending them. A new picture gets a new id, so apps can keep what they
-- have. AUTOINCREMENT, because an id must never come back for another picture.
CREATE TABLE pictures (
  id      INTEGER PRIMARY KEY AUTOINCREMENT,
  user_id INTEGER NOT NULL UNIQUE,
  jpeg    TEXT NOT NULL -- base64url
);
ALTER TABLE users ADD COLUMN picture INTEGER;

-- Whether other people may see whom this account follows.
ALTER TABLE users ADD COLUMN show_following INTEGER NOT NULL DEFAULT 1;

-- Lets a phone ask "anything new?" while Rivet is closed, without the account's
-- key. All it gives access to is who sent unread messages.
CREATE TABLE notify_tokens (
  token_hash TEXT PRIMARY KEY,
  user_id    INTEGER NOT NULL,
  created_at INTEGER NOT NULL
) WITHOUT ROWID;
CREATE INDEX notify_tokens_user ON notify_tokens (user_id, created_at);
