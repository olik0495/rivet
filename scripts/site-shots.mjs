// Takes the website's pictures from the real app with demo data. Windows only.
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { App } from "./app-driver.mjs";
import { d1, migrate, prepare, start } from "./backend.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const state = mkdtempSync(join(tmpdir(), "rivet-shots-"));
prepare();
migrate(state);
for (const file of ["seed.sql", "seed-clips.sql"]) d1(state, ["execute", "rivet", "--file", join(root, "scripts", file)]);
// A few more people, so the pictures don't look empty.
d1(state, ["execute", "rivet", "--command", `
  INSERT INTO users (id, handle, display_name, bio, public_key, created_at) VALUES (10,'mika_films','Mika Films','','k10',1),(11,'zosia','Zosia','','k11',1),(12,'dev_tomek','Tomek','','k12',1),(13,'orbit','Orbit Radio','','k13',1);
  INSERT INTO follows VALUES (1,10),(1,11),(1,12),(1,13);
  INSERT INTO posts (author_id, body, created_at) VALUES (11,'Pierogi for breakfast is a lifestyle, not a mistake.',unixepoch()-1500),(12,'Shipped it. It works on my machine and, somehow, also on yours.',unixepoch()-900),(13,'Tonight at 21:00: two hours of music recorded in lighthouses.',unixepoch()-300);
  INSERT OR IGNORE INTO likes SELECT u.id, p.id FROM users u, posts p WHERE p.author_id <> 1 AND p.repost_of IS NULL AND (u.id * 7 + p.id * 3) % 5 < 3 AND u.id <> p.author_id`]);
const backend = await start({ state, port: 8797, quiet: true });
const app = await App.open({ exe: join(root, "target", "debug", "rivet.exe"), name: "shots", port: 9335, api: "http://127.0.0.1:8797" });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
try {
  await app.click(".demo button", "Ada");
  await app.until("document.querySelectorAll('.post').length > 3");
  await app.cdp("Emulation.setDeviceMetricsOverride", { width: 1280, height: 800, deviceScaleFactor: 1.5, mobile: false });
  await app.go("/settings"); await app.go("/home");
  await app.until("document.querySelectorAll('.post').length > 3 && document.querySelector('.rail .post, .rail a')");
  await wait(2500);
  await app.shot(join(root, "website", "desktop.png"));
  await app.cdp("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 1.5, mobile: true });
  await app.go("/clips");
  await app.until("(() => { const v = document.querySelector('video'); return v && v.currentTime > 1.5 })()", "a playing clip", 25000);
  await app.shot(join(root, "website", "clips.png"));
  await app.go("/settings"); await app.click(".setting .button", "Log out"); await app.click("dialog .danger", "Log out"); await app.text("Create account");
} catch (e) { console.error(e.message); process.exitCode = 1; } finally { await app.close(); backend.child.kill(); }
