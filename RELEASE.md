# Nutriterm 1.0.1

A small update. Your diary keeps the same format and 1.0.1 syncs with 1.0.0, so you can update your devices in any order.

- **Windows** — A silent install, such as one by a package manager, now adds Nutriterm to the Start menu and Installed apps.
- **Desktop and web** — **Escape** closes a dialog even when a save finishes at that moment.
- **More ways to install** — The terminal app is now on Homebrew and crates.io, and the desktop app is on Homebrew and Scoop. The [README](README.md#install-from-a-release) has each command.

The phone apps are the same as in 1.0.0.

# Nutriterm 1.0

Take the diary you started in the terminal to your desktop, phone or browser. Keep a single copy on one device, or run [Nutriterm Sync](docs/self-hosting.md) on your own server and review what moves between them.

## What’s New Since 0.6.1

| App | What You Can Do |
| --- | --- |
| [Terminal And CLI](TERMINAL.md) | Search with `/`, repeat a serving with `r`, add calories with `A` and review a sync with F8. Choose your diary mode at startup. JSON exports retain small serving weights. The [command reference](docs/cli.md) covers scripts. |
| [Desktop](desktop/README.md) | A new app for Linux, macOS and Windows. Reorder and time meals, move foods with the keyboard and undo edits. Drag across Trends to compare a week or month. Import both terminal CSV layouts. |
| [Android And iPhone](docs/phones.md) | Search offline, save a recipe and reuse a meal template on another day. A [widget](docs/phones.md#home-screen-widget) keeps today’s numbers on your home screen. |
| [Web And Sync](docs/self-hosting.md) | Host a browser diary, Sync or both. Each keeps its own diary until you pair them. |

### For Every App

- **One command to install** — The terminal app, desktop app and server each have [a single command](README.md) for Linux and macOS. The Linux downloads run on Ubuntu 22.04, Debian 12, Fedora and newer.
- **Faster logging** — [Log a food](docs/logging.md) by name, repeat a portion or enter just the details you know. Packaged foods can be found by name too.
- **Barcodes** — Scan with the phone’s camera or one your browser supports, type the digits or use a keyboard scanner. If a package is new, you can look it up on Open Food Facts.
- **Imports** — [Bring a tracker export](docs/import.md) to the desktop app, terminal or phone. Preview dates, portions and missing measurements before saving. You can map columns from other CSV files.
- **Review before combining** — Preview the first transfer. Nutriterm combines compatible edits locally and asks about conflicts. You can enable automatic sync on each device.
- **Automatic backups** — The desktop and terminal apps and the server each keep up to five daily copies of your diary. [Restore one](docs/migrate.md#keep-a-recoverable-copy) beside your current diary.
- **Updates** — [Check for updates](docs/logging.md#profile-and-updates) compares your version with the latest stable release. Checks at launch are off by default. Most downloads can then [install it for you](docs/logging.md#install-an-update).
- **Apple Health and Health Connect** — Your phone can [read workouts, weight, body fat and sleep](docs/phones.md#apple-health-and-health-connect) from your watch or scale, and add the food and weight you log. Both are off until you turn them on.
- **AI assistants** — [Connect an assistant](docs/assistants.md) that supports MCP to your diary, for reading only or for logging too.
- **Appearance and profile** — Try the optional profile guide, the Iris theme and the reorganized Settings.

## Before Upgrading

**Using 0.6.1?** The diary format changes in 1.0. [Back up 0.6.1 first](docs/migrate.md#upgrade-from-061), close the old app and install 1.0. Nutriterm asks before it upgrades an older diary. Older versions can’t open an upgraded one, so keep them closed.

A server is for one person. Every paired device can edit that diary.

## Licensing

This release uses [GNU AGPL version 3 only](LICENSE) for the application and sync server, with two [additional permissions](LICENSING.md#additional-permissions). [Earlier grants through v0.6.1](LICENSE-APACHE) continue. The matching source and [build instructions](BUILDING.md) are next to the downloads. Contributions are welcome under the same terms with [DCO sign-off](CONTRIBUTING.md#license-and-sign-off).

The project includes the [food data notices](THIRD_PARTY_NOTICES.md) and [credits](CREDITS.md).
