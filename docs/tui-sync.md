# Standalone And Self-Hosted Diaries In The Terminal

| At First Launch | Keys | Where Your Diary Lives |
| --- | --- | --- |
| **Standalone** | **Enter** | On this device |
| **Self-hosted** | **↓**, then **Enter** | On this device, with a shared copy on your server |

Read the short notice, then press **Enter** to acknowledge it. Press **d** to read the full disclaimer or **Esc** to go back. Self-hosted setup opens after you acknowledge the notice.

Existing diaries keep their setup. To change modes, press **o**, then **s** for **Options → Sync & Storage**. The terminal and desktop share a pairing if they use the same diary folder. Each app has its own automatic sync setting.

## Connect Your Server

1. [Start your server](self-hosting.md) and [create a device file](self-hosting.md#create-a-device-key). Use one private file per device. The server operator and anyone with the file can read the diary. The file also allows edits.
2. [Back up](migrate.md#keep-a-recoverable-copy) before combining existing diaries. If you logged the same meal independently on two devices, both entries will stay.
3. Open **Sync & Storage**. Enter your server’s address and press **Enter**. On [your home network](self-hosting.md#home-network) that’s one like `http://192.168.1.20:8174`. On the server computer or through an [SSH tunnel](self-hosting.md#another-computer), use `http://127.0.0.1:8174`. Anywhere else, use HTTPS.
4. Type the **path** to the device file, such as `~/laptop.token`. Keep the key itself in the file. Press **Enter** to save the pairing and preview changes. The preview leaves both diaries unchanged.
5. Check the counts, including deletions. Press **a** to apply or **Esc** to cancel the transfer and keep the pairing. Press **p** in sync settings to preview again if either diary changes.

### Review Conflicts

Nutriterm combines independent edits locally. When two edits disagree, choose which to keep. Keep a meal and its entries together.

| Key | Action |
| --- | --- |
| **↑** / **↓** | Move between conflicts |
| **PgUp** / **PgDn** | Read long values |
| **l** / **r** | Keep the local / server version of one record |
| **L** / **R** | Pick a side for all conflicts, then adjust individual records |
| **a** | Review your choices and check removals on both sides |
| **y** / **Esc** | Confirm or go back |

### Share Optional Foods

Every client includes the bundled foods. If a diary uses Branded, DSLD or Open Food Facts, each device needs the same catalog. Phones can’t open those computer catalogs. One missing food pauses the whole transfer.

To [share custom copies](../self-host/README.md#share-optional-foods), back up first. On the computer with the catalog, press **c** in sync settings to review the foods and **y** to copy them with the same nutrients.

## Sync And Disconnect

- **Sync now** — Press **F8** in Diary to sync or review paused changes. Quitting keeps your local edits.
- **Automatic sync** — Complete a manual sync in this session, then press **a** in sync settings to turn automatic sync on for this pairing. Press **a** there again to turn it off.
- **Return to Standalone** — Press **d**, then **y** in sync settings. Both diaries stay intact. This removes the pairing for the terminal and any desktop app sharing that folder. [Revoke the device](self-hosting.md#upgrade-or-remove-the-server) on the server to invalidate its key.
- **Scripts** — Use the [sync commands](../self-host/README.md#connect-a-diary) without opening the terminal app. Scripts never start automatic sync.

<details>
<summary><strong>When Automatic Sync Runs</strong></summary>

The terminal app syncs only while open. It waits about five seconds after you stop editing and checks about every two minutes otherwise. It waits while you fill out a form or select entries. Conflicts and removals pause automatic sync for review.

After a failed request, the app retries after 15 seconds, 30 seconds, one minute, two minutes, four minutes and then every five minutes until it succeeds. If you quit, it retries when you next open the app.

</details>
