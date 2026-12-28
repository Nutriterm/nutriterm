<!-- Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20. -->
# Nutriterm For The Terminal

**1.0.1**

Search 13,324 foods and supplements offline. The interactive diary and [command line](#command-line) use the same data. [Sync](#connect-your-server) is optional.

## Install The Command

On **Linux x86-64**, a **Mac with Apple silicon** or [Windows with WSL2](#windows-with-wsl2), run

```sh
curl -fsSL https://github.com/Nutriterm/nutriterm/releases/latest/download/install.sh | sh
```

It checks the download, puts `nutriterm` in `~/.local/bin` without `sudo` and tells you how to start it. Run it again to update. You don’t need Rust or Git.

- **Next** — [Open your diary](#first-launch).
- **Using 0.6.1?** — [Save a backup first](#before-you-start).
- **Prefer to check and extract the files yourself?** — [Install it by hand](#install-it-by-hand).

### What You Need

- **Linux** — glibc 2.34 or newer, such as Ubuntu 22.04, Debian 12 or Fedora. Run `getconf GNU_LIBC_VERSION` to check.
- **Mac** — An Apple chip. Look in **Apple menu → About This Mac**.
- **Another computer** — [Build it from source](BUILDING.md).

macOS and most Linux systems include the tools the installer uses. If yours says one is missing, run the matching command and try again.

- **Ubuntu or Debian** — `sudo apt update && sudo apt install curl ca-certificates coreutils tar gzip`
- **Fedora** — `sudo dnf install curl coreutils tar gzip`

### Windows With WSL2

The terminal app runs in Ubuntu on Windows. The desktop app runs directly on Windows and doesn’t need this.

1. On Windows 11, or Windows 10 version 2004 (build 19041) or newer, open **PowerShell as administrator** and run `wsl --install -d Ubuntu-24.04`. Skip this step if you already have Ubuntu 22.04 or newer in WSL2.
2. Restart Windows if prompted. Open **Ubuntu 24.04** from Start and create your Linux username and password.
3. In PowerShell, run `wsl -l -v`. Check that Ubuntu shows **2** in the version column. If it doesn’t, see [Microsoft’s WSL guide](https://learn.microsoft.com/en-us/windows/wsl/install).
4. In **Ubuntu**, run the [install command](#install-the-command) above.

### Install It By Hand

1. Download the archive for your computer and `SHA256SUMS` from the [release page](https://github.com/Nutriterm/nutriterm/releases/tag/v1.0.1) into the same folder. The checksums are on [nutriterm.com](https://nutriterm.com/checksums) too.
2. Open a terminal in that folder. Use the block for your computer to check the archive and extract it into a new directory.
3. [Check the version](#check-the-version) before opening your diary.

In WSL2, run `mkdir -p ~/nutriterm-download && cd ~/nutriterm-download && explorer.exe .` in Ubuntu. Copy the two files into the window that opens, then return to Ubuntu.

**Linux x86-64**

```sh
archive=nutriterm-1.0.1-x86_64-unknown-linux-gnu.tar.gz &&
sha256sum --ignore-missing -c SHA256SUMS &&
mkdir nutriterm-terminal-1.0.1 &&
tar -xzf "$archive" -C nutriterm-terminal-1.0.1 &&
cd "nutriterm-terminal-1.0.1/${archive%.tar.gz}"
```

**macOS On Apple Silicon**

```sh
archive=nutriterm-1.0.1-aarch64-apple-darwin.tar.gz &&
shasum -a 256 --ignore-missing -c SHA256SUMS &&
mkdir nutriterm-terminal-1.0.1 &&
tar -xzf "$archive" -C nutriterm-terminal-1.0.1 &&
cd "nutriterm-terminal-1.0.1/${archive%.tar.gz}"
```

The Mac program is signed and notarized. macOS may need internet access to check it on first launch. If macOS blocks it, compare the checksum again and get a fresh copy from the original source. A program you build yourself isn’t notarized.

### Check The Version

From the extracted folder, run `./nutriterm --version`. Check for `1.0.1`.

- **Open your usual diary** with `./nutriterm`. [Continue to first launch](#first-launch).
- **Install the command** to run `nutriterm` from any folder. [Follow the steps below](#add-nutriterm-to-your-path).
- **Try a new diary** with the commands below. Keep the printed folder path to reopen it with the same configuration.

```sh
trial=$(mktemp -d) &&
printf '%s\n' "$trial" &&
NUTRITERM_DATA_DIR="$trial" ./nutriterm --config "$trial/config.toml"
```

### Add Nutriterm To Your PATH

From the extracted folder, run these commands. If you’re asked to replace an existing command, check that you’ve [backed up your diary](#before-you-start) and kept the old program first.

```sh
mkdir -p "$HOME/.local/bin" &&
cp -i ./nutriterm "$HOME/.local/bin/nutriterm" &&
export PATH="$HOME/.local/bin:$PATH" &&
command -v nutriterm &&
nutriterm --version
```

Check that the path ends in `.local/bin/nutriterm` under your home folder and the version is `1.0.1`. For this session only, you can skip the install and use `export PATH="$PWD:$PATH"` from the extracted directory.

To keep the command on your PATH in new terminals, add this line once to `~/.bashrc` for Bash or `~/.zshrc` for Zsh. Then open a new terminal and check `command -v nutriterm` again.

```sh
export PATH="$HOME/.local/bin:$PATH"
```

### Uninstall

Remove `~/.local/bin/nutriterm` and `~/.local/share/doc/nutriterm`. For a Cargo install, use `cargo uninstall nutriterm`. Your diary stays in its data directory.

## Before You Start

**Using 0.6.1?** Close it and save a backup with it.

```sh
nutriterm backup "$HOME/nutriterm-0.6.1-backup"
```

Then install 1.0 and open your usual diary. Type `upgrade` at the prompt and press **Enter**. Nutriterm first saves a copy in a `before-v2-…` folder beside the diary. Press **Enter** alone to quit without changes.

**0.6.1 can’t open the upgraded diary.** The install command keeps the old program beside the new one as `nutriterm-0.6.1`. If you install by hand, keep it yourself. You can [go back or try the upgrade on a copy](docs/migrate.md#upgrade-from-061).

## First Launch

Run `nutriterm` after installation or `./nutriterm` from the extracted folder. Existing diaries keep their settings. For a new diary, choose how to start.

- Press **Enter** for **Standalone**. Your diary stays on this device. [Log your first meal](#log-a-meal).
- Press **↓**, then **Enter** for **Self-hosted**. [Connect your server](#connect-your-server).

Read the short notice, then press **Enter** to acknowledge it. Press **d** to read the full disclaimer or **Esc** to go back.

Change modes later with **o**, then **s** for **Options → Sync & Storage**.

## Log A Meal

1. Press `/` and type `strawberries`. [See food search](docs/search.png).
2. Choose **Strawberries, raw** and press **Enter**.
3. Use the arrow keys to choose a serving. Press **Tab** to change meals.
4. Press **Enter** to log it. Press `2` to check nutrient totals and `1` to return to the diary.

![A sample day of meals, water, activities and nutrient totals in Nutriterm](docs/diary.png)

**Repeat a food.** Move to the meal and press `r` to see your nine most recent foods. Press the number beside one or **Enter** for the highlighted food. Nutriterm uses its last serving.

**Only know the calories?** Press `A` (Shift+A), type the calories and press **Enter**. For either shortcut, **Tab** switches meals. Press `e` on the new entry to edit it or **Ctrl+Z** to undo.

**Have a package?** Press `/` and enter the barcode with any leading zeros, or use a keyboard scanner. Check the label and serving. Press **Enter** to log a portion or **Esc** to keep the food without logging it. For a new barcode, Nutriterm asks before it looks online. [More about barcodes](docs/logging.md#find-a-package-by-barcode)

**Only know the name?** Select **Search online** below the results to ask Open Food Facts for the words you typed.

**Prefer the mouse?** The keys shown on screen are buttons too. Click a row or field to choose it. In a list, click the chosen row again to open it.

### Diary Shortcuts

| Keys | Action |
| --- | --- |
| `/` / `a` | Search for a food, or add one to the selected meal |
| `r` | Repeat a recent food with its last serving |
| `A` | Add calories without choosing a food |
| `←` / `→` | Change the day |
| `↑` / `↓` | Move between rows |
| `e` / `m` / `d` | Edit a serving, move an entry or delete it |
| `c` | Show actions for the selected row or day |
| `Ctrl+Z` | Undo a supported change from the diary with all dialogs closed |
| `1` / `2` / `3` / `4` | Diary, nutrients, trends or profile |
| `o` / `?` / `q` | Options, help or quit |

You can also log activities, create recipes, save meal templates and track water, weight and sleep.

<details>
<summary><strong>Set A Weight Goal</strong></summary>

1. Press `4` for **Profile** and go to **Weight Goal**.
2. Choose a preset with `←` or `→`. To type a weekly change, click the rate or press **Enter**. A blank rate or zero means maintenance.
3. Press `v` on the rate to switch between the scale and a table of daily calorie adjustments.
4. Press **Enter** to save or **Esc** to cancel.

</details>

## Connect Your Server

The desktop app and terminal share a pairing when they use the same diary directory. Each app has its own automatic sync setting.

1. Follow the [self-hosting guide](https://github.com/Nutriterm/nutriterm/blob/main/docs/self-hosting.md) to start your server and create a separate device file for each device. **Keep this file private.** Anyone with it can read and change the server diary. The server operator can also read it.
2. [Back up](#data-and-backups) both diaries. A meal logged separately on two devices will appear twice.
3. Press **o**, then **s** for **Sync & Storage**. Enter your server’s address and press **Enter**. At home that’s one like `http://192.168.1.20:8174`, and on the server itself `http://127.0.0.1:8174`. Anywhere else, use HTTPS.
4. Enter the device file path, such as `~/laptop.token`, and press **Enter**. Leave the key inside the file. This saves the pairing and previews changes without uploading or applying diary edits.
5. Check the counts on both sides, including deletions. Press **a** to apply or **Esc** to cancel and keep the pairing. If either diary changes, press **p** in sync settings to preview again.

<details>
<summary><strong>Resolve Conflicts Or Missing Foods</strong></summary>

Nutriterm combines independent edits locally. If changes conflict, keep a meal and its entries together.

| Keys | Action |
| --- | --- |
| `↑` / `↓` | Select a conflict |
| `PgUp` / `PgDn` | Read long values |
| `l` / `r` | Keep the local or server version of this record |
| `L` / `R` | Choose local or server for all records, then adjust individual choices |
| `a` | Review choices and removal counts on both sides |
| `y` / `Esc` | Confirm or go back |

All clients have the bundled foods. Optional Branded, DSLD and Open Food Facts catalogs must match on each device. Phones can’t open those catalogs. One missing food pauses the whole transfer. Back up first, then press **c** in sync settings to review the foods and **y** to use custom copies with the same nutrients.

</details>

### Sync And Disconnect

| Task | Steps |
| --- | --- |
| Sync now or review paused changes | Press **F8** in Diary. |
| Turn on automatic sync | Complete a manual sync in this session. Press **a** in sync settings. Press **a** there again to turn it off. |
| Return to **Standalone** | Press **d**, then **y** in sync settings. This disconnects both desktop and terminal and keeps both diary copies. Revoke the device on the server to invalidate the key. |
| Sync from a script | See `nutriterm sync --help`. Scripts don’t run automatic sync. |

<details>
<summary><strong>When Automatic Sync Runs</strong></summary>

Automatic sync applies to this pairing while the terminal app is open. It runs about five seconds after you stop editing and about every two minutes otherwise. It waits while you’re in a form or selecting entries. Failed requests retry at increasing intervals up to five minutes. Conflicts pause sync for review.

Quitting keeps edits on this device. With automatic sync enabled, Nutriterm retries when you reopen the app.

</details>

## Check For Updates

Press `o`, then `u` to see your installed version.

- `Enter` checks GitHub for a newer stable release.
- `i` installs a newer release. Then `Enter` reopens Nutriterm. You see it when the program came from the install command, or from the release archive and sits in a folder of your own such as `~/.local/bin`.
- `a` toggles launch checks for this device. They start off. When enabled, the interactive terminal app checks at most once every 24 hours. CLI commands never trigger a check.
- `b` opens the [latest release](https://github.com/Nutriterm/nutriterm/releases/latest) in your browser. Over SSH, you can copy the address instead.

Checks send no diary data to GitHub. Nothing installs until you press `i`. The previous program stays beside the new one as `.nutriterm.previous`. For Homebrew or Cargo, the screen shows the command to use. [Back up your diary](#data-and-backups) first.

## Trends

Press `3` for **Traces**. Move left or right to compare the same day across six charts. Press `b` to open **Focus** on the selected chart and see daily values alongside a trailing seven-day average. [See Focus](docs/focus.png).

![Six Traces charts for the same period in a sample diary](docs/traces.png)

<details>
<summary><strong>Change A Chart, Adjust The Time Range Or Read A Gap</strong></summary>

Hover over a plot or use `←` and `→` to inspect a date. Press `t` for today. The `+` and `-` keys switch between 7, 14, 27, 42 and 90 days.

Traces starts with bars, a zero baseline and a soft guide below each reading. The selected chart shows the date and value. The gold line follows each day’s calorie target and any macro targets based on it. A gap in the line means that day’s target is unavailable.

Nutriterm remembers these Traces settings between sessions. Focus keeps its own chart style.

| Key | What Changes |
| --- | --- |
| `f` | Cycle through Bars, Line, Tint and Fade. |
| `y` | Switch between a zero baseline and an automatic scale. |
| `c` | Cycle through Soft guide, Axis ticks, Solo and Original. Solo keeps the other charts on today. Original draws a full-height guide on every chart. |

Press a chart’s number (`5` through `0`) to open **Focus**, or use `↑` and `↓` to select a chart and `b` to toggle Focus. Press `Esc` to return. To change a metric, press `m` or click its ▾, type part of the name and press Enter. Nutriterm saves your choices.

Each trace has its own scale. Focus shows daily observations and a trailing seven-day average. The averages use reported days only. Gaps mark missing or incomplete days, and a fraction such as `4/7` shows how many days contributed. A reference outside the plotted range stays in the header.

</details>

## Match Your Terminal

New diaries use **Catppuccin** and keep your terminal background. Choose **Sakura** for the pink headings and green bars in the screenshots.

Press `o` and choose **Appearance → Theme** to save one of the eight presets. To try one for a single session, run either command.

```sh
nutriterm --theme sakura
nutriterm --theme terminal
```

The `terminal` preset follows your terminal’s foreground, background and ANSI colors. Your terminal controls the font, padding and transparency.

<details>
<summary><strong>Use Sakura With Your Terminal Background</strong></summary>

On a dark terminal, run `nutriterm info` to locate your config. Add these settings to the existing theme section, or create it if missing.

```toml
[theme]
preset = "sakura"
background = "default"
```

Remove the background override to restore the preset’s own background. Explicit colors carry over when you change presets.

</details>

<details>
<summary><strong>Recreate The Full Desktop</strong></summary>

The desktop screenshot shows Nutriterm in Kitty with JetBrains Mono, [Sakura Mochi](https://github.com/OldJobobo/omarchy-sakura-mochi-theme) by OldJobobo and Nutriterm’s [Shade wallpaper](docs/shade.png). The diary is fictional. The desktop uses i3, Picom, Polybar, gVim and CAVA. See [credits](CREDITS.md).

The diary window is 91% opaque. To use the same wallpaper framing on a 4K X11 desktop, run `xwallpaper --clear --trim 1295x728+27+123 --zoom docs/shade.png` from the repository root. This sets your desktop wallpaper.

For the full desktop setup, use this palette in `kitty.conf` and the `terminal` preset below. You can adjust the transparency and padding in Kitty.

```conf
# Kitty palette adapted from OldJobobo's Sakura Mochi
background #0b0d11
foreground #f0b7ca
cursor #f23888
color0 #0b0d11
color1 #f23888
color2 #5aa15d
color3 #d7be96
color4 #67dd82
color5 #f0b7ca
color6 #6f9485
color7 #f0b7ca
color8 #678270
color9 #ff6aa7
color10 #86bf86
color11 #e6d3b4
color12 #8bf0a1
color13 #ffd0dc
color14 #8bb0a4
color15 #fff1f6
```

Run `nutriterm info` to find your configuration file. Merge these settings into the existing `[theme]` section, or add the section if it’s missing.

```toml
[theme]
preset = "terminal"
foreground = "bright-magenta"
foreground_dim = "bright-cyan"
accent = "bright-red"
good = "bright-green"
danger = "red"
warning = "yellow"
highlight = "#8bdbe2"
over_limit = "#f4a998"
grid = "bright-black"
border = "green"
meal_breakfast = "bright-yellow"
meal_lunch = "bright-green"
meal_dinner = "bright-red"
meal_snacks = "#cca9f0"
```

</details>

A preset passed with `--theme` takes priority over the config file, then the setting saved in your diary. See [config.example.toml](config.example.toml) for all 16 color settings.

## Command Line

See the [full CLI reference](docs/cli.md) for every command, option and example, including JSON output and shell completions.

The terminal UI and CLI share one diary. This example logs **150 g of strawberries** for breakfast, then prints the entries and a JSON summary.

```sh
nutriterm search "strawberries"
nutriterm log --id 167762 --grams 150 --meal Breakfast
nutriterm list
nutriterm --json summary
```

Use `nutriterm --help` to discover commands, `nutriterm log --help` for serving options and `nutriterm schema` for nutrient IDs, units and other reference data. `nutriterm mcp` [connects an AI assistant](docs/assistants.md).

## Food Data

Moving your diary from a different tracker? Follow the [import guide](docs/import.md) for supported exports, custom CSV columns, preview and recovery. To keep an older Nutriterm diary usable with 0.6.1, [try a copy first](docs/migrate.md).

The default catalog contains **13,324 entries**. It includes 7,793 USDA SR Legacy foods, 5,332 additional USDA survey foods (FNDDS) and 199 supplements. See [credits](CREDITS.md) and [notices](NOTICE) for sources and attribution.

<details>
<summary><strong>Add More Foods</strong></summary>

Every catalog is optional. [Back up](#data-and-backups) first. `nutriterm sources` shows what is installed.

| Command | What It Adds |
| --- | --- |
| `nutriterm download off` | 520,432 packaged foods from Open Food Facts, about 112 MB. Search then finds them by name or barcode. |
| `nutriterm download dsld` | About 64,000 supplement labels from the NIH. It is one file of about 584 MB. The import takes a minute or two and deletes the file afterwards. |
| `nutriterm download branded` | USDA Branded Foods. This one can take a long time and several GB of disk space. |

Already have a file? Large imports need space for both the expanded data and the SQLite journal.

- **NIH labels** — `nutriterm import --source dsld DSLD-full-database-JSON.zip`
- **Open Food Facts** — `nutriterm import --source off foods.csv`

The bundled USDA foods come from two archives in the source, `data/sr_legacy.zip` and `data/fndds.zip`, combined in `data/catalog.zip`. The [October 2024 FNDDS archive](https://fdc.nal.usda.gov/fdc-datasets/FoodData_Central_survey_food_csv_2024-10-31.zip) has the SHA-256 `5ccc25ec2777a8982fbb61378a42f415316173eb11e48c9a8ba4cb19f5a4f29c`.

</details>

<details>
<summary><strong>Bring In An Existing Diary</strong></summary>

Back up first and keep the original files. `nutriterm import-data ./export --dry-run` previews a [supported tracker export or custom CSV](docs/import.md). Remove `--dry-run` to import it.

If you imported a diary with an earlier version, preview the original export and check any warnings about dates, portions or nutrient values. The default mode skips matching entries and keeps the values already in your diary. If a meal total changes or the export gains a nutrient column, the preview reports how many matched food entries differ.

Preview `--mode replace` with care. It replaces earlier imports from the same source for each date and category present in the files, even if your export covers only part of that day. Rows you’ve corrected since stay as they are. If your computers sync, replace on the one that did the import.

</details>

<details>
<summary><strong>Choose A Serving</strong></summary>

Search uses how often and how recently you logged a food to rank similar matches. For raw and cooked options, specify the preparation or log by ID.

If the CLI cannot confidently match a name, use `nutriterm search "skim milk"` to check the descriptions, then `nutriterm log --id ID --grams 100` with the ID you chose.

Check the serving before you log it. The interactive picker remembers the last serving you used for that food. Large or unclear household measures default to 100 g. Use `nutriterm edit ID --qty 2` to change the number of servings, or `--grams 150` to set a new total weight.

</details>

<details>
<summary><strong>Create Foods And Recipes</strong></summary>

Press `/` in Diary and choose **+ Create custom food…**. Click either option in the popup, or use the mouse wheel or arrow keys to highlight one and press Enter. The shortcuts inside the popup change as you move between fields.

- Press `m` to enter nutrition per serving. Give the food a name and a serving weight in grams. Tab and ↓ cycle forward through the fields. Shift+Tab and ↑ cycle backward. Press Enter on Sodium to save, or press `F10` from any field.
- Press `r` to build a recipe. Tab to **Ingredients** and press `a` to add a food. Each ingredient starts at 100 g. Select a row with `↑` or `↓`, press Enter, type the grams and press Enter again. Press `F10` to save, then search for the recipe by name.

To remove a saved recipe from search, run `nutriterm recipe delete ID` with its numeric ID. Deleting a custom food also removes it from search. Existing diary entries keep their original details.

</details>

<details>
<summary><strong>Read Missing Nutrients And Incomplete Totals</strong></summary>

In the nutrient view, a dash in the amount column means no entry reported a value. A measured zero appears as zero. `+?` after an amount means some of the day’s foods have no value for that nutrient, so the real total is higher. Point at the bar to see how many. Run `nutriterm --json nutrients` for coverage counts and unreported nutrient IDs.

The diary uses `?` for unknown calories or macros and `+` for a subtotal with missing entries. When calorie data is incomplete, the diary hides the remaining calorie budget. Food exports leave missing amounts blank in CSV and use `null` in JSON. The daily JSON summary gives a `reported_entries` count for each total.

Automatic calorie budgets use the last weight logged on or before the selected date. Days before your first weigh-in show intake without an automatic budget. A custom calorie target works without a weigh-in.

Calories added with `A` are saved as a serving of a custom food named **Quick calories**. Its other nutrients are unknown, so that day’s protein, carbs and fat show `+`. Exports list it at 1 g per kcal because every entry needs a weight.

When creating a custom food, enter `0` for a measured zero and leave unknown fields blank. A new recipe reports a nutrient only when every ingredient supplies it. Weekly and monthly calorie totals and averages are unknown if any logged day lacks calorie data. The JSON summary includes `days_complete`. Nutrient charts leave a gap for incomplete days.

The folate target uses dietary folate equivalents (DFE). The folic acid and retinol rows use the amounts reported for those forms to flag upper limits. Many foods omit these details. See the NIH fact sheets on [folate](https://ods.od.nih.gov/factsheets/Folate-HealthProfessional/) and [vitamin A](https://ods.od.nih.gov/factsheets/VitaminA-HealthProfessional/).

</details>

<details>
<summary><strong>Copy Or Replace A Day</strong></summary>

To append food and activities from another day, see `nutriterm day copy --help`. To replace a day’s food, activities and meal slots with the previous day’s, use `nutriterm day clone-previous --replace`. Without `--replace` the destination must be empty.

</details>

## Data And Backups

Run `nutriterm info` to find your files. Use a new directory name for each backup and keep your TOML configuration separately.

```sh
nutriterm backup ./diary-backup
nutriterm export --csv
```

While the terminal app is open it also keeps up to five daily backups by itself, one for each day you change the diary. They share the diary’s disk, so save a backup somewhere else too.

Backups include all entries. Exports cover the last 31 days by default. Your diary, exports and backups may include sensitive information. Store them privately.

### Restore A Backup

1. Run `nutriterm restore` to list the daily backups. You can also use the path of a backup you made.
2. Restore one into a new directory. Your current diary and the backup stay as they are.
3. Open the restored copy and check your entries before you switch your usual configuration to it.

```sh
nutriterm restore 2026-03-06 ./restored
nutriterm --config ./restored/restore.toml
```

<details>
<summary><strong>Paths, Export Ranges And Automatic Backups</strong></summary>

| Platform | Diary | Configuration |
| --- | --- | --- |
| Linux | `~/.local/share/nutriterm/diary.sqlite3` | `~/.config/nutriterm/config.toml` |
| macOS | `~/Library/Application Support/nutriterm/diary.sqlite3` | `~/Library/Application Support/nutriterm/config.toml` |

Use the [example configuration](config.example.toml) to change units, colors or the data directory. A top-level `data_dir` setting takes precedence over `NUTRITERM_DATA_DIR`. Choose a dedicated, private directory. The file given to `--config` has to exist unless `NUTRITERM_DATA_DIR` is set.

A backup is a complete SQLite snapshot, including custom foods, recipes and settings stored in the diary.

CSV and JSON exports contain food entries for today and the preceding 30 days by default. Use `--from YYYY-MM-DD` and `--to YYYY-MM-DD` to select an inclusive range. Use a backup to preserve the full database.

Automatic backups are in `automatic-backups` beside the diary. Nutriterm skips a day when the disk is nearly full. To stop them, clear **Automatic backups** in Options.

</details>

## License

[GNU AGPLv3 only](LICENSE) · [Prior Apache terms](LICENSE-APACHE) · [Licensing](LICENSING.md) · [Credits](CREDITS.md) · [Notice](NOTICE) · [Third-party notices](THIRD_PARTY_NOTICES.md)

Read the [disclaimer](DISCLAIMER.md) or run `nutriterm legal`.
