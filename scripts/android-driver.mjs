// Drives the debug app on an Android emulator or phone through adb.
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { App } from "./app-driver.mjs";

const sdk = process.env.ANDROID_HOME ?? join(homedir(), "Android", "Sdk");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export class Phone extends App {
  constructor(id) {
    super();
    Object.assign(this, { name: "phone", id, errors: [], port: 9340 });
  }

  adb(...args) {
    return execFileSync(join(sdk, "platform-tools", process.platform === "win32" ? "adb.exe" : "adb"), args, { encoding: "utf8", maxBuffer: 1e8, stdio: ["ignore", "pipe", "pipe"] });
  }
  shell = (command) => this.adb("shell", command);

  async launch() {
    this.shell(`am start -W -n ${this.id}/.MainActivity`);
    let pid = "";
    for (let i = 0; i < 50 && !pid; i++) { pid = this.pid(); if (!pid) await sleep(200); }
    if (!pid) throw new Error("The app isn't running.");
    for (let i = 0; i < 100 && !this.shell("cat /proc/net/unix").includes(`webview_devtools_remote_${pid}`); i++) await sleep(200);
    this.adb("forward", `tcp:${this.port}`, `localabstract:webview_devtools_remote_${pid}`);
    await this.connect(this.port);
  }

  pid() { try { return this.shell(`pidof ${this.id}`).trim(); } catch { return ""; } }

  async stop() {
    this.socket?.close();
    this.shell(`am force-stop ${this.id}`);
    await sleep(500);
  }

  /** A real tap, sent by the system at the element's place on the screen. */
  async click(selector, text = "") {
    const find = `[...document.querySelectorAll(${JSON.stringify(selector)})].find((e) => e.checkVisibility() && (e.innerText || e.getAttribute("aria-label") || "").includes(${JSON.stringify(text)}) && !e.disabled)`;
    await this.until(`${find} && true`, `${selector} "${text}"`);
    await this.eval(`${find}.scrollIntoView({ block: "center" })`);
    // Tap only once it stands still: the keyboard may be sliding in or out.
    let spot, last;
    for (let i = 0; i < 25; i++) {
      await sleep(150);
      spot = await this.eval(`const r = ${find}.getBoundingClientRect(); return { x: (r.x + r.width / 2) * devicePixelRatio, y: (r.y + r.height / 2) * devicePixelRatio, tall: innerHeight }`);
      if (last && Math.abs(last.y - spot.y) < 1 && Math.abs(last.x - spot.x) < 1 && last.tall === spot.tall) break;
      last = spot;
    }
    const web = this.webView();
    this.shell(`input tap ${Math.round(web.x + spot.x)} ${Math.round(web.y + spot.y)}`);
    await sleep(120);
  }

  /** Everything on screen, including system windows. */
  screen() {
    for (let i = 0; i < 5; i++) {
      try { this.shell("uiautomator dump /sdcard/ui.xml"); return this.shell("cat /sdcard/ui.xml"); } catch { /* the screen was still moving */ }
    }
    throw new Error("Couldn't read the screen.");
  }
  nodes() {
    return [...this.screen().matchAll(/<node [^>]*>/g)].map(([tag]) => {
      const get = (name) => tag.match(new RegExp(` ${name}="([^"]*)"`))?.[1] ?? "";
      const [x1, y1, x2, y2] = get("bounds").match(/\d+/g).map(Number);
      return { text: get("text"), label: get("content-desc"), id: get("resource-id"), type: get("class"), x: (x1 + x2) / 2, y: (y1 + y2) / 2, x1, y1, x2, y2 };
    });
  }
  webView() {
    if (!this.web) {
      const node = this.nodes().find((n) => n.type === "android.webkit.WebView");
      if (!node) throw new Error("The app's page isn't on screen.");
      this.web = { x: node.x1, y: node.y1, bottom: node.y2 };
    }
    return this.web;
  }

  /** Taps something in a system window, such as the file picker. */
  async tapSystem(match, what) {
    let last;
    for (let i = 0; i < 20; i++) {
      const node = this.nodes().find(match);
      // These windows slide in, so wait until it stands still.
      const still = node && last?.x === node.x && last.y === node.y;
      last = node;
      if (node && !still) { await sleep(400); continue; }
      if (node) { this.shell(`input tap ${Math.round(node.x)} ${Math.round(node.y)}`); await sleep(700); return; }
      await sleep(500);
    }
    throw new Error(`Couldn't find ${what}. On screen: ${this.nodes().map((n) => n.text || n.label).filter(Boolean).join(" | ")}`);
  }

  async shot(file) {
    // Not on /sdcard: there it would show up between the photos.
    this.shell("screencap -p /data/local/tmp/shot.png");
    this.adb("pull", "/data/local/tmp/shot.png", file);
  }
  async close() { await this.stop(); }
}
