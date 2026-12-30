// Drives the real app through its web view's debugging port: WebView2 on
// Windows here, Android's WebView in android-driver.mjs.
import { execFileSync, spawn } from "node:child_process";
import { copyFileSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { createInterface } from "node:readline";
import { dirname, join } from "node:path";

// GitHub's machines are much slower than an ordinary computer.
const patience = process.env.GITHUB_ACTIONS ? 4 : 1;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export class App {
  static async open({ exe, name, port, api, env = {} }) {
    const app = new App();
    app.name = name;
    app.folder = mkdtempSync(join(tmpdir(), `rivet-app-${name}-`));
    app.backup = join(app.folder, "backup.json");
    app.options = { exe, port, api, env };
    app.errors = [];
    await app.launch();
    return app;
  }

  async launch() {
    const { port, api, env } = this.options;
    let { exe } = this.options;
    const webview = join(this.folder, "webview");
    const flags = `--remote-debugging-port=${port} --autoplay-policy=no-user-gesture-required`;
    if (process.env.GITHUB_ACTIONS) {
      // GitHub runs everything as administrator, and WebView2 then ignores its
      // environment variables. Machine policies still work; they go by file
      // name, so each copy of the app gets its own.
      const own = `rivet-${this.name}.exe`;
      const copy = join(dirname(exe), own);
      if (!this.launched) copyFileSync(exe, copy);
      exe = copy;
      const set = (key, value) => execFileSync("reg", ["add", `HKLM\\SOFTWARE\\Policies\\Microsoft\\Edge\\WebView2\\${key}`, "/v", own, "/t", "REG_SZ", "/d", value, "/f"], { stdio: "ignore" });
      set("AdditionalBrowserArguments", flags);
      set("UserDataFolder", webview);
    }
    this.launched = true;
    this.child = spawn(exe, [], {
      env: { ...process.env, RIVET_API_URL: api, RIVET_PROFILE: `-test-${this.name}`, RIVET_TEST_BACKUP: this.backup,
        WEBVIEW2_USER_DATA_FOLDER: webview, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: flags, ...env },
      stdio: ["ignore", "ignore", "pipe"],
    });
    createInterface({ input: this.child.stderr }).on("line", (line) => { if (line.trim()) this.errors.push(`${this.name}: ${line.trim()}`); });
    await this.connect(port);
  }

  /** Attaches to the page behind a local debugging port. */
  async connect(port) {
    let target;
    for (let i = 0; i < 100 * patience && !target; i++) {
      await sleep(200);
      if (this.child && this.child.exitCode !== null) throw new Error(`${this.name} exited early: ${this.errors.join("\n")}`);
      const pages = await fetch(`http://127.0.0.1:${port}/json`).then((r) => r.json(), () => []);
      target = pages.find((p) => p.type === "page" && !p.url.startsWith("about:"));
    }
    if (!target) throw new Error(`${this.name}: no window appeared\n${this.errors.join("\n")}`);
    if (process.env.RIVET_TEST_DEBUG) console.log(`  --  ${this.name}: port ${port}, process ${this.child?.pid}, window ${target.id}, ${target.url}`);
    this.socket = new WebSocket(target.webSocketDebuggerUrl);
    this.waiting = new Map();
    this.next = 0;
    this.socket.onmessage = ({ data }) => {
      const m = JSON.parse(data);
      if (m.id) { this.waiting.get(m.id)?.(m); this.waiting.delete(m.id); }
      if (m.method === "Page.fileChooserOpened") this.chooser = m.params.backendNodeId;
      if (m.method === "Runtime.exceptionThrown") this.errors.push(`${this.name}: ${m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text}`);
      if (m.method === "Log.entryAdded" && m.params.entry.level === "error") this.errors.push(`${this.name}: ${m.params.entry.text} ${m.params.entry.url ?? ""}`);
    };
    await new Promise((r) => (this.socket.onopen = r));
    await this.cdp("Runtime.enable");
    await this.cdp("Log.enable");
    await this.cdp("Page.enable");
    // Both windows count as the one in front, whatever else is on this screen.
    if (this.child) await this.cdp("Emulation.setFocusEmulationEnabled", { enabled: true });
    // GitHub's Windows machines have a small window and animations turned off.
    // RIVET_TEST_SIZE=1028x749 RIVET_TEST_CALM=1 gives the same here.
    if (process.env.RIVET_TEST_CALM) await this.calm(true);
    const [width, height] = (process.env.RIVET_TEST_SIZE ?? "").split("x").map(Number);
    if (height) await this.cdp("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
  }

  cdp(method, params = {}) {
    const id = ++this.next;
    return new Promise((resolve, reject) => {
      this.waiting.set(id, (m) => (m.error ? reject(new Error(`${method}: ${m.error.message}`)) : resolve(m.result)));
      this.socket.send(JSON.stringify({ id, method, params }));
    });
  }

  async eval(code) {
    const { result, exceptionDetails } = await this.cdp("Runtime.evaluate", { expression: `(async () => { ${code} })()`, awaitPromise: true, returnByValue: true, userGesture: true });
    if (exceptionDetails) throw new Error(`${this.name}: ${exceptionDetails.exception?.description ?? exceptionDetails.text}`);
    return result.value;
  }

  /** Waits until the expression is truthy and returns it. */
  async until(expression, what = expression, timeout = 10000) {
    for (const end = Date.now() + timeout * patience; ; await sleep(80)) {
      const value = await this.eval(`return ${expression}`).catch(() => null);
      if (value) return value;
      if (Date.now() > end) {
        await this.shot(join(tmpdir(), `rivet-failed-${this.name}.png`)).catch(() => {});
        throw new Error(`${this.name}: timed out waiting for ${what}\n${await this.eval("return document.body.innerText.slice(0, 1500)").catch(() => "")}`);
      }
    }
  }

  text = (needle, timeout) => this.until(`document.body.innerText.includes(${JSON.stringify(needle)})`, `text "${needle}"`, timeout);
  gone = (needle) => this.until(`!document.body.innerText.includes(${JSON.stringify(needle)})`, `"${needle}" to go away`);

  /** A real mouse click in the middle of the element. */
  async click(selector, text = "", clicks = 1) {
    const find = `[...document.querySelectorAll(${JSON.stringify(selector)})].find((e) => e.checkVisibility() && (e.innerText || e.getAttribute("aria-label") || "").includes(${JSON.stringify(text)}) && !e.disabled)`;
    await this.until(find + " && true", `${selector} "${text}"`);
    // Fonts and late layout can move things just after a screen opens, so wait until it holds still.
    const { x, y } = await this.eval(`await document.fonts.ready;
      const place = () => { const e = ${find}; if (!e) return null; e.scrollIntoView({ block: "center" }); const r = e.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; };
      let last = place();
      for (let i = 0; i < 40; i++) {
        await new Promise((r) => setTimeout(r, 50));
        const now = place();
        if (now && last && now.x === last.x && now.y === last.y) return now;
        last = now;
      }
      if (!last) throw new Error("the element went away");
      return last;`);
    for (let n = 1; n <= clicks; n++)
      for (const type of ["mousePressed", "mouseReleased"]) await this.cdp("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: n });
  }

  /** Clicks something that opens the system's file window, and answers with a file instead. */
  async pick(selector, text, file) {
    this.chooser = null;
    await this.cdp("Page.setInterceptFileChooserDialog", { enabled: true });
    await this.click(selector, text);
    for (let i = 0; i < 50 && !this.chooser; i++) await sleep(100);
    if (!this.chooser) throw new Error(`${this.name}: no file window opened`);
    await this.cdp("DOM.setFileInputFiles", { files: [file].flat(), backendNodeId: this.chooser });
    await this.cdp("Page.setInterceptFileChooserDialog", { enabled: false });
  }

  doubleClick = (selector) => this.click(selector, "", 2);

  async fill(selector, value) {
    await this.until(`!!document.querySelector(${JSON.stringify(selector)})`, selector);
    await this.eval(`const e = document.querySelector(${JSON.stringify(selector)}); e.focus(); e.select?.();`);
    await this.cdp("Input.insertText", { text: value });
  }

  async key(key, code = key, keyCode = 0) {
    for (const type of ["rawKeyDown", "keyUp"]) await this.cdp("Input.dispatchKeyEvent", { type, key, code, windowsVirtualKeyCode: keyCode });
  }

  /** Sets the "reduce motion" preference, whatever this computer uses. */
  calm = (on) => this.cdp("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: on ? "reduce" : "no-preference" }] });

  /** Follows a link inside the app. */
  go = (path) => this.eval(`const a = document.createElement("a"); a.href = ${JSON.stringify(`#${path}`)}; document.body.append(a); a.click(); a.remove();`);

  async size(width, height, mobile = false) {
    await this.cdp("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile });
  }

  async shot(file) {
    const { data } = await this.cdp("Page.captureScreenshot", { format: "png" });
    writeFileSync(file, Buffer.from(data, "base64"));
  }

  async stop() {
    this.socket?.close();
    if (this.child.exitCode === null) { const gone = new Promise((r) => this.child.once("exit", r)); this.child.kill(); await gone; }
    await sleep(600);
  }

  async close() {
    await this.stop();
    try { rmSync(this.folder, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }); } catch { /* still locked; it's in the temp folder */ }
  }
}
