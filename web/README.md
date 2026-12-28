# Nutriterm Web

**1.0.1** · [Upgrade guide](../docs/migrate.md) · [Run sync](../docs/self-hosting.md)

Open one private diary from any browser that can reach your web host. Every tab sees the same diary. The browser needs a connection to that host while you use it.

| Goal | Start Here |
| --- | --- |
| Use a browser diary on Linux x86-64 | [Linux kit](../docs/self-hosting.md#linux-kit), one command, then `./start web` |
| Add Sync for other devices | [Linux kit](../docs/self-hosting.md#linux-kit) or [Docker Compose](../docs/self-hosting.md#docker-compose) |
| Build the web app yourself | [Standalone diary from source](#start-a-standalone-diary) on Linux or macOS |

**Standalone** keeps your diary on the web host. The bundled foods work offline. **Self-hosted** adds an optional connection to your [sync server](../docs/self-hosting.md). The web host keeps its own copy and counts as one device.

## Open Your Diary

1. Open the address the host prints. On the same computer the default is [http://127.0.0.1:8175](http://127.0.0.1:8175).
2. Select **Choose browser key** and open `browser.key`. The Linux kit keeps it in `~/NutritermServer`. For [Compose](../docs/self-hosting.md#docker-compose), use the folder printed by `sh transfer.sh browser-key`.
3. For a new diary, choose **Standalone** or [connect to Sync](#connect-to-a-sync-server).
4. In **Diary**, press `/` or choose **Add food**. Type a food name, select the result and press **Enter** to check the portion. Press **Enter** again to log it.

For packaged foods, you can also [scan or type the barcode](../docs/logging.md#find-a-package-by-barcode). The camera needs a compatible browser and a secure context such as localhost or HTTPS. To [import another tracker’s diary](../docs/import.md), use Desktop or the terminal and sync both diaries.

Outside text fields, press **G** and then **1** for Diary, **2** for Nutrients, **3** for Trends, **4** for Profile or **5** for Settings. Browser tab shortcuts still work.

- **Profile** saves valid changes automatically. You can edit your details directly or use **Guided setup**.
- **Appearance** saves each change as you make it. **Done**, Escape and clicking outside keep your changes. **Cancel** restores the settings you had when you opened the panel. Texture starts at **Off**.
- **Settings → Updates** compares the web host with the latest stable release on GitHub. **Check on launch** is off by default. If enabled, the host checks after unlock at most once every 24 hours across all tabs. Restoring a full backup with the Linux kit or Compose starts with it off.

A [Linux kit](../docs/self-hosting.md#upgrade-or-remove-the-server) can install a newer release from **Settings → Updates** if its operator allows it. Otherwise the operator installs updates.

[![Selecting a date range in the shared interface](../docs/showcase/trends.png)](../docs/showcase/trends.png)

### Lock Your Diary

**Keep the browser key private.** Anyone who has it and can reach the host can read and change the diary and its sync settings. On Unix, only the owner may have access to the key.

An unlocked tab stays signed in for up to 12 hours. Reloading keeps the session if tab storage is available. Select **Settings → Lock diary** before leaving. To replace the browser key, create one at a new path and restart the web host with that path. Restarting ends all sessions. A tab that is still open keeps unsaved text and continues once you choose the key again.

## Source For Remote Users

When serving other users, set `NUTRITERM_SOURCE_URL` to an HTTPS download for the exact source you run. Include local changes and the scripts needed to build and install them.

- Use a direct address without credentials, query or fragment. Every user must be able to download it free of charge. Keep it available when you change deployments.
- Write `{version}` in the address where the version number goes, and the link follows each update.
- The unlock page and Settings show the link. A host using `--origin` requires it at startup.
- A loopback-only setup can use the source supplied with the package.

## Start With Docker Compose

Follow the [Compose installation and setup](../docs/self-hosting.md#docker-compose) for the browser and Sync together. You can keep the browser diary in Standalone until you choose a sync device file.

## Start A Standalone Diary

On Linux or macOS, [set up the source folder](../BUILDING.md#open-the-source-folder) and [install Rust 1.89+, Cargo and a C compiler](../BUILDING.md#install-the-build-tools). Install [Node.js 22 with npm](../BUILDING.md#extra-tools-by-task). The web app uses the same [renderer](../renderer/README.md) as Desktop.

From the repository root, choose a new private folder for the diary and browser key. Keep it outside the repository and separate from Sync and native app data. These commands use `$HOME/.nutriterm-web`.

```sh
(
set -eu
umask 077
npm --prefix renderer ci --ignore-scripts --no-audit --no-fund
npm --prefix renderer run build
cargo build --release --locked --manifest-path web/Cargo.toml
web=web/target/release/nutriterm-web
store="$HOME/.nutriterm-web"
mkdir "$store"
"$web" keygen "$store/browser.key"
"$web" --assets renderer/local-desktop/dist --data-dir "$store/diary" --key-file "$store/browser.key"
)
```

Leave the process running and [open the diary](#open-your-diary) with `$HOME/.nutriterm-web/browser.key`. If the file picker hides the folder, go to your home folder and press **Ctrl+H** on Linux or **Command+Shift+.** on macOS. Open `.nutriterm-web` and select `browser.key`.

To restart in a new shell, return to the repository root and reuse the same key and directory. If the port is busy, add `--port 0` and use the address it prints.

```sh
web=web/target/release/nutriterm-web
store="$HOME/.nutriterm-web"
"$web" --assets renderer/local-desktop/dist --data-dir "$store/diary" --key-file "$store/browser.key"
```

## Extra Barcodes

The host looks up barcodes and names online without any setup here. It asks before the first barcode and sends only the barcode or the words that were typed. [See what is sent](../docs/logging.md#look-up-a-barcode-online).

You can also allow an optional library of 520,432 packaged foods. It finds them offline by barcode and in food search. Run `export NUTRITERM_WEB_BARCODE_DOWNLOADS=1` before starting `nutriterm-web`. For a packaged host, follow the [Linux kit and Compose instructions](../docs/self-hosting.md#extra-barcodes-in-web).

- Anyone who unlocks this diary can then request it in **Settings → Barcodes → Get more barcodes → Download · 112 MB**. The host needs internet access to GitHub and free space in its diary directory. The request contains no barcode or diary data.
- The host verifies the [Open Food Facts extract from Lethio, build 19](https://github.com/TerjeRu/lethio-food-db/releases/tag/off-derived-build19) and stores it in `barcode-library/off-19.sqlite` under `--data-dir`. An index of the names, about 20 MB, sits beside it.
- To install the same file manually, stop Web first and restart it afterward. To disable future downloads, unset the variable and restart Web.
- A food is shared once it is saved or logged. Sync never transfers the library itself.

## AI Assistants

**Settings → Connections** makes a key for each [assistant](../docs/assistants.md#through-your-own-server), for reading only or for reading and logging. `/mcp` answers `404` until there is one.

- A key works only at `/mcp`. The browser key and browser sessions don’t work there.
- It is shown once. `web-assistants.json` in the data directory keeps its SHA-256 hash.
- Revoking a key stops it at once, including requests that still wait.
- The Host header must match the printed address, and so must Origin if a request has one.
- Requests are limited to 256 KiB, 8 at a time for each key, and 60 calls at once followed by 2 a second.
- Restoring a full backup with the Linux kit or Compose leaves the keys out.

## Connect To A Sync Server

1. Back up both diaries before merging. Use the web host’s own `webhost.token` device file or [create one](../docs/self-hosting.md#create-a-device-key). Keep it separate from `browser.key`.
2. If you started Web and Sync together with the Linux kit or Compose, skip to step 3. For a source build, stop the web process and restart with the same paths and `--sync-server`. This example assumes Sync runs on the same computer. In a new terminal at the source root, use the same diary and key.

   ```sh
   web=web/target/release/nutriterm-web
   store="$HOME/.nutriterm-web"
   "$web" --assets renderer/local-desktop/dist --data-dir "$store/diary" \
     --key-file "$store/browser.key" --sync-server http://127.0.0.1:8174
   ```

3. Unlock the web diary with `browser.key`. Choose **Self-hosted** on first use or **Settings → Diary mode → Sync settings** later.
4. Check the server address and choose the sync device file. Review both copies, resolve conflicts and select **Apply changes**.
5. Use **Sync now** in **Sync settings** for later transfers. Once you approve the first transfer, you can enable automatic sync for this browser and pairing. It runs only while the tab is open.

If Sync is unavailable, keep editing on the web host. To switch servers, disconnect in Settings, have the operator restart Web with the new server address and pair again. Disconnecting keeps both diaries. Revoke old device files on the sync server separately.

## Operating The Host

**Use a trusted host.** Its operator can read the diary, browser key and any paired sync credential. Keep the data directory private. Run one web process per diary.

### Backups And Maintenance

- The Linux kit and Compose have a [full backup command](../docs/self-hosting.md#make-a-full-backup).
- The host also keeps up to five daily copies in `automatic-backups` inside the data directory. **Automatic backups** in **Sync settings** turns this off.
- For native backups, recovery, imports, exports and other optional food catalogs, stop Web first. Check the selected directory and use the matching native client on the host.
- Browser file actions are limited to choosing the browser key and sync device file.

### Network Settings

Native Web listens on IPv4 loopback by default. `--home-network` also lets [devices at home](../docs/self-hosting.md#home-network) connect over plain HTTP. The Linux kit adds it with `./start --home`, and Compose with `NUTRITERM_LISTEN=0.0.0.0`. Compose uses `--container-network` to listen on the container’s private interfaces and publishes the port on host loopback. Never use that flag for native or host-network launches.

For an existing private HTTPS reverse proxy, use a dedicated hostname.

1. Configure the [source download](#source-for-remote-users). Set `--origin https://diary.example.org` for a native build. With the Linux kit or Compose, set `NUTRITERM_WEB_ORIGIN` to your address before every start.
2. Serve from the origin root. Check that the printed origin matches the browser address.
3. Preserve the original `Host`, `Origin` and `Authorization` headers. Keep request bodies and authorization headers out of logs. Disable caching or follow `Cache-Control`, which only allows keeping the interface’s own files.
4. Check `/healthz` using the expected Host header. It returns 204 without authentication.

## Verify

From the source root, [build the renderer](../renderer/README.md), install [Go 1.23+](https://go.dev/doc/install) and use the local Playwright installation.

```sh
rustup component add rustfmt &&
renderer/node_modules/.bin/playwright install chromium &&
bash web/tests/verify.sh renderer
```

On a fresh Linux machine, the browsers can need extra system libraries. Use `renderer/node_modules/.bin/playwright install --with-deps chromium`, which requires administrator access.

- **Other browsers** — Install `firefox` or `webkit` the same way and name them in `BROWSERS`, such as `BROWSERS="chromium firefox webkit"`. They run side by side.
- **Other assets** — Add the folder as a second argument, such as `desktop/dist`. The default is `local-desktop/dist` in the renderer.
- **Screenshots** — Set `CAPTURE` to an absolute directory for pictures of the synthetic diary.

The checks run Rust tests, then start two real web clients and a temporary loopback sync server. They exercise both setup choices, edits, first approval, subsequent sync, disconnect, lock and reopen. A second part, `edits.mjs`, loses replies, restarts and kills the host, and lets sessions expire in the middle of edits. `assistants.mjs` covers assistant keys, and `transfers.mjs` keeps other tabs busy during large syncs.
