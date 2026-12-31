<!-- Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20. -->
<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/Nutriterm/nutriterm/main/docs/broth-dark.svg">
    <img src="docs/broth-light.svg" alt="Nutriterm" width="420">
  </picture>
</p>

<p align="center"><strong>An open-source, offline, self-hostable nutrition tracker.</strong><br>
Available for the terminal, desktop (Windows, macOS and Linux), web and phone (Android and iPhone).</p>

<p align="center">
  <a href="https://nutriterm.com/">Website</a> · <a href="TERMINAL.md">Terminal</a> · <a href="desktop/README.md">Desktop</a> · <a href="docs/phones.md">Phone</a> · <a href="web/README.md">Web</a> · <a href="docs/self-hosting.md">Self-Hosting</a>
</p>

[![Nutriterm in the terminal, on the desktop and on a phone](docs/showcase/nutriterm.png)](docs/showcase/nutriterm.png)

<p align="center"><a href="docs/showcase/diary.png">Diary close-up</a> &nbsp;·&nbsp; <a href="https://nutriterm.com/assets/demo.mp4">Short demo</a> &nbsp;·&nbsp; <a href="TERMINAL.md#match-your-terminal">Theme setup</a></p>

Search **13,324 foods and supplements** offline, log a serving and see how it changes your daily totals. Save meals you make often so you can log them again in seconds.

## Get Started

On Linux (x86-64) or a Mac with Apple silicon, this installs the terminal app.

```sh
curl -fsSL https://github.com/Nutriterm/nutriterm/releases/latest/download/install.sh | sh
```

If Ubuntu or Debian says `curl` is missing, run `sudo apt update && sudo apt install curl` first.

**[Install From A Release](#install-from-a-release)** &nbsp;·&nbsp; **[Build From Source](#build-from-source)** &nbsp;·&nbsp; [CLI Reference](docs/cli.md)

## Install From A Release

Add an option to the same command for the other setups.

**Desktop app**, on Linux or a Mac:

```sh
curl -fsSL https://github.com/Nutriterm/nutriterm/releases/latest/download/install.sh | sh -s -- --desktop
```

**Browser app and sync server**, on Linux:

```sh
curl -fsSL https://github.com/Nutriterm/nutriterm/releases/latest/download/install.sh | sh -s -- --server
```

**The same server with Docker**, on Linux or a Mac:

```sh
curl -fsSL https://github.com/Nutriterm/nutriterm/releases/latest/download/install.sh | sh -s -- --docker
```

The [script](https://github.com/Nutriterm/nutriterm/blob/main/install.sh) checks every download against the release's checksums. It works in your home folder without `sudo`, and running it again updates Nutriterm.

**Terminal app with Homebrew**, on a Mac or Linux:

```sh
brew tap nutriterm/tap && brew install nutriterm/tap/nutriterm
```

**Desktop app with Homebrew**, on a Mac:

```sh
brew tap nutriterm/tap && brew install --cask nutriterm/tap/nutriterm-app
```

**Terminal app with Cargo**, on Linux or a Mac. You need [Rust and a C compiler](BUILDING.md#terminal-and-cli).

```sh
cargo install nutriterm --locked
```

**Desktop app with WinGet**, on Windows:

```powershell
winget install RichlyLabs.Nutriterm
```

**Desktop app with Scoop**, on Windows:

```powershell
scoop bucket add nutriterm https://github.com/Nutriterm/scoop-bucket
scoop install nutriterm/nutriterm
```

**Prefer to download it yourself?** Choose your device below. You can run the terminal, desktop and Android packages without Git, Rust or a server.

| App | What You Need |
| --- | --- |
| [Terminal&nbsp;And&nbsp;CLI](TERMINAL.md#install-the-command) | [Linux x86-64 or Apple silicon Mac](TERMINAL.md#install-it-by-hand) · [Windows with WSL2](TERMINAL.md#windows-with-wsl2) |
| Desktop | [Linux x86-64](desktop/README.md#linux) · [Apple silicon Mac](desktop/README.md#macos) · [Windows x64](desktop/README.md#windows) |
| Phone | [Android 10+](docs/phones.md#android) · [iPhone with iOS 16+, built on a Mac with Xcode](docs/phones.md#iphone) |
| Browser | An existing [web host and browser key](web/README.md#open-your-diary), or start your own with the [Linux kit](docs/self-hosting.md#linux-kit) or [Docker Compose](docs/self-hosting.md#docker-compose) |
| Self-Hosting | [Sync only](docs/self-hosting.md#sync-only) · [Connect a phone](docs/self-hosting.md#phone) · [Back up and recover](docs/self-hosting.md#backup-and-recovery) |

[Release notes](RELEASE.md) · [All downloads](https://github.com/Nutriterm/nutriterm/releases/tag/v1.0.1) · [Source and prerequisites](BUILDING.md)

<details>
<summary><strong>Which File Do I Need?</strong></summary>

| Your Device | File |
| --- | --- |
| Linux terminal, x86-64 with glibc 2.34+ | [`nutriterm-1.0.1-x86_64-unknown-linux-gnu.tar.gz`](https://github.com/Nutriterm/nutriterm/releases/download/v1.0.1/nutriterm-1.0.1-x86_64-unknown-linux-gnu.tar.gz) |
| Mac terminal, Apple silicon | [`nutriterm-1.0.1-aarch64-apple-darwin.tar.gz`](https://github.com/Nutriterm/nutriterm/releases/download/v1.0.1/nutriterm-1.0.1-aarch64-apple-darwin.tar.gz) |
| Ubuntu 22.04+ or Debian 12+ desktop | [`nutriterm-desktop_1.0.1_amd64.deb`](https://github.com/Nutriterm/nutriterm/releases/download/v1.0.1/nutriterm-desktop_1.0.1_amd64.deb) |
| Fedora desktop | [`nutriterm-desktop-1.0.1-1.x86_64.rpm`](https://github.com/Nutriterm/nutriterm/releases/download/v1.0.1/nutriterm-desktop-1.0.1-1.x86_64.rpm) |
| Other Linux desktop, x86-64 with glibc 2.34+ | [`Nutriterm-1.0.1-Linux-x64`](https://github.com/Nutriterm/nutriterm/releases/download/v1.0.1/Nutriterm-1.0.1-Linux-x64) |
| Mac desktop, Apple silicon | [`Nutriterm-1.0.1-macOS-arm64.zip`](https://github.com/Nutriterm/nutriterm/releases/download/v1.0.1/Nutriterm-1.0.1-macOS-arm64.zip) |
| Windows desktop, x64 | [`Nutriterm-1.0.1-Windows-x64-Setup.exe`](https://github.com/Nutriterm/nutriterm/releases/download/v1.0.1/Nutriterm-1.0.1-Windows-x64-Setup.exe) |
| Windows portable, x64 | [`Nutriterm-1.0.1-Windows-x64.zip`](https://github.com/Nutriterm/nutriterm/releases/download/v1.0.1/Nutriterm-1.0.1-Windows-x64.zip) |
| Android 10+ | [`Nutriterm-1.0.1-Android.apk`](https://github.com/Nutriterm/nutriterm/releases/download/v1.0.1/Nutriterm-1.0.1-Android.apk) |
| Linux server, x86-64 with glibc 2.34+ | [`nutriterm-server-1.0.1-x86_64-unknown-linux-gnu.tar.gz`](https://github.com/Nutriterm/nutriterm/releases/download/v1.0.1/nutriterm-server-1.0.1-x86_64-unknown-linux-gnu.tar.gz) |
| Docker on x86-64 or ARM64 | [`nutriterm-docker-1.0.1.tar.gz`](https://github.com/Nutriterm/nutriterm/releases/download/v1.0.1/nutriterm-docker-1.0.1.tar.gz) |
| Full application source, including Docker Compose | [`nutriterm-1.0.1-source.tar.gz`](https://github.com/Nutriterm/nutriterm/releases/download/v1.0.1/nutriterm-1.0.1-source.tar.gz) |
| Android and iPhone source | [`nutriterm-mobile-1.0.1-source.tar.gz`](https://github.com/Nutriterm/nutriterm/releases/download/v1.0.1/nutriterm-mobile-1.0.1-source.tar.gz) |

To check a download, compare it with the list on [nutriterm.com](https://nutriterm.com/checksums). The same list is in [`SHA256SUMS`](https://github.com/Nutriterm/nutriterm/releases/download/v1.0.1/SHA256SUMS).

Intel Macs, ARM Linux and older Linux releases have no other package. There you can try [building from source](BUILDING.md), or use a browser to open [Nutriterm Web](web/README.md) on a supported host.

</details>

**Using 0.6.1?** Close it, install 1.0 and open your usual diary. Confirm once. Nutriterm saves and checks a copy of the old diary, then upgrades it. The older version can't open an upgraded diary, but you can [go back](docs/migrate.md#go-back-to-061) with that copy. [Upgrade guide](docs/migrate.md#upgrade-from-061)

## Build From Source

[Install the build tools](BUILDING.md#install-the-build-tools) and [Git](https://git-scm.com/install/), then get the source. Android and iPhone have [their own archive](BUILDING.md#open-the-source-folder).

```sh
git clone --branch v1.0.1 https://github.com/Nutriterm/nutriterm.git &&
cd nutriterm
```

Run **one** of these from that folder.

<details>
<summary><strong>Terminal And CLI</strong> · Linux, WSL2 And macOS</summary>

You need [Rust, Cargo and a C compiler](BUILDING.md#terminal-and-cli). Close Nutriterm before replacing an existing Cargo install.

```sh
cargo install --path . --locked &&
nutriterm
```

To try a separate diary without installing, use this instead.

```sh
trial=$(mktemp -d) &&
NUTRITERM_DATA_DIR="$trial" cargo run --locked -- --config "$trial/config.toml"
```

</details>

<details>
<summary><strong>Desktop</strong> · Linux, macOS And Windows</summary>

Install [Rust, Node.js 22, npm and your platform's desktop tools](BUILDING.md#desktop). Run this in a POSIX shell. On Windows, use Git Bash with the MSVC toolchain.

```sh
test ! -e desktop/dist &&
npm --prefix renderer ci --ignore-scripts --no-audit --no-fund &&
npm --prefix renderer run build &&
cp -R renderer/local-desktop/dist desktop/dist &&
cargo build --locked --release --manifest-path desktop/src-tauri/Cargo.toml
```

Open `desktop/src-tauri/target/release/nutriterm-desktop` (`.exe` on Windows). [Choose a diary](desktop/README.md#first-launch) or [build an installer](BUILDING.md#build-a-local-installer).

</details>

<details>
<summary><strong>Web</strong> · Standalone Browser Diary</summary>

Install [Rust, Node.js 22 and npm](BUILDING.md#install-the-build-tools) on Linux or macOS.

```sh
npm --prefix renderer ci --ignore-scripts --no-audit --no-fund &&
npm --prefix renderer run build &&
cargo build --release --locked --manifest-path web/Cargo.toml
```

[Create a browser key and start the host](web/README.md#start-a-standalone-diary). Keep the key private.

</details>

<details>
<summary><strong>Self-Hosting</strong> · Sync Or The Linux Server Kit</summary>

For **Sync alone**, [install Go 1.23+](BUILDING.md#web-and-sync). Build the server, then [set up your devices](docs/self-hosting.md#sync-only).

```sh
(cd self-host && go build -o nutriterm-sync .)
```

For **Web and Sync together**, install the [Linux kit tools](BUILDING.md#web-and-sync) on Linux x86-64.

```sh
python3 -B self-host/package-linux/build.py --output target/server-kit
```

[Start the Linux kit](docs/self-hosting.md#linux-kit) or follow the [Docker Compose guide](docs/self-hosting.md#docker-compose).

</details>

<details>
<summary><strong>Android</strong> · Debug APK</summary>

In the phone source, follow the setup steps in `android/README.md` for Python, the JDK and the Android SDK. Set `JAVA_HOME` and `ANDROID_HOME`. Use a clean test device or choose a separate app ID if you already have a signed copy.

```sh
mkdir -p android/src/main/assets &&
python3 -B package.py --output android/src/main/assets/index.html &&
./gradlew -p android --no-daemon assembleDebug
```

Find the APK in `android/build/outputs/apk/debug/`. [Install and test it](docs/phones.md#android).

</details>

<details>
<summary><strong>iPhone</strong> · iOS Simulator On A Mac</summary>

In the phone source, follow `ios/README.md` to set up Xcode, XcodeGen and Python. The simulator build needs no signing team.

```sh
python3 -B package.py --output ios/index.html &&
cd ios &&
xcodegen generate &&
xcodebuild build -project Nutriterm.xcodeproj -scheme Nutriterm -configuration Debug \
  -destination 'generic/platform=iOS Simulator' -derivedDataPath SimBuild
```

Open `ios/Nutriterm.xcodeproj` in Xcode. Select a simulator and press **Command+R**, or [sign for your own iPhone](docs/phones.md#iphone).

</details>

## A Meal In A Few Keys

1. Press `/` and type `strawberries`.
2. Choose a serving and press Enter to log it.
3. Press `2` for nutrients or `3` for trends. Press `b` to focus on one chart.

To repeat a serving, press `r` in the diary. You can also [use a barcode](docs/logging.md#find-a-package-by-barcode) or [enter calories](docs/logging.md#add-calories) and [import another tracker's data](docs/import.md).

[![Search for a food, log it and compare trends in the terminal](docs/demo.gif)](TERMINAL.md#log-a-meal)

[Terminal setup](docs/desktop.png) · [Keyboard guide](TERMINAL.md#log-a-meal) · [Match your terminal](TERMINAL.md#match-your-terminal) · [Traces and Focus](TERMINAL.md#trends)

## Desktop - Linux/macOS/Windows

Drag meals into order and set the time you ate. In Trends, drag across a chart to zoom in on a week or a month. The [web app](web/README.md) uses the same layout.

[![Desktop and web tour showing how to log a food, review nutrients and zoom in on a trend](docs/showcase/app.gif)](docs/showcase/app.gif)

[Diary close-up](docs/showcase/app.png) · [Trends close-up](docs/showcase/trends.png)

## Mobile - Android/iOS

Tap **+** beside a meal, search for a food and pick a serving. You can also repeat a portion or scan a package. Your diary works offline. [Home screen widgets](docs/phones.md#home-screen-widget) and [Apple Health or Health Connect](docs/phones.md#apple-health-and-health-connect) are there if you want them.

<p align="center">
  <a href="docs/showcase/phone-log.gif"><img src="docs/showcase/phone-log.gif" width="34%" alt="Search for strawberries, set a 125 g serving and log it with breakfast"></a>
  &nbsp;&nbsp;
  <a href="docs/showcase/phone-history.gif"><img src="docs/showcase/phone-history.gif" width="34%" alt="Explore 30 days of trends, open Energy in Focus and switch to one week"></a>
</p>

<p align="center"><a href="docs/showcase/phone.png">Diary close-up</a> &nbsp;·&nbsp; <a href="docs/showcase/phone-trends.png">Trends close-up</a></p>

Screens use sample diaries. The editor and status bar in the terminal setup screenshot belong to the Linux desktop. [Theme and data credits](CREDITS.md)

## Packaged Foods And Barcodes

The built-in library covers everyday foods. For packages, choose what suits you.

- **Offline** — [Download 520,432 packaged foods](docs/logging.md#get-more-barcodes) once and find them by barcode or name.
- **Online** — [Look up a barcode](docs/logging.md#look-up-a-barcode-online) in Open Food Facts. Nutriterm asks first and sends only the barcode.

## One Diary Across Devices

Choose **Standalone** to use one device. To sync later, [set up your server](docs/self-hosting.md) and give each device its own key.

- **First sync** — Review the changes before applying them.
- **After that** — Sync manually or turn on automatic transfers. Nutriterm combines compatible edits and asks about conflicts.
- **Privacy** — Use one server per person. Paired devices and the server operator can read the diary.
- **Backups** — The computer apps and the server keep a daily copy. [Save one somewhere else too](docs/self-hosting.md#backup-and-recovery).

[Terminal pairing](docs/tui-sync.md) · [Desktop pairing](desktop/README.md#sync--backups) · [Phone pairing](docs/phones.md) · [Add a browser](self-host/README.md#add-the-browser)

## Scripts And Agents

Run Nutriterm headlessly from a script, dashboard or AI agent. Use `--json` for machine-readable totals.

```sh
nutriterm search "strawberries"
nutriterm list
nutriterm --json summary
```

[Full CLI reference](docs/cli.md) · [Connect an AI assistant](docs/assistants.md) · [Log a serving from the command line](TERMINAL.md#command-line) · [Import a diary](docs/migrate.md#importing-from-another-app)

## Contributing

[Report a bug](https://github.com/Nutriterm/nutriterm/issues/new/choose) or read the [contribution guide](CONTRIBUTING.md). Sign off each contribution under the [DCO](https://developercertificate.org/). **Copy details** in the app gives the version and system for a report. Please use a fictional diary in reports. Send security issues privately as described in [SECURITY.md](SECURITY.md).

<details>
<summary><strong>Run The Checks And Build An Archive</strong></summary>

For a change, include a small regression test and check both the terminal view and the command line when they share behavior. [Install Rust](BUILDING.md#install-the-build-tools) and run the following checks from the source tree.

```sh
rustup component add rustfmt clippy
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

To [build an archive](BUILDING.md#terminal-and-cli), follow the packaging steps for Linux or macOS. Check the archive on its target platform with `python3 scripts/check_archive.py target/dist/<archive>.tar.gz`.

</details>

## License

[GNU AGPLv3 only](LICENSE) · [Licensing and earlier Apache grants](LICENSING.md) · [Build from source](BUILDING.md) · [Credits](CREDITS.md) · [Notice](NOTICE) · [Third-party notices](THIRD_PARTY_NOTICES.md)

Read the [disclaimer](DISCLAIMER.md) or run `nutriterm legal`.
