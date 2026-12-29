// Draws the pictures for the Windows installer with Edge, at three times their
// size. The installer scales them to the screen. Run after changing the design:
//   node scripts/installer-art.mjs
// The fonts next to them are Onest at weights 450 and 800, cut with fontTools.
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const out = join(root, "app", "src-tauri", "windows", "art");
const temp = mkdtempSync(join(tmpdir(), "rivet-art-"));
const font = readFileSync(join(root, "node_modules/@fontsource-variable/onest/files/onest-latin-wght-normal.woff2")).toString("base64");
const edge = join(process.env["ProgramFiles(x86)"], "Microsoft/Edge/Application/msedge.exe");

function draw(name, width, height, body) {
  const page = join(temp, `${name}.html`);
  writeFileSync(page, `<!doctype html><meta charset="utf-8"><style>@font-face{font-family:Onest;font-weight:100 900;src:url(data:font/woff2;base64,${font})}
    *{margin:0}body{background:#000;overflow:hidden}svg{display:block}text{font:700 16px Onest;letter-spacing:-.01em;text-anchor:middle}</style>
    <svg width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">${body}</svg>`);
  execFileSync(edge, ["--headless=new", "--disable-gpu", "--hide-scrollbars", "--force-device-scale-factor=3", `--user-data-dir=${join(temp, "edge")}`,
    `--window-size=${Math.max(width, 500)},${Math.max(height, 400)}`, "--virtual-time-budget=1500", `--screenshot=${join(temp, `${name}.png`)}`, pathToFileURL(page).href], { stdio: "ignore" });
  // Edge has a smallest window size, so cut the picture out of it.
  execFileSync("powershell", ["-NoProfile", "-Command", `Add-Type -AssemblyName System.Drawing; $a = [Drawing.Bitmap]::new('${join(temp, `${name}.png`)}');
    $a.Clone([Drawing.Rectangle]::new(0, 0, ${width * 3}, ${height * 3}), [Drawing.Imaging.PixelFormat]::Format24bppRgb).Save('${join(out, `${name}.png`)}')`]);
}

// The rivet: its head comes down on the shank as the installation goes on.
const HEAD = 118, SEATED = 206;
const panel = (y, rings) => `<rect width="320" height="520" fill="#0e0e0f"/>
  ${rings.map((r, i) => `<circle cx="160" cy="${SEATED}" r="${r}" fill="none" stroke="#ff4f38" stroke-width="${10 - i * 2}" opacity="${0.42 - i * 0.12}"/>`).join("")}
  <rect x="82" y="${SEATED + HEAD + 18}" width="156" height="400" rx="78" fill="#f7f7f7"/>
  <circle cx="160" cy="${y}" r="${HEAD}" fill="#ff4f38"/>`;
draw("start", 320, 520, panel(20, []));
draw("busy", 320, 520, panel(108, []));
for (const [i, y, rings] of [[1, 140, []], [2, 178, []], [3, 216, []], [4, 208, [140]], [5, 204, [150, 178]], [6, 206, [156, 196, 238]]]) draw(`done${i}`, 320, 520, panel(y, rings));

// White pills like the app's own buttons, plus one for when the mouse is on them.
for (const [name, label] of [["install", "Install"], ["update", "Update"], ["again", "Install again"], ["open", "Open Rivet"], ["close", "Close"]])
  for (const [state, fill] of [["", "#f7f7f7"], ["-on", "#d6d6da"]])
    draw(name + state, 420, 52, `<rect width="420" height="52" rx="26" fill="${fill}"/><text x="210" y="31.6" fill="#000">${label}</text>`);
for (const [state, fill] of [["", "#ff4f38"], ["-on", "#ff7461"]])
  draw(`remove${state}`, 420, 52, `<rect width="420" height="52" rx="26" fill="${fill}"/><text x="210" y="31.6" fill="#000">Remove Rivet</text>`);
draw("check", 24, 24, `<rect width="24" height="24" rx="7" fill="#ff4f38"/><path d="M6.5 12.5l3.8 3.8 7.4-8" fill="none" stroke="#000" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"/>`);
draw("check-off", 24, 24, `<rect x="1" y="1" width="22" height="22" rx="6" fill="#141416" stroke="#77777d" stroke-width="2"/>`);
