# Nutriterm Desktop

**1.0.0** · [Upgrade guide](../docs/migrate.md) · [Web companion](../web/README.md)

Keep a diary on your computer and [connect your own server](#sync--backups) if you want to share it. Install the app on [Linux](#linux), [macOS](#macos) or [Windows](#windows). The terminal app is a separate download.

**Using 0.6.1?** Close it, [save a backup](../docs/migrate.md#upgrade-from-061) and open your usual diary in Desktop. Choose **OK** to save a recovery copy and upgrade the diary. **Cancel** quits without changes.

**0.6.1 can’t open the upgraded diary.** Update every app that shares it. To [try Desktop separately](../docs/migrate.md#upgrade-from-061), use `--data-dir` with an empty folder.

## Linux

On x86-64 Linux with glibc 2.34 or newer, such as Ubuntu 22.04, Debian 12 or Fedora, run

```sh
curl -fsSL https://github.com/Nutriterm/nutriterm/releases/latest/download/install.sh | sh -s -- --desktop
```

It checks the download, installs the app for your user without `sudo` and adds it to your menu. Open **Nutriterm** from the application menu and [start logging](#first-launch). The app then updates itself from **Settings → Updates**.

**Missing WebKitGTK 4.1 or Zenity?** The app needs both. The command stops and prints the one line that adds them. Run that line, then try again.

- **Ubuntu or Debian** — `sudo apt install libwebkit2gtk-4.1-0 zenity`
- **Fedora** — `sudo dnf install webkit2gtk4.1 zenity`

### Install A Package By Hand

1. Download the file for your system from the [release page](https://github.com/Nutriterm/nutriterm/releases/tag/v1.0.0). You can compare its checksum on [nutriterm.com](https://nutriterm.com/checksums).
2. Open a terminal in the download folder and run the matching command. Stay online so the package manager can add WebKitGTK and its other dependencies.
3. Open **Nutriterm** from the application menu or run `nutriterm-desktop`.

**Ubuntu 22.04 or Debian 12 on x86-64**, or newer

```sh
sudo apt install ./nutriterm-desktop_1.0.0_amd64.deb
```

**Fedora on x86-64**

```sh
sudo dnf install ./nutriterm-desktop-1.0.0-1.x86_64.rpm
```

**Another Linux on x86-64** with glibc 2.34 or newer. Install WebKitGTK 4.1 and Zenity from your distribution first. Keep this name and folder, so the app can update itself.

```sh
install -Dm755 Nutriterm-1.0.0-Linux-x64 ~/.local/bin/nutriterm-desktop
~/.local/bin/nutriterm-desktop
```

The licenses for that file are a separate download, `Nutriterm-1.0.0-Linux-x64-licenses.tar.gz`.

For a separate test diary, run `nutriterm-desktop --data-dir "$(mktemp -d)"`. The `nutriterm` command opens the terminal interface.

## macOS

You need a Mac with an Apple chip. Look in **Apple menu → About This Mac**. This installs the app in `~/Applications`.

```sh
curl -fsSL https://github.com/Nutriterm/nutriterm/releases/latest/download/install.sh | sh -s -- --desktop
```

Start it with `open ~/Applications/Nutriterm.app`, then [log your first meal](#first-launch).

**By hand** — Open `Nutriterm-1.0.0-macOS-arm64.zip` in Finder. Drag **Nutriterm.app** to **Applications** and open it there.

The app is signed and notarized. If macOS rejects it, check the download and signature before trying again.

For a separate diary, quit the app and run this. If you used the command above, start the path with `~/Applications`.

```sh
/Applications/Nutriterm.app/Contents/MacOS/nutriterm-desktop --data-dir "$(mktemp -d)"
```

## Windows

1. Download [`Nutriterm-1.0.0-Windows-x64-Setup.exe`](https://github.com/Nutriterm/nutriterm/releases/download/v1.0.0/Nutriterm-1.0.0-Windows-x64-Setup.exe).
2. Open it, choose the installation folder and launch **Nutriterm** from Start. The app and its installer are signed by Richly Labs Inc.

   Windows can still show **Windows protected your PC** for a new release. Choose **More info**, check that the publisher includes Richly Labs Inc. and choose **Run anyway**.
3. [Start logging](#first-launch).

**Doesn’t open?** Check **Settings → Apps → Installed apps** for Microsoft Edge WebView2 Runtime. Windows 11 [normally includes it](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution). The Nutriterm installer doesn’t install it. If it’s missing, run Microsoft’s [WebView2 Evergreen Bootstrapper](https://developer.microsoft.com/microsoft-edge/webview2/).

### Check The Download

1. Open the download folder in File Explorer. Type `powershell` in the address bar and press **Enter**.
2. Run the command for your file.

   ```powershell
   Get-FileHash -Algorithm SHA256 .\Nutriterm-1.0.0-Windows-x64-Setup.exe
   ```

   ```powershell
   Get-FileHash -Algorithm SHA256 .\Nutriterm-1.0.0-Windows-x64.zip
   ```

3. Compare the entire hash with the one on [nutriterm.com](https://nutriterm.com/checksums). Don’t open the file if they differ.

### Portable

Extract `Nutriterm-1.0.0-Windows-x64.zip` into a new folder and open `nutriterm-desktop.exe`. Keep the DLL and licenses beside it. It needs WebView2 too.

To try a fresh diary, open PowerShell in that folder and run

```powershell
.\nutriterm-desktop.exe --data-dir (New-Item -ItemType Directory -Path (Join-Path $env:TEMP ([guid]::NewGuid()))).FullName
```

## First Launch

Nutriterm builds its food index on the first launch. You can log a meal without setting up a profile.

1. For a new diary, press **Enter** for **Standalone**. Existing diaries keep their settings.
2. In **Diary**, choose **Add food** beside a meal or press `/`. Type a name such as `strawberries`.
3. Select the food and press **Enter**. Check the portion, then press **Enter** again to log it.
4. Close the app and reopen the same diary to check that your entry was saved.

When you’re ready, open **Profile → Guided setup**, [repeat a serving or scan a barcode](../docs/logging.md) or [import another tracker’s diary](../docs/import.md). Desktop and terminal show the same diary if they use the same folder. An open window picks up terminal edits within a few seconds.

- **Profile** saves valid changes automatically. You can edit your details directly or use **Guided setup**.
- **Appearance** saves each change as you make it. **Done**, Escape and clicking outside keep your changes. **Cancel** restores the settings you had when you opened the panel. Texture starts at **Off**.
- **Settings → Updates** shows your installed version. **Check for updates** compares it with the latest stable release on GitHub. **Check on launch** is off by default. Turn it on for at most one automatic check every 24 hours.

**Download and install** appears when a newer release is ready. It works for the Linux and macOS downloads and the Windows installer. Your system may ask for approval. On Windows, Nutriterm closes, updates and opens again. To update the portable Windows ZIP or a build of your own, use **View release**.

[![Desktop diary with a meal and nutrient totals](../docs/showcase/app.png)](../docs/showcase/app.png)

## Meal Times And Compatibility

- **Reorder meals** by dragging a meal’s grip or focusing it and pressing **Alt+↑** or **Alt+↓**.
- **Set time** suggests the current local minute, including AM or PM on a 12-hour clock. Press **Enter** to accept. A saved time opens at its previous value.
- Change or clear the time in Desktop. The matching terminal version preserves it. Meal order stays as you arranged it.

## Editing A Day

The diary scrolls as one page, including both nutrient columns on wide screens. Hover over a navigation item for one second to see its shortcut. On macOS, use **Command** in place of **Ctrl**.

| Task | Shortcut |
| --- | --- |
| Switch sections or open Settings | **Ctrl+1** through **Ctrl+5** or **Ctrl+,** |
| Search the diary | **/** |
| Select a meal, food or activity | **Select** or **Ctrl+click** |
| Move between rows or toggle one | **↑** or **↓**, then **Space** |
| Extend the selection | **Shift+click**, **Shift+↑** or **Shift+↓** |
| Copy, cut or duplicate | **Ctrl+C**, **Ctrl+X** or **Ctrl+D** |
| Switch days | **←** or **→** |
| Paste or cancel | **Ctrl+V** or **Esc** |
| Undo or redo | **Ctrl+Z** or **Ctrl+Shift+Z**. **Ctrl+Y** also redoes on Linux and Windows. |

### Copy Or Move Entries

1. Select the rows and copy or cut them. Cut keeps the originals in place until the paste succeeds.
2. Select the destination date. For food, click a meal or highlight it with **↑** or **↓**.
3. Choose **Keep meal names** to preserve the original grouping. Paste the entries.

Use **Transfer** to see two dates side by side. Pick each date with the calendar or type `YYYY-MM-DD`. Transfer shares the diary’s in-app clipboard. Click an activity name to edit it or change whether it counts toward your budget.

**Undo** and **Redo** cover up to 20 diary edits. A new edit clears redo. Closing the app or having another client write to the diary clears history. Imports, library management and preferences have no undo history.

### Reuse Meals And Recipes

Open **Library** to build recipes, manage custom foods, log a portion or save a meal or day as a template. Edits preserve past logs. A default template adds foods and portions once when you open an unused current day.

### Explore Trends And Profile

- **Trends → Custom** lets you enter dates. You can also drag across an overview or Focus chart to set the range for all metrics.
- **Profile** links the weight, body fat and sleep charts. Drag on any of the three to change all their date ranges.
- Release to apply a range. Press **Esc** while dragging to cancel or use **Undo** afterward. **Reset** in Profile returns to the selected preset.
- **Trends → Style** lets you customize the overview and Focus separately. Press **F** for drawing style, **Y** for baseline or **C** for cursor guides.

<details>
<summary><strong>Read Measurements And Daily Budgets</strong></summary>

Today’s empty fields show earlier measurements with their dates. An idle Today view follows midnight. Selecting a past date or editing a field keeps the date in view.

Trends records a daily budget locally when you open a logged day on that date. Gaps mean there is no recorded budget. If the entire range lacks history, the chart labels its estimates. It calculates them from your current profile and each day’s logs.

</details>

## Sync & Backups

1. [Set up a server](../docs/self-hosting.md) and create a device file for this diary.
2. Choose **Self-hosted** on first launch, or open **Settings → Diary mode** or **Sync & backups** later.
3. Enter the server address and select the device file. Review and apply the first transfer before enabling automatic sync.

Automatic sync runs after edits and about once a minute while the app is active. The sidebar shows pending changes, delays and conflicts. Open the sync panel to review conflicts or check the last successful transfer. Disconnecting keeps both diary copies.

### Back Up Or Restore A Diary

Open **Sync & backups → Storage**.

1. Choose **Save backup…** and select a new folder. This saves the full local diary without the device key. If the terminal uses the same diary, `nutriterm backup NEW-FOLDER` works too.
2. To recover, choose **Restore from folder…** and preview the backup. **Restore to new folder…** opens a separate, disconnected copy.
3. Your original diary opens on the next launch. Use **Open restored…** to return to the copy.

**Automatic backups** keeps up to five daily copies beside the diary, one for each day you change it. It skips a day when the disk is nearly full. Choose a date under **Restore by date** to restore that copy the same way. They share the diary’s disk, so save a backup somewhere else too.

### Exports And Extra Foods

**Import / Export** saves a date range of food entries as CSV or JSON. Choose Nutriterm as the source to import the exported calories and macros as serving snapshots. Use a full backup to keep recipes and micronutrients. For [another tracker or a custom CSV](../docs/import.md), review the counts and choose whether to skip matching entries.

**Food Library** offers optional Open Food Facts, USDA and NIH downloads or local catalog files. Open it from **Settings → Food library**. Each download shows its size and asks before it starts. Install them on each device where you want them. Phones have the Open Food Facts one only. [Use custom copies](../self-host/README.md#share-optional-foods) to sync foods from the others to a phone.

### Diary Location And Removal

| System | Default Diary Folder | Configuration File |
| --- | --- | --- |
| Windows | `%APPDATA%\nutriterm` | `%APPDATA%\nutriterm\config.toml` |
| Linux | `~/.local/share/nutriterm` | `~/.config/nutriterm/config.toml` |
| macOS | `~/Library/Application Support/nutriterm` | `~/Library/Application Support/nutriterm/config.toml` |

To make a restored copy the default for both Desktop and the terminal, follow these steps.

1. Close both clients. Open the configuration file above or create it if needed.
2. Before any section headings, set `data_dir` to the absolute path of the **restored folder**. On Windows, for example, use `data_dir = 'C:\Users\Alex\RestoredNutriterm'`.

To remove Desktop, use the way you installed it. Your diary stays in its data folder.

- **Linux install command or single file** — Delete `~/.local/bin/nutriterm-desktop` and, for the menu entry, `~/.local/share/applications/nutriterm-desktop.desktop`.
- **Linux package** — Use your package manager.
- **Mac** — Move **Nutriterm.app** to the Trash.
- **Windows** — Use **Installed apps**, or delete the extracted portable folder.

## Window Zoom

Hold **Ctrl** (**Command** on macOS) and press **+** or **−**, or turn the mouse wheel. Zoom changes in 5% steps from 50% to 200%. Press **Ctrl+0** or **Command+0** to reset, or use **Settings → Window zoom**. The app remembers each display setup on this device and checks it when you focus or resize the window.

## Build From A Clean Checkout

Desktop embeds the shared React [renderer](../renderer/README.md) in Tauri. Diary, Nutrients, Trends, Profile and Appearance use the terminal’s Rust library.

1. Follow the [platform tool setup](../BUILDING.md#install-the-build-tools) and [Desktop prerequisites](../BUILDING.md#desktop) for Rust, Node 22, npm and Tauri.
2. Open a shell in the full source folder containing `Cargo.toml` and `renderer`. Use Git Bash on Windows. Start in a fresh extraction if `desktop/dist` already exists.

```sh
(
set -eu
npm --prefix renderer ci --ignore-scripts --no-audit --no-fund
npm --prefix renderer run build
test ! -e desktop/dist
cp -R renderer/local-desktop/dist desktop/dist
cargo build --release --locked --manifest-path desktop/src-tauri/Cargo.toml
cargo build --release --locked --bin nutriterm
)
```

For a fresh test, open a separate local directory in both clients.

```sh
diary=$(mktemp -d)
desktop/src-tauri/target/release/nutriterm-desktop --data-dir "$diary" &
NUTRITERM_DATA_DIR="$diary" target/release/nutriterm --config "$diary/preview.toml"
```

Without an override, both clients use the terminal’s data directory. An explicit `data_dir` in the default configuration takes precedence over `NUTRITERM_DATA_DIR`.

## Verify

Install [Go 1.23+](https://go.dev/doc/install) for the Sync tests. Use Linux or macOS with a C compiler for the race detector.

```sh
rustup component add rustfmt clippy
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --locked --manifest-path desktop/src-tauri/Cargo.toml
(cd self-host && go test -race ./... && go vet ./...)
```

On macOS or Linux, exercise real server recovery, revocation, stale previews, address changes and cross-client edits with a disposable diary.

```sh
tmp=$(mktemp -d)
(cd self-host && go build -o "$tmp/nutriterm-sync" .)
NUTRITERM_TEST_SERVER="$tmp/nutriterm-sync" cargo test --locked --test self_host -- --ignored
```
