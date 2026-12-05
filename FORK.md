# Mochy Desktop — YouTube Music account fork

This repository is a fork of **[ryukeicii/Mochy-Desktop](https://github.com/ryukeicii/Mochy-Desktop)**, maintained at **[touchkale/Mochy-Desktop](https://github.com/touchkale/Mochy-Desktop)**.

The upstream project is the original work and deserves the credit. This fork adds optional YouTube Music account support and keeps the same license: **GNU General Public License v3.0** (see [`LICENSE`](LICENSE)). Any binary built from this fork is distributed under the GPL-3.0 too, and the source for it stays available in this repository.

`README.md` is upstream's readme and is intentionally left as it is. This file documents what the fork adds and how to build, connect and release it.

## Status (5 Dec 2026)

`1.1.0` is the latest release and works. The **Refresh from Brave** button is on the
`wip/refresh-from-brave` branch and is **not released**.

The macOS reader works in a terminal harness (24/24 Brave cookies decrypted, the
32-byte host hash stripped, the account validated). The installed app still reports
"Brave doesn't have a working music.youtube.com session", so the app-context
SQLite/Keychain path is the open issue. The code includes a direct read-only DB
fallback and a detailed failing-stage error to continue from.

## What this fork adds

All of it is opt-in: without a connected account, Mochy behaves like upstream.

- **Cookie-based YouTube Music sign-in** — connect the account with the browser's `Cookie` request header, with no OAuth app registration, client ID or redirect URL.
- **Personalized home and radio** — the home page and radio stations follow the signed-in account's taste instead of the anonymous feed.
- **YouTube Music library view** — the account's saved songs and library are shown in Mochy.
- **Like / unlike** — heart or unheart a song on the connected account.
- **YouTube Music playlists** — add and remove songs, and create, edit and delete playlists on the account.
- **Explicit two-way playlist sync** — link local and YouTube Music playlists and run a sync on demand.

## Build and run

Requirements:

- **Rust stable** with [rustup](https://rustup.rs).
- macOS: Xcode Command Line Tools (`xcode-select --install`).
- Windows: the MSVC build tools and a Rust `*-pc-windows-msvc` toolchain.
- Linux: the usual winit/wgpu build dependencies for your distro.

From the repository root:

```bash
cd native
cargo run --release
```

`cargo run --release` builds the optimized binary and opens the app. The binary is also left at `native/target/release/mochy-native` (`mochy-native.exe` on Windows, or `target/<triple>/release/` when cross-compiling).

To use the packaged macOS app:

```bash
cargo build --release --manifest-path native/Cargo.toml
mkdir -p dist
./scripts/package-macos.sh native/target/release/mochy-native 1.1.0 dist arm64
./scripts/make-dmg.sh dist/Mochy-1.1.0-macos-arm64.zip dist/Mochy-1.1.0-arm64.dmg
```

The app's version comes from `native/Cargo.toml`; keep that and the release tag in step.

## Connect a YouTube Music account

Mochy reuses the browser session you already have. It does not ask for your Google password.

### Copy the cookie header (Brave or Chrome)

Brave and Chrome are both Chromium, so the steps are the same.

1. Open <https://music.youtube.com> in Brave or Chrome and make sure you are signed in to the Google account you want to use.
2. Open DevTools: **⌘⌥I** on macOS, **Ctrl+Shift+I** on Windows/Linux. (Or right-click the page → **Inspect**.)
3. Open the **Network** tab.
4. Reload the page (**⌘R** / **Ctrl+R**) so the request list fills up.
5. Filter by `music.youtube.com` and click one of the requests to that domain — the page/document request is the easiest.
6. In the **Headers** panel, scroll to **Request Headers** and find the `cookie` header. If DevTools says *Provisional headers are shown*, pick another request that actually completed.
7. Right-click the `cookie` header row and choose **Copy value**. (Selecting the value text by hand works too, but copy the whole thing.)
8. Check that the value contains `__Secure-3PAPISID=` or `SAPISID=`. Mochy needs one of those to sign requests; a cookie without either is rejected with a hint.
9. In Mochy, open **Settings → Integrations → YouTube Music**, paste the header into the cookie field (the **Paste** button is there for this), then press **Connect**.

The header can be very long and DevTools may wrap it on screen. Mochy strips line breaks on paste; if you paste by hand, make sure no newlines or tabs end up inside the value.

### Security notes

- The cookie is a **full Google session**, not a YouTube-Music-only token. Anyone who has it can act as the signed-in account across Google services until it expires or is revoked.
- Mochy stores it only on this computer, in the profile's app-data folder as `ytmusic-account.json`. On macOS that is normally `~/Library/Application Support/Mochy/ytmusic-account.json`; additional profiles live under `.../Mochy/profiles/<id>/`. On Linux it is under `~/.local/share/Mochy/`, on Windows under `%APPDATA%\Mochy\`.
- On Unix the file is written with mode **0600** (owner read/write only). Do not copy it to a shared folder, a cloud drive, a chat, an issue or a screenshot.
- **Disconnect** in Settings deletes the saved session file. If you think the cookie leaked, disconnect in Mochy and also sign out of all sessions / change the Google password from your Google account security page.
- Use the account at your own risk. See the risks below.

## Playlist sync

Sync lives in **Settings → Integrations → YouTube Music → Library sync**, and only runs when you ask it to.

- **Push local playlists** sends local playlists to YouTube Music. A local playlist that is not linked yet gets a matching YouTube Music playlist, and its songs are added.
- **Pull YouTube Music playlists** brings the account's playlists into the local library, creating local copies for playlists that are not linked yet.
- Playlists are linked **by ID**, and the mapping is stored in `ytmusic-sync.json` next to the library (same app-data folder as above). Renaming a playlist on either side keeps the link.
- Same-name playlists are **not** matched automatically. If a playlist already exists on both sides with the same name, the first sync can create a duplicate; the two copies are linked after that.
- On later syncs, **additions to linked playlists go both ways**.
- **Removals are not propagated.** Removing a song locally does not remove it from YouTube Music, and vice versa.
- Mochy's sync stops at **1000 songs per playlist**.
- There is no background or scheduled sync; every pass is explicit.

Deleting `ytmusic-sync.json` unlinks everything, so the next sync treats the playlists as new and may duplicate them. Back it up if you care about the links.

## Staying in sync with upstream

`main` is pristine upstream; fork work lives on `feat/ytmusic-account` (1.1.0) and `wip/refresh-from-brave` (1.1.1 WIP, current default). The helper script does the fetch, fast-forward and rebase:

```bash
./scripts/sync-upstream.sh
```

It will:

1. add the `upstream` remote (`https://github.com/ryukeicii/Mochy-Desktop.git`) if it is missing;
2. `git fetch upstream --prune`;
3. stop if the working tree has uncommitted changes;
4. fast-forward `main` to `upstream/main`;
5. if you are on `main`, stop there; otherwise switch back to your branch and `git rebase main`.

The script never pushes. When it finishes it prints the commands to run by hand:

```bash
git push origin main
git push --force-with-lease origin feat/ytmusic-account   # if the branch was already pushed
```

A rebase rewrites the feature branch, so a branch that was already pushed needs `--force-with-lease` — never a bare `--force`.

If the rebase conflicts, the script stops and prints:

```bash
git status                 # see the conflicted files
# edit, then
git add <resolved-files>
git rebase --continue
# or back out entirely
git rebase --abort
```

Run the script again once the branch is clean.

## Releases and the updater

This fork's updater points at the fork, not upstream:

```rust
// core/src/updater.rs
pub const REPO: &str = "touchkale/Mochy-Desktop";
```

That means the app checks **fork releases** and installs fork builds. Upstream releases are ignored by this build. Do not publish a fork release with a version older than the running one, or clients will not see it.

### Cut a release

1. Bump the version in `native/Cargo.toml` (currently `1.1.0`). This is the version the app reports and the updater compares against the release tag.
2. Commit the bump on the feature branch.
3. Tag the commit with a leading `v`:
   ```bash
   git tag v1.1.0
   git push origin feat/ytmusic-account
   git push origin v1.1.0
   ```
4. Let the `Release` workflow build and attach the packages.

### GitHub Actions on the fork

Actions are disabled on forks until you enable them. On the fork's GitHub page:

- **Actions** tab → enable workflows if GitHub asks, **or** from a terminal:
  ```bash
  gh workflow enable Release
  ```
- If the release job cannot create a release, check **Settings → Actions → General → Workflow permissions** and allow read/write for the `GITHUB_TOKEN`. The workflow's release job already asks for `contents: write`.

The `Release` workflow runs on `v*` tags and packages Windows (x64 and x86), macOS (Apple Silicon and Intel/universal), Linux (tar.gz, deb, rpm, Arch package) and Android, then publishes them as one GitHub release. The in-app updater picks the asset matching the platform (`macos-arm64`, `windows-x64`, and so on).

## Known limits and risks

- **Internal API.** Account features use YouTube Music's internal web API (Innertube), not a documented public API. Google can change or block it at any time, and a Mochy update may be needed when that happens.
- **Cookie expiry.** The session cookie expires, and signing out or changing the Google password revokes it. Mochy shows "Cookie expired" and you reconnect with a fresh header.
- **Terms of service and account risk.** Automating a consumer Google account can conflict with Google's terms and may put the account at risk (rate limits, challenges, suspension). Consider a separate account, and use the feature at your own risk.
- **Alpha software.** This is still alpha. Back up your library and your `ytmusic-sync.json` before a large sync.
- **No removal propagation.** As above: additions sync, removals do not.
- **No background sync.** Sync is a manual button, not a daemon.
- **1000-song cap.** Mochy's sync stops at 1000 songs per playlist.
- **One account per profile.** Connecting another account replaces that profile's saved session.
- **Unsigned macOS builds.** The local packaging script ad-hoc signs the app; macOS may still ask you to confirm the first launch. Release downloads are not notarized unless the release process adds notarization.
