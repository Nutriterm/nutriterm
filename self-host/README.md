# Nutriterm Sync

**1.0.0** · [Upgrade guide](../docs/migrate.md) · [Terminal](../docs/tui-sync.md) · [Desktop](../desktop/README.md) · [Phones](../docs/phones.md) · [Web](../web/README.md)

**One installation serves one person.** Every paired device can read and edit the entire diary. The server operator can read it too. The terminal, desktop and phone apps work offline. The browser needs its web host.

**For your first install, follow the [step-by-step guide](../docs/self-hosting.md).** One command sets up the Linux kit or Docker with ready-made images. It also covers [phones](../docs/self-hosting.md#phone) and [recovery](../docs/self-hosting.md#backup-and-recovery).

The commands on this page build Sync from source with Compose. [Set up Docker](../docs/self-hosting.md#prepare-docker) and [extract the full application source](../docs/self-hosting.md#from-source) first. From the folder containing `Cargo.toml`, run `cd self-host` once. Check that `compose.yaml` and `transfer.sh` are here.

## Start Your Server

**Upgrading?** [Keep your existing project name](#manage-devices-and-upgrades). Compose uses the name `nutriterm` by default, wherever this folder is. A different `COMPOSE_PROJECT_NAME` selects a separate diary.

For Sync alone, run these commands inside `self-host`.

```sh
docker compose config -q &&
docker compose up -d --build &&
sh transfer.sh pair laptop
```

The final command prints the private folder containing `laptop.token`. Choose a unique name per device and [transfer the file privately](../docs/self-hosting.md#create-a-device-key). Anyone with it can read and change the diary. Keep keys out of messages and command arguments. The server keeps only a digest after transfer. Store volumes and backups on storage you trust.

| Connection | What To Use |
| --- | --- |
| App on the server | `http://127.0.0.1:8174`. Set `NUTRITERM_PORT` before startup to change the local port. |
| [Your home network](../docs/self-hosting.md#home-network) | Set `NUTRITERM_LISTEN=0.0.0.0` before startup and use the server’s address, such as `http://192.168.1.20:8174` |
| [Phone away from home](../docs/self-hosting.md#phone) | A private HTTPS address with a trusted certificate |
| [Another computer](../docs/self-hosting.md#another-computer) with SSH | A tunnel |

Keep the service private. Compose accepts connections from this computer only unless you set `NUTRITERM_LISTEN`. Sync answers only devices on private networks, and clients refuse plain HTTP elsewhere. They don’t follow redirects. A working Sync server returns HTTP 204 for `GET /healthz`.

<details>
<summary><strong>Run Sync Without Docker</strong></summary>

On Linux or macOS, [install Go](https://go.dev/doc/install) and check `go version` for Go 1.23+. [Extract the full source](../BUILDING.md#open-the-source-folder) and open a terminal in `self-host`, the folder containing `go.mod`. Build and start the server.

```sh
go build -o nutriterm-sync . &&
./nutriterm-sync serve
```

Open a second terminal in the same folder and run `./nutriterm-sync pair laptop /path/to/new-file.token`. Data lives in `./data`. For another folder, set `NUTRITERM_SYNC_DATA` for every command. Only one server can use a given folder at a time.

</details>

## Add The Browser

Select both services. Repeat the `export` line in each new terminal. To change the local Web port, set `NUTRITERM_WEB_PORT` before starting and use that port in your browser.

```sh
export COMPOSE_FILE=compose.yaml:compose.web.yaml
docker compose config -q &&
docker compose up -d --build &&
sh transfer.sh browser-key
```

1. Open [Nutriterm Web](http://127.0.0.1:8175) on this computer. Select `browser.key` from the private folder the script printed. Anyone with that file and access to the app can edit the diary.
2. Choose **Standalone** for a local web diary. To share the diary, run `sh transfer.sh pair webhost`, choose **Self-hosted**, select `webhost.token` and review the transfer.
3. Pair each installed app separately with **Sync on port 8174**. Every browser that unlocks this web host shares the same diary and pairing.

The two services share a private container network. Both ports accept connections from this computer only unless you set `NUTRITERM_LISTEN`. Each service uses its own volume. The Web volume holds the browser key, pairing and unsynced edits. A [full backup](#the-server) saves both volumes.

For another computer, use [your home network](../docs/self-hosting.md#home-network) or an [SSH tunnel](../docs/self-hosting.md#another-computer). If you already use an HTTPS proxy for Web, set `NUTRITERM_WEB_ORIGIN` to the exact browser address and `NUTRITERM_SOURCE_URL` to your source download before `docker compose up`. Do the same in each new terminal, or save both in a file named `.env` in this folder. See the [web host guide](../web/README.md#operating-the-host).

## Connect A Diary

**Back up both diaries first.** Start with an empty diary on the second device if possible. Two independent logs of the same lunch remain two entries.

| Client | How To Connect |
| --- | --- |
| [Desktop](../desktop/README.md) | Open **Settings → Diary mode**, enter the server address and select the device file. Review the counts, then select **Apply changes**. |
| [Phone](../docs/phones.md#first-launch) | Open **More → Storage & Sync**, enter the Sync address and paste your device key. Review and approve the first transfer. |
| [Web](../web/README.md) | Use a separate diary folder. If running the companion directly, start it with `--sync-server`. Select its own device file under **Settings → Diary mode**. |
| [Terminal](../docs/tui-sync.md) | Press **o**, then **s**. The terminal and desktop share a pairing when they use the same local diary folder. |

Sync starts in manual mode. Use **Sync now** or **F8** in the terminal. Each app can enable automatic sync after the first review. **Disconnect** keeps the local diary.

### Command Line

Use the matching terminal build. Substitute your server address and device file path.

```sh
nutriterm sync connect --server http://127.0.0.1:8174 --token-file /path/to/laptop.token
nutriterm sync preview
```

The preview downloads the server copy and compares it locally. Check the counts, then run the `nutriterm sync apply --preview …` command it prints to approve the first upload. Avoid edits during a transfer. If the local diary, server state or pairing changes, preview again.

- `nutriterm sync now` exchanges later changes.
- `nutriterm sync status` shows the address without contacting the server.
- `nutriterm sync disconnect` removes local pairing settings.
- Scripts can add `--json` to any of these commands.

### What Sync Includes

| Shared | Stays On Each Device |
| --- | --- |
| Meals, food logs, custom foods, recipes, templates, notes, activities, measurements, nutrition and water targets, profile | Appearance, device key, import history and food catalogs |

A complete snapshot can be up to 32 MiB. Keep your apps on matching builds. All clients include the bundled foods. For optional foods, install the same catalog on each device or [use custom copies](#share-optional-foods).

Nutriterm compares both diaries with their last shared version. Independent changes can combine. For example, move a food to another meal on one device and adjust the portion on another. The portion, unit and food stay together. A weight correction can combine with a note edit. Water pours can combine when both devices kept the original pours.

### Review Changes

**Automatic sync pauses for conflicts and removals.** Review conflicting amounts, edits to deleted entries and uncertain changes. Keep a renamed meal and its moved foods together.

- **Desktop and Web** — Choose a side for each conflict. **Next unresolved** finds the ones you haven’t decided. **Set all choices…** covers every page, and you can still change single ones before applying.
- **Command line** — Try `nutriterm sync preview --prefer local` or `nutriterm sync preview --prefer remote` to preview one choice for all conflicts. Check the local and server removal counts before running the printed command. Only add `--confirm-removals` once you accept those counts.
- **After restoring** — Keep an offline copy before reconnecting. A later server deletion can remove the restored record.

If the connection drops, keep working locally. Retry manually or let the active client retry. A fresh pairing needs a new preview and approval. The browser still needs its web host while Sync is offline.

<details>
<summary><strong>Recipe, Template And Catalog Compatibility</strong></summary>

A recipe can carry an automatic serving count or a measured finished batch weight. An older recipe without either keeps its saved serving size. A single meal template adds food. Only a day template can replace an existing day.

Optional catalog entries include a short name to identify missing foods. Older transfers may show just the catalog and source ID. A name alone can’t confirm a match. If an ID or nutrient value differs, sync pauses and keeps the local diary intact.

</details>

### Share Optional Foods

Packaged foods you log on a phone sync by themselves. Your other devices get a custom food with the same nutrients.

A computer’s optional catalog holds more detail, so there you decide. One missing food pauses the whole transfer to a phone. On the computer that has the catalog, replace its references with custom copies that can sync everywhere.

1. **Back up first.** Making copies clears undo history. Restore the backup to go back.
2. Open the review and check the proposed changes.
3. Confirm, then preview sync as usual.

| Device | Review | Confirm |
| --- | --- | --- |
| Desktop or Web | **Review custom copies** in the sync panel | **Use custom copies** |
| Terminal | **c** in sync settings | **y** |
| Command line | `nutriterm sync portable` | `nutriterm sync portable --apply` |

A copy keeps the name, brand, nutrients and servings. Logged weights, units, dates, recipes and saved templates stay the same. Nutriterm checks every nutrient before saving. One failed check cancels the entire change.

<details>
<summary><strong>How Copies Handle Later Changes</strong></summary>

- Copies are made only on request. Logging a different optional food can pause sync to phones until you copy it too. An existing copy is used from the next sync.
- Later catalog updates leave copies alone. A food with revised nutrients gets its own copy.
- The copy becomes a custom food without a catalog ID. Servings lighter than 0.001 g or heavier than 100 kg are omitted.
- Two devices with the same catalog make the same copy, even offline. The same product from a phone and from a computer catalog stays two foods because the phone’s has fewer nutrients.
- A bundled food that differs between builds pauses sync. Update both apps to matching builds.

</details>

## Back Up And Restore

### The Server

The [step-by-step guide](../docs/self-hosting.md#backup-and-recovery) compares a full backup with a copy of the synced records. To stop both services, select both files in this terminal. For Sync alone, use `export COMPOSE_FILE=compose.yaml` instead. Set your usual `COMPOSE_PROJECT_NAME` first if you use one.

```sh
export COMPOSE_FILE=compose.yaml:compose.web.yaml
docker compose stop
sh transfer.sh backup
docker compose start
```

Check that the script printed a new private backup folder. The last command restarts the services even if the backup failed. The folder holds `sync.tar` and, with Web, `web.tar`. **These archives contain your diary and keys in plain form.** Store a private copy on another disk.

The script locates containers by project name and checks each archive. It refuses to run while either service is up or if the web diary’s container is missing. Add a date, such as `sh transfer.sh backup 2026-03-06`, to take the web diary from its [automatic backup](../docs/self-hosting.md#go-back-a-few-days) of that day.

1. To [restore beside the original](../docs/self-hosting.md#restore-a-full-backup), choose a new `COMPOSE_PROJECT_NAME` and free ports. Run `sh transfer.sh restore FOLDER` with your backup folder. The project must have no diary.
2. Check the restored web diary and synced records before [returning to the original address](../docs/self-hosting.md#use-the-restored-copy-from-now-on). Use the restored project name for all later commands.
3. Unlock with the original browser key. Pair devices again. Sync gets a new diary identity, so each device reviews a fresh merge.

### A Device

Use **Save backup…** or `nutriterm backup /path/to/new-folder` for a full local SQLite copy. It includes local history and the food library and leaves out the device key. Keep this personal data private.

To recover deleted entries, keep the backup untouched. Open a separate copy offline.

- **Desktop** — Run `nutriterm-desktop --data-dir /path/to/new-folder`.
- **Terminal** — Set `NUTRITERM_DATA_DIR` and use a configuration with no `data_dir` override.

A local copy remembers its last sync even without a key. Pairing it with the same server can apply later deletions again. Copy missing entries into a current diary before syncing, or restore the server snapshot to a fresh server and review each device before reconnecting. Scripts can check the preview’s `removed_local` and `removed_remote` counts.

### Synced Records Only

This saves the records that reached Sync while the server runs. It leaves out the web diary, unsynced edits and keys. If nothing has synced, it stops without creating a file.

```sh
sh transfer.sh backup-sync
```

Restore those records into an unused Compose project and volume. Open a new shell in this directory so the original project keeps its settings. Choose a free local port and substitute the actual backup file. The first line leaves the browser service out of the restore.

```sh
export COMPOSE_FILE=compose.yaml
export COMPOSE_PROJECT_NAME=nutritermrecovered
export NUTRITERM_PORT=8176
docker compose build
docker compose run --rm --no-deps -T sync restore - < /path/to/diary.backup.json
docker compose up -d
sh transfer.sh pair recovered-laptop
```

A restore creates a new diary identity. It refuses to overwrite a diary. Open the recovered diary on a fresh device first and inspect its contents. Old credentials do not transfer. Back up existing clients before disconnecting and reconnecting them. A first merge with the new history can bring back older records. A missing entry in a restored backup alone cannot delete a newer local entry.

For a native server, use `./nutriterm-sync backup /path/to/new.json` and `NUTRITERM_SYNC_DATA=/path/to/new-data ./nutriterm-sync restore /path/to/new.json`.

## Manage Devices And Upgrades

List devices first. To block future sync requests from a lost device, replace `laptop` in the second command with its name. Revocation leaves any local copy on the device.

```sh
docker compose exec -T sync /nutriterm-sync devices
docker compose exec -T sync /nutriterm-sync revoke laptop
```

**To upgrade,** run `docker compose ls -a` first to find your existing project. Earlier builds often used the folder name, `self-host`. If it isn’t called `nutriterm`, the upgrade opens empty volumes unless you name it.

1. In the updated source’s `self-host` folder, set your old project name in each terminal. Replace `self-host` with that name. For Sync alone, use `COMPOSE_FILE=compose.yaml`. Skip this step if the project is already called `nutriterm` and has both services.

   ```sh
   export COMPOSE_PROJECT_NAME=self-host COMPOSE_FILE=compose.yaml:compose.web.yaml
   ```

2. Run the upgrade.

   ```sh
   sh transfer.sh upgrade
   ```

3. Check the web diary before updating and syncing your other devices.

It builds the new version while the old one keeps running, saves a full backup in `private` and switches over with the same ports and settings. If the build or the backup fails, the old version stays.

## Source Code

Nutriterm Sync uses GNU AGPL version 3 only. The API links to `GET /source.zip`. A paired device can use its existing authorization to download this server’s exact source, license files and build instructions. Extract the archive and run `go build -o nutriterm-sync .` with Go 1.23 or newer.

The archive is embedded at build time. Keep the source offer available in modified deployments and include new build inputs in `sourceFiles`.

## Sync Protocol

Each device has its own bearer token. A complete snapshot can be up to 32 MiB.

1. **Read** — `GET /v1/diary` returns a diary ID, revision, schema and records. Store the response ETag with that exact snapshot. A later GET with `If-None-Match` can return 304. Reuse the saved snapshot or fetch again without the header if it’s missing.
2. **Write** — Send the entire merged snapshot to `PUT /v1/diary` with the ID and revision you read. The server increments the revision and returns the new revision and diary ID.
3. **Handle a mismatch** — HTTP 409 means the ID, revision, parent or schema didn’t match. Fetch the current diary and confirm its identity before merging again. Never overwrite a different diary.

To skip a second download, send `Nutriterm-Ack: etag` on PUT. The JSON acknowledgment can include the next GET’s validator in `etag`. Only reuse it with the corresponding saved snapshot and updated revision. Older servers may omit it. In that case, fetch normally.

### Revision History

Send `Nutriterm-History: ids` on GET to also get `history`, the random IDs of the newest 1,000 revisions with the newest last. An ID is 16 lowercase hex digits. Older servers leave `history` out.

If you got a `history`, leave it out of the PUT and add two fields. You can then also compress the body and send `Content-Encoding: gzip`. The 32 MiB limit applies before compression.

- `parent` is the ID of the revision you read, omitted while the history is empty.
- `next` is a new random ID for the revision you are making.

The history answers two questions.

- **Did the server go back to an older copy?** If your last known revision has another ID there, the server holds an older copy that went on without you. Compare both diaries as on a first sync.
- **Did a lost upload arrive?** If a reply gets lost or a repeated upload returns 409, look for your `next`. The upload arrived if it is there.

### What A Later Version Can Add

`schema` says whether an app can work with a diary at all. An app that finds a higher number than its own (3 in 1.0) changes nothing on either side and asks for an update. Raise it only for a change that an older app would misread. New kinds of records and new fields leave it alone. Every app from 1.0 on keeps them and sends them back, also when it edits the same record.

What an app does with something it doesn’t know:

- A record of an unknown kind merges as a whole. If two devices changed it, a person chooses.
- An unknown field merges by itself, apart from the fields around it. A person’s choice of a side reaches it only if both devices changed that field.
- A food stays in the diary while unknown data names its key.

What a new kind or field has to respect:

- **Kind**. One record, `{"kind": value}`, under `kind/ID`, or under `kind` if there is only one. `setting` takes no other names, so a new setting is a new kind.
- **Field**. It goes in `entry`, `entry.item`, `activity`, `food`, `template` or `profile`, and it’s optional. It must still be right after an older app has changed the fields it knows. Nothing else can grow, which includes template items, ingredients, portions, nutrients, catalog references, meal slots and measurements.
- **Known fields** keep their type and their set of values.
- **Numbers** stay within ±9007199254740991. Text and field names have no control characters.
- **Foods** are named by their whole key, `food/ID`. Expect that one can be missing. Editing a food or a template in an older app makes a new record without the added fields.
- **The top level** of a download or an upload has a fixed set of fields. Offer a new one only to apps that ask for it with a request header, as with `Nutriterm-History`.

An app that is updated already has the data its earlier version didn’t know. It must take that over when it first opens the diary, before it syncs, or the data looks deleted. The desktop and terminal core keeps it in `sync_unused`, and raises the version of the diary file when it does this. The phone has it in its copy of the last sync, and counts up `syncMeta.scope`.
