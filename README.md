# Nutriterm

Keep a food diary in the terminal. Use the interactive view to explore meals, nutrients and trends, or use the same diary from scripts with the `nutriterm` command.

Nutriterm works offline from the first search. The executable includes 13,324 foods and supplements. Meals live in a local SQLite database.

[![A sample diary with breakfast, lunch and a breakdown of nutrients](docs/demo.png)](docs/demo.gif)

[Watch a short recording of a food search and the nutrient view](docs/demo.gif). The examples use a fictional diary.

## Install

The [release downloads](https://github.com/Nutriterm/nutriterm/releases/latest) support Linux (x86-64, glibc 2.39 or newer) and macOS (Apple silicon). On Linux, run `getconf GNU_LIBC_VERSION` to check your version. For older systems, build from source.

### From source

You'll need Git, a current stable Rust toolchain with Cargo, and a C compiler. Run this in a directory where Git can create a new `nutriterm` folder.

```sh
git clone https://github.com/Nutriterm/nutriterm.git &&
cd nutriterm &&
cargo install --path . --locked &&
nutriterm
```

Cargo downloads the locked dependencies and compiles SQLite with the app. If your shell can't find `nutriterm`, add Cargo's bin directory (usually `$HOME/.cargo/bin`) to your `PATH`.

### From a binary archive

If you have a release archive, keep its matching `.sha256` file in the same directory. The official Apple silicon download is signed by Richly Labs Inc. and notarized by Apple. On first launch, macOS may need internet access to verify the notarization ticket.

| Platform | Archive |
| --- | --- |
| Linux x86-64 | `nutriterm-0.2.0-x86_64-unknown-linux-gnu.tar.gz` |
| Apple silicon | `nutriterm-0.2.0-aarch64-apple-darwin.tar.gz` |

For example, in a fresh directory on Linux, run the following commands. On macOS, set `archive` to the Apple silicon filename and replace `sha256sum -c` with `shasum -a 256 -c`.

```sh
archive=nutriterm-0.2.0-x86_64-unknown-linux-gnu.tar.gz
sha256sum -c "$archive.sha256" &&
  tar -xzf "$archive" &&
  "./${archive%.tar.gz}/nutriterm"
```

To use `nutriterm` from any directory, put the extracted executable on your `PATH`. Run `command -v nutriterm` first. If another tool already uses that name, keep both by installing this one as `nutriterm-tui`.

### First launch

On first launch, Nutriterm builds a local search index from the data embedded in the executable. Read the disclaimer and press Enter to open the diary. The first food search from the command line also sets up the index.

## Match your terminal

Try `nutriterm --theme terminal` to use your terminal's foreground, background and ANSI palette. Your terminal controls the font, padding and transparency. The other six presets are still available, with Catppuccin as the default.

Press `o`, go to **Appearance → Theme** and use the arrow keys to save a preset for this diary. To keep the same look across diaries, put a preset in your [config file](#data-and-backups). For example, this follows your terminal with a brighter accent and a custom breakfast color.

```toml
[theme]
preset = "terminal"
accent = "bright-cyan"
meal_breakfast = "#ffb86c"
```

`--theme` takes priority over the config preset, which takes priority over the diary. When either sets the preset, cycling in Options previews it for this session. Individual color overrides apply in all three cases. See [config.example.toml](config.example.toml) for all 16 color settings.

## Log breakfast

Press `/`, type `oat milk` and press Enter to select a result. Choose a serving with the arrow keys, use Tab to cycle meals and press Enter to log it. Press Esc to go back.

| Keys | Action |
| --- | --- |
| `←` / `→` | Change the day |
| `↑` / `↓` | Move between rows |
| `e` / `m` / `d` | Edit a serving, move an entry or delete it |
| `Ctrl+Z` | Undo a diary change |
| `1` / `2` / `3` / `4` | Diary, nutrients, trends or profile |
| `o` / `?` / `q` | Options, help or quit |

You can also track activities, create foods and recipes, and reuse meal templates. For a command-line example, the following adds one entry and displays today's totals.

```sh
nutriterm search "oat milk"
nutriterm log --id 175334 --grams 100 --meal Breakfast
nutriterm list
nutriterm --json summary
```

Use `nutriterm --help` to discover commands, `nutriterm log --help` for serving options and `nutriterm schema` for nutrient IDs, units and other reference data. `nutriterm completions bash` prints shell completions.

### Trends

Press `3` for **Traces**. Use `←` and `→` or hover over a plot to inspect the same date across all six metrics. Press `t` for today. The `+` and `-` keys change the window between 7, 14, 27, 42 and 90 days.

Press a chart's number (`5` through `0`) to open **Focus**, or use `↑` and `↓` to select a chart and `b` to toggle Focus. Press `Esc` to return. To change a metric, press `m` or click its ▾, type part of the name and press Enter. Nutriterm saves your choices.

Each trace has its own scale. Focus shows daily observations and a trailing seven-day average. The averages use reported days only. Gaps mark missing or incomplete days, and a fraction such as `4/7` shows how many days contributed. A reference outside the plotted range stays in the header.

### Servings and missing values

Search uses how often and how recently you logged a food to rank similar matches. For raw and cooked options, specify the preparation or log by ID.

Check the serving before you log it. The interactive picker remembers the last serving you used for that food. Large or unclear household measures default to 100 g. Use `nutriterm edit ID --qty 2` to double a single serving, or `--grams 150` to set a new total weight.

In the nutrient view, a dash in the amount column means no entry reported a value. A measured zero appears as zero. A fraction such as `5/6` means five of the six entries reported that nutrient. The displayed total covers those five. Run `nutriterm --json nutrients` for coverage counts and unreported nutrient IDs.

The diary uses `?` for unknown calories or macros and `+` for a subtotal with missing entries. When calorie data is incomplete, the diary hides the remaining calorie budget. Food exports leave missing amounts blank in CSV and use `null` in JSON. The daily JSON summary gives a `reported_entries` count for each total.

When creating a custom food, enter `0` for a measured zero and leave unknown fields blank. A new recipe reports a nutrient only when every ingredient supplies it. Weekly and monthly calorie totals and averages are unknown if any logged day lacks calorie data. The JSON summary includes `days_complete`. Nutrient charts leave a gap for incomplete days.

Deleting a custom food removes it from search and keeps its past entries. To append food and activities from another day, use `nutriterm day copy --help`. To replace a day's food, activities and meal slots with the previous day's, use `nutriterm day clone-previous --replace`. Without `--replace` the destination must be empty.

The folate target uses dietary folate equivalents (DFE). The folic acid and retinol rows use the amounts reported for those forms to flag upper limits. Many foods omit these details. See the NIH fact sheets on [folate](https://ods.od.nih.gov/factsheets/Folate-HealthProfessional/) and [vitamin A](https://ods.od.nih.gov/factsheets/VitaminA-HealthProfessional/).

## Food data

The default catalog contains **13,324 entries**. It includes 7,793 USDA SR Legacy foods, 5,332 additional USDA survey foods (FNDDS) and 199 supplements. See [credits](CREDITS.md) and [notices](NOTICE) for sources and attribution.

Make a backup before importing additional catalogs or diary data. Large imports need space for both the expanded data and the SQLite journal.

- `nutriterm sources` shows what is installed.
- `nutriterm download branded` downloads USDA Branded Foods. `nutriterm download dsld` fetches supplement labels from the NIH. Both are optional and can require substantial time and disk space.
- `nutriterm import --source off foods.csv` reads a local Open Food Facts file.
- `nutriterm import-data --help` explains how to bring in a diary export from Cronometer, MyFitnessPal or Lose It!

The bundled [October 2024 FNDDS archive](https://fdc.nal.usda.gov/fdc-datasets/FoodData_Central_survey_food_csv_2024-10-31.zip) is stored in `data/fndds.zip`. Its SHA-256 is `5ccc25ec2777a8982fbb61378a42f415316173eb11e48c9a8ba4cb19f5a4f29c`.

## Data and backups

Run `nutriterm info` to see the diary directory and configuration path. The default paths are below.

| Platform | Diary | Configuration |
| --- | --- | --- |
| Linux | `~/.local/share/nutriterm/diary.sqlite3` | `~/.config/nutriterm/config.toml` |
| macOS | `~/Library/Application Support/nutriterm/diary.sqlite3` | `~/Library/Application Support/nutriterm/config.toml` |

Use the [example configuration](config.example.toml) to change units, colors or the data directory. A top-level `data_dir` setting takes precedence over `NUTRITERM_DATA_DIR`. Choose a dedicated, private directory.

```sh
nutriterm backup ./diary-backup
nutriterm export --csv
```

A backup creates a new directory containing a complete SQLite snapshot, including custom foods, recipes and settings stored in the diary. Choose a new name for each backup. Keep your TOML configuration separately.

CSV and JSON exports contain food entries for today and the preceding 30 days by default. Use `--from YYYY-MM-DD` and `--to YYYY-MM-DD` to select an inclusive range. Use a backup to preserve the full database.

To verify or restore a backup, copy the backup directory to a new location and set `data_dir` in a separate TOML file to the absolute path of that copy. Run `nutriterm --config /path/to/restore.toml list` and then `nutriterm --config /path/to/restore.toml`. Check your entries before switching your usual configuration. Keep the original backup unchanged.

The diary, backups and exports can contain sensitive information. Store them privately and use synthetic data in bug reports.

## Contributing

For bug reports, include your operating system, terminal, Nutriterm version, steps to reproduce and the expected result. Use a temporary directory and a made-up meal. Leave out your diary, exports, configuration and identifying paths. Follow [SECURITY.md](SECURITY.md) for private reports.

For a change, include a small regression test and check both the terminal view and the command line when they share behavior. From the source tree, run the following checks.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

To build a native archive with checksums and dependency notices, use Python 3, Cargo and the Rust documentation component. Run `python3 scripts/package.py` in a clean checkout. Output goes to `target/dist`. Test a trusted local build with `python3 scripts/check_archive.py target/dist/<archive>.tar.gz` on its target platform.

See [AGENTS.md](AGENTS.md) for the source layout and test conventions. Read the [disclaimer](DISCLAIMER.md) or run `nutriterm legal`.

The code is licensed under [Apache-2.0](LICENSE). See [NOTICE](NOTICE) and [third-party notices](THIRD_PARTY_NOTICES.md) for attribution.
