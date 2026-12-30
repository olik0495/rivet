// Sends the two storage keys from secrets/backblaze.txt to the live server, so
// that nobody has to paste them. `--dry-run` only checks the file.
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const note = readFileSync(join(root, "secrets", "backblaze.txt"), "utf8");
const get = (name) => note.match(new RegExp(`^${name}:[ \\t]*(\\S+)[ \\t]*\\r?$`, "m"))?.[1] ?? "";
const keys = { STORAGE_KEY_ID: get("keyID"), STORAGE_KEY: get("applicationKey") };
if (!/^[0-9a-f]{25}$/.test(keys.STORAGE_KEY_ID) || !/^K[\w/+]{30}$/.test(keys.STORAGE_KEY)) {
  console.error("secrets/backblaze.txt needs a line with keyID: and one with applicationKey:, copied from Backblaze.");
  process.exit(1);
}
if (process.argv.includes("--dry-run")) {
  console.log("Both keys look right. Nothing was sent.");
  process.exit(0);
}
const wrangler = join(root, "node_modules", "wrangler", "bin", "wrangler.js");
const sent = spawnSync(process.execPath, [wrangler, "secret", "bulk", "--config", "backend/wrangler.toml"], {
  cwd: root, input: JSON.stringify(keys), stdio: ["pipe", "inherit", "inherit"],
});
console.log(sent.status === 0 ? "\nDone: the live server has both keys." : "\nThat didn't work. Nothing else was changed.");
process.exit(sent.status ?? 1);
