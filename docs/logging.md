# Log A Food Quickly

Search for a food by name. Try `strawberries`, then choose **Strawberries, raw**.

- **Terminal** — Press `/` and type the name. Pick a result with the arrows and press **Enter**. Choose a serving, switch meals with **Tab** if needed and press **Enter** to log.
- **Desktop And Web** — Choose **Add food** or press `/`. Type the name, select a result and press **Enter**. Adjust the portion and press **Enter** again.
- **Android And iPhone** — Tap **+** beside a meal. Search by name, tap the food, check the serving and tap **Add food**.

## Repeat A Serving Or Add Calories

### Repeat A Serving

- **Terminal** — Press `r`, then the number beside the last serving. **Tab** switches meals.
- **Desktop And Web** — Open **Add food** and choose **+** beside a recent portion.
- **Android And iPhone** — Tap **+** beside a meal, then a portion under **Add again**.

To change the amount, open the food itself. Desktop and web remember your last portion. Save a recipe or meal template to reuse several ingredients together.

### Add Calories

- **Terminal** — Press **Shift+A**, type the calories and press **Enter**. Undo with **Ctrl+Z**.
- **Desktop And Web** — Choose **Quick entry**, type calories and press **Enter**. Add a weight to save a name or macros. In a phone’s browser it is **Add Food → Quick Add**.
- **Android And iPhone** — Choose **Quick add** and check the weight and calories for one portion.

With a weight, **Quick entry** and **Quick add** save a reusable food. Leave unknown nutrients blank. Use zero only when the label reports zero.

Calorie-only entries on desktop, web and terminal share a food named **Quick calories**. Its exported weight of one gram per calorie is a placeholder.

## Find A Package By Barcode

Keep any leading zeros when typing a barcode. A USB scanner in keyboard mode can type into the search box.

- **Terminal** — Press `/` and enter the digits.
- **Desktop And Web** — Type the digits in food search or choose **Add food → Scan barcode** if available. In a phone’s browser choose **Add Food → Barcode**, then type the digits or choose **Scan with camera** if available.
- **Android And iPhone** — Tap **+ → Scan**. Choose **Scan with camera**, or enter the digits and tap **Look up barcode**.

1. If using a camera, allow access and fit the entire barcode in view.
2. Compare the food name, nutrients and package size with the label. Several foods may share a code. Store labels can change with price or weight.
3. Confirm the portion.

For UPC-E and EAN-8, enter all eight digits. If both readings match, choose the correct label. When both are valid, Nutriterm saves new labels as UPC-E by default. Prefix the eight digits with six zeros to specify EAN-8.

### Look Up A Barcode Online

Nutriterm checks your device or web host first: your saved labels, the food library and any barcodes you downloaded. If nothing matches, it asks **Look up packages online?**

| Choice | What Happens |
| --- | --- |
| **Always look up online** | Looks it up now, and every new barcode after it without asking. |
| **Just this once** | Looks up this one. The next new barcode asks again. |
| **Add from the label instead** | Opens a new food with the barcode filled in. Nothing is sent. |

The label comes from [Open Food Facts](https://world.openfoodfacts.org). Check it against the package and save the food. The next scan finds it offline. If Open Food Facts doesn’t know the barcode, add the label once yourself.

To change your choice, switch **Always look up barcodes online** on or off.

- **Desktop And Web** — **Settings → Barcodes**
- **Android And iPhone** — **More → Preferences**
- **Terminal** — Press `o` for Options.

<details>
<summary><strong>What Is Sent</strong></summary>

- Open Food Facts receives the barcode, your Nutriterm version and your IP address. Nothing from your diary is sent. In the web app, your server makes the request.
- The switch starts off. Each device keeps its own setting, and a web server has one for all its browsers. Backups and sync leave it out.
- Nutrients missing from the label stay blank.
- Drinks keep the numbers per 100 ml. As with the drinks in the food library, 1 ml counts as 1 g.
- Camera images stay on the device.

The lookup needs direct internet access and ignores the system proxy. The data comes from Open Food Facts contributors under [ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/).

</details>

### Search Online By Name

Food search looks only at what is on your device or your own web server, also while you type. To find a package by its name, choose **Search online** below the results. Nutriterm asks Open Food Facts for those words. A food you log is saved with your diary, so you can find it offline the next time.

- Open Food Facts receives the words you typed, your Nutriterm version and your IP address. **Always look up barcodes online** doesn’t affect this search.
- Open Food Facts limits how often you can search. If you reach the limit, wait a minute and choose **Try again**.

### Get More Barcodes

Download 520,432 packaged foods to find them offline by barcode or name. It is one file of 112 MB from GitHub.

- **Desktop** — Open **Settings → Barcodes → Get more barcodes** and choose **Download · 112 MB**. It is also in **Settings → Food library**.
- **Web** — [Allow downloads](self-hosting.md#extra-barcodes-in-web) on your server first. Then open **Settings → Barcodes → Get more barcodes**.
- **Android And iPhone** — Open **More → Barcode library** and tap **Download · 112 MB**. Keep the app open until it finishes.
- **Terminal** — Run `nutriterm download off`.

Food search lists these products after the matches from your diary and the food library. The first search after a download can take a while, as Nutriterm prepares an index of the names. The index takes another 20 MB.

Compare any match with the package before saving. Some products are missing or have incomplete labels.

<details>
<summary><strong>About The Download</strong></summary>

- It fetches a [fixed Open Food Facts library](https://github.com/TerjeRu/lethio-food-db/releases/tag/off-derived-build19) from GitHub. GitHub receives the download request and IP address. Your barcode and diary stay off GitHub.
- Each device stores its own library. In the web app, the server stores one copy. Sync does not transfer the library.
- The desktop and web download needs direct internet access to GitHub. It ignores the system proxy. If another copy is downloading to the same folder, let it finish first.

To free space on a phone, open **More → Barcode library → Remove library**. On desktop or web, quit the app or stop the host before removing just the `barcode-library` folder from its data folder. Saved custom foods stay in your diary.

This library uses data from [Open Food Facts](https://world.openfoodfacts.org) contributors under [ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/) via Lethio build 19.

</details>

<details>
<summary><strong>Where Barcode Matches Come From</strong></summary>

The starter library contains generic foods and supplements, so a new diary won’t have many packaged products. Saved labels work offline and can sync with your diary.

- **Phone** — The Android download includes a local USDA Branded Foods index. Builds from source can omit it. A packaged food you log here syncs as a custom food.
- **Terminal and desktop** — Run `nutriterm download branded` in the terminal to add USDA Branded Foods. Allow time and disk space. Desktop sees the labels when it uses the same diary folder.
- **Older imports** — If a previous import kept only USDA IDs, you may need to import it again. Nutriterm indexes Open Food Facts imports with saved package codes on first open. A large catalog can take longer.

</details>

## Use The Command Line

Search by name first. This example logs 150 g of raw strawberries for breakfast. Check the ID in the search results before running the second command.

```sh
nutriterm search "strawberries"
nutriterm log --id 167762 --grams 150 --meal Breakfast
```

For a barcode, replace the example digits with the code on your package. The first command only searches.

```sh
nutriterm --json search 036000291452
```

If exactly one label matches, this logs 100 g.

```sh
nutriterm log 036000291452 --grams 100
```

- **Several matches** — Choose the correct ID and run `nutriterm log --id=ID --grams 100`.
- **No match** — Add `--online` to ask Open Food Facts about that barcode. `nutriterm search "oat drink" --online` sends a name instead.
- **A label of your own** — See `nutriterm custom-food create --help` for its fields and `--barcode`.

## Profile And Updates

**Profile → Guided setup** is optional on desktop, web and phones. Edit it later whenever you like. The terminal has its own **Profile** screen.

**Check for updates** compares your installed version with the [latest stable release](https://github.com/Nutriterm/nutriterm/releases/latest) on GitHub. A build of your own can be ahead of it.

| App | Check Now | Turn On Launch Checks |
| --- | --- | --- |
| Desktop and web | **Settings → Updates → Check for updates** | **Check on launch** |
| Android and iPhone | **More → About Nutriterm → Check for updates** | **Check on launch** |
| Terminal | Press `o`, then `u`, then **Enter** | Press `o`, then `u`, then `a` |

Automatic checks are off by default. When enabled, the app checks on launch at most once every 24 hours. A manual check or a failed attempt also starts that interval. On Web, the host checks after unlock. CLI commands never trigger a check.

GitHub receives a request for release information. It includes no diary data, device key or installed version. **View release** (or `b` on the terminal update screen) opens GitHub separately.

### Install An Update

Some downloads can install a newer release themselves. Nothing installs until you ask.

| Your Copy | Install |
| --- | --- |
| Desktop download for Linux or macOS, or the Windows installer | **Settings → Updates → Download and install** |
| Terminal, from the install command or the archive | Press `i` on the update screen |
| Android APK from GitHub | **More → About Nutriterm → Install** |
| [Linux server kit](self-hosting.md#upgrade-or-remove-the-server) | **Settings → Updates → Download and install** in the browser |

The app checks the publisher’s signature first and keeps your diary where it is. On Windows it closes, updates and opens again. For every other copy, including the portable Windows ZIP, iPhone, app stores, Homebrew, Cargo and Docker, update the way you installed it.

If an update says to update your other devices too, sync pauses until they all have it. Your entries stay on each device.

[Back up your diary](migrate.md#keep-a-recoverable-copy) before you replace an app yourself.
