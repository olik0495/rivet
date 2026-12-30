// Stories: the row of faces, looking at them full screen, and adding one.
import { asError, fileDrop, read, saved, sendMessage, shareStory, write } from "./api";
import { dialog, menu, report, confirm, type MenuItem } from "./dialogs";
import { busy, h, icon, toast } from "./dom";
import { choose, hand, preparePhoto, prepareVideo, type Picture, type Video } from "./files";
import { avatar, number, time } from "./format";
import { pagedList } from "./list";
import { player, state } from "./state";
import type { Page, Stories, Story, User } from "./types";

const DAY = 86_400;
const PHOTO_SECONDS = 6;
const MAX_VIDEO_SECONDS = 60;

/** Everyone you follow who has one, and you. */
let people: Stories[] = [];
const alive = (all: Stories[]) => all.map((p) => ({ ...p, items: p.items.filter((s) => s.created_at > Date.now() / 1000 - DAY) })).filter((p) => p.items.length);
const fresh = (p: Stories) => p.items.some((s) => !s.seen);
const isMe = (user: User) => user.handle === state.me?.handle;
const seenBy = (story: Story) => story.views ? `Seen by ${number(story.views)}` : "Nobody has seen it yet";
const tell = () => document.dispatchEvent(new CustomEvent("rivet:stories"));

export async function refreshStories(): Promise<void> {
  if (!people.length) await saved<Page<Stories>>({ kind: "stories" }).then((old) => { if (old && !people.length) { people = alive(old.items); tell(); } }, () => {});
  try {
    people = alive((await read<Page<Stories>>({ kind: "stories" })).data.items);
    tell();
  } catch { /* what was there stays */ }
}
export const forgetStories = () => { people = []; };

/** You, then new stories, then the ones you've seen, then whoever posted lately. */
export function drawTray(row: HTMLElement, lately: User[]): void {
  people = alive(people);
  const mine = people.find((p) => isMe(p.user));
  const others = people.filter((p) => !isMe(p.user)).sort((a, b) => Number(fresh(b)) - Number(fresh(a)));
  const known = new Set([state.me!.handle, ...others.map((p) => p.user.handle)]);
  const you = h("div", { class: "you" },
    h("button", { "aria-label": mine ? "Your story" : "Add a story", onclick: (e: Event) => (mine ? openStories([mine], 0, e.currentTarget as HTMLElement) : addStory()) },
      h("div", { class: mine ? "ring seen" : "ring" }, avatar(state.me!)), h("span", null, mine ? "Your story" : "Add story")),
    h("button", { class: "plus", "aria-label": mine ? "Add another story" : "Add", tabindex: mine ? 0 : -1, onclick: () => addStory() }, icon("compose")));
  row.replaceChildren(you,
    ...others.map((p, i) => h("button", { "data-story": p.user.handle, "aria-label": `Story by ${p.user.display_name}${fresh(p) ? ", new" : ""}`, onclick: (e: Event) => openStories(others, i, e.currentTarget as HTMLElement) },
      h("div", { class: fresh(p) ? "ring hot" : "ring seen" }, avatar(p.user)), h("span", null, p.user.handle))),
    ...lately.filter((u) => !known.has(u.handle)).slice(0, 20).map((u) =>
      h("a", { href: `#/u/${u.handle}`, "aria-label": `@${u.handle}` }, h("div", { class: "ring none" }, avatar(u)), h("span", null, u.handle))));
}

/** Puts a ring around the face on a profile when there's a story to open. */
export function ringFor(user: User, face: HTMLElement): void {
  read<Page<Stories>>({ kind: "stories_of", handle: user.handle }).then(({ data }) => {
    const [found] = alive(data.items);
    if (!found) return;
    face.classList.add("has-story");
    face.classList.toggle("hot", fresh(found));
    face.prepend(h("button", { class: "open-story", "aria-label": `Story by ${user.display_name}`, onclick: () => { openStories([found], 0, face); face.classList.remove("hot"); } }));
  }, () => {});
}

const REACTIONS = ["❤️", "😂", "😮", "😢", "🔥", "👏"];

export function openStories(list: Stories[], at: number, from?: HTMLElement): void {
  let person = at;
  let n = Math.max(0, list[at]!.items.findIndex((s) => !s.seen));
  let playing: Animation | null = null;
  let video: HTMLVideoElement | null = null;
  let held = false;
  let run = 0; // which story is on, for answers that come late
  const seen = new Set<number>();

  const bars = h("div", { class: "bars", "aria-hidden": "true" });
  const who = h("div", { class: "story-who" });
  const stage = h("div", { class: "story-media" });
  const foot = h("div", { class: "story-foot" });
  const screen = h("div", { class: "story-screen" }, stage,
    // Fingers and mice are followed below. These are for screen readers.
    ...([[-1, "Previous"], [1, "Next"]] as const).map(([by, label]) => h("button", { class: "sr", "aria-label": label, tabindex: -1, onclick: () => step(by) })),
    h("div", { class: "story-top" }, bars, who));
  const el = dialog("Stories", h("div", { class: "story-frame" }, screen, foot), { kind: "story", onclose: () => { playing?.cancel(); video?.pause(); clearInterval(watcher); document.removeEventListener("rivet:stories", count); reportSeen(); } });
  if (from) {
    // It grows out of the face that was tapped.
    const a = from.getBoundingClientRect();
    el.style.transformOrigin = `${a.left + a.width / 2}px ${a.top + a.height / 2}px`;
  }

  const story = (): Story => list[person]!.items[n]!;
  function reportSeen(): void {
    if (!seen.size) return;
    const ids = [...seen];
    seen.clear();
    for (const p of [...people, ...list]) for (const s of p.items) if (ids.includes(s.id)) s.seen = true;
    tell();
    write({ kind: "seen_stories", ids }).catch(() => {});
  }

  /** Someone may have looked at yours since the row of faces was loaded. */
  function count(): void {
    const known = new Map(people.flatMap((p) => p.items).map((s) => [s.id, s.views]));
    for (const p of list) if (isMe(p.user)) for (const s of p.items) s.views = known.get(s.id) ?? s.views;
    const now = list[person]?.items[n];
    const views = foot.querySelector(".story-views span");
    if (now && views) views.textContent = seenBy(now);
  }

  function step(by: number): void {
    if (n + by >= 0 && n + by < list[person]!.items.length) n += by;
    else if (list[person + by]) { person += by; n = by < 0 ? list[person]!.items.length - 1 : Math.max(0, list[person]!.items.findIndex((s) => !s.seen)); }
    else if (by > 0) { el.close(); return; }
    show(by);
  }

  /** Something else has the screen, or the user holds it. */
  const busyElsewhere = () => held || document.hidden || !!document.querySelector(".menu") || [...document.querySelectorAll("dialog[open]")].at(-1) !== el || !!document.activeElement?.closest(".story-reply input");
  const sync = () => {
    if (!playing) return;
    const stop = busyElsewhere() || (!!video && video.readyState < 3);
    if (stop && playing.playState === "running") playing.pause();
    if (!stop && playing.playState === "paused") playing.play();
    if (video && busyElsewhere() !== video.paused) { if (video.paused) void video.play().catch(() => {}); else video.pause(); }
    screen.classList.toggle("held", held);
  };
  const watcher = setInterval(sync, 150);

  function show(by = 0): void {
    const mine = ++run;
    const now = story();
    const { user } = list[person]!;
    playing?.cancel();
    playing = null;
    video?.pause();
    video = null;
    bars.replaceChildren(...list[person]!.items.map((_, i) => h("i", { class: i < n ? "full" : null }, h("b"))));
    const sound = h("button", { class: "round", onclick: () => { player.muted = !player.muted; loud(); } });
    const loud = () => { if (video) video.muted = player.muted; sound.replaceChildren(icon(player.muted ? "muted" : "sound")); sound.setAttribute("aria-label", player.muted ? "Turn sound on" : "Turn sound off"); };
    const more = h("button", { class: "round", "aria-label": "More", onclick: () => options(more, now, user) }, icon("more"));
    who.replaceChildren(avatar(user), h("a", { class: "name", href: `#/u/${user.handle}` }, user.display_name), time(now.created_at), h("span", { class: "grow" }), now.video ? sound : "", more,
      h("button", { class: "round", "aria-label": "Close", onclick: () => el.close() }, icon("close")));
    const start = (seconds: number) => {
      if (mine !== run || playing) return;
      playing = bars.children[n]!.firstElementChild!.animate([{ transform: "scaleX(0)" }, { transform: "scaleX(1)" }], { duration: seconds * 1000, fill: "forwards" });
      playing.onfinish = () => { if (mine === run) step(1); };
      if (!now.seen) seen.add(now.id);
      now.seen = true;
      if (seen.size > 9) reportSeen();
      sync();
      ahead();
    };
    const broken = () => { if (mine !== run) return; stage.append(h("p", { class: "story-broken" }, "This story can't be loaded.")); start(2); };
    const back = h("div", { class: "story-back" });
    if (now.cover ?? (!now.video && now.url)) back.style.backgroundImage = `url(${JSON.stringify(now.cover ?? now.url)})`;
    let media: HTMLElement;
    if (now.video) {
      const film = video = h("video", { playsInline: true, muted: player.muted, preload: "auto", disablepictureinpicture: true, "aria-label": `Story by ${user.display_name}` });
      if (now.cover) film.poster = now.cover;
      film.addEventListener("playing", () => start(Math.min(film.duration || MAX_VIDEO_SECONDS, MAX_VIDEO_SECONDS + 5)));
      film.addEventListener("error", broken);
      film.src = now.url;
      film.play().catch(() => { film.muted = player.muted = true; loud(); void film.play().catch(() => {}); });
      media = film;
    } else {
      const img = h("img", { alt: `Story by ${user.display_name}`, referrerpolicy: "no-referrer", draggable: "false" });
      img.addEventListener("load", () => start(PHOTO_SECONDS));
      img.addEventListener("error", broken);
      img.src = now.url;
      media = img;
    }
    loud();
    const words = now.text ? h("p", { class: "story-text" }, now.text) : null;
    if (words) words.style.top = `${now.place}%`;
    const shot = h("div", { class: "shot" }, back, media, words);
    stage.dataset.way = by < 0 ? "back" : by > 0 ? "on" : "";
    stage.replaceChildren(shot);
    drawFoot(now, user);
  }

  /** The next picture is already there when it's needed. */
  function ahead(): void {
    const next = list[person]!.items[n + 1] ?? list[person + 1]?.items[0];
    if (next && !next.video) new Image().src = next.url;
  }

  function drawFoot(now: Story, user: User): void {
    if (isMe(user)) {
      foot.replaceChildren(h("button", { class: "story-views", onclick: () => viewers(now) }, icon("eye"), h("span", null, seenBy(now))),
        h("button", { class: "button quiet", onclick: () => { el.close(); addStory(); } }, icon("compose"), "Add another"));
      return;
    }
    if (!list[person]!.can_chat) { foot.replaceChildren(h("p", { class: "hint" }, "You can answer when you follow each other.")); return; }
    const text = h("input", { type: "text", maxlength: 1000, placeholder: `Reply to ${user.display_name}`, "aria-label": `Reply to @${user.handle}`, autocomplete: "off", enterkeyhint: "send" });
    const send = async (words: string) => {
      text.value = "";
      text.blur();
      try { await sendMessage(user.handle, { text: words, story: now.id }); toast("Sent to your chat."); }
      catch (e) { text.value = words; toast(asError(e).message); }
    };
    foot.replaceChildren(h("form", { class: "story-reply", onsubmit: (e: Event) => { e.preventDefault(); if (text.value.trim()) void send(text.value); } }, text,
      h("button", { class: "button", type: "submit", "aria-label": "Send" }, icon("send"))),
      h("div", { class: "reactions" }, REACTIONS.map((r) => h("button", { type: "button", "aria-label": `React with ${r}`, onclick: busy(async (e) => {
        const b = e.currentTarget as HTMLElement;
        b.classList.remove("sent"); requestAnimationFrame(() => b.classList.add("sent"));
        await send(r);
      }) }, r))));
  }

  function options(anchor: HTMLElement, now: Story, user: User): void {
    const items: MenuItem[] = [];
    const gone = () => {
      for (const p of [...people, ...list]) p.items = p.items.filter((s) => s.id !== now.id);
      people = people.filter((p) => p.items.length);
      el.close();
      tell();
      toast("Story removed.");
    };
    if (isMe(user)) items.push({ label: "Delete story", danger: true, run: () => confirm("Delete this story?", "It disappears for everyone.", "Delete", async () => { await write({ kind: "delete_story", id: now.id }); gone(); }) });
    else {
      items.push({ label: "Report", run: () => report({ handle: user.handle }) });
      if (state.me?.is_admin) items.push({ label: "Remove as moderator", danger: true, run: () => confirm("Remove this story?", "It will be removed for everyone and logged.", "Remove", async () => { await write({ kind: "remove_story", id: now.id }); gone(); }) });
    }
    menu(anchor, items);
  }

  // Tap to move on, hold to pause, pull down to close, sideways for the next person.
  let down: { x: number; y: number; t: number } | null = null;
  screen.addEventListener("pointerdown", (e) => {
    if ((e.target as Element).closest(".story-top")) return;
    down = { x: e.clientX, y: e.clientY, t: Date.now() };
    held = true;
    (document.activeElement as HTMLElement | null)?.blur();
    sync();
  });
  screen.addEventListener("pointermove", (e) => {
    if (!down) return;
    const dy = e.clientY - down.y;
    if (dy > 0 && dy > Math.abs(e.clientX - down.x)) { el.classList.add("pulled"); el.style.transform = `translateY(${dy}px) scale(${1 - Math.min(dy, 400) / 2400})`; }
  });
  const up = (e: PointerEvent) => {
    if (!down) return;
    const { x, y, t } = down;
    const [dx, dy, quick] = [e.clientX - x, e.clientY - y, Date.now() - t < 260];
    down = null;
    held = false;
    el.classList.remove("pulled");
    if (e.type === "pointerup" && dy > 110 && dy > Math.abs(dx)) { el.close(); return; }
    el.style.transform = "";
    if (e.type !== "pointerup") return;
    if (Math.abs(dx) > 60 && Math.abs(dx) > Math.abs(dy)) {
      const to = person + (dx < 0 ? 1 : -1);
      if (list[to]) { person = to; n = Math.max(0, list[to]!.items.findIndex((s) => !s.seen)); show(dx < 0 ? 1 : -1); } else if (dx < 0) el.close();
    } else if (quick && Math.abs(dx) < 12 && Math.abs(dy) < 12) step((e.clientX - screen.getBoundingClientRect().left) / screen.clientWidth < .33 ? -1 : 1);
  };
  screen.addEventListener("pointerup", up);
  screen.addEventListener("pointercancel", up);
  el.addEventListener("focusin", sync);
  el.addEventListener("keydown", (e) => {
    if ((e.target as Element).closest("input")) return;
    if (e.key === "ArrowRight") step(1); else if (e.key === "ArrowLeft") step(-1); else if (e.key === " ") { held = !held; sync(); } else return;
    e.preventDefault();
  });
  show();
  if (list.some((p) => isMe(p.user))) { document.addEventListener("rivet:stories", count); void refreshStories(); }
}

function viewers(story: Story): void {
  const list = pagedList<User>({ request: (cursor) => ({ kind: "viewers", id: story.id, cursor }), empty: () => h("p", { class: "hint pad" }, "Nobody yet."),
    draw: (u) => h("div", { class: "user" }, avatar(u), h("div", null, h("a", { class: "name stretched", href: `#/u/${u.handle}` }, u.display_name), h("span", { class: "handle" }, `@${u.handle}`))) });
  dialog("Seen by", list);
}

/** Pick a photo or a video, put words on it, share. */
export function addStory(): void {
  choose("image/*,video/*", false, ([file]) => void prepare(file!));
}

function prepare(file: File): void {
  const isVideo = file.type.startsWith("video/");
  let ready: { photo: Picture } | { film: Video } | null = null;
  let sending: number[] | null = null;
  let look = "";
  let place = 78;
  const stop = new AbortController();
  const preview = h("div", { class: "story-new" });
  const words = h("p", { class: "story-text", hidden: true });
  const text = h("input", { type: "text", maxlength: 120, placeholder: "Add words (optional)", "aria-label": "Words on your story", autocomplete: "off" });
  const bar = h("progress", { max: 1, value: 0 });
  const doing = h("div", { class: "doing", role: "status" }, h("span"), bar);
  const work = (label: string, part = 0) => { doing.hidden = !label; doing.firstElementChild!.textContent = label; bar.value = part; };
  const error = h("p", { class: "error", role: "alert" });
  const share = h("button", { class: "button", type: "submit", disabled: true }, "Share story");
  text.addEventListener("input", () => { words.hidden = !text.value.trim(); words.textContent = text.value; });
  words.style.top = `${place}%`;
  words.addEventListener("pointerdown", (e) => { words.setPointerCapture(e.pointerId); e.preventDefault(); });
  words.addEventListener("pointermove", (e) => {
    if (!words.hasPointerCapture(e.pointerId)) return;
    const box = preview.getBoundingClientRect();
    place = Math.round(Math.max(8, Math.min(90, ((e.clientY - box.top) / box.height) * 100)));
    words.style.top = `${place}%`;
  });
  const el = dialog("New story", h("form", { class: "story-form", onsubmit: async (e: Event) => {
    e.preventDefault();
    if (share.disabled || !ready) return;
    share.disabled = true;
    error.textContent = "";
    sending = [];
    work("Uploading…");
    try {
      const take = async (blob: Blob) => { const id = await hand(blob); sending!.push(id); return id; };
      const media = "photo" in ready ? { photo: await take(ready.photo.blob), video: null }
        : { photo: null, video: { id: await take(ready.film.blob), cover: ready.film.cover ? await take(ready.film.cover.blob) : null } };
      await shareStory({ ...media, text: text.value, place }, (part) => work(part < 1 ? "Uploading…" : "Almost there…", part));
      el.close();
      toast("Your story is up for a day.");
      void refreshStories();
    } catch (err) { error.textContent = asError(err).message; share.disabled = false; }
    if (sending?.length) void fileDrop(sending);
    sending = null;
    work("");
  } }, preview, text, h("p", { class: "hint" }, "Everyone who follows you sees it for 24 hours. Drag the words up or down."), doing, error, h("div", { class: "row end" }, share)),
    { onclose: () => { stop.abort(); if (sending?.length) void fileDrop(sending); if (look) URL.revokeObjectURL(look); } });

  work(isVideo ? "Getting your video ready…" : "Getting your photo ready…");
  (isVideo ? prepareVideo(file, (part) => work("Getting your video ready…", part), stop.signal, MAX_VIDEO_SECONDS).then((film) => { ready = { film }; look = URL.createObjectURL(film.blob); preview.replaceChildren(h("video", { src: look, muted: true, loop: true, playsInline: true, autoplay: true }), words); })
    : preparePhoto(file).then((photo) => { ready = { photo }; look = URL.createObjectURL(photo.blob); preview.replaceChildren(h("img", { src: look, alt: "Your story" }), words); }))
    .then(() => { share.disabled = false; }, (e) => { if (!stop.signal.aborted) error.textContent = asError(e).message; })
    .finally(() => work(""));
}
