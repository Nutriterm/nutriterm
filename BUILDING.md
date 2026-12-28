# Build Nutriterm From Source

Using a ready-made app? Skip this guide. For a source build, [open the source folder](#open-the-source-folder) and [install the tools for your platform](#install-the-build-tools).

| App | What You Need |
| --- | --- |
| [Terminal](#terminal-and-cli) | Rust 1.89+, Cargo and a C compiler |
| [Desktop](#desktop) | Rust, Node.js 22, npm and the platform tools below |
| [Web And Sync](#web-and-sync) | Linux kit toolchain below, or Docker with Compose |
| Android And iPhone | See the README inside the mobile source archive |

Keep personal diaries, credentials, development settings and build caches out of packages. Preserve modification notices.

An app you build links to new releases and never replaces itself.

## Open The Source Folder

Download **one** source archive from the [release page](https://github.com/Nutriterm/nutriterm/releases) and extract it into a new folder. Your file manager’s **Extract** command works, or run `tar -xzf` followed by the filename. In WSL2, extract inside your Ubuntu home folder.

| Archive | Open A Terminal In The Folder Containing |
| --- | --- |
| `nutriterm-1.0.0-source.tar.gz` | `Cargo.toml`, `src`, `desktop` and `self-host` |
| `nutriterm-mobile-1.0.0-source.tar.gz` | `package.py`, `gradlew` and `ios`. Follow `android/README.md` or `ios/README.md` there. |

The commands below start at the **full application source root**. Use Terminal on macOS, a Linux shell or Git Bash on Windows. The first build downloads dependencies. For a clone, [install Git](https://git-scm.com/install/) first and use the matching revision.

## Install The Build Tools

**Only building Sync?** Skip to [Go](#web-and-sync). For Docker Compose, follow the setup in `docs/self-hosting.md`. Neither route needs Rust on your machine.

### Linux And WSL2

Use your distribution’s command to install a C compiler and tools. On Windows, open Ubuntu in WSL2 for the Linux terminal build. See **Windows With WSL2** in the terminal guide for first-time setup.

- **Ubuntu or Debian** — `sudo apt update && sudo apt install build-essential curl ca-certificates`
- **Fedora** — `sudo dnf install gcc gcc-c++ make`. If `curl --version` fails, install it with `sudo dnf install curl`.

Check that `cc --version` prints a compiler version.

### macOS

Run `xcode-select --install` in Terminal and finish the installation. If the tools are already installed, run `cc --version` to check them.

### Windows Desktop

Follow the [Tauri Windows prerequisites](https://v2.tauri.app/start/prerequisites/). Install Visual Studio Build Tools with **Desktop development with C++** and a Windows SDK, plus the [WebView2 Evergreen Runtime](https://developer.microsoft.com/en-us/microsoft-edge/webview2/) if missing. Install [Git for Windows](https://git-scm.com/install/windows) for Git Bash. Use the native MSVC Rust toolchain for Desktop. WSL2 is only for the Linux commands.

### Rust And Cargo

Install the current stable [Rust toolchain with rustup](https://rust-lang.org/tools/install/) using the default options. This includes Cargo. Open a new terminal in the source folder, or run `. "$HOME/.cargo/env"` on Linux or macOS.

```sh
rustc --version
cargo --version
```

Check for Rust **1.89 or newer**. For an older rustup installation, run `rustup update stable`.

### Extra Tools By Task

| Task | Install | Check |
| --- | --- | --- |
| Build Desktop or Web | [Node.js 22](https://nodejs.org/en/download) with npm. Choose the 22.x line. | `node --version` and `npm --version` |
| Package an app or run guide checks | [Python 3.12+](https://www.python.org/downloads/) covers all the scripts. Add Rust’s notices with `rustup component add rust-docs` for packages. | `python3 --version` |
| Build Sync | [Go 1.23+](https://go.dev/doc/install) | `go version` |
| Change the Rust code | `rustup component add rustfmt clippy` | `cargo clippy --version` |

On Windows, type `python` or `py -3` where a command says `python3`.

## Terminal And CLI

Build the command and confirm its version.

```sh
cargo build --locked --release --bin nutriterm
target/release/nutriterm --version
```

For a terminal archive on Linux or macOS, set up [Python and Rust’s notices](#extra-tools-by-task) and run `python3 -B scripts/package.py` in a clean source tree.

Use the executable from `target/release` or extract the archive under `target/dist`. See the terminal guide for a disposable diary and upgrade instructions. A Mac program you build isn’t signed by the publisher or notarized. It’s meant for the Mac that built it.

## Desktop

Install [Node.js 22 and npm](#extra-tools-by-task), then follow the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your operating system.

- **Linux** — Install the full development package list for your distribution, including GTK 3 and WebKitGTK 4.1. For the file picker, install `zenity` with `sudo apt install zenity` or `sudo dnf install zenity`.
- **Windows** — MSVC and WebView2
- **macOS** — Xcode command-line tools

The executable embeds the renderer. If `desktop/dist` already exists, use a fresh source folder so the build can’t embed old files.

```sh
test ! -e desktop/dist &&
npm --prefix renderer ci --ignore-scripts --no-audit --no-fund &&
npm --prefix renderer run build &&
cp -R renderer/local-desktop/dist desktop/dist &&
cargo build --locked --release --manifest-path desktop/src-tauri/Cargo.toml
```

Start `desktop/src-tauri/target/release/nutriterm-desktop` with `--data-dir` pointing to a new folder. On Windows use the .exe. Local builds require no publisher signing credentials.

### Build A Local Installer

Complete the desktop steps above in a clean extraction. Keep Cargo’s cache and [install Python and Rust’s notices](#extra-tools-by-task). From the root in Bash, run

```sh
python3 -B scripts/desktop_notices.py --output desktop/src-tauri/licenses &&
cp LICENSE LICENSE-APACHE LICENSING.md BUILDING.md CONTRIBUTING.md NOTICE CREDITS.md THIRD_PARTY_NOTICES.md \
  desktop/dist/RENDERER-LICENSES.txt renderer/local-desktop/media/OFL-Inter.txt \
  renderer/public/fonts/OFL-*.txt desktop/src-tauri/licenses/ &&
npm --prefix desktop ci --ignore-scripts --no-audit --no-fund &&
npm --prefix desktop run tauri -- build --ci --config '{"bundle":{"resources":["licenses/*"]}}' --bundles deb,rpm -- --locked
```

For macOS use `--bundles app`. For Windows, run in Git Bash with `--bundles nsis`. The cross-compiled Windows preview uses a separate NSIS template in `desktop/tests/native/windows`.

Open the app or installer in `desktop/src-tauri/target/release/bundle`. Local builds omit publisher signatures.

## Web And Sync

For **Sync alone**, [install Go 1.23 or newer](https://go.dev/doc/install) and check `go version`. From the full source root, run `cd self-host && go build -o nutriterm-sync .`. See `self-host/README.md` for pairing.

For the **Linux server kit**, use an x86-64 Linux machine. Install the [Linux and Rust tools](#install-the-build-tools) plus [Node, npm, Go, Python 3.11+ and rust-docs](#extra-tools-by-task). Install binutils with `sudo apt install binutils` or `sudo dnf install binutils`. From the full source root, run

```sh
python3 -B self-host/package-linux/build.py --output target/server-kit
```

1. Extract the archive into a new folder and run `./start`. Both services listen on this computer only. For your home network, add `--home` and see **Home Network** in `docs/self-hosting.md`.
2. Follow the archive README to open the browser.

To build **Web alone**, follow `web/README.md`.

**Docker Compose** — Follow **Docker Compose** in `docs/self-hosting.md`. The supplied ports are for this computer only unless you set `NUTRITERM_LISTEN`.

**Network access** — Set `NUTRITERM_SOURCE_URL` to a direct HTTPS download of the complete matching source before making the web app available over a network. Retain the Sync source offer.

### Ready-Made Docker Images

1. On an x86-64 and an ARM64 machine with Docker and Python 3.11+, run

   ```sh
   python3 -B self-host/package-docker/build.py image target/docker
   ```

2. Collect the files in one folder, then build the kit.

   ```sh
   python3 -B self-host/package-docker/build.py kit target/docker --registry ghcr.io/your-name
   ```

It writes one image per service for both processors, and a kit that pulls exactly those once you upload them.

## Linux Downloads

A program built on a recent Linux may not start on an older one. The published Linux files come from a pinned Ubuntu 22.04 container and run on x86-64 systems with glibc 2.34 or newer. With Docker, put `scripts/linux/run.sh` in front of a build command to use the same one.

```sh
bash scripts/linux/run.sh python3 -B scripts/package.py --output target/downloads
bash scripts/linux/run.sh python3 -B self-host/package-linux/build.py --output target/downloads
```

The container brings its own compilers, Node.js, Go and Python. `scripts/linux/Dockerfile` pins the base image, the date of the Ubuntu packages and a checksum for each compiler. The packagers read every finished program and refuse to make a release that needs a newer glibc. A build without the release key only prints a note, since it will run where you built it.

## Release Checks

With Python 3.11 or newer, run these in the full source tree.

```sh
python3 -B scripts/check_guides.py
python3 -B scripts/check_readme.py
python3 -B scripts/check_licensing.py
python3 -B scripts/test_install.py
```

- **Guides** — The check also covers both Linux archives and fails if a guide names a different version than the manifests.
- **README** — Its check knows every command by name and compares the file table with `install.sh`. Add a release folder to compare the table with that too. In a throwaway account, `python3 -B scripts/check_readme.py run terminal` runs a command as printed.
- **Installer** — Attach `install.sh` from the same source to each release and list it in `SHA256SUMS` with the other files. It finds the newest version there. Its test runs it against small stand-ins.
- **Packages** — Validate them against their intended platforms, provide the exact source next to every build and verify its download before distributing.
- **Downloads** — Once a release is public, download every link under **Which File Do I Need?** in README.md and compare it with the tested files before announcing the release.

Keep the original Apache grants, modification notices, data attributions, font notices and dependency terms in addition to the application license. For a modified build include every local change, including changes to installation or packaging.

The Android and iPhone sources have separate build instructions and notices. See the README inside their source archive.
