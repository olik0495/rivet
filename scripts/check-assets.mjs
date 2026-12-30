// Run by the release workflow: publishes nothing itself, only says whether the
// draft release has everything people and the updater need.
//   node scripts/check-assets.mjs v0.1.0 [--android]     (needs gh)
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";

const [tag, android] = [process.argv[2], process.argv.includes("--android")];
const linux = JSON.parse(readFileSync(new URL("../rivet.config.json", import.meta.url), "utf8")).without_linux !== tag;
const gh = (...args) => execFileSync("gh", args, { encoding: "utf8", maxBuffer: 1e8 });
const { assets, isDraft } = JSON.parse(gh("release", "view", tag, "--json", "assets,isDraft"));
const names = assets.filter((a) => a.size > 0).map((a) => a.name);
const problems = [];
const need = { "Windows installer": /-setup\.exe$/, "latest.json": /^latest\.json$/ };
if (linux) Object.assign(need, { AppImage: /\.AppImage$/, "Debian package": /\.deb$/, "RPM package": /\.rpm$/ });
if (android) need["Android APK"] = /\.apk$/;
for (const [label, pattern] of Object.entries(need)) if (!names.some((n) => pattern.test(n))) problems.push(`${label} is missing`);
if (!isDraft) problems.push("the release is already public");
if (names.includes("latest.json")) {
  const latest = JSON.parse(gh("release", "download", tag, "--pattern", "latest.json", "--output", "-"));
  if (`v${latest.version.replace(/^v/, "")}` !== tag) problems.push(`latest.json is for ${latest.version}`);
  for (const platform of ["windows-x86_64", ...(linux ? ["linux-x86_64"] : [])]) {
    const entry = latest.platforms?.[platform];
    if (!entry?.signature) problems.push(`latest.json has no signed ${platform} update`);
    else if (!entry.url.includes(`/releases/download/${tag}/`) || !names.includes(decodeURIComponent(entry.url.split("/").at(-1)))) problems.push(`latest.json points ${platform} to ${entry.url}`);
  }
}
if (problems.length) { console.error(`Not publishing ${tag}:\n- ${problems.join("\n- ")}\nAssets: ${names.join(", ")}`); process.exit(1); }
console.log(`${tag} is complete: ${names.join(", ")}`);
