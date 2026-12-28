#!/usr/bin/env bash
# Run on a build worker. Reuse the renderer's locked Playwright installation.
set -euo pipefail
umask 077
site=$(cd "${1:?Pass the built renderer checkout with its node_modules}" && pwd)
assets=$(cd "${2:-$site/local-desktop/dist}" && pwd)
cd "$(dirname "$0")/../.."
export PATH="$PATH:/usr/local/go/bin:/opt/homebrew/bin"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/web/target}"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
if [[ $CARGO_TARGET_DIR != /* ]]; then
  CARGO_TARGET_DIR="$PWD/$CARGO_TARGET_DIR"
fi
cmp desktop/sync.js "$assets/sync.js"
test -d "$site/node_modules/@playwright/test"
cargo fmt --manifest-path web/Cargo.toml -- --check
cargo test --manifest-path web/Cargo.toml --locked
cargo build --manifest-path web/Cargo.toml --locked
scratch=$(mktemp -d "${TMPDIR:-/tmp}/nutriterm-web.XXXXXXXX")
(cd self-host && GOMAXPROCS="$CARGO_BUILD_JOBS" go build -o "$scratch/nutriterm-sync" .)
cp web/tests/*.mjs "$scratch/"
ln -s "$site/node_modules" "$scratch/node_modules"
cd "$scratch"
export TEST_BUILD=1
# Each browser has its own hosts and diaries, and spends most of its time waiting.
check() {
  export BROWSER=$1
  node browser.mjs "$CARGO_TARGET_DIR/debug/nutriterm-web" ./nutriterm-sync "$assets" &&
    node edits.mjs "$CARGO_TARGET_DIR/debug/nutriterm-web" "$assets" &&
    node assistants.mjs "$CARGO_TARGET_DIR/debug/nutriterm-web" "$assets"
}
browsers=${BROWSERS:-${BROWSER:-${WEBKIT:+webkit}}} runs=() failed=()
for browser in ${browsers:-chromium}; do
  check "$browser" > "$browser.log" 2>&1 &
  runs+=("$browser:$!")
done
for run in "${runs[@]}"; do
  if ! wait "${run#*:}"; then failed+=("${run%:*}"); fi
  echo "${run%:*}:"
  cat "${run%:*}.log"
done
if [[ ${#failed[@]} != 0 ]]; then
  echo "Failed: ${failed[*]}" >&2
  exit 1
fi
node transfers.mjs "$CARGO_TARGET_DIR/debug/nutriterm-web" ./nutriterm-sync "$assets"
