// Creates the Android signing key once and stores it in the repo's GitHub
// secrets.
//   node scripts/android-key.mjs            asks for a password, in a terminal
//   node scripts/android-key.mjs --random   makes one up and keeps it in secrets/
import { spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const keystore = join(root, "secrets", "android.jks");
const alias = "rivet";
const { repo } = JSON.parse(readFileSync(join(root, "rivet.config.json"), "utf8"));
const windows = process.platform === "win32";

function find(name, ...places) {
  return places.filter(Boolean).find((p) => existsSync(p)) ?? name;
}
const vendor = join(process.env.ProgramFiles ?? "", "Eclipse Adoptium");
const jdk = windows && existsSync(vendor) ? readdirSync(vendor).filter((n) => n.startsWith("jdk-")).sort().at(-1) : undefined;
const keytool = find("keytool", process.env.JAVA_HOME && join(process.env.JAVA_HOME, "bin", windows ? "keytool.exe" : "keytool"), jdk && join(vendor, jdk, "bin", "keytool.exe"));
const gh = find("gh", windows && join(process.env.ProgramFiles ?? "", "GitHub CLI", "gh.exe"));

/** Reads a line without showing it. */
function secret(question) {
  return new Promise((resolve) => {
    const { stdin, stdout } = process;
    let text = "";
    stdout.write(question);
    stdin.setRawMode(true);
    stdin.setEncoding("utf8");
    stdin.resume();
    const read = (chunk) => {
      for (const c of chunk) {
        if (c === "\u0003") { stdout.write("\nStopped. Nothing was changed.\n"); process.exit(1); }
        if (c === "\r" || c === "\n") { stdin.off("data", read); stdin.setRawMode(false); stdin.pause(); stdout.write("\n"); return resolve(text); }
        if (c === "\u007f" || c === "\b") { if (text) { text = text.slice(0, -1); stdout.write("\b \b"); } }
        else { text += c; stdout.write("*"); }
      }
    };
    stdin.on("data", read);
  });
}
const stop = (text) => { console.error(`\n${text}`); process.exit(1); };

const have = existsSync(keystore);
const saved = join(root, "secrets", "android-password.txt");
let password;
if (process.argv.includes("--random")) {
  if (have && !existsSync(saved)) stop("There is already a key in secrets/android.jks with a password of your own. Run this without --random.");
  if (!existsSync(saved)) {
    mkdirSync(dirname(saved), { recursive: true });
    writeFileSync(saved, randomBytes(24).toString("base64url"));
  }
  password = readFileSync(saved, "utf8").trim();
} else if (!process.stdin.isTTY) stop("Run this in a terminal window, or add --random.");
else console.log(have
  ? "\nYou already have an Android key in secrets/android.jks. Type its password to send it to GitHub.\n"
  : "\nChoose a password for Rivet's Android signing key.\nUse at least 12 letters, numbers or - _ . and save it in your password manager.\nIf you lose the key or the password, installed Android apps can never be updated.\n");
while (!password) {
  const typed = await secret("Password: ");
  if (have) { password = typed; continue; }
  if (!/^[A-Za-z0-9._-]{12,}$/.test(typed)) { console.log("Use at least 12 characters: only letters, numbers and - _ . (no spaces).\n"); continue; }
  if ((await secret("Repeat it: ")) === typed) password = typed;
  else console.log("Those don't match. Try again.\n");
}
const env = { ...process.env, RIVET_KEY_PASSWORD: password };
if (!have) {
  console.log("\nCreating the key...");
  mkdirSync(dirname(keystore), { recursive: true });
  const made = spawnSync(keytool, ["-genkeypair", "-keystore", keystore, "-storetype", "PKCS12", "-storepass:env", "RIVET_KEY_PASSWORD", "-keyalg", "RSA", "-keysize", "4096", "-validity", "10000", "-alias", alias, "-dname", "CN=Rivet"], { env, encoding: "utf8" });
  if (made.status !== 0 || !existsSync(keystore)) stop(`The key couldn't be created: ${made.error?.message ?? made.stdout}`);
}
const opened = spawnSync(keytool, ["-list", "-keystore", keystore, "-storepass:env", "RIVET_KEY_PASSWORD", "-alias", alias], { env, encoding: "utf8" });
if (opened.status !== 0) stop("That password doesn't open secrets/android.jks.");

console.log(`Sending it to the encrypted secrets of ${repo}...`);
for (const [name, value] of [["ANDROID_KEYSTORE_BASE64", readFileSync(keystore).toString("base64")], ["ANDROID_KEYSTORE_PASSWORD", password], ["ANDROID_KEY_ALIAS", alias]]) {
  const sent = spawnSync(gh, ["secret", "set", name, "--repo", repo], { input: value, encoding: "utf8" });
  if (sent.status !== 0) stop(`${name} couldn't be saved: ${sent.error?.message ?? sent.stderr}`);
}
console.log("\nDone. Now copy the whole \"secrets\" folder somewhere safe outside this computer.");
