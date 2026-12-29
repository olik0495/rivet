// Run by the release workflow before check-assets.mjs. While a release is a
// draft, tauri-action writes api.github.com addresses into latest.json. GitHub
// only allows a few of those requests an hour, so use the normal links.
//   GH_REPO=owner/name node scripts/fix-latest.mjs v0.1.0     (needs gh)
import { execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const tag = process.argv[2];
const repo = process.env.GH_REPO;
if (!tag || !repo) throw new Error("Give a tag, and set GH_REPO to owner/name.");
const gh = (...args) => execFileSync("gh", args, { encoding: "utf8", maxBuffer: 1e8 });
const { assets } = JSON.parse(gh("release", "view", tag, "--json", "assets"));
const names = new Map(assets.map((a) => [a.apiUrl, a.name]));
const latest = JSON.parse(gh("release", "download", tag, "--pattern", "latest.json", "--output", "-"));
let changed = 0;
for (const [platform, entry] of Object.entries(latest.platforms)) {
  if (!entry.url.startsWith("https://api.github.com/")) continue;
  const name = names.get(entry.url);
  if (!name) throw new Error(`${platform} points to a file that isn't in this release: ${entry.url}`);
  entry.url = `https://github.com/${repo}/releases/download/${tag}/${encodeURIComponent(name)}`;
  changed++;
}
if (changed) {
  const file = join(mkdtempSync(join(tmpdir(), "rivet-latest-")), "latest.json");
  writeFileSync(file, JSON.stringify(latest, null, 2));
  gh("release", "upload", tag, file, "--clobber");
}
console.log(`latest.json: ${changed} links fixed.`);
