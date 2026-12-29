// Builds the Android app and puts the APK in dist/android.
//   npm run android:debug     for an emulator (x86_64) and ordinary phones (arm64)
//                             add "-- --emulator" to build only the emulator's half
//   npm run android:release   needs api_url; signed when keystore.properties exists
import { cpSync, existsSync, mkdirSync, readdirSync, rmSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { env as base, run } from "./backend.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const debug = process.argv.includes("--debug");
const newest = (folder) => (existsSync(folder) ? readdirSync(folder).sort((a, b) => a.localeCompare(b, "en", { numeric: true })).at(-1) : undefined);

const sdk = process.env.ANDROID_HOME ?? join(homedir(), "Android", "Sdk");
const ndk = process.env.NDK_HOME ?? join(sdk, "ndk", newest(join(sdk, "ndk")) ?? "");
let java = process.env.JAVA_HOME;
if (!java && process.platform === "win32") {
  const vendor = join(process.env.ProgramFiles ?? "C:\\Program Files", "Eclipse Adoptium");
  const found = existsSync(vendor) && readdirSync(vendor).filter((n) => n.startsWith("jdk-")).sort().at(-1);
  if (found) java = join(vendor, found);
}
for (const [name, path] of Object.entries({ "Java 21 (JAVA_HOME)": java, "the Android SDK (ANDROID_HOME)": sdk, "the Android NDK (NDK_HOME)": join(ndk, "toolchains") }))
  if (!path || !existsSync(path)) { console.error(`Couldn't find ${name}. See "Android" in README.md.`); process.exit(1); }

const env = { ...base, JAVA_HOME: java, ANDROID_HOME: sdk, NDK_HOME: ndk };
const targets = process.argv.includes("--emulator") ? ["x86_64"] : debug ? ["x86_64", "aarch64"] : ["aarch64", "armv7"];
const args = ["android", "build", "--apk", "--ci", ...(debug ? ["--debug", "--config", "src-tauri/tauri.debug.conf.json"] : []), "--target", ...targets];
// Copies from an earlier build for other phones would end up in this APK.
rmSync(join(root, "app/src-tauri/gen/android/app/src/main/jniLibs"), { recursive: true, force: true });
// Gradle updates an old APK in place and leaves its dead space inside.
rmSync(join(root, "app/src-tauri/gen/android/app/build/outputs/apk"), { recursive: true, force: true });
const built = run(process.execPath, [join(root, "node_modules/@tauri-apps/cli/tauri.js"), ...args], { cwd: join(root, "app"), env });
if (built.status !== 0) process.exit(built.status ?? 1);

const kind = debug ? "debug" : "release";
const from = join(root, "app/src-tauri/gen/android/app/build/outputs/apk/universal", kind);
const apk = readdirSync(from).find((f) => f.endsWith(".apk"));
const to = join(root, "dist", "android", `rivet-${kind}${apk.includes("unsigned") ? "-unsigned" : ""}.apk`);
mkdirSync(dirname(to), { recursive: true });
cpSync(join(from, apk), to);
console.log(`\n${to} (${Math.round(statSync(to).size / 1e6)} MB)`);
