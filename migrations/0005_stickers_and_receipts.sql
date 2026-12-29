-- Stickers. The picture is encrypted on the device that made it; its key only
-- travels inside encrypted messages. `id` is a fingerprint of `data`, so it
-- always means the same sticker.
CREATE TABLE stickers (
  id         TEXT NOT NULL UNIQUE,
  maker_id   INTEGER NOT NULL,
  data       TEXT NOT NULL, -- base64url
  created_at INTEGER NOT NULL
);
CREATE INDEX stickers_maker ON stickers (maker_id, created_at);

-- Everyone's own collection. `body` holds the sticker's key, encrypted so that
-- only this account can read it.
CREATE TABLE saved_stickers (
  user_id    INTEGER NOT NULL,
  sticker_id TEXT NOT NULL,
  body       TEXT NOT NULL,
  saved_at   INTEGER NOT NULL,
  PRIMARY KEY (user_id, sticker_id)
) WITHOUT ROWID;
CREATE INDEX saved_stickers_sticker ON saved_stickers (sticker_id);

-- Which sticker a message needs, so that the daily cleanup only removes
-- stickers nobody has any more.
ALTER TABLE messages ADD COLUMN sticker_id TEXT;
CREATE INDEX messages_sticker ON messages (sticker_id) WHERE sticker_id IS NOT NULL;

-- How far this person's apps have received and read the chat.
ALTER TABLE chats ADD COLUMN delivered_id INTEGER NOT NULL DEFAULT 0;
ALTER TABLE chats ADD COLUMN read_id INTEGER NOT NULL DEFAULT 0;
UPDATE chats SET delivered_id = last_id, read_id = last_id WHERE unread = 0;

-- As before, and someone who answers has read what came before.
DROP TRIGGER messages_add;
CREATE TRIGGER messages_add AFTER INSERT ON messages BEGIN
  INSERT INTO chats (user_id, peer_id, last_id, unread)
    VALUES (NEW.sender_id, NEW.low_id + NEW.high_id - NEW.sender_id, NEW.id, 0)
    ON CONFLICT (user_id, peer_id) DO UPDATE SET last_id = NEW.id, unread = 0,
      delivered_id = MAX(delivered_id, last_id), read_id = MAX(read_id, last_id);
  INSERT INTO chats (user_id, peer_id, last_id, unread)
    VALUES (NEW.low_id + NEW.high_id - NEW.sender_id, NEW.sender_id, NEW.id, 1)
    ON CONFLICT (user_id, peer_id) DO UPDATE SET last_id = NEW.id, unread = unread + 1;
END;
