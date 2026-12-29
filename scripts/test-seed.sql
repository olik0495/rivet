-- Used only by the end-to-end tests. The moderator's key is public.
UPDATE limits SET value = 100000 WHERE name IN ('signups_ip_day', 'signups_day');
UPDATE limits SET value = 0 WHERE name = 'popular_ttl';
UPDATE limits SET value = 100000 WHERE name = 'logins_ip_day';
UPDATE limits SET value = 6 WHERE name = 'logins_user_day';
INSERT INTO users (handle, display_name, public_key, is_admin, created_at)
VALUES ('mod_demo', 'Moderator', '7UkoxijRwsbq6QM4kFmVYSlZJzpcY_k2NsFGFKyHN9E', 1, unixepoch());

-- One expired and one current row each, for the daily cleanup.
INSERT INTO nonces (user_id, ts, nonce) SELECT id, 1000, 'test-old' FROM users ORDER BY id LIMIT 1;
INSERT INTO nonces (user_id, ts, nonce) SELECT id, unixepoch(), 'test-new' FROM users ORDER BY id LIMIT 1;
INSERT INTO signup_log (day, ip_hash, n) VALUES (1, 'test', 1), (unixepoch() / 86400, 'test', 1);
-- A vault from before v0.1.2, which the cleanup has to seal.
UPDATE users SET vault = 'old-vault' WHERE handle = 'mod_demo';
INSERT INTO login_log (day, who, kind, n) VALUES (1, 'test', 'test', 1), (unixepoch() / 86400, 'test', 'test', 1);
