// Opens two real copies of the desktop app and has two people talk.
//   npm run test:app [-- --shots <folder>] [-- --skip-build]
// RIVET_TEST_SLOT=1 lets a second run go on at the same time.
import { existsSync, mkdtempSync, mkdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { App } from "./app-driver.mjs";
import { d1, migrate, prepare, run, start } from "./backend.mjs";
import { about, ball, photo, video } from "./samples.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
if (process.platform !== "win32") { console.log("This test needs Windows (WebView2)."); process.exit(0); }
const shots = process.argv.includes("--shots") ? process.argv[process.argv.indexOf("--shots") + 1] : null;
if (shots) mkdirSync(shots, { recursive: true });
const shot = async (app, name) => { if (shots) { await new Promise((r) => setTimeout(r, 350)); await app.shot(join(shots, `${name}.png`)); } };
const state = mkdtempSync(join(tmpdir(), "rivet-app-test-"));
const slot = Number(process.env.RIVET_TEST_SLOT ?? 0);
const port = 8798 + slot;
const api = `http://127.0.0.1:${port}`;
const exe = join(root, "target", "debug", "rivet.exe");
const told = join(state, "told.txt"); // notifications that would have been shown
const step = (text) => console.log(`  ok  ${text}`);
const check = (ok, text) => { if (!ok) throw new Error(`Failed: ${text}`); step(text); };
const suffix = Date.now().toString(36).slice(-5);
const [uma, theo] = [`uma_${suffix}`, `theo_${suffix}`];
let backend, a, b, failed = false;

const password = "correct horse";
async function signUp(app, handle) {
  await app.fill("input[autocomplete=username]", handle);
  await app.fill("input[autocomplete=new-password]", "short");
  await app.click("button[type=submit]", "Create account");
  await app.text("at least 8 characters");
  await app.fill("input[autocomplete=new-password]", password);
  await app.click(".secret button", "Show");
  await app.until("document.querySelector('.secret input').type === 'text'", "the password to show");
  await app.click("button[type=submit]", "Create account");
  await app.text("It's quiet here");
}
async function logOut(app, warning) {
  await app.go("/settings");
  await app.click(".setting .button", "Log out");
  await app.text(warning);
  await app.click("dialog .danger", "Log out");
  await app.click("[role=tab]", "Log in");
}
async function logIn(app, handle, secret) {
  await app.fill("input[autocomplete=username]", handle);
  await app.fill("input[autocomplete=current-password]", secret);
  await app.click("button[type=submit]", "Log in");
}

try {
  if (!process.argv.includes("--skip-build")) {
    const built = run(process.execPath, [join(root, "node_modules/@tauri-apps/cli/tauri.js"), "build", "--debug", "--no-bundle", "--config", "src-tauri/tauri.debug.conf.json"], { cwd: join(root, "app") });
    if (built.status !== 0) throw new Error("The app doesn't build.");
  }
  prepare();
  migrate(state);
  d1(state, ["execute", "rivet", "--file", join(root, "scripts", "seed.sql")]);
  const clip = (n, file) => `(2, 1, 'Test clip ${n}', 'https://test-videos.co.uk/vids/${file}', 'test-videos.co.uk', unixepoch() - ${1000 - n})`;
  d1(state, ["execute", "rivet", "--command", `INSERT INTO posts (author_id, kind, body, media_url, credit, created_at) VALUES ${[
    clip(1, "jellyfish/mp4/h264/360/Jellyfish_360_10s_1MB.mp4"), clip(2, "bigbuckbunny/webm/vp9/360/Big_Buck_Bunny_360_10s_1MB.webm"),
    clip(3, "bigbuckbunny/webm/vp8/360/Big_Buck_Bunny_360_10s_1MB.webm"), clip(4, "jellyfish/webm/vp9/360/Jellyfish_360_10s_1MB.webm"),
    clip(5, "bigbuckbunny/mp4/h264/360/Big_Buck_Bunny_360_10s_1MB.mp4")]}`]);
  backend = await start({ state, port, quiet: true });
  [a, b] = await Promise.all([App.open({ exe, name: `a${slot || ""}`, port: 9333 + slot * 2, api, env: { RIVET_TEST_NOTIFY: join(state, "told-a.txt") } }), App.open({ exe, name: `b${slot || ""}`, port: 9334 + slot * 2, api, env: { RIVET_TEST_NOTIFY: told } })]);

  await a.text("Create account");
  await shot(a, "01-welcome");
  // A run that broke off can leave its keys behind, and signing up would use those again.
  for (const app of [a, b]) await app.eval("await window.__TAURI_INTERNALS__.invoke('logout').catch(() => {})");
  await Promise.all([signUp(a, uma), signUp(b, theo)]);
  const who = (app) => app.eval("return document.querySelector('.side [data-me]').getAttribute('href').slice(4)");
  const [first, second] = [await who(a), await who(b)];
  check(first === uma && second === theo, `each window has its own account: ${first}, ${second}`);
  step("two people signed up with a username and password");

  await a.go("/settings");
  await a.click(".setting .button", "Save a backup file");
  await a.text("forget your password");
  await shot(a, "02-backup");

  await a.fill("dialog input[autocomplete=new-password]", "correct horse battery");
  await a.fill("dialog .field:nth-of-type(2) input", "correct horse battery");
  await a.click("dialog button[type=submit]");
  await a.text("Backup saved");
  await a.go("/home");
  step("backup file saved");

  await a.text("It's quiet here");
  await shot(a, "03-empty-home");
  await a.click(".prompt");
  await a.fill("dialog textarea", `Hello from Uma ${suffix} <img src=x onerror=alert(1)> @${theo} https://example.org/page.`);
  await shot(a, "04-compose");
  await a.click("dialog button[type=submit]", "Post");
  await a.text(`Hello from Uma ${suffix}`);
  check(await a.eval("return document.querySelectorAll('.post img').length === 0 && document.querySelectorAll('.post .body a').length === 2"), "post text is shown as text, links and mentions work");

  await b.go(`/u/${uma}`);
  await b.click(".profile .button", "Follow");
  await b.text("Following");
  await b.click(".act-reply");
  await b.fill("dialog textarea", "Hi Uma, got it!");
  await b.click("dialog button[type=submit]", "Reply");
  await b.text("Reply posted");
  await a.go(`/u/${theo}`);
  await a.click(".profile .button", "Follow back");
  await a.text("Following");
  await a.go(`/u/${uma}`);
  await a.until("document.querySelector('.act-reply span')?.textContent === '1'", "one reply on the post");
  await a.click(".post > .cover");
  await a.text("Hi Uma, got it!");
  await shot(a, "05-thread");
  await a.click(".list .act-reply");
  await a.fill("dialog textarea", "Great, replies work both ways.");
  await a.click("dialog button[type=submit]", "Reply");
  await a.text("Reply posted");
  step("both accounts follow and reply to each other");
  await a.until("document.querySelector('.branch .branch .post.nested')?.innerText.includes('replies work both ways')", "the answer right under the reply");
  await b.go("/home");
  await b.click(`.post[data-author="${uma}"] > .cover`);
  await b.until("document.querySelector('.branch.root .below .post')?.innerText.includes('replies work both ways')", "the whole conversation on one page");
  await b.until("document.querySelector('.branch.root > .post .tag')?.textContent === 'You'", "a mark on your own reply");
  step("answers sit under the reply they belong to, without opening anything");

  await b.go("/home");
  await b.text(`Hello from Uma ${suffix}`);
  await b.click(".act-like");
  await b.until("document.querySelector('.act-like[aria-pressed=true] span')?.textContent === '1'", "a like");
  await shot(b, "06-home");
  await b.go(`/u/${uma}`);
  await b.until("document.querySelector('.counts > :last-child')?.innerText.replace(/\\s+/g, '') === '1like'", "the like on the profile");
  await b.go("/home");
  await b.until("document.querySelector('.act-like')", "the feed");
  step("home feed and likes");

  await a.go(`/search?q=${theo.slice(0, 7)}`);
  await a.text(`@${theo}`);
  await a.go(`/search?q=${suffix}`);
  await a.text(`Hello from Uma ${suffix}`);
  await shot(a, "07-search");
  step("search finds people and posts");

  // The bell: what others did.
  await a.until("Number(document.querySelector('.side a[href=\"#/activity\"] .badge:not([hidden])')?.textContent) >= 3", "the number next to Activity");
  await a.go("/activity");
  await a.text("liked your post");
  await a.text("replied to your post");
  await a.text("followed you");
  await shot(a, "44-activity");
  await a.until("document.querySelector('.side a[href=\"#/activity\"] .badge').hidden", "the news to count as seen");
  check(await a.eval("return document.querySelectorAll('.event.new').length >= 3"), "what's new stays marked while you look");
  await b.go("/activity");
  await b.text("replied to your reply");
  await b.click(".event-reply .cover");
  await b.text("Great, replies work both ways.");
  step("the activity page shows likes, replies and follows, and opens them");

  await a.go(`/u/${uma}`);
  await a.click(".profile .button", "Edit profile");
  await a.fill("dialog textarea", "Testing Rivet.");
  await a.click("dialog button[type=submit]", "Save");
  await a.text("Testing Rivet.");
  await shot(a, "08-profile");
  step("profile edited");

  // They follow each other by now, so they can chat and see each other's dot.
  const dot = (who) => `document.querySelector('.slot .avatar[data-user="${who}"]')?.classList.contains("online")`;
  await a.go(`/u/${theo}`);
  await a.until(dot(theo), "the green dot of someone you follow");
  await a.text("Online");
  await shot(a, "22-online");
  await a.click(".chat-button");
  await a.text("Only the two of you can read this chat");
  await b.go("/chats");
  await b.until(`document.querySelector('.tray a[href="#/chat/${uma}"] .avatar.online')`, "a friend to start a chat with");
  step("a green dot shows who is online");

  await a.fill(".talk-box textarea", "Hey Theo! <b>hi</b>");
  await a.click(".talk-box button[type=submit]");
  await b.until("document.querySelector('.chat-row.unread .badge')?.textContent === '1'", "an unread chat");
  check(await b.eval("return !document.querySelector('.side .badge').hidden"), "a new message shows a badge");
  await a.until("document.querySelector('.stamp.mine')?.textContent.endsWith('Delivered')", "Delivered under the message");
  await shot(b, "23-chats");
  await b.click(".chat-row a");
  await b.text("Hey Theo! <b>hi</b>");
  await b.until("document.querySelector('.side .badge').hidden", "the chat to count as read");
  await a.until("document.querySelector('.stamp.mine')?.textContent.endsWith('Read')", "Read under the message");
  step("the sender sees Delivered, then Read");
  await a.until("document.querySelector('.msg.mine:not(.sending) .bubble')", "the message to be sent");
  await b.fill(".talk-box textarea", "Hi");
  await a.until("!document.querySelector('.typing').hidden", "the typing dots");
  await shot(a, "24-typing");
  await b.fill(".talk-box textarea", "Hi Uma, did you see the fog?");
  await b.key("Enter", "Enter", 13);
  await a.text("did you see the fog?");
  check(await a.eval("return document.querySelector('.typing').hidden"), "messages and typing arrive by themselves");
  for (const text of ["Yes!", "It was so pretty this morning", "\u{1F32B}\uFE0F"]) {
    await a.fill(".talk-box textarea", text);
    await a.click(".talk-box button[type=submit]");
    await b.text(text);
  }
  check(await a.eval("return document.querySelectorAll('.msg').length === 6 && new Set([...document.querySelectorAll('.lines .msg')].map((l) => l.dataset.message)).size === 5"), "no message shows twice");
  await shot(a, "25-chat");
  await shot(b, "26-chat-other-side");
  await a.eval("[...document.querySelectorAll('.msg.mine')].at(-1).querySelector('.round').click()");
  await a.click(".menu button", "Unsend");
  await b.until("document.querySelectorAll('.lines .msg').length === 4", "the message to be taken back");
  step("unsending removes a message for both");

  await b.go("/settings");
  await b.click(".switch", "Show when I'm online");
  await a.until(`!(${dot(theo)})`, "the dot to go out");
  await b.click(".switch", "Show when I'm online");
  await a.until(dot(theo), "the dot to come back");
  step("the green dot can be turned off");
  await a.go("/chats");
  await a.text("You: It was so pretty this morning");
  await b.go("/home");
  await a.go(`/chat/${theo}`);
  await a.fill(".talk-box textarea", "Are you there?");
  await a.click(".talk-box button[type=submit]");
  await b.click(".toast.letter", "Are you there?");
  await b.until("[...document.querySelectorAll('.msg')].at(-2)?.innerText.includes('Are you there?')", "the chat to open");
  step("a message pops up on other screens and opens the chat");

  // A sticker: cut out of a picture, sent, saved by the other person, and sent back.
  const last = "[...document.querySelectorAll('.lines .msg')].at(-1)";
  const picture = join(root, "website", "desktop.png");
  const toy = await ball(a, join(state, "ball.png"));
  await a.click(".talk-box .round", "Stickers");
  await a.text("Make your first sticker");
  await a.pick(".sticker-add", "New", toy);
  await a.until("document.querySelector('.cut-board')", "the picture to cut");
  const spots = "const c = document.querySelector('.sticker-preview').getContext('2d'); return [c.getImageData(1, 1, 1, 1).data[3], c.getImageData(96, 96, 1, 1).data[3]].join()";
  await a.until("!document.querySelector('.touch-up').hidden", "the app to find the ball", 30000);
  await new Promise((r) => setTimeout(r, 300));
  check((await a.eval(spots)) === "0,255", "the app finds what to cut out by itself");
  await shot(a, "30-smart-sticker");
  const middle = await a.eval("const r = document.querySelector('.cut-board').getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }");
  const rub = async () => { for (const [type, dx] of [["mousePressed", -8], ["mouseMoved", 0], ["mouseMoved", 8], ["mouseReleased", 8]]) await a.cdp("Input.dispatchMouseEvent", { type, x: middle.x + dx, y: middle.y, button: "left", buttons: 1, clickCount: 1 }); await new Promise((r) => setTimeout(r, 300)); };
  await a.eval("document.querySelector('.tick input').click()"); // without the white edge, holes can be seen through
  await rub();
  const hole = await a.eval(spots);
  await a.click(".touch-up button", "Bring back");
  await rub();
  const back = await a.eval(spots);
  await a.click(".touch-up button", "Undo");
  await new Promise((r) => setTimeout(r, 300));
  check([hole, back, await a.eval(spots)].join(" ") === "0,0 0,255 0,0", "parts can be rubbed out, brought back and undone");
  await a.eval("document.querySelector('.tick input').click()");
  await a.click(".shapes button", "Draw");
  check(await a.eval("return [...document.querySelectorAll('dialog .button')].at(-1).disabled"), "drawing needs a line first");
  const board = await a.eval("const r = document.querySelector('.cut-board').getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height }");
  const mouse = (type, x, y) => a.cdp("Input.dispatchMouseEvent", { type, x: board.x + board.w * x, y: board.y + board.h * y, button: "left", buttons: 1, clickCount: 1 });
  await mouse("mousePressed", .7, .5);
  for (let i = 1; i <= 24; i++) await mouse("mouseMoved", .5 + .2 * Math.cos((i / 24) * 6.2) * (1 + .2 * Math.sin(i)), .5 + .35 * Math.sin((i / 24) * 6.2));
  await mouse("mouseReleased", .69, .48);
  await a.until("document.querySelector('dialog .hint')?.textContent.includes('Draw again')", "the cut-out");
  await new Promise((r) => setTimeout(r, 300));
  check((await a.eval(spots)) === "0,255", "only what's inside the line is kept");
  await shot(a, "30-new-sticker");
  await a.click("dialog .button", "Save and send");
  const arrived = `${last}?.querySelector('.sent-sticker img')?.src.startsWith('data:image/webp')`;
  await a.until(`${last}?.matches('.mine:not(.sending)') && ${arrived}`, "the sticker to be sent");
  await b.until(arrived, "the sticker on the other screen");
  await shot(b, "31-sticker-in-chat");
  await b.click(".sent-sticker");
  await b.click("dialog .button", "Save to my stickers");
  await b.text("Saved to your stickers.");
  await b.until("!document.querySelector('dialog')", "the window to close");
  await b.click(".talk-box .round", "Stickers");
  await b.click(".sticker-grid button", "Send sticker");
  await a.until(`!${last}?.matches('.mine') && ${arrived}`, "the sticker to come back");
  await shot(a, "32-stickers");
  step("a sticker can be made, sent, saved and sent back");

  // A web view that can't make WebP gives PNG, and the app has to manage with that.
  await b.eval("const real = HTMLCanvasElement.prototype.toDataURL; HTMLCanvasElement.prototype.toDataURL = function () { return real.call(this, 'image/png'); }");
  await b.pick(".sticker-add", "New", picture);
  for (const shape of ["Round", "Square", "Whole"]) await b.click(".shapes button", shape);
  await b.click(".shapes button", "Square");
  await new Promise((r) => setTimeout(r, 300));
  await shot(b, "33-square-sticker");
  await b.click("dialog .button", "Save and send");
  await a.until(`${last}?.querySelector('.sent-sticker img')?.src.startsWith('data:image/png')`, "the PNG sticker");
  await b.until("document.querySelectorAll('.sticker-grid > button').length === 3", "both saved stickers");
  await b.click(".stickers header .link", "Edit");
  await b.click(".sticker-grid button", "Remove sticker");
  await b.click("dialog .button", "Remove");
  await b.until("document.querySelectorAll('.sticker-grid > button').length === 2", "the sticker to be removed");
  await b.go("/chats");
  await b.text("You: Sticker");
  step("other shapes and PNG work, and stickers can be removed");

  // A sticker from another app: it already has a see-through background.
  const readyOne = readFileSync(await ball(a, join(state, "ready.png"), false)).toString("base64");
  const count = () => JSON.parse(d1(state, ["execute", "rivet", "--json", "--command", "SELECT (SELECT COUNT(*) FROM stickers) AS made, (SELECT COUNT(*) FROM saved_stickers) AS saved"]))[0].results[0];
  await a.go(`/chat/${theo}`);
  await a.until("document.querySelectorAll('.lines .msg').length > 3 && !document.querySelector('.talk-box').hidden", "the chat");
  const [had, shown] = [count(), await a.eval("return document.querySelectorAll('.sent-sticker').length")];
  await a.eval("document.querySelector('.talk-box textarea').focus()");
  for (let n = 1; n <= 2; n++) {
    await a.eval(`window.rivetPicture("image/png", "${readyOne}")`);
    await a.until(`document.querySelectorAll('.sent-sticker img').length === ${shown + n} && !document.querySelector('.msg.sending')`, "a pasted sticker to be sent");
  }
  const has = count();
  check(has.made === had.made + 1 && has.saved === had.saved, "a sticker from the keyboard is sent as it is, and sending it again reuses it");
  await shot(a, "34-keyboard-sticker");
  await a.go("/home");
  await a.eval(`document.activeElement.blur(); window.rivetPicture("image/png", "${readyOne}")`);
  await a.text("You can send stickers in a chat.");
  await a.go("/home");
  await b.go("/home");

  // Screens you go back to are kept in memory. They have to stay right, and keep working.
  const liked = (on) => `document.querySelector('.post[data-author="${uma}"] .act-like[aria-pressed=${on}]')`;
  await b.go("/explore/recent");
  await b.until(liked(true), "a post Theo liked");
  await b.go(`/u/${uma}`);
  await b.click(".act-like");
  await b.until(liked(false), "the like taken back");
  await b.eval("history.back()");
  await b.until("location.hash.startsWith('#/explore')", "going back");
  await b.until(liked(false), "the earlier screen to know about it");
  await b.click(`.post[data-author="${uma}"] .act-like`);
  await b.until(liked(true), "the button to work after going back");
  step("buttons stay right and keep working after going back");

  // A profile picture, from choosing it to seeing it on someone else's screen.
  const face = (who) => `document.querySelector('.slot .avatar[data-user="${who}"] .photo')?.getAttribute("href")?.startsWith("data:image/jpeg")`;
  await a.go(`/u/${uma}`);
  await a.pick(".face-big .round", "Change picture", join(root, "package.json"));
  await a.text("can't be opened as a picture");
  await a.pick(".face-big .round", "Change picture", join(root, "website", "desktop.png"));
  await a.until("document.querySelector('.crop')", "the picture to place");
  await a.eval("const s = document.querySelector('.zoom input'); s.value = 2.5; s.dispatchEvent(new Event('input'))");
  const seen = () => a.eval("const c = document.querySelector('.crop'); return [...c.getContext('2d').getImageData(0, 0, c.width, c.height).data].filter((_, i) => i % 997 === 0).join()");
  const spot = await a.eval("const r = document.querySelector('.crop').getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }");
  const still = await seen();
  for (const [type, dx] of [["mousePressed", 0], ["mouseMoved", 40], ["mouseMoved", 90], ["mouseReleased", 90]])
    await a.cdp("Input.dispatchMouseEvent", { type, x: spot.x + dx, y: spot.y + dx / 2, button: "left", buttons: 1, clickCount: 1 });
  check((await seen()) !== still, "a picture can be zoomed and dragged into place");
  await shot(a, "27-place-picture");
  await a.click("dialog .button", "Save");
  await a.text("Profile picture saved.");
  await a.until(face(uma), "the new picture on the profile");
  await a.until("document.querySelectorAll('.side .avatar .photo').length === 2", "the new picture in the menu");
  await shot(a, "28-profile-picture");
  await b.go("/explore/recent");
  await b.until(face(uma), "the picture on a post");
  await b.go("/chats");
  await b.until(face(uma), "the picture in the chat list");
  await b.go("/home");
  await b.until(face(uma), "the picture in the home feed");
  await shot(b, "29-picture-in-feed");
  step("a new profile picture shows up everywhere, also for others");
  await a.click(".profile .button", "Edit profile");
  await shot(a, "30-edit-profile");
  await a.click("dialog .button", "Remove");
  await a.click("dialog .danger", "Remove");
  await a.until("!document.querySelector('.avatar .photo')", "the picture to go");
  await a.pick("dialog .button", "Change picture", join(root, "app/src-tauri/icons/128x128.png"));
  await a.click("dialog:has(.crop) .button", "Save");
  await a.until("document.querySelector('.face-edit .avatar .photo')", "another picture");
  await a.fill("dialog input:not([type=file])", "Uma Renamed");
  await a.click("dialog button[type=submit]", "Save");
  await a.until("document.querySelector('.side .account b').textContent === 'Uma Renamed'", "the new name in the menu");
  step("the picture can be removed and changed while editing the profile");

  // Hiding whom you follow.
  await b.go(`/u/${uma}`);
  await b.until(`document.querySelector('.counts a[href="#/u/${uma}/following"]')`, "a list of people Uma follows");
  await a.go("/settings");
  await a.click(".switch", "Show who I follow");
  await a.until("!document.querySelectorAll('.switch input')[2].disabled && !document.querySelectorAll('.switch input')[2].checked", "the switch to be saved");
  await shot(a, "31-settings");
  await b.go("/home");
  await b.go(`/u/${uma}`);
  await b.until("document.querySelector('.counts') && !document.querySelector('.counts a[href$=following]')", "the list of people Uma follows to be closed for others"); // the saved copy still has it for a moment
  await b.go(`/u/${uma}/following`);
  await b.text("keeps this private");
  await a.go(`/u/${uma}/following`);
  await a.text("Only you can see this list");
  await a.text(`@${theo}`);
  step("hiding whom you follow works, and you still see your own list");

  // Notifications outside the window, when Rivet is behind something else.
  const notes = () => (existsSync(told) ? readFileSync(told, "utf8").trim().split("\n").filter(Boolean) : []);
  const settle = () => new Promise((r) => setTimeout(r, 900));
  await b.go("/home");
  await b.eval("document.hasFocus = () => true");
  await a.go(`/chat/${theo}`);
  const write = async (text) => { await a.fill(".talk-box textarea", text); await a.click(".talk-box button[type=submit]"); await b.text(text); await settle(); };
  const early = notes().length;
  await write("You're looking at Rivet");
  check(notes().length === early, "no notification outside the window while you use Rivet");
  await b.eval("document.hasFocus = () => false");
  await write("You're doing something else");
  await write("One is enough");
  check(notes().length === early + 1 && notes().at(-1) === "Uma Renamed", "one notification outside the window, with only the name");
  await b.go("/settings");
  await b.click(".switch", "Notify me about new messages");
  await b.go("/home");
  await new Promise((r) => setTimeout(r, 5000));
  await a.fill(".talk-box textarea", "Quiet please");
  await a.click(".talk-box button[type=submit]");
  await b.until("Number(document.querySelector('.side .badge').textContent) > 0 && !document.querySelector('.side .badge').hidden", "the number next to Chats");
  await settle();
  check(notes().length === early + 1 && await b.eval("return !document.body.innerText.includes('Quiet please')"), "switched off, nothing pops up, but the number next to Chats stays");
  await b.go("/settings");
  await b.click(".switch", "Notify me about new messages");
  await b.go(`/chat/${uma}`);
  await b.text("Quiet please");
  await a.go("/home");
  await b.go("/home");

  // Reposts and quotes, for text.
  await b.go(`/u/${uma}`);
  await b.click(".act-repost");
  await b.click(".menu button", "Repost");
  await b.text("Reposted.");
  await b.go(`/u/${theo}`);
  await b.text(`Reposted by @${theo}`);
  await b.click(".act-repost");
  await b.click(".menu button", "Undo repost");
  await b.text("Repost removed.");
  await b.go(`/u/${theo}/replies`);
  await b.go(`/u/${theo}`);
  await b.text("No posts yet");
  await b.go(`/u/${uma}`);
  await b.click(".act-repost");
  await b.click(".menu button", "Quote");
  await b.fill("dialog textarea", "Quoting this.");
  await b.click("dialog button[type=submit]", "Post");
  await b.text("Posted.");
  await a.go("/home");
  await a.until("[...document.querySelectorAll('.post')].some((p) => p.innerText.includes('Quoting this.') && p.querySelector('.embed')?.innerText.includes('Hello from Uma'))", "the quote with its card");
  await shot(a, "12-quote");
  step("repost, undo and quote a text post");

  // Photos.
  const files = () => backend.files.names();
  const gone = async (n, what) => { for (let i = 0; i < 60 && files().length !== n; i++) await new Promise((r) => setTimeout(r, 250)); check(files().length === n, what); };
  const photos = [await photo(a, join(state, "p1.png")), await photo(a, join(state, "p2.png"), 900, 1200, .5), await photo(a, join(state, "p3.png"), 1600, 1200, 1)];
  await a.click(".side .new");
  await a.pick("dialog .round", "Add photos", join(root, "package.json"));
  await a.text("can't be opened as a picture");
  await a.pick("dialog .round", "Add photos", photos);
  await a.until("document.querySelectorAll('.added img').length === 3", "three previews");
  await a.click(".added > div:last-child .round");
  await a.until("document.querySelectorAll('.added img').length === 2", "one photo less");
  await a.pick("dialog .round", "Add photos", photos[2]);
  await a.until("document.querySelectorAll('.added img').length === 3", "three previews again");
  await a.fill("dialog textarea", `Photos by Uma ${suffix}`);
  await shot(a, "35-add-photos");
  await a.click("dialog button[type=submit]", "Post");
  await a.text("Posted.", 20000);
  check(files().length === 3 && files().every((n) => n.endsWith(".webp")) && !backend.files.refused.length, "three photos were uploaded with the post");
  await b.go("/explore/recent");
  await b.go("/home");
  const arrivedPhotos = "[...document.querySelectorAll('.photos[data-count=\"3\"] img')].filter((i) => i.naturalWidth > 0).length === 3";
  await b.until(arrivedPhotos, "Uma's photos");
  await shot(b, "36-photos");
  await b.click(".photos button:nth-child(2)");
  await b.until("document.querySelector('.place')?.textContent.startsWith('2')", "the second photo, large");
  await b.key("ArrowRight", "ArrowRight", 39);
  await b.until("document.querySelector('.place')?.textContent.startsWith('3')", "the third photo");
  await shot(b, "37-photo-viewer");
  await b.key("Escape", "Escape", 27);
  await b.until("!document.querySelector('dialog')", "the photo to close");
  step("others see the photos, and can open and turn them over");

  // Videos: one that has to be converted, and one from a phone that says where it was made.
  for (const [name, mp4] of [["Converted", false], ["Straight from a phone", true]]) {
    const film = await video(a, join(state, mp4 ? "v.mp4" : "v.webm"), { mp4, ...(mp4 ? { width: 720, height: 1280 } : { fps: 60 }) });
    await a.click(".side .new");
    await a.pick("dialog .round", "Add a video", film);
    await a.until("document.querySelector('.added.film video, .film video')", "the video's preview", 40000);
    await a.fill("dialog textarea", `${name} ${suffix}`);
    if (!mp4) await shot(a, "38-add-video");
    check(await a.eval("return document.querySelector('.places input:checked').value === 'feed'"), "a video is a normal post unless you choose Clips");
    if (!mp4) await a.click(".places label:last-child", "Clips");
    await a.click("dialog button[type=submit]", "Post");
    await a.until("!document.querySelector('dialog[open]')", "the video to be posted", 40000);
  }
  const films = files().filter((n) => n.endsWith(".mp4"));
  check(films.length === 2 && files().length === 7 && films.every((n) => !readFileSync(join(backend.files.folder, n)).includes("+52.37")), "videos are uploaded with a cover, and without the place where they were made");
  const kinds = await Promise.all(films.map((n) => about(join(backend.files.folder, n))));
  check(kinds.every((k) => k.codec === "avc" && k.width === 720 && k.height === 1280 && k.fps === 30 && k.sound), `every video becomes 720p at 30 frames a second, with sound: ${JSON.stringify(kinds)}`);
  await a.go("/home");
  await a.click(".side .new");
  await a.pick("dialog .round", "Add a video", photos[0]);
  await a.text("isn't a video");
  await a.click("dialog [aria-label=Close]");
  for (const feed of ["/home", "/explore/recent", `/u/${uma}`]) {
    await b.go(feed);
    await b.until("document.querySelector('.list')?.innerText.includes('Straight from a phone')", `the post in ${feed}`);
    check(await b.eval("return !document.querySelector('.list').innerText.includes('Converted')"), `a clip stays out of ${feed}`);
  }
  await b.calm(false);
  await b.go("/clips");
  await b.until(`document.querySelector('.clip')?.innerText.includes('Converted') && document.querySelector('.clip video').currentTime > 0`, "the uploaded video to play", 20000);
  check(await b.eval("return !document.querySelector('.clips').innerText.includes('Straight from a phone')"), "a video that's just a post stays out of Clips");
  await b.go(`/u/${uma}`);
  await b.until("[...document.querySelectorAll('.post')].some((p) => p.innerText.includes('Straight from a phone'))", "the post with the video");
  await b.eval("[...document.querySelectorAll('.post')].find((p) => p.innerText.includes('Straight from a phone')).querySelector('.clip-card .open').click()");
  await b.until("document.querySelector('.clip video')?.currentTime > 0.5", "the video by itself", 20000);
  check(await b.eval("return document.querySelectorAll('.clip').length === 1 && document.querySelector('.clip').innerText.includes('Straight from a phone')"), "tapping it shows only that video");
  await shot(b, "39-uploaded-clip");
  await b.calm(true);
  step("an uploaded video plays in Clips");

  // Your banner.
  await a.go(`/u/${uma}`);
  await a.click(".banner-box .round", "Change banner");
  await a.until("document.querySelectorAll('.look').length === 13", "the designs");
  await shot(a, "40-banners");
  await a.click(".look:nth-child(5)");
  await a.text("Banner saved.");
  await b.go(`/u/${uma}`);
  await b.until("document.querySelector('.banner-box .banner')", "the banner");
  const drawing = async (app) => (await app.eval("return document.querySelector('.banner-box .banner')?.outerHTML ?? ''")).replace(/(id="|url\(#)[^")]+/g, "$1"); // those are different on every screen
  const alike = async () => { const [mine, theirs] = [await drawing(a), await drawing(b)]; return !!mine && mine === theirs; };
  for (let i = 0; i < 40 && !await alike(); i++) await new Promise((r) => setTimeout(r, 100)); // both pages are being drawn again
  check(await b.eval("return !document.querySelector('.banner-box .round')") && await alike(), "others see the design you picked, and can't change it");
  await a.click(".banner-box .round", "Change banner");
  await a.pick("dialog .button", "Use a photo", photos[0]);
  await a.until("document.querySelector('.crop.wide')", "the photo to place");
  await a.click("dialog:has(.crop) .button", "Save");
  await a.until("document.querySelector('img.banner')?.naturalWidth === 1500", "the photo as a banner", 15000);
  await shot(a, "41-banner-photo");
  await b.go("/home");
  await b.go(`/u/${uma}`);
  await b.until("document.querySelector('img.banner')?.naturalWidth === 1500", "the photo on the other screen");
  check(files().length === 8, "a photo can be a banner");
  await a.click(".banner-box .round", "Change banner");
  await a.click(".look:nth-child(1)");
  await a.until("!document.querySelector('img.banner')", "the banner without a photo");
  await gone(7, "the old banner photo is deleted");

  await a.go(`/u/${uma}/clips`);
  await a.click(".tile");
  await a.click(".clip .act-more");
  await a.click(".menu button", "Delete");
  await a.click("dialog .danger", "Delete");
  await a.text("This post is unavailable.");
  for (const text of ["Photos by Uma", "Straight from a phone"]) {
    await a.go("/home");
    await a.go(`/u/${uma}`);
    await a.until(`[...document.querySelectorAll('.post')].some((p) => p.innerText.includes('${text}'))`, text);
    // Scrolling closes menus, so bring the post into view first.
    await a.eval(`const more = [...document.querySelectorAll('.post')].find((p) => p.innerText.includes('${text}')).querySelector('.act-more'); more.scrollIntoView({ block: 'center', behavior: 'instant' }); await new Promise((r) => setTimeout(r, 400)); more.click()`);
    await a.click(".menu button", "Delete");
    await a.click("dialog .danger", "Delete");
    await a.until("!document.querySelector('dialog[open]')", "the post to go");
  }
  await gone(0, "deleting posts deletes their files");

  // Stories: a photo with words, and a video.
  await a.go("/home");
  await a.pick(".you button", "Add story", photos[1]);
  await a.fill(".story-form input", `Story by Uma ${suffix}`);
  await a.until("document.querySelector('.story-new img')", "the photo to be ready", 20000);
  await shot(a, "45-new-story");
  await a.click(".story-form button", "Share story");
  await a.text("Your story is up for a day.", 20000);
  await a.pick(".you .plus", "", await video(a, join(state, "s.webm")));
  await a.until("document.querySelector('.story-new video')", "the video to be ready", 40000);
  await a.click(".story-form button", "Share story");
  await a.until("!document.querySelector('dialog[open]')", "the video story", 40000);
  check(files().length === 3, "stories are uploaded: a photo, and a video with its cover");
  await b.go("/chats");
  await b.go("/home");
  await b.click(`[data-story="${uma}"]:has(.ring.hot)`);
  await b.until("document.querySelector('.shot img')?.naturalWidth > 0 && document.querySelector('.story-text').textContent.startsWith('Story by Uma')", "Uma's story");
  await b.fill(".story-reply input", "Lovely morning");
  await b.until("document.querySelector('.bars b').getAnimations()[0]?.playState === 'paused'", "the story to wait while you type");
  await shot(b, "46-story");
  await b.key("Enter", "Enter", 13);
  await b.click(".story-reply button");
  await b.text("Sent to your chat.");
  await b.key("Escape", "Escape", 27);
  await b.until("!document.querySelector('dialog')", "the story to close");
  await b.click(`[data-story="${uma}"]`);
  await b.until("document.querySelector('.shot video')?.currentTime > 0", "the video story, which is next", 20000);
  await b.until("!document.querySelector('dialog[open]') && document.querySelector('[data-story] .ring.seen')", "it to end by itself, and the ring to go grey", 20000);
  step("stories play one after the other, and close at the end");
  await a.go(`/chat/${theo}`);
  await a.click(".about-story", "Answered your story");
  await a.until("document.querySelector('.shot img')?.naturalWidth > 0", "the story from the chat");
  await a.key("Escape", "Escape", 27);
  await a.until("!document.querySelector('dialog')", "the story to close");
  await a.go("/home");
  await a.click(".you button", "Your story");
  await a.until("document.querySelector('.story-views')?.innerText.includes('Seen by 1')", "how many saw it");
  await a.key("Escape", "Escape", 27);
  await a.until("!document.querySelector('dialog')", "the story to close");
  d1(state, ["execute", "rivet", "--command", "UPDATE stories SET view_count = view_count + 1"]); // while the row of faces is already there
  await a.click(".you button", "Your story");
  await a.click(".story-views", "Seen by 2");
  await a.until(`[...document.querySelectorAll('dialog')].at(-1).innerText.includes('@${theo}')`, "who saw it");
  await shot(a, "47-seen-by");
  await a.key("Escape", "Escape", 27);
  await a.click(".story-who .round", "More");
  await a.click(".menu button", "Delete story");
  await a.click("dialog .danger", "Delete");
  await a.text("Story removed.");
  await gone(2, "a deleted story takes its photo along");
  d1(state, ["execute", "rivet", "--command", "UPDATE stories SET created_at = created_at - 86401"]);
  await b.go("/chats");
  await b.go("/home");
  await b.until("document.querySelector('.you') && !document.querySelector('[data-story]')", "yesterday's story to be gone");
  step("an answer lands in the chat, you see who watched, and stories end after a day");

  // Clips: post one, and make sure only one ever plays.
  await a.calm(false);
  await a.go("/clips");
  await a.cdp("Page.setInterceptFileChooserDialog", { enabled: true }); // this opens the window for choosing a video
  await a.click(".clips-add");
  await a.click("dialog .round", "Add a link to a video");
  await a.fill("dialog input[placeholder*='video.mp4']", "https://www.tiktok.com/@someone/video/123");
  await a.click("dialog button[type=submit]", "Post");
  await a.text("That's a link to a web page, not a video file");
  await a.fill("dialog input[placeholder*='video.mp4']", "https://test-videos.co.uk/bigbuckbunny/missing.mp4");
  await a.click("dialog button[type=submit]", "Post");
  await a.text("That video couldn't be reached");
  await a.fill("dialog textarea", `Clip by Uma ${suffix}`);
  await a.fill("dialog input[placeholder*='video.mp4']", "https://test-videos.co.uk/vids/sintel/mp4/h264/360/Sintel_360_10s_1MB.mp4");
  await a.fill("dialog input[placeholder*='Who made it']", "Sintel, Blender Foundation, CC BY 3.0");
  await a.click("dialog button[type=submit]", "Post");
  await a.text("Posted in Clips.", 20000);
  await a.cdp("Page.setInterceptFileChooserDialog", { enabled: false });
  step("web pages and dead links are refused, a direct MP4 is accepted");
  const clipsNow = "[...document.querySelectorAll('video')].map((v) => ({ playing: !v.paused && v.currentTime > 0, loaded: v.hasAttribute('src'), muted: v.muted, loop: v.loop }))";
  const only = (n) => `(() => { const v = ${clipsNow}; return v.length >= 6 && v.every((x, i) => x.playing === (i === ${n})) && v.filter((x) => x.loaded).length <= 3 })()`;
  await a.until(`${clipsNow}[0]?.playing`, "the first clip to play", 20000);
  for (let n = 0; n < 5; n++) {
    await a.until(only(n), `only clip ${n + 1} playing, at most three loaded: ${JSON.stringify(await a.eval(`return ${clipsNow}`))}`, 20000);
    if (n === 0) await shot(a, "13-clip");
    if (n < 4) await a.key("ArrowDown", "ArrowDown", 40);
  }
  for (let n = 3; n >= 0; n--) { await a.key("ArrowUp", "ArrowUp", 38); await a.until(only(n), `clip ${n + 1} again`, 20000); }
  check(await a.eval(`return ${clipsNow}.every((v) => v.loop && v.muted)`), "only one clip plays at a time, distant ones unload, clips loop and start muted");
  await a.click(".clip .clip-tap", "Pause");
  await a.until("document.querySelector('.clip').classList.contains('paused')", "pause on tap");
  await a.click(".clip .clip-tap", "Play");
  await a.click(".clip .sound");
  await a.until("[...document.querySelectorAll('video')].every((v) => !v.muted)", "sound on");
  await a.click(".clip .sound");
  await a.go("/settings");
  check(await a.eval("return !document.querySelector('video')"), "tap to pause, sound button, and nothing keeps playing on other screens");
  await a.eval("history.back()");
  await a.until(`${clipsNow}[0]?.playing`, "playing again after going back");

  // In a feed, only the video that's most in view plays, without sound.
  d1(state, ["execute", "rivet", "--command", "INSERT INTO posts (author_id, kind, body, media_url, credit, created_at) SELECT author_id, 0, 'As a post', media_url, credit, unixepoch() FROM posts WHERE kind = 1 AND body LIKE 'Test clip%'"]);
  await a.go("/u/bruno");
  await a.until("document.querySelector('.post .clip-card')", "a video on a profile");
  await a.eval("document.querySelector('.post .clip-card').scrollIntoView({ block: 'center' })");
  await a.until("[...document.querySelectorAll('.post video')].filter((v) => !v.paused && v.currentTime > 0 && v.muted).length === 1", "the clip in the feed to play", 20000);
  await a.go("/explore/recent");
  await a.until("document.querySelectorAll('.post video').length > 3", "clips in Explore");
  await a.eval("document.querySelector('.post .clip-card').scrollIntoView({ block: 'center' })");
  await a.until("[...document.querySelectorAll('.post video')].filter((v) => !v.paused && v.currentTime > 0).length === 1", "one playing clip in Explore", 20000);
  await a.eval("document.querySelectorAll('.post .clip-card')[2].scrollIntoView({ block: 'center' })");
  await a.until("(() => { const v = [...document.querySelectorAll('.post video')]; return v.filter((x) => !x.paused).length === 1 && v[0].paused && !v[0].hasAttribute('src') })()", "only the clip in view to play and the first to unload");
  step("clips in a feed play one at a time, muted, and unload off screen");

  await a.go("/settings");
  await a.calm(true);
  await a.go("/clips");
  await a.until("document.querySelector('video[src]')", "a loaded clip");
  await new Promise((r) => setTimeout(r, 1500));
  const waited = await a.eval("return [...document.querySelectorAll('video')].every((v) => v.paused)");
  await a.click(".clip .clip-tap", "Play");
  await a.until(`${clipsNow}[0]?.playing`, "the clip to play after a tap", 20000);
  check(waited, "with reduced motion, clips wait for a tap");
  await a.calm(false);

  // The same repost tools on a clip.
  await b.calm(false);
  await b.go("/clips");
  await b.until("document.querySelector('.clip')?.innerText.includes('Clip by Uma')", "Uma's clip");
  await b.click(".clip .act-like");
  await b.until("document.querySelector('.clip .act-like[aria-pressed=true]')", "like on a clip");
  await b.click(".clip .act-repost");
  await b.click(".menu button", "Repost");
  await b.text("Reposted.");
  await b.click(".clip .act-reply");
  await b.text("No comments yet");
  await b.fill("dialog.comments textarea", "Lovely light.");
  await b.click("dialog.comments button[type=submit]");
  await b.until("document.querySelector('dialog.comments .post')?.innerText.includes('Lovely light.') && document.querySelector('.clip .act-reply span').textContent === '1'", "the comment and its count");
  await shot(b, "18-comments");
  await b.click("dialog.comments [aria-label=Close]");
  step("comment on a clip without leaving it");
  await b.click(".clip .act-like");
  await b.until("document.querySelector('.clip .act-like[aria-pressed=false]')", "the like taken back");
  // A double tap likes the clip and leaves it playing or paused, as it was.
  const settled = () => new Promise((r) => setTimeout(r, 700));
  await b.until("document.querySelector('.clip video').currentTime > 0 && !document.querySelector('.clip video').paused", "the clip to play", 20000);
  await b.doubleClick(".clip .clip-tap");
  await b.until("document.querySelector('.clip .act-like[aria-pressed=true]')", "a double tap to like");
  await settled();
  const played = await b.eval("return !document.querySelector('.clip video').paused");
  await b.click(".clip .act-like");
  await b.until("document.querySelector('.clip .act-like[aria-pressed=false]')", "the like taken back again");
  await b.click(".clip .clip-tap", "Pause");
  await b.until("document.querySelector('.clip').classList.contains('paused')", "pause");
  await settled();
  await b.doubleClick(".clip .clip-tap");
  await b.until("document.querySelector('.clip .act-like[aria-pressed=true]')", "a double tap to like a paused clip");
  await settled();
  check(played && await b.eval("return document.querySelector('.clip video').paused && document.querySelector('.clip').classList.contains('paused')"), "double tap likes a clip and leaves it playing or paused");
  await b.click(".clip .act-repost");
  await b.click(".menu button", "Quote");
  await b.fill("dialog textarea", "What a scene.");
  await b.click("dialog button[type=submit]", "Post");
  await b.text("Posted.");
  await b.go(`/u/${theo}`);
  await b.until("document.querySelectorAll('.post .clip-card').length === 2 && document.body.innerText.includes('Reposted by @')", "the repost and the quote of the clip");
  await shot(b, "14-clip-repost");
  await a.go(`/u/${uma}/clips`);
  await a.click(".tile");
  await a.click(".clip .act-more");
  await a.click(".menu button", "Delete");
  await a.click("dialog .danger", "Delete");
  await a.text("This post is unavailable.");
  await b.go("/explore/recent");
  await b.go(`/u/${theo}`);
  await b.until("document.querySelectorAll('.post .unavailable').length === 2", "both show the original as unavailable");
  await shot(b, "15-unavailable");
  step("repost and quote a clip; deleting it shows 'unavailable' in both");

  // The key survives a restart, and the last feed is readable without a server.
  await b.stop();
  await b.launch();
  await b.text(`Hello from Uma ${suffix}`);
  step("still logged in after a restart");
  backend.child.kill();
  await new Promise((r) => setTimeout(r, 1500));
  await b.go("/home");
  await b.text("Showing what was saved");
  await shot(b, "09-offline");
  await b.go(`/chat/${uma}`);
  await b.text("did you see the fog?");
  await b.go("/u/bruno");
  await b.text("You're offline");
  step("offline shows saved posts, or a clear message");
  backend = await start({ state, port, quiet: true });
  await b.click(".state .button", "Try again");
  await b.until("document.querySelector('.post')", "posts after reconnecting");
  step("recovers when the server is back");

  // Uma's account on the second device: with the password, then with the backup file.
  await logOut(b, "and your password to log in again");
  await shot(b, "19-login");
  await logIn(b, uma, "wrong horse");
  await b.text("Wrong username or password");
  await logIn(b, uma.toUpperCase(), password);
  await b.text(`@${uma}`);
  step("the password logs in on another device, a wrong one doesn't");

  await b.go("/settings");
  await b.click(".setting .button", "Change password");
  await b.text("already logged in stay logged in");
  await b.fill("dialog input[autocomplete=new-password]", "battery staple");
  await shot(b, "20-change-password");
  await b.click("dialog button[type=submit]", "Save password");
  await b.text("Password saved");
  await logOut(b, "and your password to log in again");
  await logIn(b, uma, password);
  await b.text("Wrong username or password");
  await logIn(b, uma, "battery staple");
  await b.text(`@${uma}`);
  step("after changing the password only the new one works");

  // Like someone who comes from v0.1.0, the demo accounts have no password.
  await logOut(b, "and your password to log in again");
  await b.click(".demo button", "Ada");
  await b.text("Bruno Demo");
  await b.go("/u/ada");
  await b.text("Set a password, so you can");
  await shot(b, "21-no-password");
  await logOut(b, "this account will be lost for good");
  await logIn(b, "ada", password);
  await b.text("no password yet");
  await b.click(".demo button", "Ada");
  await b.text("Bruno Demo");
  await b.go("/u/ada");
  await b.click(".note button", "Set a password");
  await b.fill("dialog input[autocomplete=new-password]", password);
  await b.click("dialog button[type=submit]", "Save password");
  await b.text("Password saved");
  await b.until("!document.querySelector('.note')", "the reminder to go away");
  await logOut(b, "and your password to log in again");
  await logIn(b, "ada", password);
  await b.text("Bruno Demo");
  step("an account without a password is asked to set one");

  await logOut(b, "and your password to log in again");
  await b.click("form .link", "Use a backup file instead");
  b.backup = a.backup;
  await b.eval(`document.querySelector("form textarea").value = ${JSON.stringify((await import("node:fs")).readFileSync(a.backup, "utf8"))}`);
  await b.fill("input[type=password]", "wrong passphrase");
  await b.click("button[type=submit]", "Log in");
  await b.text("Wrong passphrase");
  await b.fill("input[type=password]", "correct horse battery");
  await b.click("button[type=submit]", "Log in");
  await b.text(`@${uma}`);
  step("the backup logs in on another device, a wrong passphrase doesn't");

  await a.go("/home");
  // A link must show where it really goes.
  await a.click(".new");
  await a.fill("dialog textarea", `Links ${suffix}: https://bank.example@evil.example/x https://\u0430pple.example/y`);
  await a.click("dialog button[type=submit]", "Post");
  await a.text(`Links ${suffix}`);
  check(await a.eval("const l = [...document.querySelector('.post .body').querySelectorAll('a')]; return l.length === 1 && l[0].textContent.startsWith('xn--')"), "links can't pretend to lead somewhere else");

  // Only Rivet itself may fill the window.
  await a.eval("setTimeout(() => { location.href = 'https://example.org/'; }, 0)");
  await new Promise((r) => setTimeout(r, 1500));
  check(await a.eval("return document.title.endsWith('Rivet') && !!document.querySelector('.shell')"), "other websites can't replace the app");

  await a.go("/settings");
  await a.text("Log out");
  await a.eval("document.activeElement?.blur()");
  await a.key("/", "Slash", 191);
  await a.until("location.hash.startsWith('#/explore') && document.activeElement?.closest('.search')", "the search box after pressing /");
  step("the / key opens search");

  // Uma reports Theo's reply, and a moderator deals with it.
  await a.go(`/u/${theo}/replies`);
  await a.click(".act-more");
  await a.click(".menu button", "Report");
  await a.fill("dialog textarea", `Please check ${suffix}`);
  await a.click("dialog button[type=submit]", "Send report");
  await a.text("Report sent.");
  await b.go("/settings");
  await b.click(".setting .button", "Log out");
  await b.click("dialog .danger", "Log out");
  await b.click(".demo button", "Moderator");
  await b.text("@mod_demo");
  await b.go("/moderation");
  await b.text(`Please check ${suffix}`);
  await shot(b, "17-moderation");
  await b.click(".report .button", "Remove post");
  await b.text("Post removed.");
  await b.text("All clear");
  // A new username, which Uma has to agree to.
  const renamed = `${uma}2`;
  await b.go(`/u/${uma}`);
  await b.click(".profile .round", "More");
  await b.click(".menu button", "Change username");
  await b.fill("dialog input", theo);
  await b.click("dialog button[type=submit]", "Ask them");
  await b.text("already taken");
  await b.fill("dialog input", renamed);
  await shot(b, "42-suggest-username");
  await b.click("dialog button[type=submit]", "Ask them");
  await b.text(`Asked to become @${renamed}`);
  await a.until("document.querySelector('dialog.rename')", "the question about the username");
  await a.fill("dialog.rename input", "wrong horse");
  await a.click("dialog.rename button[type=submit]", "Change to");
  await a.text("That isn't your password");
  await shot(a, "43-new-username");
  await a.click("dialog.rename .button", "Keep @");
  await a.text("Your username stays the same.");
  await b.go("/home");
  await b.go(`/u/${uma}`);
  await b.until("document.querySelector('.profile') && !document.querySelector('.profile').innerText.includes('Asked')", "the declined question to go");
  await b.click(".profile .round", "More");
  await b.click(".menu button", "Change username");
  await b.fill("dialog input", renamed);
  await b.click("dialog button[type=submit]", "Ask them");
  await a.until("document.querySelector('dialog.rename')", "the question again");
  await a.fill("dialog.rename input", "battery staple");
  await a.click("dialog.rename button[type=submit]", "Change to");
  await a.text(`You're @${renamed} now`, 20000);
  await a.go(`/u/${renamed}`);
  await a.text("Edit profile");
  await logOut(a, "and your password to log in again");
  await logIn(a, renamed, "battery staple");
  await a.until(`document.querySelector('.account')?.innerText.includes('@${renamed}')`, "the new username");
  await b.go(`/u/${uma}`);
  await b.until("!document.querySelector('.profile') && document.querySelector('.state')", "nobody under the old username");
  step("a username changes only when its owner agrees, and the same password goes with it");

  await b.go(`/u/${theo}`);
  await b.click(".profile .round", "More");
  await b.click(".menu button", "Suspend account");
  await b.text("Account suspended");
  check(await b.eval("return document.querySelector('.profile h2').textContent === 'Suspended account'"), "a moderator sees the report, removes the post and suspends the account");

  for (const extra of (process.env.RIVET_EXTRA_STEPS ?? "").split(",").filter(Boolean)) await (await import(extra)).default({ a, b, api, step, check, shot, uma, theo, suffix });

  if (shots) {
    await a.size(390, 800, true);
    await a.go("/explore/recent"); await a.until("document.querySelector('.post')"); await shot(a, "10-mobile-explore");
    await a.go("/clips"); await a.until(`${clipsNow}[0]?.playing`, "mobile clip", 20000); await shot(a, "16-mobile-clip");
    await a.go("/settings"); await shot(a, "11-mobile-settings");
  }
  // Leave nothing in this computer's keychain.
  for (const app of [a, b]) { await app.go("/settings"); await app.click(".setting .button", "Log out"); await app.click("dialog .danger", "Log out"); await app.text("Create account"); }
  step("logged out, keys removed from the keychain");
  const errors = [...a.errors, ...b.errors].filter((e) => !/ERR_CONNECTION_REFUSED|update check/.test(e));
  if (errors.length) throw new Error(`The app logged errors:\n${errors.join("\n")}`);
  console.log("\nAll desktop checks passed.");
} catch (error) {
  failed = true;
  console.error(`\n${error.message}`);
  for (const app of [a, b]) if (app?.errors.length) console.error(app.errors.slice(-8).join("\n"));
} finally {
  await Promise.allSettled([a?.close(), b?.close()]);
  backend?.child.kill();
  await new Promise((r) => setTimeout(r, 500));
  try { rmSync(state, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 }); } catch { /* in the temp folder */ }
}
process.exit(failed ? 1 : 0);
