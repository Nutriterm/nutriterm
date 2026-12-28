# Import A Diary From Another Tracker

Import once with [Desktop](../desktop/README.md), the [terminal](../TERMINAL.md) or your phone. Each reads your files locally. To use the diary in a browser or on another device, [sync it through a server you control](../self-host/README.md). Phone backups use a separate format.

| Your Tracker | What To Prepare |
| --- | --- |
| [Cronometer](#cronometer-cronometer) | Servings, saved foods, measurements, exercise or notes |
| [MyFitnessPal](#myfitnesspal-mfp) | Premium export with meal totals, exercise or weight |
| [Lose It!](#lose-it-loseit) | English CSV export |
| [OpenNutriTracker](#opennutritracker-opennutritracker) | CSV bundle with the day boundary file if present |
| [SparkyFitness](#sparkyfitness-sparkyfitness) | Food Diary, Exercise Entries or Body Measurements CSV |
| [openCalory](#opencalory-opencalory) | Food and weight logs |
| [YAZIO Exporter](#yazio-exporter-yazio-experimental) | Experimental import of `consumed.csv`. Check calories first. |
| [MacroFactor, FatSecret or another tracker](#other-trackers-and-spreadsheets-csv) | Custom CSV with dates, units and column names mapped |

## Before You Start

1. Make a [full backup](migrate.md#keep-a-recoverable-copy). Pause automatic sync until you’ve checked the imported diary.
2. [Choose the right files](#which-files-to-use) for your tracker. Keep the original export.
3. **On a phone, skip this step.** Create a folder called `export`. Unzip a copy of the export and put only the CSV files you need from **one tracker** directly into the folder. Keep their original filenames. Nutriterm skips subfolders and can’t read spreadsheets or ZIP files here.
4. Check the format. Use UTF-8, commas between columns and a period for decimals. Quote cells containing commas. Each import can hold up to 64 MiB. Split larger exports by non-overlapping date ranges and keep the header in each file.

## Preview, Then Import

### Desktop

1. Open **Settings → Sync & backups → Import / Export**.
2. Choose **Detect CSV folder automatically**, a tracker or **Custom CSV**. Leave **Skip matching entries** selected.
3. Click **Choose CSV folder…** and select `export`. For a Nutriterm food-entry export, choose **Nutriterm · CSV or JSON** and select the file directly.
4. Check the source, counts, ignored columns and warnings. Desktop groups repeated warnings and lists up to 20.
5. Choose **Import now** when the preview looks right. [Check a familiar day](#check-a-familiar-day) before resuming sync.

### Phone

1. Open **More → Import from another tracker**.
2. Choose the ZIP as it is, or the CSV files.
3. Check the dates, the counts and what is left out. Then tap **Import**.

**Earlier Imports** on the same screen undoes one.

### Terminal

In the directory containing `export`, run a preview first.

```sh
nutriterm import-data ./export --dry-run
```

Check the source, counts and warnings. Use `nutriterm --json import-data ./export --dry-run` to see all warnings and ignored headers. When the preview looks right, remove `--dry-run` to save.

```sh
nutriterm import-data ./export
```

### Check A Familiar Day

Open a date from the export in the diary, or run `nutriterm list --date 2026-05-10` with your date. Compare a meal, the day’s calories and any measurements with the original. Resume sync when those match. If you need to change the column mapping, try the new import on a [separate copy](migrate.md#try-it-without-touching-your-diary) first.

## Which Files To Use

The names in parentheses are the terminal’s optional `--source` values. For example, `nutriterm import-data ./export --source mfp --dry-run` selects MyFitnessPal.

### Cronometer (`cronometer`)

On the web, open [Account Settings → Export Data](https://support.cronometer.com/hc/en-us/articles/360018760151-Account-Settings). Pick your dates and export each category you want.

| File | What Comes Over |
| --- | --- |
| `servings.csv` or a filename containing `Food_Recipe_Export` | Logged food names, portions, meal groups and reported nutrients. Some versions omit nutrients. The preview warns when it finds no nutrient columns. |
| `Food_Export` and `Recipe_Export` CSVs | Saved foods and recipe nutrition as food snapshots. Ingredient lists are not rebuilt. |
| `biometrics.csv` or a filename containing `Biometric` | Weight with units and body fat in percent. Other metrics are skipped. |
| `exercises.csv` or a filename containing `Exercise` | Activities, calories and minutes when supplied. |
| `notes.csv` or a filename containing `Notes` | Daily notes. Select Cronometer explicitly when importing only `notes.csv`. |
| `dailysummary.csv` or a filename containing `Daily_Nutrition` | Skipped to avoid counting days twice. |

If only the summary includes nutrition, you can instead [map](#other-trackers-and-spreadsheets-csv) one total row per day. Use either the daily totals or the individual servings for a given day.

### MyFitnessPal (`mfp`)

Use [Reports → Export](https://support.myfitnesspal.com/hc/en-us/articles/360032273352-Export-your-nutrition-progress-and-exercise-data) on the website. This export requires Premium. Choose a date range and download the emailed ZIP.

- `Nutrition-Summary…csv` contains **meal totals**. Nutriterm stores each reported meal as a single serving with its nutrients and copies meal notes into the day’s notes. The export cannot reconstruct the individual foods.
- `Exercise-Summary…csv` supplies activities, calories and duration.
- `Measurement-Summary…csv` supplies weight, without its unit. See [Pounds Or Kilograms](#pounds-or-kilograms).

### Lose It! (`loseit`)

Use the whole English CSV export. Keep its original names.

- `food-logs.csv` supplies meals and portions. `custom-foods.csv` and `recipes.csv` supply saved nutrition snapshots. Amounts marked `n/a` stay unknown. Recipes with a value missing are skipped and counted.
- `weights.csv` supplies weight, without its unit. See [Pounds Or Kilograms](#pounds-or-kilograms).
- `exercise-logs.csv` supplies activities and calories, plus duration when measured in minutes.
- `notes.csv` supplies notes. The other files, such as steps and water, are skipped and listed.

### Pounds Or Kilograms

MyFitnessPal and Lose It! files don’t name the unit of a weight. The preview shows one weight so you can check it. If the unit is wrong, change it before you import.

- **Desktop** — Choose it under **Weights are in**.
- **Phone** — Switch it in the preview.
- **Terminal** — Add `--weight-unit kg` or `--weight-unit lb`.

Already imported in the wrong unit? Import the same files again with the right one.

<details>
<summary><strong>How Nutriterm Picks The Unit</strong></summary>

It reads the file like the last one from the same tracker. The first time, it goes by a weight you already have for one of the days, then by the unit you chose for your weight in the terminal, then by pounds.

</details>

### OpenNutriTracker (`opennutritracker`)

Choose **Settings → Export / Import App Data → Export** and select **CSV**. This gives you the [export bundle](https://github.com/simonoppowa/OpenNutriTracker/blob/5048a9b57f4ab08b17699af556c280f7f058e07c/docs/export-format.md).

- `user_intake.csv` supplies meals and nutrients per 100 units. Keep [the exported amount](https://github.com/simonoppowa/OpenNutriTracker/blob/5048a9b57f4ab08b17699af556c280f7f058e07c/lib/features/meal_detail/util/meal_quantity_converter.dart) intact. OpenNutriTracker already converts servings and ounces to a base amount when logging. Nutriterm applies that amount once and keeps volume labels without assuming liquid density.
- `user_activity.csv` supplies exercise names, duration and recorded calories burned.
- Include `tracked_day_boundary.csv` when present to keep a custom day start, such as 04:00. Without it, dates follow the exported wall clock.
- `user_tracked_day.csv` is skipped. Goals and photos stay in the original backup.

For older Open Food Facts entries, Nutriterm uses the export’s `meal_source` and `meal_data_version` to convert micronutrients from grams to the appropriate milligrams or micrograms. Keep both columns intact.

### SparkyFitness (`sparkyfitness`)

In Reports, export the English [Food Diary, Exercise Entries or Body Measurements CSV](https://github.com/CodeWithCJ/SparkyFitness/blob/f2d0b6f5224a543db12ea0f4e86c7e246a5fda1e/SparkyFitnessFrontend/src/utils/reportUtil.ts). Energy can be in kcal or kJ.

- **Food Diary** keeps portions and brands. Choose total carbohydrates when exporting. Nutriterm ignores net carbs and daily **Total** lines.
- **Exercise Entries** keeps names, duration and calories. Weights lifted are separate from body weight and are skipped.
- **Body Measurements** supplies weight in kilograms, pounds or stones, and body fat. Steps, height and the neck, waist and hip columns are skipped.

SparkyFitness can fill missing nutrient values with zeros, except for added sugars. Nutriterm keeps every reported zero because some are genuine. For both SparkyFitness and openCalory, clear any known placeholders in a copy of the export to keep those values unknown.

### openCalory (`opencalory`)

Use the [food logs and weight logs CSVs](https://github.com/NathanP278/openCalory/blob/ab380b68647dd0edd50ccd6802307b37a0c3cbd9/src/lib/db/csv-export.ts).

- **Food logs** keep portion totals under **Imported** because there is no meal column. The export may use zero for missing calories, protein, carbs, fat or fiber.
- **Weight logs** use `weightKg`. Nutriterm keeps the latest weigh-in per day by `recordedAt`. If timestamps are missing, keep one weight per day in the file.
- Nutriterm skips daily summaries, individual log notes and net carbs.

### YAZIO Exporter (`yazio`, Experimental)

Use only `consumed.csv` from the [third-party YAZIO Exporter](https://github.com/aleksandr-bogdanov/yazio-exporter/blob/01a0f18f3568b0e7449cfa7384a3c4fdae576795/src/yazio_exporter/formatters.py). Compare reported calories and macros for several portions with YAZIO **before importing**. The exporter’s CSV and report calculations differ, so calories could be 100 times too low. Nutriterm treats energy as logged kcal and leaves it unchanged. Use a corrected copy if needed.

Nutriterm imports foods and recipe portions, including repeated servings. The preview lists unnamed rows with no nutrients as skipped and keeps named portions with blank nutrients as unknown. For other YAZIO exports, use custom CSV if they contain logged portions.

## Other Trackers And Spreadsheets (`csv`)

Use this method for a spreadsheet or any tracker that exports a table of logged amounts.

- [MacroFactor](https://help.macrofactorapp.com/en/articles/68-export-your-data) — Choose **More → Data Export → Granular Export**. Save the nutrition or weight sheet as **CSV UTF-8**. For Quick Export, use consumed calories and scale weight. Omit calorie goals, expenditure and weight trends.
- [FatSecret](https://www.fatsecret.com/au/fatsecret-app-help/reports-page/use-export-or-print-function) — Choose **Export** in the food diary and select CSV. Remove section headings, subtotals and footers. Keep the column names.

Use **one type of table per file**. Include a `date` in `YYYY-MM-DD` format in every row. Convert dates, units and numbers before mapping. Leave unknown values blank. Use zero only for measured zeros. Match the sample headers below or [keep your original headings](#keep-your-original-headings). The examples use fictional data.

### Food Entries

Use one row per logged portion. All nutrients are **totals for that portion**. For amounts per 100 g, multiply each nutrient by the grams eaten and divide by 100 first. Supply at least one known nutrient per food.

```csv
date,meal,food,grams,calories,protein_g,carbs_g,fat_g,fiber_g,sodium_mg
2026-05-10,Lunch,"Bread, pita",50,120,4,23,1.5,2,210
```

The `meal`, `brand` and `grams` fields are optional. An absent meal becomes **Imported**. You may supply `amount,unit` instead of grams. Use `kcal` or `energy_kj` for energy and unit-labelled columns such as `sugars_g`, `saturated_fat_g`, `potassium_mg` and `vitamin_d_mcg`. Never map percentages to mass or net carbs to total carbs.

### Daily Nutrition

Keep one row per day. This makes a single entry under **Daily total**. Exclude the individual foods for the same day.

```csv
date,daily_kcal,protein_g,carbs_g,fat_g
2026-05-10,1890,94,239,62
```

### Activities

Use calories burned and optional minutes. Nutriterm rounds values to whole units.

```csv
date,activity,burned_kcal,duration_min
2026-05-10,Walk,92,25
```

### Measurements Or Notes

Include any of the fields after the date. Use `weight_lb` for pounds. Keep at most one value per measurement per day.

```csv
date,weight_kg,body_fat_pct,note
2026-05-10,70.5,18.2,Afternoon walk
```

### Keep Your Original Headings

Instead of renaming columns, add a file called `columns.csv` beside your CSV. Put each exact original header in `column` and its Nutriterm name in `field`. For example, a table with the headers `Logged,Dish,Energy,Mass,Protein` could use this map when the units are kcal and grams.

```csv
column,field
Logged,date
Dish,food
Energy,kcal
Mass,grams
Protein,protein_g
```

Nutriterm detects this map automatically. It applies to every data file in the folder. List **all** columns you want to import, including those whose names already match. Unlisted columns are reported and ignored. Use `ignore` to exclude a column intentionally. A missing source heading or an unknown destination stops the import.

### Preview A Custom CSV

Choose **Custom CSV · other trackers** in Desktop or use `--source csv` in the terminal.

```sh
nutriterm import-data ./export --source csv --dry-run
```

## Repeats, Missing Values And Recovery

| Mode | Effect |
| --- | --- |
| **Skip** | Keeps previously imported rows. Use this for normal imports. |
| **Append** | Adds all rows and can create duplicates. |
| **Replace** | Terminal only. Replaces earlier imports from the same source for each date and category in the files, even for partial days. Rows you’ve corrected since stay. Disabled for custom CSV because all trackers share one source. |

**Back up before changing modes.** If your computers sync, use **Replace** on the one that did the import. If a malformed row stops the import, use the filename and line number in the message to fix your copy. Preview again. To recover after saving, [restore your backup](migrate.md#keep-a-recoverable-copy) in a separate location.

For custom foods and activities, use `entry_id` if your tracker gives each logged occurrence a permanent ID. Avoid product IDs shared by several meals. Use distinct prefixes when combining trackers. Without an ID, Nutriterm compares dates, labels, portions and occurrence counts. Multiple identical servings can be intentional. Check counts for partial days.

**Missing weights.** If a portion has nutrient totals but no grams, Nutriterm keeps the label. You log these foods by the serving, such as 2 × “1 oz”, and not by weight. The importer can’t recover missing nutrients, recipes, targets, photos or original meal times from individual portions.

**Skipped files.** Reports that Nutriterm doesn’t read, such as sleep, are listed beside a food or weight file. Check that list for a file you expected to import.

<details>
<summary><strong>Why A Food Can Appear Twice In The Library</strong></summary>

For OpenNutriTracker, SparkyFitness, openCalory, YAZIO Exporter and custom CSV, different weights of a food share one record when names match and nutrients per 100 g agree to nine significant digits.

Rounding can give two portions different values. SparkyFitness writes whole calories and one decimal for protein, carbs and fat. Oats at 193 kcal for 50 g and 290 kcal for 75 g work out to 386 and 386.67 kcal per 100 g. Nutriterm keeps both foods so each entry matches the export.

For these sources, foods and activities stay in file order. The terminal ranks recent foods by their logged date, so older imports won’t push recent meals down the list. OpenNutriTracker and openCalory also supply a time.

</details>
