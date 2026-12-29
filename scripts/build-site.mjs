// Copies the website to website/dist, filling in the repo and the fonts.
import { cpSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const [from, to] = [join(root, "website"), join(root, "website", "dist")];
const { repo } = JSON.parse(readFileSync(join(root, "rivet.config.json"), "utf8"));
rmSync(to, { recursive: true, force: true });
mkdirSync(join(to, "fonts"), { recursive: true });
for (const file of readdirSync(from)) {
  if (file === "dist") continue;
  if (/\.(html|js|css)$/.test(file)) writeFileSync(join(to, file), readFileSync(join(from, file), "utf8").replaceAll("{{REPO}}", repo));
  else cpSync(join(from, file), join(to, file), { recursive: true });
}
for (const set of ["latin", "latin-ext"]) {
  const name = `onest-${set}-wght-normal.woff2`;
  cpSync(join(root, "node_modules", "@fontsource-variable", "onest", "files", name), join(to, "fonts", name));
}
const left = readdirSync(to).filter((f) => /\.(html|js)$/.test(f) && readFileSync(join(to, f), "utf8").includes("{{"));
if (left.length) throw new Error(`Unfilled placeholders in ${left}`);
console.log(`Website built for ${repo}.`);
