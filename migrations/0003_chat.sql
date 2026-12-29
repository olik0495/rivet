-- Chat between people who follow each other, and the online dot.
ALTER TABLE users ADD COLUMN show_online INTEGER NOT NULL DEFAULT 1;

-- `body` is encrypted on the sender's device. A chat is stored once, with the
-- smaller user id first. AUTOINCREMENT, because apps remember ids: a new message
-- must never get the id of one that was taken back.
CREATE TABLE messages (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  low_id     INTEGER NOT NULL,
  high_id    INTEGER NOT NULL,
  sender_id  INTEGER NOT NULL,
  body       TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE INDEX messages_chat ON messages (low_id, high_id, id);

-- Each person's own view of a chat, so the list needs no counting.
CREATE TABLE chats (
  user_id INTEGER NOT NULL,
  peer_id INTEGER NOT NULL,
  last_id INTEGER NOT NULL, -- 0 when every message was deleted
  unread  INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (user_id, peer_id)
) WITHOUT ROWID;

CREATE TRIGGER messages_add AFTER INSERT ON messages BEGIN
  INSERT INTO chats (user_id, peer_id, last_id, unread)
    VALUES (NEW.sender_id, NEW.low_id + NEW.high_id - NEW.sender_id, NEW.id, 0)
    ON CONFLICT (user_id, peer_id) DO UPDATE SET last_id = NEW.id, unread = 0;
  INSERT INTO chats (user_id, peer_id, last_id, unread)
    VALUES (NEW.low_id + NEW.high_id - NEW.sender_id, NEW.sender_id, NEW.id, 1)
    ON CONFLICT (user_id, peer_id) DO UPDATE SET last_id = NEW.id, unread = unread + 1;
END;

-- A lively chat needs more room than posts did.
UPDATE limits SET value = 90 WHERE name = 'writes_2min';
UPDATE limits SET value = 2000 WHERE name = 'writes_day';
