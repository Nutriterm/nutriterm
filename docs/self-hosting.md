# Run Nutriterm On Your Own Server

You only need a server to share a diary or open it in a browser. For one local diary in an installed app, choose **Standalone**. You can add Sync later, or disconnect and keep your local copy.

| What You Want | Where To Start |
| --- | --- |
| Web and Sync on Linux x86-64, without Docker | [Linux kit](#linux-kit) |
| Web and Sync with Docker on Linux or macOS, x86-64 or ARM64 | [Docker Compose](#docker-compose) |
| One diary across your installed apps | [Sync only](#sync-only) |
| Only a browser diary | [Linux kit](#linux-kit) with `./start web` or [build Web](../web/README.md#start-a-standalone-diary) |
| A phone or another computer on an existing server | [Connect another device](#connect-another-device) |

**One installation serves one person.** Anyone with a paired device or access to the server can read and change the diary. [Back up existing diaries](migrate.md#keep-a-recoverable-copy) before pairing or upgrading. For a first test, start with empty diaries.

There’s no server package for Windows. On ARM Linux, use Docker. WSL2 hasn’t been tested.

## Linux Kit

On Linux x86-64, run this as a regular user.

```sh
curl -fsSL https://github.com/Nutriterm/nutriterm/releases/latest/download/install.sh | sh -s -- --server &&
~/nutriterm-server/start
```

It checks the download, puts the kit in `~/nutriterm-server` and starts Web and Sync. Your diary and keys are separate, in `~/NutritermServer`. You don’t need a compiler or a database.

1. Wait for **Nutriterm ready**. Leave the terminal open.
2. [Open your diary](#open-your-diary) with `browser.key` and, for Sync, `webhost.token` from `~/NutritermServer`.
3. Press **Ctrl+C** to stop. Closing the terminal also stops the server.
4. To return, run `~/nutriterm-server/start` again.

Where this guide says to run `./start`, open the kit’s folder first with `cd ~/nutriterm-server`.

- **Web and Sync** — `./start`
- **Web only** — `./start web`
- **Sync only** — `./start sync`, then [connect a device](#connect-another-device). It prints `Sync address http://127.0.0.1:8174` in place of **Nutriterm ready**, and you can skip the browser steps.

To start it whenever the computer starts, follow **Keep It Running** in the kit’s `OPERATIONS.md`. It also covers changing folders and ports.

<details>
<summary><strong>What The Kit Needs</strong></summary>

Ubuntu 22.04, Debian 12 and Fedora, or newer, have what the kit needs. On another Linux, check `uname -m` for `x86_64`, `getconf GNU_LIBC_VERSION` for glibc 2.34 or newer and `bash --version` for Bash 4.3 or newer. If a minimal system misses a tool, install it first.

- **Ubuntu or Debian** — `sudo apt update && sudo apt install curl ca-certificates bash coreutils grep tar gzip util-linux libgcc-s1`
- **Fedora** — `sudo dnf install curl bash coreutils grep tar gzip util-linux libgcc`

If glibc is too old, use [Docker](#docker-compose).

</details>

<details>
<summary><strong>Install The Kit By Hand</strong></summary>

Download `nutriterm-server-1.0.0-x86_64-unknown-linux-gnu.tar.gz` and `SHA256SUMS` from the [release page](https://github.com/Nutriterm/nutriterm/releases/tag/v1.0.0) into a new folder. The checksums are on [nutriterm.com](https://nutriterm.com/checksums) too. Open a terminal there as a regular user.

```sh
kit=nutriterm-server-1.0.0-x86_64-unknown-linux-gnu &&
sha256sum --ignore-missing -c SHA256SUMS &&
tar -xzf "$kit.tar.gz" &&
cd "$kit" &&
./start
```

</details>

## Docker Compose

**Upgrading?** [Back up and keep the existing project name](#upgrade-or-remove-the-server). A different name can open a separate, empty diary.

### Prepare Docker

1. On Linux or macOS, [install Docker with Compose](https://docs.docker.com/compose/install/). Docker Desktop includes Compose. For Linux Engine, install the [Compose plugin](https://docs.docker.com/compose/install/linux/). Start Docker and wait for it to be ready.
2. Run `docker ps` as your regular user. If it fails on Linux, see [Docker’s post-install steps](https://docs.docker.com/engine/install/linux-postinstall/). Using `sudo` can drop your settings and leave key files owned by root.
3. Run `docker compose version`. Use Compose 2.17 or newer.

### With Ready-Made Images

```sh
curl -fsSL https://github.com/Nutriterm/nutriterm/releases/latest/download/install.sh | sh -s -- --docker
```

It puts a small Docker kit in `~/nutriterm-docker-1.0.0`, starts Web and Sync and prints where your two key files are. The images are downloaded, so nothing compiles. [Open your diary](#open-your-diary) with those files.

Everywhere this guide says `self-host`, use the kit’s folder instead. Its README covers backups and upgrades.

<details>
<summary><strong>Start The Docker Kit By Hand</strong></summary>

Download [`nutriterm-docker-1.0.0.tar.gz`](https://github.com/Nutriterm/nutriterm/releases/download/v1.0.0/nutriterm-docker-1.0.0.tar.gz) and open a terminal in the same folder.

```sh
tar -xzf nutriterm-docker-1.0.0.tar.gz &&
cd nutriterm-docker-1.0.0 &&
docker compose up -d &&
sh transfer.sh browser-key &&
sh transfer.sh pair webhost
```

</details>

### From Source

Compose can build the images itself. You don’t need Rust, Go or Node on your computer.

1. Download the full application source, [`nutriterm-1.0.0-source.tar.gz`](https://github.com/Nutriterm/nutriterm/releases/download/v1.0.0/nutriterm-1.0.0-source.tar.gz). Extract it and open a terminal in the folder with `Cargo.toml` and `self-host`.
2. Build and start both services. The first run downloads and compiles everything. It took about five minutes on a 12-thread test machine, and a small server needs longer.

   ```sh
   cd self-host &&
   export COMPOSE_FILE=compose.yaml:compose.web.yaml &&
   docker compose config -q &&
   docker compose up -d --build &&
   docker compose ps
   ```

3. Once both services are running, create the two key files in the same terminal. Do this only once.

   ```sh
   sh transfer.sh browser-key &&
   sh transfer.sh pair webhost
   ```

The commands print **two different folders**. The first contains `browser.key` and the second contains `webhost.token`. Keep both files private and out of your source archive. [Open your diary](#open-your-diary).

### Stop And Restart With Compose

The services start again with Docker after a reboot. Run `docker compose stop` to pause them. To restart, open a new terminal in the source folder.

```sh
cd self-host &&
export COMPOSE_FILE=compose.yaml:compose.web.yaml &&
docker compose up -d
```

In the Docker kit, `docker compose up -d` in its folder is enough.

- **Use the same settings in each terminal.** If you serve the web diary at your own address, that includes `NUTRITERM_WEB_ORIGIN` and `NUTRITERM_SOURCE_URL`. For your home network, it’s `NUTRITERM_LISTEN`. Without them, `up` puts the diary back on this computer’s address only. To set them once, save them in the file named `.env` beside `compose.yaml`, one per line.
- **Keep both Docker volumes.** The Web volume holds local edits and pairing details. The Sync volume holds the shared copy and device registry. Never remove volumes to fix a startup problem.

## Sync Only

Choose this if you use only installed apps. A phone can sync without Web.

- **Linux kit** — Install [the kit](#linux-kit) and run `./start sync` in its folder. Leave that terminal open.
- **Docker kit** — Change `.env` to `COMPOSE_FILE=compose.yaml`, then run `docker compose up -d`.
- **Docker from source** — [Prepare Docker](#prepare-docker) first. In a fresh terminal in the source folder, run

  ```sh
  cd self-host &&
  docker compose -f compose.yaml config -q &&
  docker compose -f compose.yaml up -d --build
  ```

Next, [connect a device](#connect-another-device). You can skip the browser key. For a native Go build, see [Start Your Server](../self-host/README.md#start-your-server).

## Open Your Diary

If the server has no screen, [open an SSH tunnel](#another-computer) with both ports and copy the keys to your computer first.

1. Open [http://127.0.0.1:8175](http://127.0.0.1:8175). Select **Choose browser key** and open `browser.key`. Every tab uses the same diary.
2. Choose **Standalone** to keep edits on the web host. To share the diary, choose **Self-hosted**, open `webhost.token`, review the transfer and select **Apply changes**. To change modes later, open **Settings → Diary mode**.
3. Press **/** and log one food. If paired, open **Sync settings** and select **Sync now**. Automatic sync is optional and needs an active client.
4. Select **Settings → Lock diary** when you finish. Restarting the server ends browser sessions. Unlock again with the same browser key.

## Extra Barcodes In Web

Looking up a barcode or searching online works without any setup. Your server sends the request, and Nutriterm asks before the first barcode lookup. [See what is sent](logging.md#look-up-a-barcode-online).

You can also keep 520,432 packaged foods on the server and find them offline by barcode or name. Downloads are off by default. To allow one, keep your existing folder, ports and other settings.

- **Linux kit** — Stop the server with **Ctrl+C**. Run `NUTRITERM_WEB_BARCODE_DOWNLOADS=1 ./start` (add `web` for Web alone). For a service, set the flag when you create the service file.
- **Docker Compose** — From `self-host` with the same project, `COMPOSE_FILE` and web address as before, run `NUTRITERM_WEB_BARCODE_DOWNLOADS=1 docker compose up -d web`.

Unlock the diary again. Open **Settings → Barcodes → Get more barcodes** and choose **Download · 112 MB**. The server downloads a fixed [Open Food Facts extract](https://github.com/TerjeRu/lethio-food-db/releases/tag/off-derived-build19) from GitHub without sending your barcodes or diary.

Check the label before you save a product. Starting Web again without the flag turns off further downloads and keeps the installed library.

## AI Assistants

An assistant with its own key can read this diary and log food. Make one in **Settings → Connections**. Until then `/mcp` is off. [Set it up](assistants.md#through-your-own-server).

## Connect Another Device

**Sync uses port 8174. Web uses port 8175.** At first both accept connections from the server computer only. Choose how to reach Sync, then [create a device key](#create-a-device-key).

| Device | Sync Address |
| --- | --- |
| An app on the server computer | `http://127.0.0.1:8174` |
| [Phones and computers at home](#home-network) | The server’s address on your network, such as `http://192.168.1.20:8174` |
| [A phone away from home](#phone) | A private HTTPS address with a trusted certificate, such as `https://sync.example.org` |
| [Another computer](#another-computer) with SSH | `http://127.0.0.1:8174` through a tunnel |

### Home Network

Devices on the same network can connect without a certificate.

1. Let them in when you start the server.
   - **Linux kit** — Run `./start --home`. If it starts with the computer, create the service file again with `./start service-file --home`, as in **Keep It Running** in the kit’s `OPERATIONS.md`.
   - **Docker** — Add the line `NUTRITERM_LISTEN=0.0.0.0` to the file named `.env` beside `compose.yaml`. Then run `docker compose up -d` as before.
2. Find the server’s address. The Linux kit prints it. Otherwise, look in the computer’s network settings. If your router can reserve an address, do that so it doesn’t change.
3. In the app, enter `http://192.168.1.20:8174` with your server’s address. A name such as `http://nas.local:8174` works too. For the browser diary, open port 8175 instead.

**Plain HTTP isn’t encrypted.** Others on your network could read your diary and the device key. If you share the network with people you don’t trust, use [HTTPS](#phone).

The apps only use plain HTTP at home addresses, and Sync and Web only answer devices on your network. Don’t forward these ports on your router. Health Connect on Android needs HTTPS. In a browser, so does the camera, and reloading the page asks for the browser key again.

**Can’t connect?** A firewall on the server may block the ports. On Fedora, run

```sh
sudo firewall-cmd --permanent --add-port=8174/tcp --add-port=8175/tcp &&
sudo firewall-cmd --reload
```

On Ubuntu with its firewall on, run `sudo ufw allow 8174:8175/tcp`.

### Another Computer

If you already use SSH to sign in to the server, you can open a [tunnel](https://man.openbsd.org/ssh#L) without an HTTPS certificate. On the other computer, replace `you@server` with your SSH login and leave the terminal open.

```sh
ssh -N -L 8174:127.0.0.1:8174 you@server
```

Use `http://127.0.0.1:8174` in the app. If you close the tunnel, you can keep logging locally. Changes wait for the next sync.

**No `ssh` command?** Run `sudo apt install openssh-client` on Ubuntu or Debian, or `sudo dnf install openssh-clients` on Fedora. macOS includes it.

**For browser access**, add `-L 8175:127.0.0.1:8175` before `you@server` in the SSH command. In a second terminal on your computer, copy the keys into a new private folder. This example uses the Linux kit. With Compose, replace each `NutritermServer` path with the corresponding folder printed under `self-host/private`. For Web alone, omit the `webhost.token` line.

```sh
mkdir -m 700 "$HOME/NutritermKeys"
scp you@server:NutritermServer/browser.key "$HOME/NutritermKeys/"
scp you@server:NutritermServer/webhost.token "$HOME/NutritermKeys/"
```

Then [open your diary](#open-your-diary) on this computer.

### Phone

At home, the [home network](#home-network) option is enough. **To sync anywhere, or to encrypt the connection, give Sync a private HTTPS address with a trusted certificate.** There are two ways to get one.

- **No domain or certificate yet?** [Tailscale](https://tailscale.com/docs/features/tailscale-serve) is the shortest route. It supplies both and renews the certificate, and you don’t open a port on your router. It’s a private network app from another company and needs a Tailscale account.
- **Already have a domain?** Use your own HTTPS proxy.

1. Set up the address with one of the two guides below. Point it at Sync, `http://127.0.0.1:8174` on the server. Port 8175 is for Web. Keep both ports closed to the public internet.
2. Open the address in the phone’s browser. A blank page or “not found” is normal and means the phone can reach Sync. Fix certificate warnings or timeouts before pairing.
3. [Create a device key](#create-a-device-key). In Nutriterm, use the same HTTPS address without any extra path.

<details>
<summary><strong>Use Tailscale</strong></summary>

These steps follow Tailscale’s own guides. We haven’t tested them ourselves yet.

1. Install Tailscale on the [server](https://tailscale.com/docs/install/linux) and your [Android phone](https://tailscale.com/docs/install/android) or [iPhone](https://tailscale.com/docs/install/ios). Sign in to the same account on both.
2. Check the server name on Tailscale’s **Machines** page. HTTPS puts the name in a [public list of certificates](https://tailscale.com/docs/how-to/set-up-https-certificates). Rename the machine first if the name reveals anything private. The list contains no diary data.
3. Start Sync, then run the command below on the server. Use **serve**. The similarly named **funnel** would make the server public.

   ```sh
   sudo tailscale serve --bg http://127.0.0.1:8174
   ```

4. If the command prints a setup link, open it and allow HTTPS. It then prints an address like `https://server.example.ts.net`. Keep Tailscale on at both ends.

Sharing resumes after a restart. To stop sharing, run `sudo tailscale serve --https=443 off`. Paired devices keep their local diaries.

</details>

<details>
<summary><strong>Use Your Own HTTPS Proxy</strong></summary>

Point the name at your server’s private address and use a **publicly trusted** certificate. Even if the server is private, you can get and renew one through a [DNS challenge](https://caddyserver.com/docs/automatic-https#dns-challenge). The terminal, desktop, web and Android apps won’t accept a private certificate authority such as mkcert or Caddy’s internal one, even if you install it on the device.

This example uses [Caddy](https://caddyserver.com/docs/install) as the [proxy](https://caddyserver.com/docs/caddyfile/directives/reverse_proxy), with [certificate files](https://caddyserver.com/docs/caddyfile/directives/tls) you renew separately. Run Caddy on the Sync computer. Replace the name, private address and file paths with yours.

```caddyfile
https://sync.example.org {
    bind 192.168.1.20
    tls /path/to/fullchain.pem /path/to/private-key.pem
    reverse_proxy 127.0.0.1:8174
}
```

Keep the `Authorization` header intact, allow 32 MiB per snapshot and disable caching and request-body logging. Avoid redirects. Check from another computer on the private network.

```sh
curl -sS -o /dev/null -w "%{http_code}\n" https://sync.example.org/healthz
```

Expect **204** with no redirects or certificate warning. Leave `/healthz` out of the app’s address.

This forwards Sync only. For a browser diary over HTTPS, see the [web host guide](../web/README.md#operating-the-host) and [matching source download](../web/README.md#source-for-remote-users).

</details>

### Create A Device Key

Open a second terminal on the server. Pick a unique name for each installation. Replace `phone` with `laptop`, for example, if you’re pairing a laptop.

| Setup | Command | Where To Find The File |
| --- | --- | --- |
| Linux kit, in its folder | `./start pair phone` | `~/NutritermServer/phone.token` |
| Compose, in `self-host` | `sh transfer.sh pair phone` | The private folder printed by the script |

**Each key gives full access to the diary.** Keep it out of chat, email, command arguments and screenshots.

- **Computer** — Copy the file over SSH, for example `scp you@server:NutritermServer/laptop.token .`, or use a USB drive.
- **Phone** — Use a secure note in a password manager you already use on both devices. Or copy the file over USB and open it as text on the phone.

Enter the Sync address and use the key in the app.

| App | Where To Pair |
| --- | --- |
| [Android or iPhone](phones.md#first-launch) | Open **More → Storage & Sync**. Enter the Sync address and paste the key in **Device key**. |
| [Desktop](../desktop/README.md#sync--backups) | Open **Settings → Diary mode**, enter the Sync address and select this device’s file. |
| [Terminal](tui-sync.md) | Press **o**, then **s**. Choose the server and type the path to this device’s file. |
| [Web](../web/README.md#connect-to-a-sync-server) | Pair the web host once with its own file. All browsers share that pairing. |

Review and approve the first transfer on each device. If the preview shows unexpected removals, cancel and check both copies. After pairing, delete the secure note and extra copies of that device key. The server no longer needs the device file.

**Check that changes go both ways.** If you haven’t logged a food yet, add one on the first device and sync. On the second device, sync and find that entry. Change its portion and sync again. Sync the first device and check that the same row shows the new portion. Logging the same meal twice creates two entries. See [conflicts and automatic sync](../self-host/README.md#what-sync-includes).

## Backup And Recovery

Make a **full backup** regularly and before every upgrade. You can export a **Sync-only copy** while the server runs, but it leaves out the web diary and keys.

| What It Saves | Full Backup | Sync-Only Copy |
| --- | --- | --- |
| The web diary, including a Standalone one | Yes | No |
| Web edits that haven’t synced | Yes | No |
| Records that reached Sync | Yes | Yes |
| Your keys | Yes | No |
| Can run while Nutriterm is open | No | Yes |

Phones, desktops and terminals keep their own diaries. Back those up in each app too.

### Make A Full Backup

**Linux kit** — Press **Ctrl+C** in Nutriterm’s window. For a service, use `systemctl --user stop nutriterm`. From the kit’s folder, run the backup command.

```sh
./start backup
```

It checks the copy and prints its filename, which starts with `nutriterm-backup-` in your home folder. To choose the name, use `./start backup /media/usb/diary.tar.gz`. Resume with `./start` or `systemctl --user start nutriterm`.

**Compose** — In `self-host`, select both services in this terminal before stopping them. For Sync alone, use `export COMPOSE_FILE=compose.yaml` instead. If you set `COMPOSE_PROJECT_NAME` at startup, set the same name here.

```sh
export COMPOSE_FILE=compose.yaml:compose.web.yaml
docker compose stop
sh transfer.sh backup
docker compose start
```

Check that the backup printed a new folder under `self-host/private`. The last command starts Nutriterm again even if the backup failed.

A full backup contains your diary and keys. Keep it private and copy it to another disk. Neither command replaces an existing file.

### Go Back A Few Days

The web diary and Sync each keep up to five daily backups by themselves, one for each day something changes. They share the disk with the diary, so keep making full backups.

1. Stop Nutriterm and make a full backup with a date. It takes the web diary from that day and everything else as it is now. If there is no backup from that day, the command lists the days it has.

   - **Linux kit** — `./start backup 2026-03-06`
   - **Compose** — `sh transfer.sh backup 2026-03-06`

2. [Restore it](#restore-a-full-backup) with the steps below.

To stop them, turn off **Automatic backups** in the web diary’s **Sync settings**. For Sync, set `NUTRITERM_SYNC_BACKUPS=0` before you start it. Its copies are in `automatic-backups` in the Sync data folder, and `nutriterm-sync restore` opens them like any [Sync-only copy](../self-host/README.md#back-up-and-restore).

### Restore A Full Backup

Restoring never replaces a diary. Restore into an **empty folder or project**.

- **Same computer** — The commands below open a separate copy on ports 8374 and 8375 so you can check it before switching.
- **New computer with no diary** — Leave out the `export` line to use the normal folder and ports. Open Web on port 8175, check the diary and go straight to [pairing](#pair-after-recovery).

**Linux kit** — From the kit’s folder, use the filename of your backup.

```sh
export NUTRITERM_SERVER_HOME="$HOME/RecoveredNutriterm" NUTRITERM_WEB_PORT=8375 NUTRITERM_PORT=8374
./start restore "$HOME/nutriterm-backup-DATE.tar.gz" &&
./start
```

**Compose** — From `self-host` in a new terminal, use the folder of your backup.

```sh
export COMPOSE_PROJECT_NAME=nutritermrecovered NUTRITERM_WEB_PORT=8375 NUTRITERM_PORT=8374
sh transfer.sh restore private/backup-DATE
```

For the separate copy, open [http://127.0.0.1:8375](http://127.0.0.1:8375) and unlock it with the original browser key. Check a few familiar days in Standalone. Wait to pair until the server is back at its usual address. For Sync alone, skip the browser steps.

To go back to an earlier copy, always use `restore`. Never put back a raw copy or a disk snapshot of the data folder.

### Use The Restored Copy From Now On

**Linux kit** — Stop both launches with **Ctrl+C**. If the original runs as a service, use `systemctl --user stop nutriterm` for that copy. In a fresh terminal in the kit’s folder, keep the old diary under an unused name and put the restored folder in its place.

```sh
test -d "$HOME/RecoveredNutriterm" &&
test ! -e "$HOME/NutritermServer-old" &&
mv -T "$HOME/NutritermServer" "$HOME/NutritermServer-old" &&
mv -T "$HOME/RecoveredNutriterm" "$HOME/NutritermServer" &&
./start
```

If you use a service, replace the last line with `systemctl --user start nutriterm`. Adjust the paths and ports if you chose different ones. If a move fails, check both folders before starting the server.

**Compose**

1. In the original project’s terminal, open `self-host` and set the original project name if needed. Run `docker compose -f compose.yaml -f compose.web.yaml stop`. Leave the original project stopped.
2. Open a **new terminal** in `self-host` and use the commands below to return the restored project to the usual ports. For Sync alone, omit `-f compose.web.yaml` in step 1 and use `COMPOSE_FILE=compose.yaml` here.

   ```sh
   export COMPOSE_PROJECT_NAME=nutritermrecovered COMPOSE_FILE=compose.yaml:compose.web.yaml
   docker compose up -d
   ```

Repeat that `export` in every later terminal, including before backups and upgrades. For custom ports or your own web address, set the original variables before `up`.

### Pair After Recovery

Reopen the web diary at its normal address, usually [http://127.0.0.1:8175](http://127.0.0.1:8175). Use the original `browser.key` or the copy in the restored data folder. With Compose, run `sh transfer.sh browser-key` for another copy. If you use Standalone, you’re done.

The restored copy counts as a new Sync server. **Old device keys won’t work.**

1. For Web, use the restored data folder’s new `webhost.token`. With Compose, run `sh transfer.sh pair webhost` to create one.
2. Review the transfer. Earlier unsynced edits can appear as conflicts. Choose **Keep all from web diary** to keep the web version. Entries deleted since the backup can come back.
3. Disconnect the other clients from the old server. [Pair each device](#create-a-device-key) with a fresh key and review its transfer.

### Copy Only The Synced Records

- **Linux kit** — Run `./start backup-sync "$HOME/synced.json"`. Restore it into an unused data folder with `./start restore-sync "$HOME/synced.json"`.
- **Compose** — Run `sh transfer.sh backup-sync`. See the [restore steps](../self-host/README.md#back-up-and-restore).

If nothing has synced, both commands stop without creating a file.

## Upgrade Or Remove The Server

**Pause automatic sync and close older clients.** Update Sync first, then Web and your apps. Apps on an older version keep syncing and pass on what a newer one adds. If a later version has to change the format itself, they pause and ask for an update. Keep the old release and backup until you’ve checked the diary and reviewed the next transfer.

### Upgrade The Linux Kit

**In the browser** — Open **Settings → Updates**, check for updates and choose **Download and install**. The server checks the publisher’s signature, saves a full backup to your home folder, replaces the kit and restarts. Unlock again with the same browser key. The kit’s `OPERATIONS.md` explains when this is available and how to turn it off.

**In a terminal** — Stop the old version and run the [install command](#linux-kit) again. If the server has a diary in the usual folder, it saves a full backup first.

<details>
<summary><strong>Upgrade The Kit By Hand</strong></summary>

1. Stop the old version. Extract the new archive beside it.
2. Select the original data folder and run `./start backup` from the **new** kit. An earlier kit’s backup command can miss the Standalone web diary and unsynced edits.
3. Check the full backup, then run `./start`. For a service, follow **Keep It Running** in the new kit’s `OPERATIONS.md` instead.

</details>

### Upgrade Compose

- **Docker kit** — Run the [install command](#with-ready-made-images) again. It downloads the new version, saves a full backup and switches over with the same ports and settings. By hand, extract the new kit beside the old one and run `sh transfer.sh upgrade` from the **new** folder.
- **From source** — Check `docker compose ls -a` for your project name. If it isn’t `nutriterm`, [set the old project name](../self-host/README.md#manage-devices-and-upgrades) first, in `self-host` in the new source. Then run `sh transfer.sh upgrade`. It builds the new version before it saves the backup and switches over.

### Revoke A Device Or Remove The Server

**Revoke a lost device** — Use `./start revoke phone` or `docker compose exec -T sync /nutriterm-sync revoke phone`. Disconnecting a device keeps its local entries.

**Remove the Linux kit** — Stop the server before deleting the kit’s folder. Keep your data folder, normally `~/NutritermServer`.

**Remove Compose containers** — Run `docker compose down` to keep the diary volumes. Keep the `self-host/private` folder if it holds backups or keys.

### Move To Another Computer

Make a [full backup](#make-a-full-backup). Stop the original server and keep its files. Transfer the backup privately to the new computer and [restore it](#restore-a-full-backup) with the same release. Check your dates and totals before [pairing devices](#pair-after-recovery) with the new address. Keep the original server stopped to avoid splitting later edits between two copies.

## Troubleshooting

| Symptom | First Check |
| --- | --- |
| Browser will not open | Use the exact printed origin. Check ports 8174 and 8175 and the service status. |
| A phone cannot connect | Join the right Wi-Fi or turn on Tailscale on both devices. Open the Sync address in the phone’s browser. At home, check [the option and the firewall](#home-network). With HTTPS, check the certificate and confirm the proxy points to Sync on 8174. |
| Another computer cannot connect | Check that Sync is running on the server and the SSH tunnel is still open. At home, check [the option and the firewall](#home-network). |
| Key refused | Select `browser.key` at unlock. Use a fresh device key at pairing. Check for a revoked device. |
| Changes missing | Confirm the same date and server on each device. Sync the sending client first and review on the receiver. Unsynced local changes remain on that device. |
| Backup says Nutriterm is running | Stop the launcher or its service. With Compose [select both files before stopping](#make-a-full-backup), even in a new terminal. |
| A new diary appeared after an upgrade | Stop and confirm the data directory or Compose project name before logging anything. Keep the original volumes. |
| HTTP 413 during sync | Check that your reverse proxy permits requests up to 32 MiB. The Sync server also limits each snapshot to 32 MiB. |
