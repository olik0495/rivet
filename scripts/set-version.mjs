// node scripts/set-version.mjs 0.2.0
// The Android versionCode is worked out from this, so it always goes up.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const next = process.argv[2] ?? "";
if (!/^\d+\.\d+\.\d+$/.test(next)) { console.error("Give a version like 0.2.0"); process.exit(1); }
const code = (v) => v.split(".").reduce((sum, n) => sum * 1000 + Number(n), 0);
const now = JSON.parse(readFileSync(join(root, "package.json"), "utf8")).version;
if (code(next) <= code(now)) { console.error(`The new version must be higher than ${now}.`); process.exit(1); }
for (const [file, find] of [["package.json", /("version": ")[^"]+/], ["app/package.json", /("version": ")[^"]+/], ["Cargo.toml", /(\[workspace\.package\]\nversion = ")[^"]+/]]) {
  const path = join(root, file);
  writeFileSync(path, readFileSync(path, "utf8").replace(find, `$1${next}`));
}
execFileSync("cargo", ["update", "--workspace", "--quiet"], { cwd: root, stdio: "inherit" });
execFileSync("npm", ["install", "--package-lock-only", "--silent"], { cwd: root, stdio: "inherit", shell: process.platform === "win32" });
console.log(`Version ${next} is set. Commit it, then tag v${next}.`);
