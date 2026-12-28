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
const backend = await start({ state, port: 8797, quiet: true });
const app = await App.open({ exe: join(root, "target", "debug", "rivet.exe"), name: "shots", port: 9335, api: "http://127.0.0.1:8797" });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
try {
  await app.click(".demo button", "Ada");
  await app.until("document.querySelectorAll('.post').length > 3");
  await app.cdp("Emulation.setDeviceMetricsOverride", { width: 1080, height: 720, deviceScaleFactor: 1.5, mobile: false });
  await app.go("/p/2"); await app.until("document.querySelector('.focus')");
  await app.go("/explore/recent"); await app.until("document.querySelectorAll('.post').length > 5");
  await app.eval("document.querySelectorAll('.post:has(.clip-card)').forEach((p) => p.remove())");
  await wait(600);
  await app.shot(join(root, "website", "desktop.png"));
  await app.cdp("Emulation.setDeviceMetricsOverride", { width: 390, height: 780, deviceScaleFactor: 1.5, mobile: true });
  await app.go("/clips");
  await app.until("(() => { const v = document.querySelector('video'); return v && v.currentTime > 1.5 })()", "a playing clip", 25000);
  await app.shot(join(root, "website", "clips.png"));
  await app.go("/settings"); await app.click(".setting .button", "Log out"); await app.click("dialog .danger", "Log out"); await app.text("Create account");
} catch (e) { console.error(e.message); process.exitCode = 1; } finally { await app.close(); backend.child.kill(); }
