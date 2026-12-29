-- Username and password login. The server never sees a password: `password_check`
-- is a keyed hash of a value worked out from it, and `vault` is the account's
-- key, locked with another. Accounts from v0.1.0 have neither until they set one.
ALTER TABLE users ADD COLUMN password_check TEXT;
ALTER TABLE users ADD COLUMN vault TEXT;

-- Password attempts per day, by hashed network and by hashed username.
CREATE TABLE login_log (
  day  INTEGER NOT NULL,
  who  TEXT NOT NULL,
  kind TEXT NOT NULL, -- the row in `limits` that applies
  n    INTEGER NOT NULL,
  PRIMARY KEY (day, who)
) WITHOUT ROWID;

INSERT INTO limits (name, value) VALUES ('logins_ip_day', 100), ('logins_user_day', 200);

CREATE TRIGGER login_limit BEFORE UPDATE ON login_log
WHEN NEW.n > (SELECT value FROM limits WHERE name = NEW.kind) BEGIN
  SELECT RAISE(ABORT, 'rivet:login_limited');
END;
