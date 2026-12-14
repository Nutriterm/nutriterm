# Contributing to Nutriterm

A useful report can be as small as a food search that returned the wrong first result. Please [search existing issues](https://github.com/Nutriterm/nutriterm/issues) first. If you can reproduce the problem, include the exact search terms, keys or command you used and what you expected.

**Use a fictional diary.** Keep real entries, exports, backups, configuration files and personal screenshots out of issues and pull requests. Report security issues privately using [SECURITY.md](SECURITY.md).

## Try a change in a fresh diary

From the repository root, use a current stable Rust toolchain and a C compiler. Cargo fetches dependencies on the first build. This example runs in a subshell with a separate database and configuration.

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

## Send a pull request

1. Branch from `main`. For a change to the diary format, keyboard controls or CLI output, describe your proposal in an issue first so others can discuss compatibility.
2. Keep the change focused. For a bug fix, add a small test that reproduces the failure. For a change shared by the CLI and interactive view, check both with the same example.
3. Run the relevant checks below. In the pull request, explain what changed for users, what you tested and anything you could not check.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

For terminal input or shutdown changes on Linux or macOS, also run these commands with Python 3 available.

```sh
cargo build --locked --bin nutriterm
python3 scripts/check_terminal.py target/debug/nutriterm
```

For food data corrections, include a source and serving weight. Keep unreported nutrients distinct from measured zeroes. For new dependencies, update [the third-party notices](THIRD_PARTY_NOTICES.md) using the [generator](scripts/gen_third_party_notices.py) and review the diff.
