# Rivet

A small microblog with photos, videos in a vertical feed, and private chat, for Windows, Linux and Android. You log in with a username and password. Behind the scenes each account is an Ed25519 key, which the server only stores locked with that password. The app is Tauri 2 (Rust and TypeScript), the server is a Rust Cloudflare Worker with a D1 database, photos and videos go to a private Backblaze B2 bucket, and everything runs on free plans that need no credit card.

## Run it locally

You need [Rust](https://rustup.rs), Node 24 or newer, and Tauri's [system packages](https://v2.tauri.app/start/prerequisites/). You don't need a Cloudflare account.

```sh
rustup target add wasm32-unknown-unknown
npm install
npm run dev:api     # the real backend on http://127.0.0.1:8787, with demo data
npm run dev:app     # in a second terminal: the desktop app
```

Uploaded files end up in a small stand-in for Backblaze (`scripts/storage.mjs`), so you need no account there either. Debug builds show demo accounts on the welcome screen. `npm run dev:api -- --fresh` starts with a clean database.

### Android

You need Java 21 and the Android SDK with an NDK (`ANDROID_HOME`, `NDK_HOME` and `JAVA_HOME`; the usual folders are found by themselves), and once:

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
npm run android:debug     # dist/android/rivet-debug.apk, for emulators and phones
npm run test:android      # uses the app on a running emulator, on its own database
```

A debug app on an emulator reaches `npm run dev:api` at `http://10.0.2.2:8787`. For photos and videos, also run `adb reverse tcp:8887 tcp:8887`. For a phone on USB, run `adb reverse tcp:8787 tcp:8787` and build with `RIVET_API_URL=http://127.0.0.1:8787`. Only debug builds allow plain HTTP.

| Command | What it checks |
| --- | --- |
| `cargo test --workspace --exclude rivet-e2e` | Unit tests |
| `npm run test:api` | The API, on a real local Worker and D1 |
| `npm run test:app` | Two real desktop apps using each other (Windows) |
| `npm run test:android` | The real Android app on an emulator |
| `node scripts/test-linux.mjs` | Keyring, H.264 and VP9 playback on Linux; the setup is in `ci.yml` |
| `RIVET_TEST_API=https://… cargo test -p rivet-e2e --test live -- --ignored` | A deployed server, with two temporary accounts |
| `npm run check:config` | That names, versions and addresses agree |

## Settings to fill in

| Value | Where |
| --- | --- |
| GitHub `owner/name` | `repo` in `rivet.config.json`, plus the updater endpoint and `identifier` in `app/src-tauri/tauri.conf.json` |
| Worker address | `api_url` in `rivet.config.json` |
| D1 `database_id` | `backend/wrangler.toml` |
| `STORAGE_ENDPOINT` and `STORAGE_BUCKET` | `backend/wrangler.toml`, see below |

`npm run check:config` lists whatever is missing. Releases fail until all of it is set.

## Deploy the backend

```sh
cd backend
npx wrangler login
npx wrangler d1 create rivet        # copy database_id into wrangler.toml
npx wrangler d1 migrations apply rivet --remote
node -e "process.stdout.write(require('crypto').randomBytes(32).toString('hex'))" | npx wrangler secret put SERVER_SECRET
npx wrangler deploy                 # copy the address into rivet.config.json
```

Keep a copy of `SERVER_SECRET`, because Cloudflare won't show it again, and never change it: handles of deleted accounts are reserved with it.

For a later update: set the version, apply the migrations, deploy, and run the check of a deployed server from the table above. It waits until Cloudflare has switched over, and uses up two of the five sign-ups allowed per address and day. Release the app after that, because new apps need the new server.

### Photos and videos

They go straight from the app to [Backblaze B2](https://www.backblaze.com/cloud-storage), never through the Worker. Without this part everything else works, and uploading says that it isn't available. Signing up asks for an email address, and no card.

1. Create a bucket with **Files in Bucket are: Private**, leave Object Lock off, and set its **Lifecycle Settings** to **Keep only the last version of the file**.
2. Under **Application Keys**, add a key that is allowed only that bucket, with **Read and Write** access.
3. Under **Caps & Alerts**, set limits, so that nothing can ever cost money.
4. Put the bucket's name and its endpoint (`https://s3.<region>.backblazeb2.com`) into `backend/wrangler.toml`.
5. Save the key. Each command asks for the value:

```sh
npx wrangler secret put STORAGE_KEY_ID
npx wrangler secret put STORAGE_KEY
npx wrangler deploy
```

Or write both into `secrets/backblaze.txt`, on lines that start with `keyID:` and `applicationKey:`, and run `node scripts/storage-keys.mjs`.

The first 10 GB are free. Rivet stops at 9 GB in total, 2 GB per account and 500 MB per account and day (table `limits`). Downloads have a daily limit, see [Known limits](#known-limits).

To make yourself a moderator, sign up in the app, then run:

```sh
npx wrangler d1 execute rivet --remote --command "UPDATE users SET is_admin = 1 WHERE handle = 'your_handle'"
```

`scripts/seed-clips.sql` holds a few openly licensed clips with credits. Replace `bruno` with your handle and run it with `d1 execute rivet --remote --file`.

## Signing keys

**Back up both keys somewhere safe, outside this computer.** If you lose one, people who already installed Rivet can't update to newer versions.

**Desktop updates.** The key and its password are in `secrets/`, which Git ignores. The release workflow reads them from the repository secrets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.

**Android.** Create the key once, in your own terminal:

```sh
node scripts/android-key.mjs
```

It asks for a password (or makes one up with `--random` and keeps it in `secrets/`), creates `secrets/android.jks`, and saves `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD` and `ANDROID_KEY_ALIAS` as repository secrets. Without them, releases are desktop only and show a warning.

To sign on your own computer, create `app/src-tauri/gen/android/keystore.properties` with `storeFile`, `keyAlias` and `password`, then run `npm run android:release`. Git ignores that file.

## Release

1. `node scripts/set-version.mjs 0.2.0`, then commit and push. The Android `versionCode` comes from this version, so it always goes up.
2. Wait for CI to pass on `main`. If you merge on GitHub, turn on **Keep my email addresses private** in your GitHub email settings first, or the merge publishes your address.
3. `git tag v0.2.0 && git push origin v0.2.0`

The workflow makes a draft, builds and signs everything, and publishes only when every file and a valid `latest.json` are attached. The website picks up the new files by itself. To bring one version out without Linux, put its tag in `without_linux` in `rivet.config.json`: Linux keeps the version before, and gets the next one. For the website, set **Settings → Pages → Source** to **GitHub Actions** once.

## Linux video

WebKitGTK plays clips through GStreamer. The AppImage bundles what it needs. With the `.deb` or `.rpm`, MP4 (H.264) clips may need:

- Debian and Ubuntu: `gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-libav`
- Fedora: `gstreamer1-plugins-good gstreamer1-plugins-bad-free gstreamer1-plugin-libav`

Rivet also needs a system keyring, such as GNOME Keyring or KWallet. It won't store keys in a plain file.

## Known limits

- **A forgotten password can't be reset by anyone.** A device that is still logged in can set a new one, and an optional backup file from Settings also opens the account.
- **Changing the password doesn't log out other devices.** They hold the account's key, which stays the same. Someone who already got in keeps access.
- Password login is limited to 100 attempts a day per address and 200 per username (table `limits`). Someone can use up a username's attempts on purpose; that only delays new logins until midnight UTC, not devices that are logged in.
- **Free plan limits:** 100,000 requests, 5 million database rows read and 100,000 rows written per day. When one runs out, the app shows saved posts and a message until midnight UTC.
- Most requests take 1 to 7 ms of processing time. The first ones after a quiet period took 11 to 35 ms, above the 10 ms the free plan promises. Cloudflare allowed them when measured in December 2026.
- **Photos** are saved as WebP (JPEG on Linux), at most 2048 pixels long. **Videos** can be 3 minutes and 60 MB; the app turns them into MP4 (H.264) at up to 720p and 30 frames a second first. A device that can't do that uploads MP4 and WebM files as they are.
- Whoever has the address of a photo or video can open it for up to 7 days, also without an account. Backblaze sees viewers' IP addresses.
- **Downloads are limited:** a new Backblaze account without a card allows 1 GB and 2,500 file requests a day (see **Caps & Alerts** there). After that, expect photos and videos to stop loading until the next day. Devices keep what they loaded, so looking at a photo twice counts once.
- Clips can also be links to MP4 or WebM files on other sites. Those sites see viewers' IP addresses, and a clip stops working if its file goes away.
- **Overload:** there are limits per address and per account, but someone who sets out to can still use up, even with a few accounts, the day's free quota. Nothing leaks then; the app is just read-only until midnight UTC. A modified app can also send the same file many times and fill the bucket for about a day, until Backblaze removes the old copies.
- Signed reads expire after about a minute, but only logins and changes use a stored single-use code. Storing one for every read would use up the daily write limit.
- The Windows installer has no paid certificate, so SmartScreen warns about it.
- Android updates are installed by hand. Google is extending [developer verification](https://developer.android.com/developer-verification) to apps shared outside Play, so check its rules before each Android release.
- **Chat is encrypted between two accounts' keys**, which never change. Someone who steals an account's key can read its old chats, and a dishonest server could hand out a wrong public key without the app noticing. Moderators can't read chats, or see stickers.
- **Notifications on a phone can be 15 minutes late or more.** There is no push service: the phone asks the server every 15 minutes, the shortest time Android allows, and later when it is saving power. On a computer, Rivet has to be open.
- Profile pictures and stickers are kept in the database, at most 48 and 64 KB each. The free plan allows 500 MB per database, so one account can make 60 stickers a day and 400 in total.
- Stickers don't move, also not the ones from a phone's keyboard. "Read" can't be turned off.
- Rivet finds the subject of a picture on the device itself, with a small network. It's good at people, animals and things in front of a calm background; the rest can be touched up or drawn by hand.
- An answer in a chat tells the server which message it answers, but not what either of them says.
- A streak counts days on which you both wrote. Its days change at midnight UTC, for everyone at the same moment, so in the Netherlands that's 1 or 2 at night.
- Hiding whom you follow hides the list and your name in other people's lists of followers. The numbers stay visible.
- Chat and the green dots use one Durable Object (`backend/src/hub.rs`). The free plan allows it 100,000 requests a day. When it's unavailable, messages are still saved and show up on the next visit to Chats.
- No iOS, macOS or push notifications.

## Licence

[MIT](LICENSE). The Onest font uses the SIL Open Font License, the video converter [Mediabunny](https://mediabunny.dev) the Mozilla Public License 2.0, and the network that cuts out stickers, [U²-Net](https://github.com/xuebinqin/U-2-Net) by Xuebin Qin and others, the Apache License 2.0. Demo clips belong to the authors credited on each one.
