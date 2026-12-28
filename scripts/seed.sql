-- Demo content for local development only. Log in as Ada or Bruno from the
-- debug build's login screen. NEVER run this on a live database: everyone knows
-- the keys of these accounts, and one of them is a moderator.
UPDATE limits SET value = 1000 WHERE name = 'signups_ip_day';
UPDATE limits SET value = 5 WHERE name = 'popular_ttl';

INSERT INTO users (id, handle, display_name, bio, public_key, is_admin, created_at) VALUES
  (1, 'ada', 'Ada Demo', 'Demo account. Likes engines and tidy code.', 'iojj3XQJ8ZX9UtstPLpdcspnCb8dlBIb83SIAbQPb1w', 0, unixepoch() - 864000),
  (2, 'bruno', 'Bruno Demo', 'Demo account. Films things outdoors.', 'gTl3Dqh9F19Wo1Rmw0x-zMuNipG07jeiXfYPW4_Js5Q', 0, unixepoch() - 777600),
  (3, 'mod_demo', 'Moderator Demo', 'Demo moderator account.', '7UkoxijRwsbq6QM4kFmVYSlZJzpcY_k2NsFGFKyHN9E', 1, unixepoch() - 864000);

INSERT INTO follows (follower_id, followee_id) VALUES (1, 2), (2, 1);

INSERT INTO posts (id, author_id, body, reply_to, quote_of, created_at) VALUES
  (1, 1, 'First post on my own little server. Everything here runs locally.', NULL, NULL, unixepoch() - 90000),
  (2, 2, 'Fog over the river this morning. Worth the cold hands.', NULL, NULL, unixepoch() - 80000),
  (3, 1, 'Did you get any of it on film?', 2, NULL, unixepoch() - 79000),
  (4, 2, 'A few seconds! I will put it in Clips.', 3, NULL, unixepoch() - 78000),
  (5, 1, 'This is why I set an alarm on Sundays.', NULL, 2, unixepoch() - 70000),
  (6, 3, 'Welcome to the local demo. Try replying, quoting and reposting.', NULL, NULL, unixepoch() - 60000);
INSERT INTO posts (id, author_id, repost_of, created_at) VALUES (7, 2, 1, unixepoch() - 50000);
INSERT INTO likes (user_id, post_id) VALUES (1, 2), (2, 1), (3, 2);
