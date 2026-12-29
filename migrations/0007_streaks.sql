-- Streaks: how many days in a row two people have both written to each other.
-- Days are counted from 1970 and change at midnight UTC. Both rows of a chat
-- hold the same streak. Nothing has to run when a day is missed: whoever reads
-- a streak has to check that `streak_day` is today or yesterday.
ALTER TABLE chats ADD COLUMN wrote_day INTEGER NOT NULL DEFAULT 0; -- when user_id last wrote
ALTER TABLE chats ADD COLUMN streak INTEGER NOT NULL DEFAULT 0;
ALTER TABLE chats ADD COLUMN streak_day INTEGER NOT NULL DEFAULT 0; -- the last day on which both wrote

-- As in 0005, with the streak. It counts when the second of the two writes. The
-- sender's row looks at the other row, which this message hasn't changed yet.
DROP TRIGGER messages_add;
CREATE TRIGGER messages_add AFTER INSERT ON messages BEGIN
  INSERT INTO chats (user_id, peer_id, last_id, unread, wrote_day)
    VALUES (NEW.sender_id, NEW.low_id + NEW.high_id - NEW.sender_id, NEW.id, 0, NEW.created_at / 86400)
    ON CONFLICT (user_id, peer_id) DO UPDATE SET last_id = NEW.id, unread = 0,
      delivered_id = MAX(delivered_id, last_id), read_id = MAX(read_id, last_id),
      wrote_day = NEW.created_at / 86400,
      streak = CASE
        WHEN streak_day = NEW.created_at / 86400 OR (SELECT o.wrote_day FROM chats o WHERE o.user_id = chats.peer_id AND o.peer_id = chats.user_id) IS NOT NEW.created_at / 86400 THEN streak
        WHEN streak_day = NEW.created_at / 86400 - 1 THEN streak + 1 ELSE 1 END,
      streak_day = CASE
        WHEN (SELECT o.wrote_day FROM chats o WHERE o.user_id = chats.peer_id AND o.peer_id = chats.user_id) IS NEW.created_at / 86400
        THEN NEW.created_at / 86400 ELSE streak_day END;
  INSERT INTO chats (user_id, peer_id, last_id, unread)
    VALUES (NEW.low_id + NEW.high_id - NEW.sender_id, NEW.sender_id, NEW.id, 1)
    ON CONFLICT (user_id, peer_id) DO UPDATE SET last_id = NEW.id, unread = unread + 1,
      streak = CASE
        WHEN streak_day = NEW.created_at / 86400 OR wrote_day <> NEW.created_at / 86400 THEN streak
        WHEN streak_day = NEW.created_at / 86400 - 1 THEN streak + 1 ELSE 1 END,
      streak_day = CASE WHEN wrote_day = NEW.created_at / 86400 THEN NEW.created_at / 86400 ELSE streak_day END;
END;
