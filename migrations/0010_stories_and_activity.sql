-- Stories: a photo or a video that's gone after a day. The hourly cleanup
-- removes the row, and the trigger lets its files go.
CREATE TABLE stories (
  id         INTEGER PRIMARY KEY,
  author_id  INTEGER NOT NULL,
  media      TEXT NOT NULL, -- the id of an upload
  cover      TEXT,          -- only for videos: the id of its still picture
  video      INTEGER NOT NULL,
  text       TEXT NOT NULL DEFAULT '',
  place      INTEGER NOT NULL DEFAULT 80, -- how far down the text is, in percent
  view_count INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);
CREATE INDEX stories_author ON stories (author_id, created_at);

CREATE TABLE story_views (
  story_id INTEGER NOT NULL,
  user_id  INTEGER NOT NULL,
  PRIMARY KEY (story_id, user_id)
) WITHOUT ROWID;

INSERT INTO limits (name, value) VALUES ('stories_day', 20);
CREATE TRIGGER stories_limit BEFORE INSERT ON stories
WHEN (SELECT COUNT(*) FROM stories WHERE author_id = NEW.author_id AND created_at > NEW.created_at - 86400)
  >= (SELECT value FROM limits WHERE name = 'stories_day') BEGIN
  SELECT RAISE(ABORT, 'rivet:stories_limited');
END;
CREATE TRIGGER story_views_add AFTER INSERT ON story_views BEGIN
  UPDATE stories SET view_count = view_count + 1 WHERE id = NEW.story_id;
END;
CREATE TRIGGER stories_remove AFTER DELETE ON stories BEGIN
  UPDATE uploads SET state = 2 WHERE state = 1 AND user_id = OLD.author_id AND id IN (OLD.media, OLD.cover);
  DELETE FROM story_views WHERE story_id = OLD.id;
END;

-- An answer to a story, as an ordinary encrypted chat message.
ALTER TABLE messages ADD COLUMN story_id INTEGER;

-- What others did that concerns someone: the list behind the bell. Triggers
-- write it, so it can't get out of step with likes, follows and posts.
CREATE TABLE activity (
  user_id  INTEGER NOT NULL, -- whom it concerns
  actor_id INTEGER NOT NULL,
  kind     INTEGER NOT NULL, -- 0 like, 1 reply, 2 quote, 3 repost, 4 follow
  post_id  INTEGER NOT NULL, -- the liked post or the new reply; 0 for a follow
  at       INTEGER NOT NULL, -- in milliseconds, which also orders the list
  PRIMARY KEY (user_id, actor_id, kind, post_id)
) WITHOUT ROWID;
CREATE INDEX activity_newest ON activity (user_id, at);
ALTER TABLE users ADD COLUMN activity_seen INTEGER NOT NULL DEFAULT 0;

CREATE TRIGGER likes_tell AFTER INSERT ON likes BEGIN
  INSERT OR REPLACE INTO activity (user_id, actor_id, kind, post_id, at)
    SELECT author_id, NEW.user_id, 0, id, CAST(unixepoch('subsec') * 1000 AS INTEGER) FROM posts
    WHERE id = NEW.post_id AND author_id <> NEW.user_id AND deleted_at IS NULL;
END;
CREATE TRIGGER likes_untell AFTER DELETE ON likes BEGIN
  DELETE FROM activity WHERE user_id = (SELECT author_id FROM posts WHERE id = OLD.post_id)
    AND actor_id = OLD.user_id AND kind = 0 AND post_id = OLD.post_id;
END;
CREATE TRIGGER follows_tell AFTER INSERT ON follows BEGIN
  INSERT OR REPLACE INTO activity (user_id, actor_id, kind, post_id, at)
    VALUES (NEW.followee_id, NEW.follower_id, 4, 0, CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER follows_untell AFTER DELETE ON follows BEGIN
  DELETE FROM activity WHERE user_id = OLD.followee_id AND actor_id = OLD.follower_id AND kind = 4 AND post_id = 0;
END;
CREATE TRIGGER posts_tell AFTER INSERT ON posts
WHEN NEW.reply_to IS NOT NULL OR NEW.quote_of IS NOT NULL OR NEW.repost_of IS NOT NULL BEGIN
  INSERT OR REPLACE INTO activity (user_id, actor_id, kind, post_id, at)
    SELECT author_id, NEW.author_id,
      CASE WHEN NEW.reply_to IS NOT NULL THEN 1 WHEN NEW.quote_of IS NOT NULL THEN 2 ELSE 3 END,
      CASE WHEN NEW.repost_of IS NOT NULL THEN NEW.repost_of ELSE NEW.id END,
      CAST(unixepoch('subsec') * 1000 AS INTEGER)
    FROM posts WHERE id = COALESCE(NEW.reply_to, NEW.quote_of, NEW.repost_of)
      AND author_id <> NEW.author_id AND deleted_at IS NULL;
END;
CREATE TRIGGER posts_untell AFTER UPDATE OF deleted_at ON posts
WHEN OLD.deleted_at IS NULL AND NEW.deleted_at IS NOT NULL AND (OLD.reply_to IS NOT NULL OR OLD.quote_of IS NOT NULL) BEGIN
  DELETE FROM activity WHERE user_id = (SELECT author_id FROM posts WHERE id = COALESCE(OLD.reply_to, OLD.quote_of))
    AND actor_id = OLD.author_id AND kind IN (1, 2) AND post_id = OLD.id;
END;
CREATE TRIGGER reposts_untell AFTER DELETE ON posts WHEN OLD.repost_of IS NOT NULL BEGIN
  DELETE FROM activity WHERE user_id = (SELECT author_id FROM posts WHERE id = OLD.repost_of)
    AND actor_id = OLD.author_id AND kind = 3 AND post_id = OLD.repost_of;
END;
