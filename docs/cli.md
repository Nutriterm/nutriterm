# Nutriterm CLI Reference

Run `nutriterm` to open the [interactive diary](../TERMINAL.md). Add a command to work with the same diary from your shell.

If you’re upgrading from 0.6.1, [save a backup first](migrate.md). To install or update the command on Linux x86-64 or a Mac with Apple silicon, run

```sh
curl -fsSL https://github.com/Nutriterm/nutriterm/releases/latest/download/install.sh | sh
```

[Food](#find-and-log-food) · [Options](#options-and-help) · [Entries](#edit-diary-entries) · [Measurements](#measurements-notes-and-activities) · [Reports](#reports-and-trends) · [Meals](#meal-headings) · [Days](#copy-or-clear-a-day) · [Templates](#templates) · [Recipes](#custom-foods-and-recipes) · [Profile](#profile) · [Targets](#targets-and-settings) · [Backups](#backups-and-exports) · [Imports](#import-a-diary) · [Catalogs](#food-catalogs) · [Sync](#self-hosted-sync) · [Assistants](#ai-assistants) · [Scripts](#json-and-shell-completions)

## Find And Log Food

First, check the food and its portions. These commands leave your entries unchanged.

```sh
nutriterm search strawberries --limit 5
nutriterm food 167762
```

To add 150 g of raw strawberries to today’s breakfast, run the next three commands. Each time you run `log`, it adds an entry.

```sh
nutriterm log --id 167762 --grams 150 --meal Breakfast
nutriterm list
nutriterm --json summary
```

In the tables, put `nutriterm` before each command. Replace uppercase words with your values, quote names with spaces, and leave out the square brackets around optional arguments. Dates use `YYYY-MM-DD`. An omitted `--date` means today in your local time zone. Write decimals with a point or a comma and no thousands separator, such as `1500`.

| Command | What It Does |
| --- | --- |
| `search FOOD [--limit N]` | Find foods by name or [barcode](logging.md). Shows up to 10 matches by default, each with a food ID and default portion. Once you’ve downloaded [packaged foods](#food-catalogs), it also lists up to that many of those, each with its barcode. Add `--online` to ask Open Food Facts too. |
| `food FOOD_ID` | Show a food’s portions and nutrients per 100 g, or per serving if its weight is unknown. |
| `log FOOD` or `log --id FOOD_ID` | Add a food by name, barcode or exact ID. An ID takes priority. If a name or barcode doesn’t clearly match one food, nothing is logged. Search and choose an ID. |

| Log Option | How to Use It |
| --- | --- |
| `--meal NAME` | Choose a heading, such as `--meal "Morning snack"`. The default is Snacks. A new name adds a heading to that day. Use the exact spelling if names differ only by case. |
| `--date DATE` | Log on another day. |
| `--qty COUNT` | Set the number of default portions, including fractions. Defaults to 1. |
| `--grams G` | Set the **total** weight. With `--qty 2 --grams 150`, the two servings weigh 75 g each. Some supplements and imported foods have no weight. Use `--qty` for those. |
| `--online` | Ask Open Food Facts about a barcode that isn’t on this device. The food you log is saved, so the barcode works offline the next time. |

Type every digit of a barcode, including leading zeros. `search` and `log` stay on this device without `--online`. With it, Open Food Facts receives the words or barcode you typed, your Nutriterm version and your IP address.

## Options And Help

| Option | What It Does |
| --- | --- |
| `-h`, `--help` | List commands or inspect one at any level, such as `nutriterm recipe create --help`. You can also run `nutriterm help recipe create`. |
| `-V`, `--version` | Print the installed version. |
| `-c FILE`, `--config FILE` | Select a [TOML file](../config.example.toml) for this run. The file has to exist unless you set `NUTRITERM_DATA_DIR`. |
| `--json` | Request [machine-readable output](#json-and-shell-completions). |
| `--upgrade-diary` | Authorize a backup and upgrade of an older diary without prompting. Close older clients first. Version 0.6.1 needs a copy of the pre-upgrade backup to go back. |
| `--theme PRESET` | Open the interactive diary with a preset for this session only. Use it without a command. Choose `warm-coffee`, `lofi-night`, `rose-pine`, `catppuccin`, `nord`, `gruvbox`, `terminal` or `sakura`. |

Use `--config`, `--upgrade-diary` and `--json` before or after a command.

Your diary is in the configuration file’s `data_dir`. Without one, Nutriterm uses the absolute path in `NUTRITERM_DATA_DIR`, then your platform’s usual folder. Run `nutriterm info` to see which one is active.

| Command | What It Does |
| --- | --- |
| `info` | Show the version, configuration path, active data directory, food count and installed sources. |
| `legal` | Print the disclaimer. |

## Edit Diary Entries

Use the **entry ID** from `list` to change one serving. The **food ID** from `search` identifies a food in the library. Activity IDs are separate and can have the same numbers as food entries. This example changes entry 1 to 200 g.

```sh
nutriterm list
nutriterm edit 1 --grams 200
```

| Command | What It Does |
| --- | --- |
| `list [--date DATE]` | Show food entries and activities with their IDs. |
| `edit ENTRY_ID` | Set `--qty COUNT` to scale the saved serving, `--grams G` to change the total weight and reset the count to 1, or both to specify the new count and total. |
| `move ENTRY_ID --meal NAME` | Move the entry to another meal on the same date. |
| `duplicate ENTRY_ID` | Add a copy to the same meal and date. |
| `reorder ENTRY_ID` | Swap with the previous entry using `--up` or the next using `--down`. Choose one direction within the same meal. |
| `delete ENTRY_ID` | Remove one food entry. Use `delete ACTIVITY_ID --activity` to remove an activity instead. There is no undo command. |

If you typed a weight when you logged the food in an app, change it with `--grams`. For a food without a weight, use `--qty`. `edit` tells you which one it needs.

## Measurements, Notes And Activities

Weight, body fat, sleep and the daily note each have one value per date. Repeating the command replaces that value.

| Command | What It Does |
| --- | --- |
| `weight KG [--note TEXT] [--date DATE]` | Record a weight from 1 to 500 kg. A new weight keeps that day’s measurement note unless you give another. Pass `--note ""` to clear it. |
| `bodyfat PERCENT [--note TEXT] [--date DATE]` | Record a percentage above 0 and up to 100. Its note works the same way. |
| `water ML [--date DATE]` | Add a whole number of milliliters, up to 20,000 for the day. Use `water --undo [--date DATE]` without an amount to remove the last drink on that date. |
| `sleep HOURS [--date DATE]` | Record 0 to 24 hours. Use `7.5` for seven and a half hours. |
| `note TEXT [--date DATE]` | Save the day’s note. Pass `""` to clear it. |
| `activity NAME --kcal N [--date DATE] [--excluded]` | Add an activity with whole calories burned, zero or more. Use `--excluded` to leave it out of the calorie budget. |
| `activity-edit ACTIVITY_ID` | Change at least one of `--name NAME`, `--kcal N` or the budget choice. Use `--include` or `--exclude` for that choice. |

## Reports And Trends

| Command | What It Does |
| --- | --- |
| `summary` | Show today’s food, calories, macros, activities, water, weight, sleep and note. Use `--today` explicitly or `--date DATE` for one day. For calories over the last 7 or 30 days ending today, use `--week` or `--month` on its own. |
| `nutrients [--date DATE]` | Show nutrient totals, units and how many entries reported each nutrient. |
| `trends METRIC [--days N]` | Show recorded days in a window ending today. The default is 30 days. Choose `calories`, `protein`, `carbs`, `fat`, `water`, `weight` or `sleep`. |

A coverage count of `4/5` means only four foods supplied that nutrient. The daily total covers those four. Weekly and monthly averages count days with food entries. If any logged day has incomplete calorie data, the period total and average are unknown.

```sh
nutriterm summary --week
nutriterm --json nutrients
nutriterm trends sleep --days 14
```

## Meal Headings

These commands change the meal layout for one date. To move one food, use `move`.

| Command | What It Does |
| --- | --- |
| `meals list [--date DATE]` | Show that day’s headings in order. |
| `meals add NAME [--date DATE]` | Add a heading. |
| `meals rename OLD NEW [--date DATE]` | Rename the heading and move its entries under the new name. |
| `meals remove NAME [--date DATE]` | Remove an empty heading. Move or delete its foods first. |
| `meals reorder ORDER [--date DATE]` | Supply every heading exactly once in a comma-separated string, such as `"Breakfast,Lunch,Snacks,Dinner"`. If a name has a comma in it, repeat `--meal NAME` for each heading instead. |

## Copy Or Clear A Day

Check the destination with `list --date DATE` first. These operations leave water, measurements, sleep and notes alone. Copying twice adds two sets of entries.

| Command | What It Does |
| --- | --- |
| `day copy FROM TO` | Append food and activities between two different dates. Keep destination headings and add any missing ones. |
| `day copy-to-today FROM` | Append another date’s food and activities to today. |
| `day clone-previous [--date DATE] [--replace]` | Copy the preceding day into the selected date. The destination must have no food, activities or saved meal headings unless you use `--replace` to overwrite all three. |
| `day clear [--date DATE]` | Remove all food entries and activities for that date immediately. Keep meal headings. |

## Templates

Templates save food entries and portions. Use `day copy` when you also want activities.

| Command | What It Does |
| --- | --- |
| `template save NAME [--date DATE]` | Save the foods from a day under a reusable name. The day needs at least one food. |
| `template list` | Show IDs, names, kinds, entry counts and the current default. |
| `template apply TEMPLATE_ID [--date DATE] [--replace]` | Append the saved foods. With a nonempty day template, `--replace` removes the destination’s food entries first. Activities stay. Meal templates can only append. |
| `template default TEMPLATE_ID` | Choose the template for new days. Use `template default --clear` to turn this off. |
| `template delete TEMPLATE_ID` | Remove the saved template. Entries already added to the diary stay. |

The interactive diary applies the default when you open today and haven’t logged food or applied a template for it before. For a script, use `template apply` explicitly.

## Custom Foods And Recipes

Creating either adds it to the library. Use its returned food ID with `log` when you eat it. Custom foods and recipes have negative IDs, such as `nutriterm log --id=-1`.

These examples save a sample label and a two-serving fruit mix, then log one pack of the crackers.

```sh
nutriterm custom-food create "Example crackers" --kcal 400 --protein 10 --carbs 72 --fat 8 --serving-name pack --serving-grams 25
nutriterm recipe create "Fruit bowl" --ingredient 167762:150 --ingredient 173944:100 --servings 2
nutriterm log --id=-1
```

| Command | What It Does |
| --- | --- |
| `custom-food create NAME` | Save a label with the options below. Enter nutrients **per 100 g**, even when you give a serving size. |
| `custom-food delete FOOD_ID` | Remove a saved label from search and keep past entries. |
| `recipe create NAME --ingredient FOOD_ID:GRAMS` | Repeat `--ingredient` once per distinct food. Combine repeated weights for the same ID. Each ingredient needs a weight. Set the yield with `--servings COUNT`, which defaults to 1. |
| `recipe delete FOOD_ID` | Remove a recipe from search and keep past entries. |

| Custom Food Option | How to Use It |
| --- | --- |
| `--kcal N`, `--protein G`, `--carbs G`, `--fat G` | Required. |
| `--fiber G`, `--sugar G`, `--sodium MG` | Leave out unknown values. Use zero for a measured zero. |
| `--serving-name NAME`, `--serving-grams G` | Describe one serving. The default weight is 100 g. |
| `--barcode CODE` | Save a UPC, EAN or GTIN, including leading zeros. |

A recipe reports a nutrient only if every ingredient supplies it.

## Profile

| Command | What It Does |
| --- | --- |
| `profile show` | Show your current profile and budget settings. |
| `profile set` | Update one or more fields from the table below. |

| Profile Option | Accepted Values |
| --- | --- |
| `--age YEARS` | Whole years from 1 to 150. |
| `--sex VALUE` | `male` or `female`. |
| `--height-cm CM` | 40 to 300 cm. |
| `--activity LEVEL` | `sedentary`, `light`, `moderate`, `active`, `very_active` or `custom`. |
| `--weight-goal KG` | Change in kg per week from −2 to 2. Negative means loss, zero means maintenance and positive means gain. |
| `--calorie-target KCAL` | Set a daily budget in whole kcal. A positive value selects `custom`, so omit `--activity` or use `--activity custom`. Use 0 to clear the manual budget. |
| `--additional-activity-kcal KCAL` | Extra daily activity calories, from −10,000 to 30,000. |
| `--tef` or `--no-tef` | Include or exclude the thermic effect of food in the calorie budget. |
| `--nutrition-mode MODE` | `macros`, `targets` or `recommended`. |
| `--protein-pct N`, `--carbs-pct N`, `--fat-pct N` | Whole percentages from 0 to 100. The resulting three values must add up to 100, including any you leave unchanged. |

## Targets And Settings

Use `nutriterm schema` to find nutrient IDs and units. Protein is `1003` in grams. For water, use `-2` with `--rda` in positive whole milliliters only. Change the calorie budget with `profile set --calorie-target KCAL`.

| Command | What It Does |
| --- | --- |
| `targets show` | List custom nutrient targets and upper limits. |
| `targets set NUTRIENT_ID` | Set a daily target with `--rda AMOUNT`, an upper limit with `--ul AMOUNT`, or both. Supply nonnegative amounts in that nutrient’s unit. Omitted values stay unchanged. |
| `targets reset NUTRIENT_ID` | Restore defaults for one nutrient. Use `targets reset --all` to remove all nutrient and water overrides. |
| `settings list` | List the key and value pairs stored in the diary. These are separate from the TOML file. |
| `settings get KEY` | Read one value. An unset key returns `null` in JSON mode. In text mode it prints `(unset)` and exits with status 1. |
| `settings set KEY VALUE` | Save or replace a value. Check the current value first. |
| `settings delete KEY` | Remove the stored value for one key. |

## Backups And Exports

Use a **backup** to restore a diary. Use an **export** for a spreadsheet or a script. Keep both private.

| Command | What It Does |
| --- | --- |
| `backup DIRECTORY` | Create a new directory containing the full SQLite diary, including custom foods, recipes, profile and saved settings. Choose a fresh name under an existing folder. Keep the configuration file and device key separately. |
| `restore [BACKUP DIRECTORY]` | List the automatic backups. Add a listed date, or the path of any backup, and a new directory to restore it there. Your current diary and the backup stay as they are. |
| `export [--from DATE] [--to DATE]` | Print food entries for an inclusive range. The start defaults to 30 days ago and the end to today. Use `--csv` for CSV (default) or `--json` for JSON with entry and food IDs. |

This example saves a backup, restores it to a new directory and opens the restored copy. `restore` creates the `restore.toml` file for you.

```sh
nutriterm backup ./diary-backup
nutriterm restore ./diary-backup ./restored
nutriterm --config ./restored/restore.toml list
nutriterm export --csv --from 2026-05-01 --to 2026-05-31
```

The terminal, desktop and web apps also keep up to five daily backups in `automatic-backups` beside the diary. They make one while open, on days the diary changed. Running a command doesn’t. A copy on the same disk doesn’t help if the disk fails, so keep your own backups elsewhere. To stop the daily ones, run `nutriterm settings set automatic_backups false`.

## Import A Diary

Back up and pause automatic sync first. Unzip one tracker’s export into its own folder. Keep the original filenames and put the UTF-8 CSV files directly in that folder, up to 64 MiB total. The [import guide](import.md) covers file names, column mapping and recovery.

| Command | What It Does |
| --- | --- |
| `import-data DIRECTORY` | Import diary data. Preview with `--dry-run` first. Check the counts and warnings, then repeat without `--dry-run` to save. |

| Import Option | How to Use It |
| --- | --- |
| `--source SOURCE` | Leave this out to detect the tracker, or choose `cronometer`, `mfp`, `loseit`, `opennutritracker`, `sparkyfitness`, `opencalory`, `yazio` (experimental) or `csv`. Your own spreadsheet needs `csv` unless its folder has a `columns.csv`. |
| `--mode MODE` | `skip` keeps matching entries (default). `append` can create duplicates. `replace` overwrites previous imports from this source for each date and category in the files, even with a partial day. It keeps rows you’ve corrected since. Custom CSV does not support replacement. |
| `--weight-unit UNIT` | `lb` or `kg`, for MyFitnessPal and Lose It! files, which don’t name the unit. The preview shows how it reads one weight. |

```sh
nutriterm --json import-data ./export --source csv --mode skip --dry-run
```

## Food Catalogs

The starter foods load automatically on first use. Back up before importing more. Large catalogs need time and free disk space.

| Command | What It Does |
| --- | --- |
| `sources` | List installed food sources and counts, then the ones you can add. |
| `download SOURCE` | Fetch and install a catalog. |
| `import PATH [--source SOURCE]` | Load a catalog from a file you have. The short form is `-s SOURCE`. The default is `sr-legacy`. |

| Source | Download or Local File |
| --- | --- |
| `sr-legacy`, `fndds`, `supplements` | USDA SR Legacy, USDA survey foods and built-in supplements. These come with Nutriterm. |
| `off` | Packaged foods from Open Food Facts. `download off` fetches 520,432 of them, about 112 MB, and keeps them beside the diary. To load a full Open Food Facts export yourself, decompress the tab-separated file and run `nutriterm import foods.csv --source off`. |
| `branded` | USDA Branded Foods, about 500,000 packages. The download is about 441 MB. A local import takes the USDA ZIP or a directory of its CSV files. |
| `dsld` | About 64,000 NIH supplement labels. The download is about 584 MB. A local import takes `DSLD-full-database-JSON.zip` or a JSON array of labels. |

If you sync, foods from `branded`, `dsld` and `import --source off` need the same catalog on every computer, and phones can’t open them. To share them without the catalog, use `sync portable`.

## Self-Hosted Sync

[Set up a server and issue a device file](self-hosting.md) first. Keep the file private. Anyone with it can read and change the server diary. The terminal and desktop share a pairing when they use the same diary directory. Ordinary CLI edits stay local until a client syncs.

1. Back up both diaries before merging. Entries you logged separately on both devices can appear twice.
2. Run `sync connect` with the server address and path to your device file. Run `sync preview` to check the changes.
3. Review conflicts and removal counts on both sides. Run the exact `sync apply` command printed by the preview when ready. If either diary changes, preview again.
4. For subsequent transfers, use `sync now`.

| Command | What It Does |
| --- | --- |
| `sync connect --server URL --token-file FILE` | Save the pairing locally without a transfer. Plain HTTP works on the server machine and on [your home network](self-hosting.md#home-network), such as `http://192.168.1.20:8174`. Anywhere else, use HTTPS. |
| `sync status` | Show the saved server or standalone mode without contacting the server. |
| `sync preview [--prefer SIDE]` | Compare both diaries without uploading local edits or applying the merge. Use `local` or `remote` to preview taking one side for **every** conflict. Use the interactive diary to choose per record. |
| `sync apply --preview PREVIEW_ID` | Apply the reviewed changes. Repeat the same `--prefer SIDE` (`local` or `remote`) if used. Include `--confirm-removals` only after checking any proposed deletions. |
| `sync now` | Sync after the first reviewed transfer. Conflicts or removals pause the transfer for review. |
| `sync portable [--apply]` | List references to optional catalog foods. If another client lacks them, back up, then use `--apply` to switch those references to custom copies with the same nutrients. Preview the sync again. |
| `sync disconnect` | Remove the local pairing and keep both diaries. Revoke the key on the server separately if needed. |

## AI Assistants

| Command | What It Does |
| --- | --- |
| `mcp [--read-only]` | Let an AI assistant on this computer read the diary and log food. Use `--read-only` if it should only look. |

You don’t run this one yourself. Add it to your assistant once, and the assistant starts it when needed. The [assistant guide](assistants.md) has the line for each assistant and says what a cloud assistant sends to its provider.

## JSON And Shell Completions

| Command | What It Does |
| --- | --- |
| `schema` | Print JSON reference lists, including nutrient IDs and units, meal names, activity levels and nutrition modes. |
| `completions SHELL` | Print a completion script for `bash`, `zsh`, `fish`, `powershell` or `elvish`. |

To complete commands and options with Tab, add one line to your shell’s startup file and open a new terminal.

| Shell | File | Line |
| --- | --- | --- |
| Bash 4 or newer | `~/.bashrc` | `source <(nutriterm completions bash)` |
| Zsh | `~/.zshrc` | `autoload -Uz compinit && compinit && source <(nutriterm completions zsh)` |
| Fish | `~/.config/fish/config.fish` | `nutriterm completions fish \| source` |

These examples return JSON, except the last one.

```sh
nutriterm --json search "skim milk" --limit 3
nutriterm --json list
nutriterm schema
nutriterm completions bash
```

- Read JSON results from standard output. Check `schema_version` before relying on a field. Search returns `results[].food_id`, and packaged foods as `packaged[].gtin`. A successful `log` returns the new entry’s `id` and its `food_id`.
- For totals, compare `reported_entries` with `food_entries`. Missing values in food exports appear as `null` in JSON and blank cells in CSV.
- Check the exit status first. A failed command exits with status 1 and invalid arguments with status 2. In JSON mode, both write `ok: false` and an `error` message to standard error.
- Help, version and completion scripts use text. In JSON mode, catalog downloads and imports print one result and no progress.
