// Starts a throwaway backend, runs the end-to-end tests against it, cleans up.
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { d1, env, migrate, prepare, start } from "./backend.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const state = mkdtempSync(join(tmpdir(), "rivet-test-"));
const config = join(root, "backend", "wrangler.test.toml");
const port = 8799;
let backend;
let status = 1;
try {
  prepare();
  // Compile the tests while the backend builds.
  const compiled = new Promise((done) =>
    spawn("cargo", ["test", "-q", "-p", "rivet-e2e", "--no-run"], { cwd: root, env, stdio: "inherit" }).on("exit", done),
  );
  // All tests share one address, so only that brake is loosened here.
  writeFileSync(config, readFileSync(join(root, "backend", "wrangler.toml"), "utf8").replace(/limit = \d+/g, "limit = 100000"));
  migrate(state);
  d1(state, ["execute", "rivet", "--file", join(root, "scripts", "test-seed.sql")]);
  backend = await start({ state, port, config: "wrangler.test.toml", quiet: true });
  for (const name of ["forgotten.jpg", "waiting.jpg", "used.jpg"]) {
    writeFileSync(join(backend.files.folder, name), "x");
    writeFileSync(join(backend.files.folder, `${name}.json`), JSON.stringify({ version: "v1", type: "image/jpeg" }));
  }
  // The daily cleanup, checked first because sign-ups and posts also clean up.
  const old = "SELECT (SELECT COUNT(*) FROM nonces WHERE nonce LIKE 'test-%') AS codes, (SELECT COUNT(*) FROM signup_log) AS signups, (SELECT COUNT(*) FROM login_log) AS logins, (SELECT COUNT(*) FROM users WHERE vault IS NOT NULL AND vault NOT LIKE 's1.%') AS bare, (SELECT GROUP_CONCAT(id) FROM (SELECT id FROM stickers WHERE id IN ('unused', 'saved', 'sent', 'new') ORDER BY id)) || '/' || (SELECT COUNT(*) FROM saved_stickers WHERE user_id = -1) AS stickers";
  const count = () => JSON.parse(d1(state, ["execute", "rivet", "--json", "--command", old]))[0].results[0];
  const before = count();
  const cleanup = await fetch(`http://127.0.0.1:${port}/cdn-cgi/handler/scheduled`);
  const after = count();
  if (!cleanup.ok || before.codes !== 2 || before.signups !== 2 || before.logins !== 2 || after.codes !== 1 || after.signups !== 1 || after.logins !== 1 || before.bare !== 1 || after.bare !== 0 || before.stickers !== "new,saved,sent,unused/2" || after.stickers !== "new,saved,sent/1")
    throw new Error(`The daily cleanup didn't work: ${cleanup.status} ${JSON.stringify({ before, after })}`);
  const kept = backend.files.names().sort().join();
  const [{ bytes }] = JSON.parse(d1(state, ["execute", "rivet", "--json", "--command", "SELECT bytes FROM storage_use WHERE user_id = 0"]))[0].results;
  if (kept !== "used.jpg,waiting.jpg" || bytes !== 11) throw new Error(`Forgotten uploads weren't removed: ${kept}, ${bytes} bytes noted`);
  for (const [size, limit] of [[9_000_000_000, "storage_full"], [2_000_000_001, "own_storage_full"], [500_000_001, "uploads_limited"]]) {
    let full = "";
    try { d1(state, ["execute", "rivet", "--command", `INSERT INTO uploads (id, user_id, kind, size, state, created_at) VALUES ('huge', -2, 1, ${size}, 1, 1)`]); } catch (error) { full = error.message; }
    if (!full.includes(`rivet:${limit}`)) throw new Error(`The limit ${limit} doesn't hold: ${full}`);
  }
  console.log("Forgotten uploads are deleted, and the storage can't go over its limit.");
  console.log("The daily cleanup removes only expired rows and unused stickers, and seals old vaults.");
  if ((await compiled) !== 0) throw new Error("The tests don't compile.");
  const args = ["test", "-q", "-p", "rivet-e2e", "--", ...process.argv.slice(2)];
  // Not `run`, which would keep the local storage from answering meanwhile.
  status = await new Promise((done) =>
    spawn("cargo", args, { cwd: root, env: { ...env, RIVET_TEST_API: `http://127.0.0.1:${port}` }, stdio: "inherit" }).on("exit", (code) => done(code ?? 1)),
  );
  if (count().bare !== 0) { console.error("An account key was stored without the server's seal."); status = 1; }
  const errors = backend.log().split("\n").filter((l) => /internal error|\[ERROR\]|Uncaught|panicked/i.test(l));
  if (errors.length) {
    console.error(`The backend logged ${errors.length} unexpected error(s):\n${errors.slice(0, 20).join("\n")}`);
    status = 1;
  }
} catch (error) {
  console.error(error.message);
} finally {
  backend?.child.kill();
  rmSync(config, { force: true });
  await new Promise((r) => setTimeout(r, 500));
  try { rmSync(state, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 }); } catch { /* still locked; it's in the temp folder */ }
}
process.exit(status);
