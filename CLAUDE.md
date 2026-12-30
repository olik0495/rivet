# Rivet

Microblog, vertical clips and chat. Tauri 2 app, Rust Worker, D1, Backblaze B2 for photos and videos. Setup, deployment and releases are in README.md.

## Structure

- `crates/types`: request and response types, validation, and the text that gets signed. Used by both sides.
- `crates/client`: signed API client, password login (`password.rs`) and the encrypted backup file. `crates/e2e`: API tests. `crates/cutout`: finds the subject of a picture for stickers, on the device, with the network in `u2netp.onnx`.
- `backend/src`: the Worker. `lib.rs` lists every route. `storage.rs` signs links and permits for the bucket, `uploads.rs` keeps track of files.
- `backend/src/hub.rs`: the Durable Object with all live connections (chat, typing, online dot). It keeps nothing: save to D1 first, then `Live(env).push(..)`, and never fail a request because a push failed. `chat.rs` has the routes.
- `migrations`: D1 schema, counters and limits. Never edit a migration that has been deployed; add a new one.
- `app/src`: TypeScript UI without a framework. `styles.css` holds the whole look: dark cards on true black, one coral accent (`--hot`), sidebar on wide windows and a floating bar under 700px. Set `--under` on every new surface: dots and rings on avatars use it. `inline.ts` plays videos in feeds, `views/clips.ts` the full-screen ones. `app/src-tauri/src`: keys, cache, signing, API calls, updates.
- `app/src-tauri/gen/android`: the Android project. `MainActivity.kt` handles screen edges, the keyboard and the back button. It's edited by hand: don't run `tauri android init` again without checking the diff.
- `app/src-tauri/windows`: the Windows installer. `look.nsh` has our pages, `installer.nsi` is Tauri's template with those pages in it: compare it with Tauri's own when the CLI is updated. `node scripts/installer-art.mjs` draws the pictures.
- `scripts`: local backend, tests, release checks. `storage.mjs` stands in for Backblaze and checks signatures like it does. `website`: static site, built by `build-site.mjs`.

## Commands

`npm run dev:api`, `npm run dev:app`, `npm run test:api`, `npm run test:app`, `npm run android:debug`, `npm run test:android`, `npm run check -w app`, `npm run check:config`, `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, and clippy for `rivet-backend` with `--target wasm32-unknown-unknown`.

Before a commit, run formatting, both clippy runs and the tests for whatever changed.

## Free plan rules

- 10 ms CPU per request. 5M rows read and 100k rows written per day; every index entry touched by a write counts as a row.
- No `COUNT(*)`, `OFFSET` or full scans in feeds. Page by id, use the partial indexes, and keep counts in columns updated by triggers.
- Put related statements in one `db.batch()`. `crates/e2e` has cost budgets; don't raise one without a reason.
- Never store photos or video in D1; profile pictures and stickers are the only files in it. Don't add R2 or anything that asks for a credit card.
- Photos and videos go directly between the app and Backblaze: the Worker has no time for them, and Cloudflare's terms restrict serving video on the free plan.

## Conventions

- Every change goes through `Viewer::commit`, which stores the single-use code and applies write limits in the same transaction.
- Only parameterised SQL. Validate in `crates/types` and again on the server.
- Only one video plays at a time, always muted at first, and videos off screen are unloaded.
- UI text goes through `h()` and `rich()`, never `innerHTML`.
- Password login: Argon2id splits the password into a check value (stored as a keyed hash) and a key that unlocks `users.vault`. The server must never receive the password or the unlocking key. The salt is the username, so a new username needs a new lock, made with the password on the device. A moderator suggests a name (`users.rename_to`), the owner accepts it (`accept_username`), and the old name stays in `retired_handles` for that person only. v0.1.0 accounts have no password (`has_password` is false) and v0.1.0 apps still sign up without one: keep both working.
- Chat: `crates/client/src/chat.rs` encrypts, `app/src-tauri/src/chats.rs` turns messages into text for the UI. The cache holds only encrypted messages, and the server must never see text. Only people who follow each other can write (`chat::friends`).
- Profile pictures: 256x256 JPEG, stored as text in `pictures`. `crates/types/src/picture.rs` strips metadata in the app and the server refuses anything that isn't already clean. An id always means the same picture, so the app keeps them by id. `avatar()` draws them; call `updateMe` (`face.ts`) after changing the own profile.
- Uploads: the app describes its files (`crates/types/src/upload.rs`), gets a permit for exactly that content (`POST /v1/uploads`), sends them, and names their ids in the post. `uploads.state` is 0 waiting, 1 in use, 2 to delete, 3 deleted but looked at again once the permit is over; triggers set 2 when a post or banner goes, and `uploads::sweep` deletes the files after such requests and every hour. Links are signed for 7 days and stay the same for 3, so that they can be cached. `files.ts` makes photos smaller and converts videos, `app/src-tauri/src/uploads.rs` holds the files and sends them. The sizes and limits are in the table `limits`.
- Debug builds use `tauri.debug.conf.json` on top of the normal one: it lets the page load files from this computer. Pass `--config` for every debug build.
- Banners: `users.banner` is empty, `look:<n>` or a file. The designs are drawn in `banner.ts`; keep their order, and raise `BANNER_LOOKS` when adding one.
- Pictures from the phone's keyboard (Samsung, Gboard): `.cargo/config.toml` adds a few lines to Tauri's WebView class, `Pictures.kt` reads the picture, and `rivetPicture` in `main.ts` pastes it. A see-through picture is sent as a sticker at once, without saving it; anything else opens the sticker maker.
- Stickers: `crates/types/src/sticker.rs` checks and cleans WebP and PNG, `crates/client/src/sticker.rs` encrypts each one with its own key. The reference `id.key` only travels encrypted, in messages (`chat::STICKER`) or in someone's collection (`chat::SAVED`); the id is a hash of the encrypted data. The server can't check the picture, so `to_data_url` does on arrival. The daily cleanup removes stickers that no collection and no message uses: a message must carry `sticker` for that.
- Delivered and read: `chats.delivered_id` and `chats.read_id` say how far that row's user got. Apps report arrival over the live connection (`{"got": id}`, gathered in `live.rs`), or by fetching the chat list. Events: `delivered` and `seen` go to the sender, `read` to the reader's own devices.
- Replies: `messages.reply_to` is only an id. The server adds the encrypted original when a chat is read (`Quoted`), so unsending a message empties its quotes.
- Streaks: the trigger `messages_add` counts days (UTC) on which both people wrote, in `chats.streak` and `streak_day`. Always read them through `chat::streak`, which knows when one is over.
- Clips and posts are separate: `posts.kind = 1` shows only in Clips and on the Clips tab of a profile, kind 0 only in feeds and under Posts. A video that is a post has `media.in_clips` false (`feed_only` when posting). A repost or quote of a clip is a post. `users.like_count` adds up likes on posts that aren't deleted, by triggers.
- Conversations: `/v1/posts/:id/conversation` pages by direct replies and sends up to 6 levels of answers along; `conversation.ts` draws them as branches. `/replies` stays for apps before 0.1.5.
- Stories (`stories.rs`, `stories.ts`): gone after `STORY_SECONDS`. Every query checks the time itself; the hourly cleanup deletes the rows, and a trigger releases the files. An answer is a normal chat message with `story_id`.
- Activity (`activity.rs`): the table is filled and emptied by triggers on likes, follows and posts. `users.activity_seen` is a time in milliseconds, like `activity.at`. The event `activity` only says "look again".
- Lists and `loader` show the saved copy first and swap in the real answer. `saved()` ignores copies from before the last change this app made. A screen can have `refresh` for pulling down; without it, it's drawn again.
- `gestures.ts` has the swipes. Pull and swipe follow the finger with a transform, and only take over once the direction is clear, so scrolling stays native.
- `users.show_following = 0` hides the list of people someone follows, and them from other people's follower lists. Every new list or answer that could show a follow has to respect it.
- Notifications name the sender and never quote a message. Desktop: `notify.rs` while Rivet runs. Android: `NewsJob.kt` asks `/v1/news` with its own token, because the account's key must not leave the app. `notifications.ts` holds the switch, which is per device.
- `app/src/live.ts` holds who is online and the chat list. A dot is drawn by `avatar()`; call `markOnline` for screens that were kept in memory.
- Animations live in one block in `styles.css` ("Movement"). They only use transform and opacity, and reduced motion switches all of them off.
- The UI says "username"; the code and the API say `handle`.
- The UI never sees the private key and never picks an API path: `read` and `write` in `requests.rs` map names to paths.
- Windows-only code, such as the updater, sits behind `#[cfg(desktop)]` and a target-specific dependency.
- Plain HTTP works in debug builds only.
- Names and addresses live in `rivet.config.json`. Run `npm run check:config` after changing them.
- Text people read: short, plain sentences that say what to do next.
- Never commit `secrets/`, `.dev.vars`, keystores or `keystore.properties`.
