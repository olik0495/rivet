// Stands in for the storage host (Backblaze B2) on this computer. It checks
// signatures, hashes, sizes and expiry like the real one, so that uploads can
// be built and tested without an account.
import { createHash, createHmac, randomBytes, timingSafeEqual } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, readdirSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";

const bucket = "rivet-local";
const keyId = "localkeyid";
const key = "local-storage-key-not-a-secret";
const sha = (data) => createHash("sha256").update(data).digest("hex");
const mac = (secret, text) => createHmac("sha256", secret).update(text).digest();
const time = (stamp) => Date.parse(stamp.replace(/^(....)(..)(..)T(..)(..)(..)Z$/, "$1-$2-$3T$4:$5:$6Z"));

function signature(method, path, query, headers, names, hash, stamp, scope) {
  const lines = names.map((n) => `${n}:${String(headers[n] ?? "").trim()}\n`).join("");
  const request = [method, path, query, lines, names.join(";"), hash].join("\n");
  const [date, region, service, end] = scope.split("/");
  const signing = mac(mac(mac(mac(`AWS4${key}`, date), region), service), end);
  return mac(signing, ["AWS4-HMAC-SHA256", stamp, scope, sha(request)].join("\n")).toString("hex");
}
const same = (a, b) => a.length === b.length && timingSafeEqual(Buffer.from(a), Buffer.from(b));

/** Null when the request is allowed, or else what's wrong with it. */
function refuse(req, url) {
  const query = url.searchParams;
  if (query.has("X-Amz-Signature")) {
    if (req.method !== "GET") return "link used for something else";
    const given = query.get("X-Amz-Signature");
    query.delete("X-Amz-Signature");
    const text = [...query].map(([k, v]) => `${encodeURIComponent(k)}=${encodeURIComponent(v)}`).sort().join("&");
    const stamp = query.get("X-Amz-Date");
    const [id, ...scope] = query.get("X-Amz-Credential").split("/");
    const lasts = Number(query.get("X-Amz-Expires"));
    if (id !== keyId) return "unknown key";
    if (!(lasts > 0 && lasts <= 604800) || time(stamp) + lasts * 1000 < Date.now() || time(stamp) > Date.now() + 9e5) return "expired";
    const names = query.get("X-Amz-SignedHeaders").split(";");
    return names.includes("host") && same(given, signature("GET", url.pathname, text, req.headers, names, "UNSIGNED-PAYLOAD", stamp, scope.join("/"))) ? null : "wrong signature";
  }
  const [, id, scope, list, given] = (req.headers.authorization ?? "").match(/^AWS4-HMAC-SHA256 Credential=([^/]+)\/(\S+), SignedHeaders=([\w;-]+), Signature=(\w+)$/) ?? [];
  if (id !== keyId) return "no signature";
  const names = list.split(";");
  const stamp = req.headers["x-amz-date"];
  if (Math.abs(time(stamp) - Date.now()) > 9e5) return "too old";
  if (!["host", "x-amz-content-sha256", "x-amz-date"].every((n) => names.includes(n))) return "unsigned headers";
  const text = [...url.searchParams].map(([k, v]) => `${encodeURIComponent(k)}=${encodeURIComponent(v)}`).sort().join("&");
  return same(given, signature(req.method, url.pathname, text, req.headers, names, req.headers["x-amz-content-sha256"], stamp, scope)) ? null : "wrong signature";
}

/** Keeps files in a folder. `names()` lists what's stored. Like the real one,
 * it keeps every version of a file: older ones are called `name~version`. */
export async function start({ folder, port }) {
  mkdirSync(folder, { recursive: true });
  const refused = [];
  let slow = 0; // milliseconds to wait before answering an upload
  const server = createServer(async (req, res) => {
    const url = new URL(req.url, `http://${req.headers.host}`);
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const body = Buffer.concat(chunks);
    const say = (code, headers = {}, data = "") => { res.writeHead(code, headers); res.end(req.method === "HEAD" ? "" : data); };
    const wrong = refuse(req, url);
    const name = url.pathname.match(/^\/rivet-local\/([\w.-]+)$/)?.[1];
    if (wrong || !name) { refused.push(`${req.method} ${url.pathname}: ${wrong}`); return say(403, {}, `<Error><Message>${wrong}</Message></Error>`); }
    const [file, about] = [join(folder, name), join(folder, `${name}.json`)];
    if (req.method === "PUT") {
      if (sha(body) !== req.headers["x-amz-content-sha256"]) { refused.push(`PUT ${name}: other content`); return say(400); }
      if (slow) await new Promise((r) => setTimeout(r, slow));
      const version = randomBytes(12).toString("hex");
      const older = existsSync(file) ? JSON.parse(readFileSync(about, "utf8")) : null;
      if (older) renameSync(file, `${file}~${older.version}`);
      writeFileSync(file, body);
      writeFileSync(about, JSON.stringify({ version, type: req.headers["content-type"], cache: req.headers["cache-control"], older }));
      return say(200, { "x-amz-version-id": version });
    }
    if (!existsSync(file)) return say(req.method === "DELETE" ? 204 : 404);
    const { version, type, cache, older } = JSON.parse(readFileSync(about, "utf8"));
    if (req.method === "DELETE") {
      // Without a version, the real host only hides the file and keeps charging for it.
      if (url.searchParams.get("versionId") === version) {
        rmSync(file);
        rmSync(about);
        if (older) { renameSync(`${file}~${older.version}`, file); writeFileSync(about, JSON.stringify(older)); }
      }
      return say(204);
    }
    const data = readFileSync(file);
    const headers = { "content-type": type, "cache-control": cache ?? "private", "x-amz-version-id": version, "accept-ranges": "bytes" };
    const [, from, to] = req.headers.range?.match(/^bytes=(\d+)-(\d*)$/) ?? [];
    if (from === undefined || req.method === "HEAD") return say(200, { ...headers, "content-length": data.length }, data);
    const end = Math.min(to ? Number(to) : Infinity, data.length - 1);
    if (Number(from) >= data.length) return say(416);
    const part = data.subarray(Number(from), end + 1);
    say(206, { ...headers, "content-length": part.length, "content-range": `bytes ${from}-${end}/${data.length}` }, part);
  });
  await new Promise((done, fail) => server.once("error", fail).listen(port, "127.0.0.1", done));
  server.unref();
  return {
    port, folder, refused,
    close: () => { server.close(); server.closeAllConnections(); },
    slow: (ms) => { slow = ms; },
    names: () => readdirSync(folder).filter((n) => !n.endsWith(".json")),
    vars: { STORAGE_ENDPOINT: `http://127.0.0.1:${port}`, STORAGE_BUCKET: bucket, STORAGE_KEY_ID: keyId, STORAGE_KEY: key },
  };
}
