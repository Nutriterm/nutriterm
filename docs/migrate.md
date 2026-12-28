# Bring An Existing Diary To 1.0

## Upgrade From 0.6.1

**Install 1.0 and confirm once.** Nutriterm upgrades your diary for you. Your entries and saved meals stay in place.

1. Close 0.6.1 and pause any scripts that write to the diary. Save a backup in a new directory. Keep your configuration file separately.

   ```sh
   nutriterm --version
   nutriterm info
   nutriterm backup "$HOME/nutriterm-0.6.1-backup"
   ```

2. Install Nutriterm for the [terminal](../TERMINAL.md#install-the-command) or [desktop](../desktop/README.md). Open your usual diary. Keep using the same folder if you chose a custom location.
3. In the terminal, type `upgrade` and press **Enter**. On desktop, choose **OK**. To quit without changes, press **Enter** on an empty line or choose **Cancel**.
4. Check a familiar day, a saved meal and your goals before you restart scripts or connect another device.

Before it changes anything, Nutriterm saves and checks a copy in a new `before-v2-…` folder beside the diary. If that fails, the upgrade stops.

**0.6.1 can’t open the upgraded diary.** You can [go back with a copy from before the upgrade](#go-back-to-061). Any later entries stay in 1.0.

- **Forgot the backup?** The terminal’s [install command](../TERMINAL.md#install-the-command) keeps the old program as `nutriterm-0.6.1` and prints the command that saves a backup with it. If you install by hand, keep the old program yourself. Installing 1.0 with Cargo replaces it.
- **Several apps on one diary?** Update every app that shares it. If you use Sync, [review the first transfer](self-hosting.md#connect-another-device) before you turn on automatic sync. Logging a meal separately on two devices can create duplicates.

<details>
<summary><strong>Try The Upgrade On A Copy First</strong></summary>

Save the backup above. Then run this in the extracted **1.0** terminal folder on Linux or macOS. The first command stops the block if the trial directory already exists.

```sh
mkdir -m 700 "$HOME/nutriterm-trial" &&
cp -R "$HOME/nutriterm-0.6.1-backup" "$HOME/nutriterm-trial/diary" &&
printf 'data_dir = "%s"\n' "$HOME/nutriterm-trial/diary" > "$HOME/nutriterm-trial/config.toml" &&
./nutriterm --config "$HOME/nutriterm-trial/config.toml"
```

Reuse the last line to reopen the trial. If you installed the command, use `nutriterm` in place of `./nutriterm`.

A script has to ask for the upgrade itself. On the copy, run `./nutriterm --config "$HOME/nutriterm-trial/config.toml" --upgrade-diary info`. For desktop, use `nutriterm-desktop --data-dir /absolute/path/to/copy --upgrade-diary`.

</details>

### Go Back To 0.6.1

Version 0.6.1 can’t open an upgraded diary, but it can open a copy from before the upgrade. Entries you added in 1.0 stay in the 1.0 diary.

1. Close every Nutriterm app. Extract the [0.6.1 download](https://github.com/Nutriterm/nutriterm/releases/tag/v0.6.1) into its own folder if you no longer have the old command.
2. Find your copy. If you made a backup, use that folder. If you didn’t, Nutriterm saved one beside the diary when it upgraded, in a folder whose name starts with `before-v2-`. On Linux, list them with

   ```sh
   ls -dt "$HOME/.local/share/nutriterm"/before-v2-*
   ```

   On a Mac, use

   ```sh
   ls -dt "$HOME/Library/Application Support/nutriterm"/before-v2-*
   ```

   The newest is first. If your diary is somewhere else, look beside the path shown by `nutriterm info`.
3. Copy that folder to a new one and leave the original alone. Set `copy` to the folder you found.

   ```sh
   copy="/path/to/before-v2-folder"
   mkdir "$HOME/nutriterm-0.6.1-diary" &&
   cp "$copy/diary.sqlite3" "$HOME/nutriterm-0.6.1-diary/" &&
   printf 'data_dir = "%s"\n' "$HOME/nutriterm-0.6.1-diary" > "$HOME/nutriterm-0.6.1.toml"
   ```

4. From the folder with the **0.6.1** program, open the copy and check a few familiar days.

   ```sh
   ./nutriterm --version &&
   ./nutriterm --config "$HOME/nutriterm-0.6.1.toml"
   ```

Keep using that `--config` option while you stay on 0.6.1. Your 1.0 diary stays where it was.

## Importing From Another App

See the [import guide](import.md) for Cronometer, MyFitnessPal, Lose It!, OpenNutriTracker, SparkyFitness, openCalory, YAZIO Exporter and custom CSV. Put one supported export in `./export` and preview it first.

```sh
nutriterm import-data ./export --dry-run
```

Check the source, dates, portions, unknown nutrients and any conflicts. If they look right, remove `--dry-run`. The default skips matching entries. Replacement can affect an entire date and category, even for a partial day. [Import details](import.md)

## Keep A Recoverable Copy

Desktop and terminal share a diary when they use the same path. Back it up once in either client. Food CSV and JSON exports only describe entries in the chosen range.

- **Terminal** — Run `nutriterm backup NEW-FOLDER` with an unused destination. If using a separate configuration, pass the same `--config` as usual. `nutriterm restore` lists the [automatic daily backups](../TERMINAL.md#data-and-backups).
- **Desktop** — Open **Settings → Sync & backups → Storage → Save backup…**. Choose a new folder. **Restore from folder…** opens a separate, disconnected copy. On later launches, choose **Open restored…** to return to it. See [desktop storage](../desktop/README.md#sync--backups) to make it the default.
- **Phone** — In **More**, choose **Export full backup** before an update or phone replacement. Use **Restore backup → Open offline copy** on the destination phone. The phone has its own backup format.
- **Server** — Make a [full backup](self-hosting.md#backup-and-recovery) of the web diary and Sync together. It is separate from your devices’ backups. A restored server needs each device to pair again.

## Try It Without Touching Your Diary

Use a separate folder. Run this inside the extracted Linux or Mac terminal archive. Keep the path printed by the second command if you want to reopen the test diary.

```sh
trial=$(mktemp -d) &&
printf '%s\n' "$trial" &&
NUTRITERM_DATA_DIR="$trial" ./nutriterm --config "$trial/config.toml"
```

For desktop, pass `--data-dir` and a new, empty directory. For phones use a test installation or a separate diary. Keep your usual device key out of the test.
