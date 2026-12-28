// Runs the real app on Linux and checks that H.264 and VP9 clips play in
// WebKitGTK. Needs WebKitWebDriver, a display and an unlocked keyring; see the
// "linux" job in .github/workflows/ci.yml.
import { spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { d1, migrate, prepare, start } from "./backend.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const state = mkdtempSync(join(tmpdir(), "rivet-linux-"));
const port = 8798;
process.env.RIVET_API_URL = `http://127.0.0.1:${port}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let backend, driver, session, failed = false;
const call = async (method, path, body) => {
  const r = await fetch(`http://127.0.0.1:4444${path}`, { method, headers: { "content-type": "application/json" }, body: body && JSON.stringify(body) });
  const { value } = await r.json();
  if (value?.error) throw new Error(`${path}: ${value.error} ${value.message}`);
  return value;
};
const js = (script) => call("POST", `/session/${session}/execute/sync`, { script, args: [] });
const until = async (script, what, timeout = 25000) => {
  for (const end = Date.now() + timeout; ; await sleep(250)) {
    const value = await js(`return ${script}`).catch(() => null);
    if (value) return value;
    if (Date.now() > end) throw new Error(`Timed out waiting for ${what}. On screen:\n${await js("return document.body.innerText.slice(0, 1200)")}\n${JSON.stringify(await js("return [...document.querySelectorAll('video')].map((v) => [v.currentSrc, v.error?.message, v.networkState, v.readyState])"))}`);
  }
};
try {
  prepare();
  migrate(state);
  d1(state, ["execute", "rivet", "--file", join(root, "scripts", "seed.sql")]);
  const clip = (n, name, file) => `(2, 1, '${name}', 'https://test-videos.co.uk/vids/bigbuckbunny/${file}', 'Big Buck Bunny, Blender Foundation, CC BY 3.0', unixepoch() - ${n})`;
  d1(state, ["execute", "rivet", "--command", `INSERT INTO posts (author_id, kind, body, media_url, credit, created_at) VALUES ${clip(1, "VP9", "webm/vp9/360/Big_Buck_Bunny_360_10s_1MB.webm")}, ${clip(2, "H264", "mp4/h264/360/Big_Buck_Bunny_360_10s_1MB.mp4")}`]);
  backend = await start({ state, port, quiet: true });
  driver = spawn("tauri-driver", [], { stdio: "inherit" });
  await sleep(1500);
  session = (await call("POST", "/session", { capabilities: { alwaysMatch: { "tauri:options": { application: join(root, "target", "debug", "rivet") } } } })).sessionId;
  await until("[...document.querySelectorAll('.demo button')].length === 3", "the welcome screen");
  await js("document.querySelector('.demo button').click()");
  await until("document.body.innerText.includes('Bruno Demo')", "Ada's home feed (needs a working keyring)");
  console.log("  ok  logged in; the key is stored in the system keyring");
  await js("document.querySelector(\"a[href='#/clips']\").click()");
  for (const [index, name] of ["H264", "VP9"].entries()) {
    await until(`(() => { const v = document.querySelectorAll('video')[${index}]; return v && !v.paused && v.currentTime > 0.5 && v.videoWidth === 640 })()`, `${name} playback`);
    console.log(`  ok  ${name} plays`);
    if (!index) await js("document.querySelectorAll('.clip')[1].scrollIntoView()");
  }
  await until("[...document.querySelectorAll('video')].filter((v) => !v.paused).length === 1", "a single playing clip");
  console.log("  ok  only one clip plays");
  if (process.env.SHOT) writeFileSync(process.env.SHOT, Buffer.from(await call("GET", `/session/${session}/screenshot`), "base64"));
} catch (error) {
  failed = true;
  console.error(error.message);
} finally {
  if (session) await call("DELETE", `/session/${session}`).catch(() => {});
  driver?.kill();
  backend?.child.kill();
}
process.exit(failed ? 1 : 0);
