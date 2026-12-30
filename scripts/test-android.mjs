// Uses the real debug app on a running emulator or connected phone.
//   npm run test:android [-- --shots <folder>] [-- --apk <file>]
// Build the app first: npm run android:debug
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, mkdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { readFileSync } from "node:fs";
import { Phone } from "./android-driver.mjs";
import { d1, migrate, prepare, start } from "./backend.mjs";
import { ball, video } from "./samples.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const option = (name) => (process.argv.includes(name) ? process.argv[process.argv.indexOf(name) + 1] : null);
const shots = option("--shots");
const apk = option("--apk") ?? join(root, "dist", "android", "rivet-debug.apk");
if (shots) mkdirSync(shots, { recursive: true });
const id = JSON.parse(readFileSync(join(root, "app/src-tauri/tauri.conf.json"), "utf8")).identifier;
const state = mkdtempSync(join(tmpdir(), "rivet-android-test-"));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (text) => console.log(`  ok  ${text}`);
const check = (ok, text) => { if (!ok) throw new Error(`Failed: ${text}`); step(text); };
const suffix = Date.now().toString(36).slice(-5);
const uma = `uma_${suffix}`;
const phone = new Phone(id);
const drawn = () => phone.eval("await document.fonts.ready; await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))").catch(() => {});
const shot = async (name) => { if (shots) { await drawn(); await sleep(900); await phone.shot(join(shots, `${name}.png`)); } };
const keyboard = () => /mInputShown=true/.test(phone.shell("dumpsys input_method | grep mInputShown || true"));
let backend, friend, failed = false;

try {
  phone.adb("install", "-r", apk);
  phone.shell(`pm clear ${id}`);
  phone.shell("settings put secure stylus_handwriting_enabled 0"); // its introduction pops up over text fields
  prepare();
  migrate(state);
  d1(state, ["execute", "rivet", "--file", join(root, "scripts", "seed.sql")]);
  const clip = (n, file) => `(2, 1, 'Test clip ${n}', 'https://test-videos.co.uk/vids/${file}', 'test-videos.co.uk', unixepoch() - ${1000 - n})`;
  d1(state, ["execute", "rivet", "--command", `INSERT INTO posts (author_id, kind, body, media_url, credit, created_at) VALUES ${[
    clip(1, "jellyfish/mp4/h264/360/Jellyfish_360_10s_1MB.mp4"), clip(2, "jellyfish/webm/vp9/360/Jellyfish_360_10s_1MB.webm"),
    clip(3, "bigbuckbunny/webm/vp9/360/Big_Buck_Bunny_360_10s_1MB.webm"), clip(4, "bigbuckbunny/mp4/h264/360/Big_Buck_Bunny_360_10s_1MB.mp4")]}`]);
  backend = await start({ state, port: 8787, quiet: true });
  // Uploads go straight to where files are kept, which is this computer here.
  phone.adb("reverse", `tcp:${backend.files.port}`, `tcp:${backend.files.port}`);

  await phone.launch();
  await phone.text("Create account");
  await shot("01-welcome");
  const size = phone.shell("wm size").match(/(\d+)x(\d+)/).slice(1).map(Number);
  const web = phone.webView();
  check(web.y > 0 && web.bottom < size[1], "the page stays clear of the status bar and navigation bar");

  await phone.fill("input[autocomplete=username]", uma);
  await phone.fill("input[autocomplete=new-password]", "correct horse");
  await phone.click("button[type=submit]", "Create account");
  await phone.text("It's quiet here");
  step("signed up, over HTTP to this computer (debug build)");
  await phone.tapSystem((n) => /^allow$/i.test(n.text), "Android's question about notifications");
  await phone.until("localStorage.getItem('notifications') === 'on'", "notifications to be on");
  step("Android asks once whether Rivet may send notifications");

  await phone.go("/settings");
  await phone.click(".setting .button", "Save a backup file");
  await phone.fill("dialog input[autocomplete=new-password]", "correct horse battery");
  await phone.fill("dialog .field:nth-of-type(2) input", "correct horse battery");
  await phone.click("dialog button[type=submit]");
  await phone.tapSystem((n) => /^save$/i.test(n.text), "the system's Save button");
  await phone.text("Backup saved");
  await phone.go("/home");
  await shot("02-home");
  step("key backup saved with Android's own file window");

  await phone.click(".side .new");
  await phone.until("document.querySelector('dialog textarea')", "the composer");
  await phone.click("dialog textarea");
  for (let i = 0; i < 20 && !keyboard(); i++) await sleep(250);
  await sleep(700);
  check(keyboard() && await phone.eval("const r = document.querySelector('dialog button[type=submit]').getBoundingClientRect(); return r.bottom <= innerHeight && r.top >= 0"), "the Post button stays above the keyboard");
  await phone.shell(`input text 'Hello%sfrom%sa%sphone%s${suffix}'`);
  await phone.until(`document.querySelector('dialog textarea').value.includes('${suffix}')`, "typed text");
  await shot("03-compose");
  phone.shell("input keyevent BACK"); // hides the keyboard
  await sleep(600);
  phone.shell("input keyevent BACK");
  await phone.text("Discard this draft?");
  phone.shell("input keyevent BACK");
  await phone.gone("Discard this draft?");
  check(await phone.eval(`return document.querySelector('dialog textarea')?.value.includes('${suffix}')`), "the back button asks before throwing a draft away");
  // Closing the question brings the keyboard back, which moves the button.
  for (let i = 0; i < 12 && !keyboard(); i++) await sleep(250);
  await sleep(1000);
  await phone.click("dialog button[type=submit]", "Post");
  await phone.text(`Hello from a phone ${suffix}`);
  step("posted with the on-screen keyboard");

  await phone.click(".side a", "Explore");
  await phone.text("Bruno Demo");
  await phone.click(".post:has(.act-repost) .act-like");
  await phone.until("document.querySelector('.act-like[aria-pressed=true]')", "a like");
  await phone.click(".post .act-repost");
  await phone.until("document.querySelector('.menu')", "the repost menu");
  phone.shell("input keyevent BACK");
  await phone.until("!document.querySelector('.menu') && location.hash.startsWith('#/explore')", "back to close only the menu");
  await phone.click(".post .act-repost");
  await phone.click(".menu button", "Repost");
  await phone.text("Reposted.");
  await shot("04-explore");
  phone.shell("input keyevent BACK");
  await phone.until("location.hash === '' || location.hash === '#/home'", "back to the home screen");
  step("like, repost, and the back button closes menus and goes back");
  const wide = [];
  for (const screen of ["/home", "/home/popular", "/explore/clips", "/clips", `/u/${uma}`, "/settings", "/activity", "/chats", "/chat/bruno", "/p/1", "/search?q=bruno"]) {
    await phone.go(screen);
    await sleep(400);
    if (await phone.eval("return document.documentElement.scrollWidth > innerWidth || document.querySelector('#view').scrollWidth > innerWidth")) wide.push(screen);
  }
  check(!wide.length, `no screen is wider than the phone${wide.length ? `: ${wide}` : ""}`);
  // With a finger: the next tab, and pulling down for something new. A busy emulator drops a swipe now and then.
  const drag = async (x1, y1, x2, y2, done, what, ms = 260) => {
    for (let tries = 0; tries < 4; tries++) {
      phone.shell(`input swipe ${[x1 * size[0], y1 * size[1], x2 * size[0], y2 * size[1], ms].map(Math.round).join(" ")}`);
      try { return await phone.until(done, what, 4000); } catch (e) { if (tries === 3) throw e; }
    }
  };
  await phone.go("/home");
  await phone.until("document.querySelector('.list .post')", "the feed");
  await drag(.8, .6, .2, .6, "location.hash === '#/home/popular'", "a swipe to open Popular");
  await sleep(500);
  await drag(.2, .6, .8, .6, "location.hash === '#/home'", "a swipe back to Following");
  await sleep(500);
  await phone.eval("window.pulled = 0; new MutationObserver(() => { if (document.querySelector('.pull.turning')) window.pulled = 1; }).observe(document.querySelector('.pull'), { attributes: true })");
  await drag(.5, .4, .5, .8, "window.pulled === 1", "pulling down to refresh", 500);
  await phone.until("!document.querySelector('.pull.turning')", "the refresh to end");
  step("swiping goes to the next tab, and pulling down refreshes");
  await phone.go("/settings");
  await shot("05-settings");
  await phone.click(".setting .button", "Check for updates");
  await phone.text("latest version", 20000);
  step("update check answers");

  // A profile picture, through Android's own photo window.
  phone.adb("push", join(root, "app/src-tauri/icons/128x128.png"), "/sdcard/Pictures/rivet-face.png");
  phone.shell("rm -f /sdcard/shot.png; touch /sdcard/Pictures/rivet-face.png"); // the newest photo comes first
  phone.shell("am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d file:///sdcard/Pictures/rivet-face.png");
  await sleep(1500);
  await phone.go(`/u/${uma}`);
  await phone.click(".face-big .round");
  await phone.tapSystem((n) => n.text.startsWith("rivet-face") || /^(Photo|Image|Media item) taken/i.test(n.label), "the photo in Android's window");
  await phone.until("document.querySelector('.crop')", "the picture to place");
  await shot("14-place-picture");
  await phone.click("dialog .button", "Save");
  await phone.text("Profile picture saved.");
  await phone.until("document.querySelector('.face-big .avatar .photo')", "the new picture");
  await shot("15-profile");
  step("a profile picture from the phone's photos");

  // A photo and a video, through the same window. The video gets converted on the phone.
  const post = async (label, file, wanted, clip = false) => {
    const there = `/sdcard/${label === "Add photos" ? "Pictures" : "Movies"}/${file.split(/[\\/]/).at(-1)}`;
    phone.adb("push", file, there);
    phone.shell(`touch ${there}; am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d file://${there}`);
    await sleep(1500);
    await phone.click(".side .new");
    for (let i = 0; i < 20 && !keyboard(); i++) await sleep(250); // it moves the buttons
    await sleep(900);
    await phone.click("dialog .round", label);
    await phone.tapSystem((n) => n.text.startsWith("rivet-") || /^(Photo|Image|Video|Media item) taken/i.test(n.label), "the file in Android's window");
    await sleep(800);
    if (label === "Add photos") await phone.tapSystem((n) => /^(add|done|select|open)( \(\d+\))?$/i.test(n.text), "the button to add it").catch(() => {});
    await phone.until("document.querySelector('.added img, .added video')", "the preview", 90000);
    await phone.fill("dialog textarea", wanted);
    await sleep(1200); // the keyboard slides in over the choice
    if (clip) {
      await phone.click(".places label:last-child", "Clips");
      await phone.until("document.querySelector('.places input[value=clips]').checked", "Clips to be chosen");
      await shot("23-clips-or-post");
    }
    await phone.click("dialog button[type=submit]", "Post");
    await phone.until("!document.querySelector('dialog[open]')", "the upload", 60000);
  };
  await post("Add photos", await ball(phone, join(state, "rivet-photo.png")), "A photo from my phone");
  await phone.go("/home");
  await phone.go(`/u/${uma}`);
  await phone.until("document.querySelector('.photos img')?.naturalWidth > 0", "the photo", 15000);
  await shot("19-photo");
  step("a photo from the phone is uploaded and shows up");
  // The same photo as a story, looked at and closed with a finger.
  await phone.go("/home");
  await phone.click(".you button", "Add story");
  await phone.tapSystem((n) => n.text.startsWith("rivet-") || /^(Photo|Image|Media item) taken/i.test(n.label), "the photo in Android's window");
  await phone.until("document.querySelector('.story-new img')", "the photo to be ready", 30000);
  await phone.click(".story-form button", "Share story");
  await phone.text("Your story is up for a day.", 30000);
  await phone.click(".you button", "Your story");
  await phone.until("document.querySelector('.shot img')?.naturalWidth > 0", "the story");
  await sleep(800); // it grows out of the face
  const fit = await phone.eval("const r = document.querySelector('.story-who').getBoundingClientRect(), f = document.querySelector('.story-foot').getBoundingClientRect(); return [r.top, f.bottom, f.right, innerHeight, innerWidth]");
  check(fit[0] >= 0 && fit[1] <= fit[3] + 1 && fit[2] <= fit[4] + 1, `a story fits the screen (${fit.map(Math.round)})`);
  await shot("21-story");
  await phone.click(".story-who .round", "More");
  await phone.click(".menu button", "Delete story");
  phone.shell("input keyevent BACK");
  await phone.until("!document.querySelector('dialog:not(.story)[open]')", "the question to close");
  await drag(.5, .35, .5, .85, "!document.querySelector('dialog[open]')", "pulling the story down to close it");
  step("a story from the phone's photos, closed by pulling it down");
  const film = await video(phone, join(state, "rivet-film.webm"), { width: 720, height: 1280 });
  const begun = Date.now();
  await post("Add a video", film, "A video from my phone", true);
  console.log(`  --  choosing, converting and uploading the video took ${((Date.now() - begun) / 1000).toFixed(1)} s`);
  await phone.go("/clips");
  await phone.until("document.querySelector('.clip')?.innerText.includes('A video from my phone') && document.querySelector('.clip video').currentTime > 0", "the video to play", 30000);
  await shot("20-uploaded-clip");
  check(backend.files.names().filter((n) => n.endsWith(".mp4")).length === 1, "a video from the phone is converted, uploaded and plays");
  d1(state, ["execute", "rivet", "--command", "DELETE FROM posts WHERE body = 'A video from my phone'"]); // the clips below are counted

  // Bruno is played by a small program on this computer.
  const heard = [];
  execFileSync("cargo", ["build", "-q", "-p", "rivet-e2e", "--example", "friend"], { cwd: root, stdio: "inherit" });
  friend = spawn(join(root, "target", "debug", "examples", "friend"), ["http://127.0.0.1:8787", uma], { stdio: ["pipe", "pipe", "inherit"] });
  friend.stdout.on("data", (text) => heard.push(...String(text).trim().split(/\s+/)));
  const hears = async (word, from = 0) => {
    for (let i = 0; i < 240 && !heard.slice(from).includes(word); i++) await sleep(250);
    if (!heard.slice(from).includes(word)) throw new Error(`Bruno never saw "${word}", only: ${heard}`);
  };
  await hears("ready");
  await phone.go("/u/bruno");
  await phone.click(".profile .button", "Follow");
  await phone.until("document.querySelector('.profile .avatar.online')", "Bruno's green dot");
  await phone.text("Online");
  await phone.until("[...document.querySelectorAll('.counts > *')].at(-2)?.textContent.replace(/\\s/g, '') === '2followers'", "two followers");
  await shot("10-online");
  await phone.click(".chat-button");
  await phone.text("Only the two of you can read this chat");
  await phone.click(".talk-box textarea");
  for (let i = 0; i < 20 && !keyboard(); i++) await sleep(250);
  await sleep(700);
  phone.shell("input text 'Hi%sBruno'");
  await phone.until("document.querySelector('.talk-box textarea').value === 'Hi Bruno'", "the typed message");
  check(keyboard() && await phone.eval("const r = document.querySelector('.talk-box .button').getBoundingClientRect(); return r.bottom <= innerHeight && r.top >= 0"), "the message box stays above the keyboard");
  await phone.click(".talk-box .button");
  await phone.until("!document.querySelector('.typing').hidden", "Bruno typing");
  await phone.text("You said: Hi Bruno");
  check(await phone.eval("const b = document.querySelector('.talk-scroll'); return b.scrollHeight - b.scrollTop - b.clientHeight < 4"), "a friend's dot, typing and answer arrive live, and the newest message is in view");
  await shot("11-chat");
  phone.shell("input keyevent BACK"); // hides the keyboard
  await sleep(600);
  check(await phone.eval("return /Read$/.test([...document.querySelectorAll('.stamp.mine')].at(-1).textContent)"), "your message says that it was read");
  // Answering by swiping a message to the right.
  const theirs = await phone.eval("const r = [...document.querySelectorAll('.msg[data-message]:not(.mine) .bubble')].at(-1).getBoundingClientRect(); return { x: (r.x + r.width / 2) * devicePixelRatio, y: (r.y + r.height / 2) * devicePixelRatio, web: devicePixelRatio }");
  await drag(theirs.x / size[0], (theirs.y + phone.webView().y) / size[1], theirs.x / size[0] + .35, (theirs.y + phone.webView().y) / size[1], "!document.querySelector('.answering').hidden && document.querySelector('.answering').innerText.includes('You said')", "a swipe to answer that message");
  await shot("22-swipe-reply");
  await phone.click(".answering .round");
  await sleep(500);
  if (keyboard()) phone.shell("input keyevent BACK");
  await sleep(600);
  step("swiping a message to the right answers it");
  // A sticker, drawn with a finger.
  await phone.click(".talk-box .round", "Stickers");
  await phone.click(".sticker-add");
  await phone.tapSystem((n) => n.text.startsWith("rivet-face") || /^(Photo|Image|Media item) taken/i.test(n.label), "the photo in Android's window");
  await phone.until("document.querySelector('.cut-board')", "the picture to cut");
  const smart = Date.now();
  await phone.until("!document.querySelector('.looking')", "the app to look for the subject", 60000);
  console.log(`  --  looking for the subject took ${((Date.now() - smart) / 1000).toFixed(1)} s`);
  await phone.click(".shapes button", "Draw");
  await sleep(700);
  const board = await phone.eval("const r = document.querySelector('.cut-board').getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height, dpr: devicePixelRatio }");
  const finger = (kind, i) => `input motionevent ${kind} ${[board.x + board.w * (.5 + .38 * Math.cos(i * .52)), board.y + board.h * (.5 + .42 * Math.sin(i * .52))].map((n) => Math.round(n * board.dpr)).join(" ")}`;
  phone.shell([finger("DOWN", 0), ...Array.from({ length: 11 }, (_, i) => finger("MOVE", i + 1)), finger("UP", 11.6)].join("; "));
  await phone.until("document.querySelector('dialog .hint').textContent.includes('Draw again')", "the cut-out");
  await sleep(400);
  check(await phone.eval("return document.documentElement.scrollWidth <= innerWidth && [...document.querySelectorAll('dialog .button')].at(-1).getBoundingClientRect().bottom <= innerHeight"), "the sticker maker fits the screen");
  await shot("16-new-sticker");
  await phone.click("dialog .button", "Save and send");
  await phone.until("[...document.querySelectorAll('.msg.mine:not(.sending)')].at(-1)?.querySelector('.sent-sticker img')", "the sticker to be sent"); // your stickers stay open, for the next one
  await phone.until("document.querySelectorAll('.sticker-grid > button').length === 2", "the saved sticker");
  await sleep(500);
  await shot("17-stickers");
  phone.shell("input keyevent BACK");
  await phone.until("document.querySelector('.stickers').hidden && location.hash.startsWith('#/chat/')", "the back button to close the stickers first");
  step("a sticker made from a photo, drawn with a finger, sent and saved");

  // Stickers from the keyboard: it has to know that pictures are welcome, and they go out at once.
  await phone.click(".talk-box textarea");
  for (let i = 0; i < 20 && !keyboard(); i++) await sleep(250);
  check(/contentMimeTypes=.*image\/webp/i.test(phone.shell("dumpsys input_method")), "the keyboard is told that it may send pictures");
  const sent = await phone.eval("return document.querySelectorAll('.sent-sticker').length");
  const toy = readFileSync(await ball(phone, join(state, "ready.png"), false)).toString("base64");
  await phone.eval(`window.rivetPicture("image/png", "${toy}")`);
  await phone.until(`document.querySelectorAll('.sent-sticker img').length === ${sent + 1} && !document.querySelector('.msg.sending')`, "the keyboard's sticker");
  await shot("18-keyboard-sticker");
  phone.shell("input keyevent BACK");
  await sleep(600);
  step("a sticker from the keyboard is sent as it is");
  await phone.go("/chats");
  await phone.text("You: Sticker");
  await shot("12-chats");
  const before = heard.length;
  phone.shell("input keyevent HOME");
  await hears("offline", before);
  phone.shell(`am start -W -n ${id}/.MainActivity`);
  await hears("online", before);
  step("you go offline when you leave the app, and back online when you return");

  // Android decides when the job runs, so ask for it now instead of in 15 minutes.
  const look = async () => { phone.shell(`cmd jobscheduler run -f ${id} 1`); await sleep(3000); };
  const notes = () => phone.shell("dumpsys notification --noredact").split("NotificationRecord(").slice(1).filter((n) => n.includes(`pkg=${id} `) && n.includes("Sent you a message."));
  await phone.go("/home");
  phone.shell("input keyevent HOME");
  await hears("offline", heard.lastIndexOf("online"));
  await look();
  const quiet = notes().length;
  const until = heard.length;
  friend.stdin.write("The secret word is axolotl\n");
  await hears("sent", until);
  await look();
  const [note, ...more] = notes();
  if (shots) { phone.shell("cmd statusbar expand-notifications"); await sleep(1500); await phone.shot(join(shots, "13-notification.png")); phone.shell("cmd statusbar collapse"); }
  check(!quiet && note?.includes("Bruno Demo") && !note.includes("axolotl") && !more.length, "a closed phone tells you who wrote, but not what");
  phone.shell(`am start -W -n ${id}/.MainActivity`);
  await phone.until("document.querySelector('.side .badge')?.textContent === '1'", "the number next to Chats");
  check(!notes().length, "opening Rivet clears the notification");
  await phone.go("/settings");
  await phone.click(".switch", "Notify me about new messages");
  await phone.until("localStorage.getItem('notifications') === 'off'", "notifications to be off");
  const pending = phone.shell("dumpsys jobscheduler").includes(`${id}/.NewsJob`) && /JOB #u0a\d+\/1:/.test(phone.shell(`dumpsys jobscheduler ${id}`));
  const left = JSON.parse(d1(state, ["execute", "rivet", "--json", "--command", "SELECT COUNT(*) AS n FROM notify_tokens"]))[0].results[0].n;
  check(!pending && left === 0, "switched off, the phone stops looking and the server forgets it");
  await phone.click(".switch", "Notify me about new messages");
  await phone.until("localStorage.getItem('notifications') === 'on'", "notifications to be on again");
  friend.kill();

  phone.shell("settings put system accelerometer_rotation 0; settings put system user_rotation 1");
  await phone.until("innerWidth > innerHeight", "the phone to turn");
  await phone.go("/explore/recent");
  await phone.until("document.querySelector('.post')", "posts");
  await shot("08-landscape");
  check(await phone.eval("return [...document.querySelectorAll('.side a:not([aria-hidden]), .side .new')].filter((e) => e.checkVisibility()).every((e) => { const r = e.getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight; })"), "the whole menu fits when the phone is on its side");
  phone.shell("settings put system user_rotation 0");
  await phone.until("innerWidth < innerHeight", "the phone to turn back");

  await phone.go("/clips");
  const now = "[...document.querySelectorAll('video')].map((v) => ({ playing: !v.paused && v.currentTime > 0, loaded: v.hasAttribute('src') }))";
  const only = (n) => `(() => { const v = ${now}; return v.length === 4 && v.every((x, i) => x.playing === (i === ${n})) && v.filter((x) => x.loaded).length <= 3 })()`;
  await phone.until(only(0), "the first clip (H.264)", 30000);
  await shot("06-clip");
  // A busy emulator drops a swipe now and then. Like a person would, try again
  // when nothing moved, but never accept a swipe that skips a clip.
  const place = () => phone.eval("const f = document.querySelector('.clips'); return f.scrollTop / f.clientHeight");
  const swipe = async (from, to, target) => {
    const before = await place();
    for (let tries = 0; tries < 4 && Math.abs((await place()) - before) < 0.02; tries++) {
      phone.shell(`input swipe ${size[0] / 2} ${Math.round(size[1] * from)} ${size[0] / 2} ${Math.round(size[1] * to)} 180`);
      await sleep(900);
    }
    await phone.until(only(target), `clip ${target + 1} to be the only one playing`, 30000);
    // The clip starts while it's still gliding into place.
    for (let i = 0; i < 20 && Math.abs((await place()) - target) > 0.02; i++) await sleep(150);
    if (Math.abs((await place()) - target) > 0.02) throw new Error(`A swipe stopped at ${await place()} instead of clip ${target + 1}`);
  };
  for (let n = 1; n < 4; n++) await swipe(0.7, 0.25, n);
  for (let n = 2; n >= 0; n--) await swipe(0.3, 0.75, n);
  step("clips: swiping moves one at a time and only one plays (H.264 and VP9)");
  await phone.click(".clip .clip-tap");
  await phone.until("document.querySelector('.clip').classList.contains('paused')", "pause on tap");
  await phone.click(".clip .clip-tap");
  await phone.click(".clip .sound");
  await phone.until("[...document.querySelectorAll('video')].every((v) => !v.muted) && !document.querySelector('video').paused", "sound on");
  phone.shell("input keyevent HOME");
  await sleep(1500);
check(await phone.eval("return document.hidden && [...document.querySelectorAll('video')].every((v) => v.paused)"), "tap to pause, sound, and nothing plays while the app is in the background");

  await phone.stop();
  await phone.launch();
  await phone.text(`Hello from a phone ${suffix}`);
  step("still logged in after a restart (key from Android Keystore)");

  backend.child.kill();
  await sleep(1500);
  await phone.go("/explore/recent");
  await phone.go("/home");
  await phone.text("Showing what was saved", 20000);
  await shot("07-offline");
  step("offline shows saved posts");
  backend = await start({ state, port: 8787, quiet: true });

  await phone.go("/settings");
  await phone.click(".setting .button", "Log out");
  await phone.click("dialog .danger", "Log out");
  await phone.click("[role=tab]", "Log in");
  await phone.fill("input[autocomplete=username]", uma);
  await phone.fill("input[autocomplete=current-password]", "correct horse");
  await shot("09-login");
  await phone.click("button[type=submit]", "Log in");
  await phone.text(`Hello from a phone ${suffix}`);
  step("logged out, then back in with the username and password");

  await phone.go("/settings");
  await phone.click(".setting .button", "Log out");
  await phone.click("dialog .danger", "Log out");
  await phone.click("[role=tab]", "Log in");
  await phone.click("form .link", "Use a backup file instead");
  await phone.click("button", "Choose backup file");
  await phone.tapSystem((n) => n.text.startsWith(`rivet-key-${uma}`), "the backup in Android's file window");
  await phone.until("document.querySelector('form textarea').value.length > 50", "the backup's contents");
  await phone.fill("input[type=password]", "correct horse battery");
  await phone.click("button[type=submit]", "Log in");
  await phone.text(`Hello from a phone ${suffix}`);
  step("logged out, then back in with the backup file");

  // The demo account's secret is 32 bytes of 1, so it's easy to look for.
  await phone.go("/settings");
  await phone.click(".setting .button", "Log out");
  await phone.click("dialog .danger", "Log out");
  await phone.click(".demo button", "Ada");
  await phone.text("Bruno Demo");
  const kept = phone.shell(`run-as ${id} find shared_prefs -type f`).trim();
  const leaks = phone.shell(`run-as ${id} grep -rlE 'AQEBAQEBAQEB|010101010101|1,1,1,1,1,1,1' . || true`).trim();
  check(kept && !leaks, `the key is stored, and never in readable form${leaks ? `: ${leaks}` : ""}`);

  const errors = phone.errors.filter((e) => !/update check|api\.github\.com/.test(e));
  if (errors.length) throw new Error(`The app logged errors:\n${errors.join("\n")}`);
  console.log("\nAll Android checks passed.");
} catch (error) {
  failed = true;
  console.error(error.message);
  if (shots) await phone.shot(join(shots, "failed.png")).catch(() => {});
  try { phone.shell("settings put system user_rotation 0"); } catch { /* the phone is gone */ }
} finally {
  await phone.close().catch(() => {});
  friend?.kill();
  backend?.child.kill();
  await sleep(500);
  try { rmSync(state, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 }); } catch { /* still locked; it's in the temp folder */ }
}
process.exit(failed ? 1 : 0);
