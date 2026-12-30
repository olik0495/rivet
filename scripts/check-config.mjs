// Checks that names, versions and addresses agree everywhere.
//   node scripts/check-config.mjs                  warn about what isn't set yet
//   node scripts/check-config.mjs --release v0.1.0 fail unless ready to release
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const text = (p) => readFileSync(join(root, p), "utf8");
const json = (p) => JSON.parse(text(p));
const tag = process.argv.includes("--release") ? (process.argv[process.argv.indexOf("--release") + 1] ?? "") : null;
const wrong = [];
const unset = [];

const { repo, api_url } = json("rivet.config.json");
const tauri = json("app/src-tauri/tauri.conf.json");
const version = json("package.json").version;
const [owner = "", name = ""] = repo.split("/");

if (!/^[\w-]+\/[\w.-]+$/.test(repo) || owner === "OWNER") unset.push("rivet.config.json: repo");
if (process.env.GITHUB_REPOSITORY && process.env.GITHUB_REPOSITORY.toLowerCase() !== repo.toLowerCase())
  wrong.push(`rivet.config.json says ${repo}, but this is ${process.env.GITHUB_REPOSITORY}`);
const endpoint = `https://github.com/${repo}/releases/latest/download/latest.json`;
if (tauri.plugins.updater.endpoints.join() !== endpoint) wrong.push(`tauri.conf.json: the updater endpoint should be ${endpoint}`);
const id = `io.github.${owner.toLowerCase().replaceAll("-", "_").replace(/^(\d)/, "_$1")}.${name.toLowerCase()}`;
if (owner !== "OWNER" && tauri.identifier !== id) wrong.push(`tauri.conf.json: the identifier should be ${id}`);
for (const [file, found] of [["app/package.json", json("app/package.json").version], ["Cargo.toml", text("Cargo.toml").match(/\[workspace\.package\]\nversion = "(.+?)"/)?.[1]]])
  if (found !== version) wrong.push(`${file} has version ${found}, package.json has ${version}`);

let api;
try { api = new URL(api_url); } catch { /* reported below */ }
if (!api_url) unset.push("rivet.config.json: api_url (the Worker address)");
else if (!api || api.protocol !== "https:" || !api.hostname.includes(".") || /^[\d.]+$|(^|\.)(localhost|local|invalid|test|example)$/.test(api.hostname))
  wrong.push(`rivet.config.json: api_url must be a public https address, not ${api_url}`);
if (text("backend/wrangler.toml").includes("00000000-0000-0000-0000-000000000000")) unset.push("backend/wrangler.toml: database_id");
if (tag !== null && tag !== `v${version}`) wrong.push(`The tag is "${tag}", but the version is ${version}`);

for (const item of unset) console.log(`${tag !== null ? "Missing" : "Not set yet"}: ${item}`);
for (const item of wrong) console.log(`Wrong: ${item}`);
if (wrong.length || (tag !== null && unset.length)) process.exit(1);
// One release can go out without Linux. The next one has it again by itself.
if (tag !== null && json("rivet.config.json").without_linux === tag) console.log("This release is without Linux.");
console.log(tag !== null ? `Ready to release ${tag}.` : "Configuration is consistent.");
