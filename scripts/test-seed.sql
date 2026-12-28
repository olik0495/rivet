-- Used only by the end-to-end tests. The moderator's key is public.
UPDATE limits SET value = 100000 WHERE name IN ('signups_ip_day', 'signups_day');
UPDATE limits SET value = 0 WHERE name = 'popular_ttl';
INSERT INTO users (handle, display_name, public_key, is_admin, created_at)
VALUES ('mod_demo', 'Moderator', '7UkoxijRwsbq6QM4kFmVYSlZJzpcY_k2NsFGFKyHN9E', 1, unixepoch());
