<!-- Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20. -->
# Contributing To Nutriterm

[Search existing issues](https://github.com/Nutriterm/nutriterm/issues) first. A useful report can be as small as a search that returned the wrong food. Include the exact search terms, keys or command you used, what happened and what you expected.

**Use a fictional diary.** Keep real entries, exports, backups, configuration files and personal screenshots out of issues and pull requests. Report security issues privately using [SECURITY.md](SECURITY.md).

## License And Sign-Off

We welcome pull requests. You retain copyright in your contributions. Submit new application code under GNU AGPL version 3 only, with the additional permissions in [LICENSING.md](LICENSING.md). These are the same terms users receive. Keep the notices and terms of separately licensed files intact. No separate contributor license agreement is required.

Read the [Developer Certificate of Origin 1.1](https://developercertificate.org/). If you can make that certification, sign off each commit with `git commit -s`. This adds a `Signed-off-by` line with your name and email to the public commit record. Check your Git identity first and use an appropriate public address. Only sign for yourself. If you cannot certify a contribution, explain its provenance in the pull request. Maintainers must resolve any provenance questions and obtain valid sign-offs before merging.

## Try A Change In A Fresh Diary

[Install Rust and a C compiler](BUILDING.md#install-the-build-tools) first. Cargo fetches dependencies on the first build. From the repository root, this example runs in a subshell with a separate database and configuration.

```sh
(
  set -e
  sample=$(mktemp -d)
  export NUTRITERM_DATA_DIR="$sample"
  cargo run --locked -- --config "$sample/config.toml" search "oat milk"
  cargo run --locked -- --config "$sample/config.toml" log --id 175334 --grams 100 --meal Breakfast
  cargo run --locked -- --config "$sample/config.toml" --json summary
  cargo run --locked -- --config "$sample/config.toml"
)
```

After the first-run notice, look for the same breakfast in the diary and the JSON output. Press `q` to quit. See the [README](README.md) for shortcuts and more examples.

## Send A Pull Request

1. Branch from `main`. For a change to the diary format, keyboard controls or CLI output, describe your proposal in an issue first so others can discuss compatibility.
2. Keep the change focused. For a bug fix, add a small test that reproduces the failure. For a change shared by the CLI and interactive view, check both with the same example.
3. Run the relevant checks below. In the pull request, explain what changed for users, what you tested and anything you could not check.

```sh
rustup component add rustfmt clippy
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

For terminal input or shutdown changes on Linux or macOS, also run these commands with Python 3 available.

```sh
cargo build --locked --bin nutriterm
python3 scripts/check_terminal.py target/debug/nutriterm
```

For food data corrections, include a source and serving weight. Keep unreported nutrients distinct from measured zeroes. For new dependencies, update [the third-party notices](THIRD_PARTY_NOTICES.md) using `scripts/gen_third_party_notices.py` from the source tree and review the diff.
