import { asError, write } from "../api";
import { changePassword, confirm, dialog, field, menu, report, type MenuItem } from "../dialogs";
import { busy, h, icon, toast } from "../dom";
import { choosePicture, updateMe } from "../face";
import { banner, changeBanner } from "../banner";
import { avatar, number, rich } from "../format";
import { empty, loader, pagedList, type List } from "../list";
import { forget } from "../live";
import { block } from "../post";
import { back, refresh, type View } from "../router";
import { state } from "../state";
import { ringFor } from "../stories";
import type { Me, Profile, Tab, Toggled, User } from "../types";
import { clipGrid, postList, tabs, userRow } from "./feeds";

const joined = new Intl.DateTimeFormat("en", { month: "long", year: "numeric" });
const header = (title: string, extra?: HTMLElement) => h("header", { class: "bar" },
  h("button", { class: "round", "aria-label": "Back", onclick: back }, icon("back")), h("h1", null, title), extra);

function editProfile(): void {
  const me = state.me!;
  const name = h("input", { value: me.display_name, maxlength: 40, required: true });
  const bio = h("textarea", { rows: 4, maxlength: 160 }, me.bio);
  const error = h("p", { class: "error", role: "alert" });
  const take = h("button", { class: "button quiet", type: "button", onclick: () => confirm("Remove your picture?", "People will see your letter instead.", "Remove", async () => {
    await write({ kind: "remove_picture" });
    updateMe({ picture: null });
    take.hidden = true;
  }) }, "Remove");
  take.hidden = !me.picture;
  const face = h("div", { class: "face-edit" }, avatar(me), h("button", { class: "button quiet", type: "button", onclick: () => choosePicture(() => { take.hidden = false; }) }, "Change picture"), take);
  const el = dialog("Edit profile", h("form", {
    onsubmit: async (e: Event) => {
      e.preventDefault();
      try {
        updateMe(await write<Me>({ kind: "edit_profile", profile: { display_name: name.value, bio: bio.value } }));
        el.close(); refresh();
      } catch (err) { error.textContent = asError(err).message; }
    },
  }, face, field("Name", name), field("Bio", bio, "Up to 160 characters."), error, h("div", { class: "row end" }, h("button", { class: "button", type: "submit" }, "Save"))));
}

function followButton(profile: Profile, followers: HTMLElement): HTMLElement[] {
  const chat = h("a", { class: "round chat-button", href: `#/chat/${profile.handle}`, "aria-label": "Chat", title: "Chat" }, icon("chats"));
  const button = h("button", { class: "button", onclick: busy(async () => {
    try {
      const result = await write<Toggled>({ kind: "follow", handle: profile.handle, on: !profile.viewer_follows });
      profile.viewer_follows = result.active;
      followers.textContent = number(result.count);
      followers.nextSibling!.textContent = result.count === 1 ? " follower" : " followers";
      if (!result.active) forget(profile.handle);
      button.classList.add("bump");
      setTimeout(() => button.classList.remove("bump"), 400);
      draw();
    } catch (e) { toast(asError(e).message); }
  }) });
  const draw = () => {
    button.textContent = profile.viewer_follows ? "Following" : profile.follows_viewer ? "Follow back" : "Follow";
    button.classList.toggle("quiet", profile.viewer_follows);
    button.setAttribute("aria-pressed", String(profile.viewer_follows));
    chat.hidden = !(profile.viewer_follows && profile.follows_viewer);
  };
  draw();
  return [chat, button];
}

/** For moderators. The change only happens once the owner agrees. */
function suggestUsername(handle: string): void {
  const name = h("input", { autocomplete: "off", autocapitalize: "none", spellcheck: "false", maxlength: 21, required: true });
  const error = h("p", { class: "error", role: "alert" });
  const el = dialog("Change username", h("form", {
    onsubmit: async (e: Event) => {
      e.preventDefault();
      try {
        await write({ kind: "suggest_username", handle, username: name.value });
        el.close(); refresh();
        toast(`Asked. It changes when @${handle} agrees.`);
      } catch (err) { error.textContent = asError(err).message; }
    },
  }, h("p", null, `@${handle} gets asked in Rivet and has to agree. Until then nothing changes.`),
    field("New username", name, "3 to 20 letters, numbers or underscores."), error,
    h("div", { class: "row end" }, h("button", { class: "button", type: "submit" }, "Ask them"))));
}

function unblock(handle: string): HTMLElement {
  return h("button", { class: "button quiet", onclick: busy(async () => {
    try { await write({ kind: "block", handle, on: false }); toast(`Unblocked @${handle}.`); refresh(); } catch (e) { toast(asError(e).message); }
  }) }, "Unblock");
}

function head(p: Profile): HTMLElement {
  const followers = h("strong", null, number(p.followers));
  const more = h("button", { class: "round", "aria-label": "More", onclick: () => {
    const items: MenuItem[] = [{ label: "Report", run: () => report({ handle: p.handle }) }];
    if (!p.viewer_blocks) items.push({ label: `Block @${p.handle}`, danger: true, run: () => block(p.handle, refresh) });
    if (state.me?.is_admin && p.picture) items.push({ label: "Remove picture", danger: true, run: () => confirm("Remove this picture?", "It will be removed for everyone and logged.", "Remove", async () => {
      await write({ kind: "remove_picture_of", handle: p.handle }); refresh();
    }) });
    if (state.me?.is_admin && p.banner && "url" in p.banner) items.push({ label: "Remove banner", danger: true, run: () => confirm("Remove this banner?", "It will be removed for everyone and logged.", "Remove", async () => {
      await write({ kind: "remove_banner_of", handle: p.handle }); refresh();
    }) });
    if (state.me?.is_admin) items.push(p.rename_to
      ? { label: "Take back new username", run: async () => { try { await write({ kind: "withdraw_username", handle: p.handle }); toast("Taken back."); refresh(); } catch (e) { toast(asError(e).message); } } }
      : { label: "Change username", run: () => suggestUsername(p.handle) });
    if (state.me?.is_admin) items.push({ label: p.suspended ? "Lift suspension" : "Suspend account", danger: !p.suspended, run: async () => {
      try { await write({ kind: "suspend", handle: p.handle, on: !p.suspended }); refresh(); } catch (e) { toast(asError(e).message); }
    } });
    menu(more, items);
  } }, icon("more"));
  const actions = p.is_me
    ? [h("button", { class: "button quiet", onclick: editProfile }, "Edit profile"), h("a", { class: "round", href: "#/settings", "aria-label": "Settings" }, icon("settings"))]
    : [p.viewer_blocks ? unblock(p.handle) : p.blocks_viewer || p.suspended ? null : followButton(p, followers), more];
  const face = h("div", { class: "face-big" }, avatar(p), p.is_me ? h("button", { class: "round", "aria-label": "Change picture", title: "Change picture", onclick: () => choosePicture() }, icon("camera")) : null);
  if (!p.suspended && !p.viewer_blocks && !p.blocks_viewer) ringFor(p, face);
  return h("section", { class: "profile" }, h("div", { class: "banner-box" }, banner(p),
    p.is_me ? h("button", { class: "round", "aria-label": "Change banner", title: "Change banner", onclick: () => changeBanner(p) }, icon("camera")) : null), h("div", { class: "row" },
    face,
    h("span", { class: "grow" }), actions),
    h("h2", null, p.display_name), h("p", { class: "handle" }, `@${p.handle}`, h("span", { class: "tag on" }, "Online"), p.follows_viewer ? h("span", { class: "tag" }, "Follows you") : null, p.rename_to ? h("span", { class: "tag" }, `Asked to become @${p.rename_to}`) : null),
    p.bio ? h("p", { class: "body" }, rich(p.bio)) : null,
    h("p", { class: "counts" }, h("span", null, h("strong", null, number(p.posts)), p.posts === 1 ? " post" : " posts"), p.following_hidden
      ? h("span", { title: "Only they can see whom they follow" }, h("strong", null, number(p.following)), " following")
      : h("a", { href: `#/u/${p.handle}/following` }, h("strong", null, number(p.following)), " following"),
      h("a", { href: `#/u/${p.handle}/followers` }, followers, p.followers === 1 ? " follower" : " followers"),
      h("span", { title: "Likes on all posts together" }, h("strong", null, number(p.likes ?? 0)), p.likes === 1 ? " like" : " likes")),
    h("p", { class: "hint" }, `Joined ${joined.format(p.created_at * 1000)}`));
}

export function profile(handle: string, tabName?: string): View {
  const tab: Tab = tabName === "replies" || tabName === "clips" ? tabName : "posts";
  const mine = handle === state.me?.handle;
  let list: List | undefined; // stays when the profile above it is drawn again
  const body = loader<Profile>({ kind: "profile", handle }, (p) => {
    const top = head(p);
    if (p.suspended) return [top, empty("Account suspended", "This account broke the content rules.")];
    if (p.blocks_viewer) return [top, empty("You're blocked", `You can't see @${p.handle}'s posts.`)];
    if (p.viewer_blocks) return [top, empty("You blocked this account", "Unblock it to see its posts.")];
    const base = `#/u/${p.handle}`;
    return [
      mine && state.me!.has_password === false
        ? h("div", { class: "note" }, h("span", null, "Set a password, so you can log in on other devices and don't lose your account."), h("button", { class: "link", onclick: () => changePassword(refresh) }, "Set a password")) : null,
      top, tabs("Profile", [["Posts", base, tab === "posts"], ["Replies", `${base}/replies`, tab === "replies"], ["Clips", `${base}/clips`, tab === "clips"]]),
      list ??= (tab === "clips" ? clipGrid : postList)((cursor) => ({ kind: "profile_posts", handle, tab, cursor }), () =>
        empty(`No ${tab} yet`, mine ? "What you share will show up here." : `@${p.handle} hasn't shared any ${tab}.`)),
    ];
  }, 2);
  return { title: `@${handle}`, node: h("div", { class: "page" }, header(mine ? "Profile" : `@${handle}`), body) };
}

export function people(handle: string, kind: "followers" | "following"): View {
  const list = pagedList<User>({ request: (cursor) => ({ kind, handle, cursor }), draw: (u) => userRow(u),
    empty: () => empty("Nobody here yet", kind === "followers" ? handle === state.me?.handle ? "Nobody follows you yet." : `@${handle} has no followers to show.` : `@${handle} doesn't follow anyone yet.`) });
  const secret = kind === "following" && handle === state.me?.handle && state.me.show_following === false;
  return { title: `@${handle}`, node: h("div", { class: "page" }, header(kind === "followers" ? `Followers of @${handle}` : `@${handle} follows`),
    secret ? h("div", { class: "note" }, "Only you can see this list.") : null, list) };
}

export function blocked(): View {
  const list = pagedList<User>({ request: (cursor) => ({ kind: "blocks", cursor }), empty: () => empty("No blocked accounts", "Accounts you block are listed here."),
    draw: (u) => {
      const row: HTMLElement = userRow(u, h("button", { class: "button quiet above", onclick: busy(async () => {
        try { await write({ kind: "block", handle: u.handle, on: false }); row.remove(); } catch (e) { toast(asError(e).message); }
      }) }, "Unblock"));
      return row;
    } });
  return { title: "Blocked accounts", node: h("div", { class: "page" }, header("Blocked accounts"), list) };
}
