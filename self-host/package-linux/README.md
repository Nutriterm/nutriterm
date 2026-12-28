# Build The Linux Web + Sync Kit

The kit lets people run Web and Sync on one computer without Docker. It includes both executables, the shared renderer, a launcher restricted to this computer and a first-run guide. The launcher and guides use the version in the application manifests.

## Build

[Install the build tools](../../BUILDING.md#web-and-sync) first. Start with a clean source tree on x86-64 Linux. To make a kit that also runs on older systems, [build it in the container](../../BUILDING.md#linux-downloads). Put these tools on your `PATH`.

| Component | Requirements |
| --- | --- |
| Web | Rust 1.89+ with standard library notices, a C compiler and binutils |
| Sync | Go 1.23+ with its standard library |
| Renderer | Node.js 22 and npm |
| Packaging | Python 3.11+ |

From the repository root, choose a new output directory.

```sh
python3 -B self-host/package-linux/build.py --output target/server-kit
```

Expect one `.tar.gz` archive and a matching `.sha256` file. The packager refuses to replace either. It uses the checked-in Cargo and npm lockfiles.

<details>
<summary><strong>Build Resources And Reproducibility</strong></summary>

Cargo and npm build in a temporary directory. Set `TMPDIR` to a filesystem with enough space and permission to execute files. Limit parallel builds with `CARGO_BUILD_JOBS` and `GOMAXPROCS`.

The packager checks the version, selects runtime files explicitly, collects notices, remaps build paths and normalizes timestamps and ownership. To compare checksums, use identical source, toolchains, C libraries, linker, build flags and compression libraries. Compiler changes can affect the binaries and Rust notices.

</details>

<details>
<summary><strong>Updates From The Browser</strong></summary>

A published kit can replace itself with a newer one. Set `NUTRITERM_SERVER_UPDATE_CHANNEL=linux-x64` and `NUTRITERM_UPDATE_PUBLIC_KEY` to the release key for that build, then sign the finished archive with `scripts/sign_update.py`. Without them the kit only links to the release. The names at the top level of a kit are also listed in `web/src/kit.rs`.

To try a whole update first, build an older and a newer version with `--rehearsal`, `NUTRITERM_UPDATE_REHEARSAL=http://127.0.0.1:8099` and a throwaway key. Sign the newer one and offer it with `scripts/rehearse_update.py`. Never publish a rehearsal build.

</details>

## Test The Archive

Use a trusted local build and the same source revision on x86-64 Linux. You’ll need Python 3.12+, Node.js 22, npm, Bash 4.3+, coreutils, grep, util-linux and Playwright Chromium’s system libraries. The check downloads the pinned browser if needed.

```sh
python3 -B self-host/package-linux/verify.py target/server-kit/*.tar.gz
```

Record the checksum of the exact archive you tested. The checks use temporary local ports and throwaway diaries. They never install the service or visit the external source URL.

<details>
<summary><strong>What The Checks Cover</strong></summary>

- **Archive** — Checksum, file list, permissions and version before running either program.
- **Browser** — Both diary modes, logging, first transfer, conflicts, automatic sync, locking and reopening.
- **Launcher** — Startup, pairing, revocation, restart, full and Sync-only backups, recovery beside the original, failed operations that must preserve files and the generated service file.
- **Source and licenses** — Embedded Sync sources, served notices and font licenses against build inputs. The Web source link is checked with a local request and simulated origin.

</details>

## Distribute The Kit

Distribute the [corresponding source](../../LICENSING.md) with the kit. Include these scripts, the [build guide](../../BUILDING.md) and every input listed in the `//go:embed` directive in `self-host/main.go`, including `.dockerignore`.

Sync provides its own source zip. For remote Web deployments, set `NUTRITERM_SOURCE_URL` as described in [Source For Remote Users](../../web/README.md#source-for-remote-users).

## Update The Guides

Edit the originals, never a packaged copy. The packager turns links to files outside the kit into plain text.

| In The Kit | Source |
| --- | --- |
| `README.md` | [First-run guide](QUICKSTART.md.in) |
| `OPERATIONS.md` | [Operations guide](OPERATIONS.md.in) |
| `docs/` | [Self-hosting](../../docs/self-hosting.md), [phone](../../docs/phones.md), [upgrade](../../docs/migrate.md), [terminal sync](../../docs/tui-sync.md) and [assistant](../../docs/assistants.md) guides |

For source-based alternatives, see [Web](../../web/README.md) and [Sync](../README.md).
