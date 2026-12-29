-- Photos and videos people upload. The files are in a private storage bucket
-- (see backend/src/storage.rs); this table knows who owns which file. `id` is
-- the file's name there. Posts refer to a file as "upload:<id>".
CREATE TABLE uploads (
  id         TEXT PRIMARY KEY,
  user_id    INTEGER NOT NULL,
  kind       INTEGER NOT NULL, -- 0 photo, 1 video, 2 cover of a video, 3 banner of a profile
  size       INTEGER NOT NULL,
  state      INTEGER NOT NULL DEFAULT 0, -- 0 waiting to be used, 1 in use, 2 to be deleted, 3 deleted but checked again later
  created_at INTEGER NOT NULL
) WITHOUT ROWID;
CREATE INDEX uploads_open ON uploads (state, user_id, created_at, size) WHERE state <> 1;

-- Up to four photos of a post: [{"id", "width", "height"}].
ALTER TABLE posts ADD COLUMN photos TEXT;

-- Bytes stored per account, and by everyone together in the row of user 0.
CREATE TABLE storage_use (
  user_id   INTEGER PRIMARY KEY,
  bytes     INTEGER NOT NULL,
  day       INTEGER NOT NULL,
  day_bytes INTEGER NOT NULL
);

-- Backblaze's free plan ends at 10 GB. Staying below it means no costs.
INSERT INTO limits (name, value) VALUES
  ('storage_total', 9000000000),
  ('storage_user', 2000000000),
  ('storage_user_day', 500000000),
  -- Announced but not used yet, so that nobody can reserve everything.
  ('uploads_waiting', 24),
  ('uploads_waiting_bytes', 200000000);

CREATE TRIGGER uploads_add AFTER INSERT ON uploads BEGIN
  INSERT INTO storage_use (user_id, bytes, day, day_bytes)
    VALUES (NEW.user_id, NEW.size, NEW.created_at / 86400, NEW.size), (0, NEW.size, NEW.created_at / 86400, NEW.size)
    ON CONFLICT (user_id) DO UPDATE SET bytes = bytes + excluded.bytes,
      day_bytes = CASE WHEN day = excluded.day THEN day_bytes ELSE 0 END + excluded.day_bytes, day = excluded.day;
  SELECT RAISE(ABORT, 'rivet:storage_full') WHERE
    (SELECT bytes FROM storage_use WHERE user_id = 0) > (SELECT value FROM limits WHERE name = 'storage_total');
  SELECT RAISE(ABORT, 'rivet:own_storage_full') WHERE
    (SELECT bytes FROM storage_use WHERE user_id = NEW.user_id) > (SELECT value FROM limits WHERE name = 'storage_user');
  SELECT RAISE(ABORT, 'rivet:uploads_limited') WHERE
    (SELECT day_bytes FROM storage_use WHERE user_id = NEW.user_id) > (SELECT value FROM limits WHERE name = 'storage_user_day');
  SELECT RAISE(ABORT, 'rivet:uploads_waiting') FROM
    (SELECT COUNT(*) AS files, SUM(size) AS bytes FROM uploads WHERE state <> 1 AND state = 0 AND user_id = NEW.user_id)
    WHERE files > (SELECT value FROM limits WHERE name = 'uploads_waiting')
      OR bytes > (SELECT value FROM limits WHERE name = 'uploads_waiting_bytes');
END;
CREATE TRIGGER uploads_remove AFTER DELETE ON uploads BEGIN
  UPDATE storage_use SET bytes = bytes - OLD.size WHERE user_id IN (0, OLD.user_id);
END;

-- A file can be used once.
CREATE TRIGGER uploads_once BEFORE UPDATE OF state ON uploads WHEN NEW.state = 1 AND OLD.state <> 0 BEGIN
  SELECT RAISE(ABORT, 'rivet:upload_used');
END;

-- Files go when their post goes, whoever removed it.
CREATE TRIGGER posts_files AFTER UPDATE OF deleted_at ON posts
WHEN OLD.deleted_at IS NULL AND NEW.deleted_at IS NOT NULL AND (OLD.photos IS NOT NULL OR OLD.media_url LIKE 'upload:%') BEGIN
  UPDATE uploads SET state = 2 WHERE state = 1 AND user_id = OLD.author_id AND id IN (
    SELECT substr(OLD.media_url, 8) UNION ALL SELECT substr(OLD.poster_url, 8)
    UNION ALL SELECT json_extract(value, '$.id') FROM json_each(OLD.photos));
END;

-- The wide picture on top of a profile: the id of an upload.
ALTER TABLE users ADD COLUMN banner TEXT;
CREATE TRIGGER users_banner AFTER UPDATE OF banner ON users WHEN OLD.banner IS NOT NULL AND OLD.banner IS NOT NEW.banner BEGIN
  UPDATE uploads SET state = 2 WHERE id = OLD.banner AND state = 1;
END;
