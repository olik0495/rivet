-- Openly licensed clips for a new feed, credited to their authors. They are
-- posted by the account named in the first line of each statement's subquery:
-- replace 'bruno' to use them on another server.
INSERT INTO posts (author_id, kind, body, media_url, poster_url, credit, created_at)
SELECT u.id, 1, c.column1, c.column2, c.column3, c.column4, unixepoch() - c.column5
FROM (SELECT id FROM users WHERE handle = 'bruno') u, (VALUES
  ('A very big rabbit wakes up. This one is an H.264 MP4.',
   'https://test-videos.co.uk/vids/bigbuckbunny/mp4/h264/360/Big_Buck_Bunny_360_10s_1MB.mp4', NULL,
   'Big Buck Bunny, Blender Foundation, CC BY 3.0', 5000),
  ('Crème brûlée, the good part.',
   'https://upload.wikimedia.org/wikipedia/commons/transcoded/5/56/Cr%C3%A8me_br%C3%BBl%C3%A9e.webm/Cr%C3%A8me_br%C3%BBl%C3%A9e.webm.480p.vp9.webm', NULL,
   'Matt morphy, Wikimedia Commons, CC BY-SA 4.0', 4000),
  ('A macaw takes its peanut seriously.',
   'https://upload.wikimedia.org/wikipedia/commons/transcoded/c/c5/Blue_and_yellow_macaw_eating_a_peanut.webm/Blue_and_yellow_macaw_eating_a_peanut.webm.480p.vp9.webm', NULL,
   'Grendelkhan, Wikimedia Commons, CC BY-SA 4.0', 3000),
  ('First minutes out of the egg.',
   'https://upload.wikimedia.org/wikipedia/commons/transcoded/d/dd/Baby_Chick_Hatching.webm/Baby_Chick_Hatching.webm.480p.vp9.webm', NULL,
   'Two Drs Homestead, Wikimedia Commons, CC BY 3.0', 2000),
  ('Victorian rivets, still holding: the Prince Consort engine at Crossness.',
   'https://upload.wikimedia.org/wikipedia/commons/transcoded/a/ac/Crossness_prince_consort_pumping.webm/Crossness_prince_consort_pumping.webm.480p.vp9.webm', NULL,
   'Secretlondon, Wikimedia Commons, CC BY-SA 4.0', 1000)
) c;
