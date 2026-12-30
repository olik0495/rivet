-- All likes on someone's posts together, without posts that were deleted.
ALTER TABLE users ADD COLUMN like_count INTEGER NOT NULL DEFAULT 0;
UPDATE users SET like_count = COALESCE(
  (SELECT SUM(p.like_count) FROM posts p WHERE p.author_id = users.id AND p.deleted_at IS NULL), 0);

DROP TRIGGER likes_add;
CREATE TRIGGER likes_add AFTER INSERT ON likes BEGIN
  UPDATE posts SET like_count = like_count + 1 WHERE id = NEW.post_id;
  UPDATE users SET like_count = like_count + 1
    WHERE id = (SELECT author_id FROM posts WHERE id = NEW.post_id AND deleted_at IS NULL);
END;
DROP TRIGGER likes_remove;
CREATE TRIGGER likes_remove AFTER DELETE ON likes BEGIN
  UPDATE posts SET like_count = like_count - 1 WHERE id = OLD.post_id;
  UPDATE users SET like_count = like_count - 1
    WHERE id = (SELECT author_id FROM posts WHERE id = OLD.post_id AND deleted_at IS NULL);
END;
CREATE TRIGGER posts_unlike AFTER UPDATE OF deleted_at ON posts
WHEN OLD.deleted_at IS NULL AND NEW.deleted_at IS NOT NULL AND OLD.like_count > 0 BEGIN
  UPDATE users SET like_count = like_count - OLD.like_count WHERE id = OLD.author_id;
END;

-- A username a moderator suggests. It only changes once the owner agrees.
ALTER TABLE users ADD COLUMN rename_to TEXT;
-- Who had a reserved name, so that they can go back to it. Empty after they
-- deleted their account.
ALTER TABLE retired_handles ADD COLUMN user_id INTEGER;
