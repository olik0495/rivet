// Runs the real backend against a local database. No Cloudflare account needed.
//   npm run dev:api            start on http://127.0.0.1:8787 with demo data
//   npm run dev:api -- --fresh start over with a clean database
import { spawn, spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { delimiter, dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import * as storage from "./storage.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const backend = join(root, "backend");
const wranglerBin = join(root, "node_modules", "wrangler", "bin", "wrangler.js");
const pathKey = Object.keys(process.env).find((k) => k.toLowerCase() === "path") ?? "PATH";
export const env = {
  ...process.env,
  [pathKey]: [join(homedir(), ".cargo", "bin"), process.env[pathKey]].join(delimiter),
  WRANGLER_SEND_METRICS: "false",
  CI: "true", // no questions
};

export function run(command, args, options = {}) {
  const result = spawnSync(command, args, { cwd: root, env, stdio: "inherit", ...options });
  if (result.error) throw result.error;
  return result;
}

function wrangler(args, options) {
  return run(process.execPath, [wranglerBin, ...args], { cwd: backend, ...options });
}

export function d1(state, args) {
  const result = wrangler(["d1", ...args, "--local", "--persist-to", state], { stdio: "pipe", encoding: "utf8" });
  if (result.status !== 0) throw new Error(`Database command failed:\n${result.stdout}\n${result.stderr}`);
  return result.stdout;
}

export function prepare() {
  if (!existsSync(wranglerBin)) run(process.platform === "win32" ? "npm.cmd" : "npm", ["install"], { shell: true });
  if (spawnSync("worker-build", ["--version"], { env, stdio: "ignore" }).error) {
    console.log("Installing worker-build (needed once, takes a few minutes)...");
    if (run("cargo", ["install", "--locked", "worker-build@^0.10"]).status !== 0) process.exit(1);
  }
  const vars = join(backend, ".dev.vars");
  if (!existsSync(vars)) {
    writeFileSync(vars, `SERVER_SECRET=${randomBytes(32).toString("hex")}\nSHOW_COSTS=1\n`);
  }
}

export function migrate(state) {
  d1(state, ["migrations", "apply", "rivet"]);
}

/** Starts wrangler and resolves once the API answers. */
export async function start({ state, port, config = "wrangler.toml", quiet = false }) {
  // The app reads files from it directly. See scripts/storage.mjs.
  const files = await storage.start({ folder: join(state, "files"), port: port + 100 });
  const vars = Object.entries(files.vars).flatMap(([name, value]) => ["--var", `${name}:${value}`]);
  const args = [wranglerBin, "dev", "--config", config, "--port", String(port), "--ip", "127.0.0.1", "--persist-to", state, ...vars];
  const child = spawn(process.execPath, args, { cwd: backend, env, stdio: quiet ? ["ignore", "pipe", "pipe"] : "inherit" });
  child.once("exit", files.close);
  let log = "";
  child.stdout?.on("data", (d) => (log += d));
  child.stderr?.on("data", (d) => (log += d));
  for (let waited = 0; waited < 600; waited++) {
    if (child.exitCode !== null) throw new Error(`The backend stopped early.\n${log}`);
    const up = await fetch(`http://127.0.0.1:${port}/health`).then((r) => r.ok, () => false);
    if (up) return { child, files, log: () => log };
    await new Promise((r) => setTimeout(r, 500));
  }
  child.kill();
  throw new Error(`The backend didn't start in time.\n${log}`);
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const state = join(backend, ".wrangler", "state");
  prepare();
  if (process.argv.includes("--fresh")) rmSync(state, { recursive: true, force: true });
  migrate(state);
  if (/"n":\s*0/.test(d1(state, ["execute", "rivet", "--json", "--command", "SELECT COUNT(*) AS n FROM users"]))) {
    for (const file of ["seed.sql", "seed-clips.sql"]) d1(state, ["execute", "rivet", "--file", join(root, "scripts", file)]);
    console.log("Added demo data.");
  }
  const { child } = await start({ state, port: 8787 });
  console.log("\nRivet API is ready on http://127.0.0.1:8787 (Android emulator: http://10.0.2.2:8787)\n");
  process.on("SIGINT", () => child.kill());
  child.on("exit", (code) => process.exit(code ?? 0));
}
