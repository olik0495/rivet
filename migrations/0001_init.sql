-- Rivet schema. D1's free tier counts every row and every index entry written,
-- so each index here has to earn its place.

CREATE TABLE users (
  id              INTEGER PRIMARY KEY,
  handle          TEXT NOT NULL UNIQUE,
  display_name    TEXT NOT NULL,
  bio             TEXT NOT NULL DEFAULT '',
  public_key      TEXT NOT NULL UNIQUE,
  status          INTEGER NOT NULL DEFAULT 0, -- 0 active, 1 suspended, 2 deleted
  is_admin        INTEGER NOT NULL DEFAULT 0,
  follower_count  INTEGER NOT NULL DEFAULT 0,
  following_count INTEGER NOT NULL DEFAULT 0,
  post_count      INTEGER NOT NULL DEFAULT 0,
  created_at      INTEGER NOT NULL
);

-- Handles of deleted accounts, hashed, so nobody can take over a known name.
CREATE TABLE retired_handles (handle_hash TEXT PRIMARY KEY) WITHOUT ROWID;

-- Text posts, clips, replies, quotes and plain reposts share one id sequence,
-- which makes "older than this id" a working cursor for every feed.
CREATE TABLE posts (
  id           INTEGER PRIMARY KEY,
  author_id    INTEGER NOT NULL,
  kind         INTEGER NOT NULL DEFAULT 0, -- 0 text, 1 clip
  body         TEXT NOT NULL DEFAULT '',
  media_url    TEXT,
  poster_url   TEXT,
  credit       TEXT,
  reply_to     INTEGER,
  quote_of     INTEGER,
  repost_of    INTEGER, -- set only on plain reposts
  like_count   INTEGER NOT NULL DEFAULT 0,
  reply_count  INTEGER NOT NULL DEFAULT 0,
  repost_count INTEGER NOT NULL DEFAULT 0,
  quote_count  INTEGER NOT NULL DEFAULT 0,
  created_at   INTEGER NOT NULL,
  deleted_at   INTEGER
);

-- A post is in exactly one of the next two indexes.
CREATE INDEX posts_author_top ON posts (author_id, id) WHERE reply_to IS NULL AND deleted_at IS NULL;
CREATE INDEX posts_author_replies ON posts (author_id, id) WHERE reply_to IS NOT NULL AND deleted_at IS NULL;
CREATE INDEX posts_author_clips ON posts (author_id, id) WHERE kind = 1 AND deleted_at IS NULL;
CREATE INDEX posts_replies ON posts (reply_to, id) WHERE reply_to IS NOT NULL;
CREATE INDEX posts_explore ON posts (id) WHERE reply_to IS NULL AND repost_of IS NULL AND deleted_at IS NULL;
CREATE INDEX posts_clips ON posts (id) WHERE kind = 1 AND deleted_at IS NULL;
CREATE UNIQUE INDEX posts_one_repost ON posts (author_id, repost_of) WHERE repost_of IS NOT NULL;

CREATE TABLE likes (
  user_id INTEGER NOT NULL,
  post_id INTEGER NOT NULL,
  PRIMARY KEY (user_id, post_id)
) WITHOUT ROWID;

CREATE TABLE follows (
  follower_id INTEGER NOT NULL,
  followee_id INTEGER NOT NULL,
  PRIMARY KEY (follower_id, followee_id)
) WITHOUT ROWID;
CREATE INDEX follows_followee ON follows (followee_id, follower_id);

CREATE TABLE blocks (
  blocker_id INTEGER NOT NULL,
  blocked_id INTEGER NOT NULL,
  PRIMARY KEY (blocker_id, blocked_id)
) WITHOUT ROWID;

CREATE TABLE reports (
  id          INTEGER PRIMARY KEY,
  reporter_id INTEGER NOT NULL,
  subject_id  INTEGER NOT NULL,
  post_id     INTEGER NOT NULL DEFAULT 0, -- 0 when a user is reported
  reason      TEXT NOT NULL,
  detail      TEXT NOT NULL DEFAULT '',
  created_at  INTEGER NOT NULL,
  resolution  TEXT,
  resolved_by INTEGER,
  resolved_at INTEGER
);
CREATE UNIQUE INDEX reports_once ON reports (reporter_id, subject_id, post_id);
CREATE INDEX reports_open ON reports (id) WHERE resolved_at IS NULL;

CREATE TABLE admin_log (
  id         INTEGER PRIMARY KEY,
  admin_id   INTEGER NOT NULL,
  action     TEXT NOT NULL,
  target     TEXT NOT NULL,
  created_at INTEGER NOT NULL
);

-- Single-use request codes. They double as the write-rate log, which saves a
-- separate counter write on every action.
CREATE TABLE nonces (
  user_id INTEGER NOT NULL,
  ts      INTEGER NOT NULL,
  nonce   TEXT NOT NULL,
  PRIMARY KEY (user_id, ts, nonce)
) WITHOUT ROWID;

-- Sign-ups per day and hashed address. The row '*' counts the whole site.
CREATE TABLE signup_log (
  day     INTEGER NOT NULL,
  ip_hash TEXT NOT NULL,
  n       INTEGER NOT NULL,
  PRIMARY KEY (day, ip_hash)
) WITHOUT ROWID;

CREATE TABLE limits (name TEXT PRIMARY KEY, value INTEGER NOT NULL) WITHOUT ROWID;
INSERT INTO limits (name, value) VALUES
  ('writes_2min', 40),
  ('writes_day', 600),
  ('signups_ip_day', 5),
  ('signups_day', 500),
  ('popular_ttl', 600);

-- Precomputed lists, stored as one row so refreshing one costs a single write.
CREATE TABLE snapshots (name TEXT PRIMARY KEY, data TEXT NOT NULL, updated_at INTEGER NOT NULL) WITHOUT ROWID;

CREATE VIRTUAL TABLE posts_fts USING fts5(body, content='posts', content_rowid='id', tokenize='unicode61 remove_diacritics 2');

-- Limits run inside the same transaction as the write they protect. The window
-- is two minutes because request clocks may be up to one minute off.
CREATE TRIGGER nonces_limit BEFORE INSERT ON nonces BEGIN
  SELECT RAISE(ABORT, 'rivet:rate_limited') WHERE
    (SELECT COUNT(*) FROM nonces WHERE user_id = NEW.user_id AND ts > unixepoch() - 120)
      >= (SELECT value FROM limits WHERE name = 'writes_2min')
    OR (SELECT COUNT(*) FROM nonces WHERE user_id = NEW.user_id AND ts > unixepoch() - 86400)
      >= (SELECT value FROM limits WHERE name = 'writes_day');
END;

CREATE TRIGGER signup_limit BEFORE UPDATE ON signup_log
WHEN NEW.n > (SELECT value FROM limits WHERE name = CASE NEW.ip_hash WHEN '*' THEN 'signups_day' ELSE 'signups_ip_day' END) BEGIN
  SELECT RAISE(ABORT, 'rivet:signup_limited');
END;

-- Stored counters. Triggers keep them right even when a duplicate is ignored.
CREATE TRIGGER likes_add AFTER INSERT ON likes BEGIN
  UPDATE posts SET like_count = like_count + 1 WHERE id = NEW.post_id;
END;
CREATE TRIGGER likes_remove AFTER DELETE ON likes BEGIN
  UPDATE posts SET like_count = like_count - 1 WHERE id = OLD.post_id;
END;
CREATE TRIGGER follows_add AFTER INSERT ON follows BEGIN
  UPDATE users SET following_count = following_count + 1 WHERE id = NEW.follower_id;
  UPDATE users SET follower_count = follower_count + 1 WHERE id = NEW.followee_id;
END;
CREATE TRIGGER follows_remove AFTER DELETE ON follows BEGIN
  UPDATE users SET following_count = following_count - 1 WHERE id = OLD.follower_id;
  UPDATE users SET follower_count = follower_count - 1 WHERE id = OLD.followee_id;
END;
CREATE TRIGGER posts_add AFTER INSERT ON posts WHEN NEW.repost_of IS NULL BEGIN
  UPDATE users SET post_count = post_count + 1 WHERE id = NEW.author_id;
  UPDATE posts SET reply_count = reply_count + 1 WHERE id = NEW.reply_to;
  UPDATE posts SET quote_count = quote_count + 1 WHERE id = NEW.quote_of;
END;
CREATE TRIGGER posts_index AFTER INSERT ON posts WHEN NEW.body <> '' BEGIN
  INSERT INTO posts_fts (rowid, body) VALUES (NEW.id, NEW.body);
END;
CREATE TRIGGER posts_remove AFTER UPDATE OF deleted_at ON posts
WHEN OLD.deleted_at IS NULL AND NEW.deleted_at IS NOT NULL BEGIN
  UPDATE users SET post_count = post_count - 1 WHERE id = OLD.author_id;
  UPDATE posts SET reply_count = reply_count - 1 WHERE id = OLD.reply_to;
  UPDATE posts SET quote_count = quote_count - 1 WHERE id = OLD.quote_of;
END;
CREATE TRIGGER posts_unindex AFTER UPDATE OF deleted_at ON posts
WHEN OLD.deleted_at IS NULL AND NEW.deleted_at IS NOT NULL AND OLD.body <> '' BEGIN
  INSERT INTO posts_fts (posts_fts, rowid, body) VALUES ('delete', OLD.id, OLD.body);
END;
CREATE TRIGGER reposts_add AFTER INSERT ON posts WHEN NEW.repost_of IS NOT NULL BEGIN
  UPDATE posts SET repost_count = repost_count + 1 WHERE id = NEW.repost_of;
END;
CREATE TRIGGER reposts_remove AFTER DELETE ON posts WHEN OLD.repost_of IS NOT NULL BEGIN
  UPDATE posts SET repost_count = repost_count - 1 WHERE id = OLD.repost_of;
END;
