<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/broth-dark.svg">
    <img src="docs/broth-light.svg" alt="Nutriterm" width="420">
  </picture>
</p>

<p align="center"><strong>An offline nutrition tracker for the terminal.</strong><br>
Search 13,324 foods and supplements. Log a meal with the keyboard or from a script.</p>

<p align="center">
  <a href="https://nutriterm.com/">Website</a> &nbsp;·&nbsp;
  <a href="https://github.com/Nutriterm/nutriterm/releases/latest">Download</a> &nbsp;·&nbsp;
  <a href="#install">Install</a> &nbsp;·&nbsp;
  <a href="#log-breakfast">First meal</a> &nbsp;·&nbsp;
  <a href="#trends">Trends</a> &nbsp;·&nbsp;
  <a href="#match-your-terminal">Themes</a> &nbsp;·&nbsp;
  <a href="#command-line">CLI</a>
</p>

![A Linux desktop running Nutriterm alongside a code editor and a spectrum visualizer](docs/desktop.png)

<p align="center"><a href="#log-breakfast">Diary close-up</a> &nbsp;·&nbsp; <a href="docs/demo.gif">Short demo</a> &nbsp;·&nbsp; <a href="docs/default.png">Default theme</a></p>

## Install

[Download a binary](https://github.com/Nutriterm/nutriterm/releases/latest) for **Linux x86-64** or **macOS on Apple silicon**. Linux needs glibc 2.39 or newer. Check with `getconf GNU_LIBC_VERSION` or build from source on older systems.

<details>
<summary><strong>Verify and run a downloaded archive</strong></summary>

If you have a release archive, keep its matching `.sha256` file in the same directory. The official Apple silicon download is signed by Richly Labs Inc. and notarized by Apple. On first launch, macOS may need internet access to verify the notarization ticket.

| Platform | Archive |
| --- | --- |
| Linux x86-64 | `nutriterm-0.6.1-x86_64-unknown-linux-gnu.tar.gz` |
| Apple silicon | `nutriterm-0.6.1-aarch64-apple-darwin.tar.gz` |

For example, in a fresh directory on Linux, run the following commands. On macOS, set `archive` to the Apple silicon filename and replace `sha256sum -c` with `shasum -a 256 -c`.

```sh
archive=nutriterm-0.6.1-x86_64-unknown-linux-gnu.tar.gz
sha256sum -c "$archive.sha256" &&
  tar -xzf "$archive" &&
  "./${archive%.tar.gz}/nutriterm"
```

To use `nutriterm` from any directory, put the extracted executable on your `PATH`. Run `command -v nutriterm` first. If another tool already uses that name, keep both by installing this one as `nutriterm-tui`.

</details>

### From source

You'll need Git, a current stable Rust toolchain with Cargo, and a C compiler. Run this in a directory where Git can create a new `nutriterm` folder.

```sh
git clone https://github.com/Nutriterm/nutriterm.git &&
cd nutriterm &&
cargo install --path . --locked &&
nutriterm
```

Cargo downloads the locked dependencies and compiles SQLite with the app. If your shell can't find `nutriterm`, add Cargo's bin directory (usually `$HOME/.cargo/bin`) to your `PATH`.

### First launch

Nutriterm builds a search index from the catalog inside the executable and stores the diary in a local SQLite database. Read the disclaimer and press Enter to open your diary. A search from the command line also sets up the index.

## Log breakfast

![A sample day of meals, water, activities and nutrient totals in Nutriterm](docs/diary.png)

Press `/` and type `strawberries`. Pick **Strawberries, raw** and press Enter. Use the arrows to choose a serving, Tab to switch meals and Enter to log it. Press `2` to see how breakfast changed your nutrient totals. [See food search](docs/search.png).

| Keys | Action |
| --- | --- |
| `←` / `→` | Change the day |
| `↑` / `↓` | Move between rows |
| `e` / `m` / `d` | Edit a serving, move an entry or delete it |
| `c` | Show actions for the selected row or day |
| `Ctrl+Z` | Undo a supported change from the diary with all dialogs closed |
| `1` / `2` / `3` / `4` | Diary, nutrients, trends or profile |
| `o` / `?` / `q` | Options, help or quit |

In **Profile** (`4`), go to **Weight Goal**. Use `←` and `→` for presets, or click the rate or press `Enter` to type a custom weekly change. Press `Enter` to save or `Esc` to cancel. A blank rate or zero means maintenance. Press `v` on the rate to switch between the scale and a table showing the daily calorie adjustment for each rate.

You can also log activities, create recipes, save meal templates and track water, weight and sleep.

## Trends

Press `3` for **Traces**. Move left or right to compare the same day across six charts. Press `b` to open **Focus** on the selected chart and see daily values alongside a trailing seven-day average. [See Focus](docs/focus.png).

![Six Traces charts for the same period in a sample diary](docs/traces.png)

<details>
<summary><strong>Change a chart, adjust the time range or read a gap</strong></summary>

Hover over a plot or use `←` and `→` to inspect a date. Press `t` for today. The `+` and `-` keys switch between 7, 14, 27, 42 and 90 days.

Traces starts with bars, a zero baseline and a soft guide below each reading. The selected chart shows the date and value. The gold line follows each day's calorie target and any macro targets based on it. A gap in the line means that day's target is unavailable.

Nutriterm remembers these Traces settings between sessions. Focus keeps its own chart style.

| Key | What changes |
| --- | --- |
| `f` | Cycle through Bars, Line, Tint and Fade. |
| `y` | Switch between a zero baseline and an automatic scale. |
| `c` | Cycle through Soft guide, Axis ticks, Solo and Original. Solo keeps the other charts on today. Original draws a full-height guide on every chart. |

Press a chart's number (`5` through `0`) to open **Focus**, or use `↑` and `↓` to select a chart and `b` to toggle Focus. Press `Esc` to return. To change a metric, press `m` or click its ▾, type part of the name and press Enter. Nutriterm saves your choices.

Each trace has its own scale. Focus shows daily observations and a trailing seven-day average. The averages use reported days only. Gaps mark missing or incomplete days, and a fraction such as `4/7` shows how many days contributed. A reference outside the plotted range stays in the header.

</details>

## Match your terminal

```sh
nutriterm --theme terminal
```

The `terminal` preset follows your terminal’s foreground, background and ANSI colors. Your terminal controls the font, padding and transparency. Nutriterm opens in **Catppuccin** by default. Press `o` and go to **Appearance → Theme** to try all seven presets.

<details>
<summary><strong>Use the pink and green colors in Nutriterm only</strong></summary>

This optional configuration uses the colors from the screenshots without changing your terminal. The background is solid. The status bar shows `catppuccin` because the colors override that base preset.

![A sample Nutriterm diary with pink headings, green nutrient bars and a near-black background](docs/blossom.png)

Save the following as `blossom.toml` and run `nutriterm --config ./blossom.toml`. Launch normally to return to your usual colors. The `--config` flag selects a whole configuration file. If you use a custom `data_dir`, keep that setting in your test copy so Nutriterm opens the same diary.

```toml
[theme]
preset = "catppuccin"
background = "#0b0d11"
foreground = "#ffd0dc"
foreground_dim = "#8bb0a4"
border = "#5aa15d"
grid = "#678270"
accent = "#ff6aa7"
on_accent = "#0b0d11"
highlight = "#8bdbe2"
good = "#86bf86"
warning = "#d7be96"
danger = "#f23888"
over_limit = "#f4a998"
meal_breakfast = "#e6d3b4"
meal_lunch = "#86bf86"
meal_dinner = "#ff6aa7"
meal_snacks = "#cca9f0"
```

To keep these colors, run `nutriterm info` to locate your usual configuration and merge the settings into its `[theme]` section. Explicit colors carry over when you change presets. Remove the overrides to use a preset’s own colors again.

</details>

<details>
<summary><strong>Recreate the full desktop</strong></summary>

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

## Command line

The terminal UI and CLI share one diary. This example logs **150 g of strawberries** for breakfast, then prints the entries and a JSON summary.

```sh
nutriterm search "strawberries"
nutriterm log --id 167762 --grams 150 --meal Breakfast
nutriterm list
nutriterm --json summary
```

Use `nutriterm --help` to discover commands, `nutriterm log --help` for serving options and `nutriterm schema` for nutrient IDs, units and other reference data. `nutriterm completions bash` prints shell completions.

## Food data

The default catalog contains **13,324 entries**. It includes 7,793 USDA SR Legacy foods, 5,332 additional USDA survey foods (FNDDS) and 199 supplements. See [credits](CREDITS.md) and [notices](NOTICE) for sources and attribution.

<details>
<summary><strong>Import catalogs or bring in an existing diary</strong></summary>

Make a backup before importing additional catalogs or diary data. Large imports need space for both the expanded data and the SQLite journal.

- `nutriterm sources` shows what is installed.
- `nutriterm download branded` downloads USDA Branded Foods. `nutriterm download dsld` fetches supplement labels from the NIH. Both are optional and can require substantial time and disk space.
- `nutriterm import --source off foods.csv` reads a local Open Food Facts file.
- `nutriterm import-data ./export --dry-run` previews a Cronometer, MyFitnessPal or Lose It! export. Remove `--dry-run` to import it. Run `nutriterm import-data --help` for source and mode options.

Keep the original files. If you imported a diary with an earlier version, preview the original export and check any warnings about dates, portions or nutrient values. The default mode skips matching entries and keeps the values already in your diary. If a meal total changes or the export gains a nutrient column, the preview reports how many matched food entries differ.

Preview `--mode replace` with care. It replaces earlier imports from the same source for each date and category present in the files, even if your export covers only part of that day.

The bundled [October 2024 FNDDS archive](https://fdc.nal.usda.gov/fdc-datasets/FoodData_Central_survey_food_csv_2024-10-31.zip) is stored in `data/fndds.zip`. Its SHA-256 is `5ccc25ec2777a8982fbb61378a42f415316173eb11e48c9a8ba4cb19f5a4f29c`.

</details>

<details>
<summary><strong>Servings and missing values</strong></summary>

Search uses how often and how recently you logged a food to rank similar matches. For raw and cooked options, specify the preparation or log by ID.

If the CLI cannot confidently match a name, use `nutriterm search "skim milk"` to check the descriptions, then `nutriterm log --id ID --grams 100` with the ID you chose.

Check the serving before you log it. The interactive picker remembers the last serving you used for that food. Large or unclear household measures default to 100 g. Use `nutriterm edit ID --qty 2` to double a single serving, or `--grams 150` to set a new total weight.

Press `/` in Diary and choose **+ Create custom food…**. Click either option in the popup, or use the mouse wheel or arrow keys to highlight one and press Enter. The shortcuts inside the popup change as you move between fields.

- Press `m` to enter nutrition per serving. Give the food a name and a serving weight in grams. Tab and ↓ cycle forward through the fields. Shift+Tab and ↑ cycle backward. Press Enter on Sodium to save, or press `F10` from any field.
- Press `r` to build a recipe. Tab to **Ingredients** and press `a` to add a food. Each ingredient starts at 100 g. Select a row with `↑` or `↓`, press Enter, type the grams and press Enter again. Press `F10` to save, then search for the recipe by name.

To remove a saved recipe from search, run `nutriterm recipe delete ID` with its numeric ID. Existing diary entries keep their original recipe details.

In the nutrient view, a dash in the amount column means no entry reported a value. A measured zero appears as zero. A fraction such as `5/6` means five of the six entries reported that nutrient. The displayed total covers those five. Run `nutriterm --json nutrients` for coverage counts and unreported nutrient IDs.

The diary uses `?` for unknown calories or macros and `+` for a subtotal with missing entries. When calorie data is incomplete, the diary hides the remaining calorie budget. Food exports leave missing amounts blank in CSV and use `null` in JSON. The daily JSON summary gives a `reported_entries` count for each total.

Automatic calorie budgets use the last weight logged on or before the selected date. Days before your first weigh-in show intake without an automatic budget. A custom calorie target works without a weigh-in.

When creating a custom food, enter `0` for a measured zero and leave unknown fields blank. A new recipe reports a nutrient only when every ingredient supplies it. Weekly and monthly calorie totals and averages are unknown if any logged day lacks calorie data. The JSON summary includes `days_complete`. Nutrient charts leave a gap for incomplete days.

Deleting a custom food removes it from search and keeps its past entries. To append food and activities from another day, use `nutriterm day copy --help`. To replace a day's food, activities and meal slots with the previous day's, use `nutriterm day clone-previous --replace`. Without `--replace` the destination must be empty.

The folate target uses dietary folate equivalents (DFE). The folic acid and retinol rows use the amounts reported for those forms to flag upper limits. Many foods omit these details. See the NIH fact sheets on [folate](https://ods.od.nih.gov/factsheets/Folate-HealthProfessional/) and [vitamin A](https://ods.od.nih.gov/factsheets/VitaminA-HealthProfessional/).

</details>

## Data and backups

Run `nutriterm info` to find your files. Use a new directory name for each backup and keep your TOML configuration separately.

```sh
nutriterm backup ./diary-backup
nutriterm export --csv
```

Backups include all entries. Exports cover the last 31 days by default. Your diary, exports and backups may include sensitive information. Store them privately.

<details>
<summary><strong>Paths, export ranges and restoring a backup</strong></summary>

| Platform | Diary | Configuration |
| --- | --- | --- |
| Linux | `~/.local/share/nutriterm/diary.sqlite3` | `~/.config/nutriterm/config.toml` |
| macOS | `~/Library/Application Support/nutriterm/diary.sqlite3` | `~/Library/Application Support/nutriterm/config.toml` |

Use the [example configuration](config.example.toml) to change units, colors or the data directory. A top-level `data_dir` setting takes precedence over `NUTRITERM_DATA_DIR`. Choose a dedicated, private directory.

A backup creates a new directory containing a complete SQLite snapshot, including custom foods, recipes and settings stored in the diary. Choose a new name for each backup. Keep your TOML configuration separately.

CSV and JSON exports contain food entries for today and the preceding 30 days by default. Use `--from YYYY-MM-DD` and `--to YYYY-MM-DD` to select an inclusive range. Use a backup to preserve the full database.

To verify or restore a backup, copy the backup directory to a new location and set `data_dir` in a separate TOML file to the absolute path of that copy. Run `nutriterm --config /path/to/restore.toml list` and then `nutriterm --config /path/to/restore.toml`. Check your entries before switching your usual configuration. Keep the original backup unchanged.

</details>

## Contributing

[Report a bug](https://github.com/Nutriterm/nutriterm/issues/new/choose) or read the [contribution guide](https://github.com/Nutriterm/nutriterm/blob/main/CONTRIBUTING.md). Please use a fictional diary in reports. Send security issues privately as described in [SECURITY.md](SECURITY.md).

<details>
<summary><strong>Run the checks and build an archive</strong></summary>

For a change, include a small regression test and check both the terminal view and the command line when they share behavior. From the source tree, run the following checks.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

To build a native archive with checksums and dependency notices, use Python 3, Cargo and the Rust documentation component. Run `python3 scripts/package.py` in a clean checkout. Output goes to `target/dist`. Test a trusted local build with `python3 scripts/check_archive.py target/dist/<archive>.tar.gz` on its target platform.

</details>

## License

[Apache-2.0](LICENSE) · [Credits](CREDITS.md) · [Notice](NOTICE) · [Third-party notices](THIRD_PARTY_NOTICES.md)

Read the [disclaimer](DISCLAIMER.md) or run `nutriterm legal`.
