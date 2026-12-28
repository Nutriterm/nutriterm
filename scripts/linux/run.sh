#!/usr/bin/env bash
# Run one build command from the source root inside the pinned container, as
# your own user. Example:
#   bash scripts/linux/run.sh python3 -B scripts/package.py
set -euo pipefail
(( $# )) || { sed -n '2,4s/^# //p' "$0" >&2; exit 2; }
root=$(cd -- "$(dirname -- "$0")/../.." && pwd -P)
recipe=$root/scripts/linux/Dockerfile
image=nutriterm-linux-build:$(sha256sum "$recipe" | cut -c1-16)
if ! docker image inspect "$image" > /dev/null 2>&1; then
    echo "Preparing the build container. The first time takes a few minutes." >&2
    docker build --platform linux/amd64 --tag "$image" - < "$recipe" >&2
fi
# Downloaded crates and npm packages stay between builds. Nothing else does.
cache=${XDG_CACHE_HOME:-$HOME/.cache}/nutriterm-linux-build
mkdir -p "$cache" "$root/target/linux-tmp"
options=(--rm --platform linux/amd64 --user "$(id -u):$(id -g)" --tmpfs /home/build:mode=1777
    --volume "$root:/src/nutriterm" --volume "$cache:/cache" --workdir /src/nutriterm
    --env HOME=/home/build --env CARGO_HOME=/cache/cargo --env npm_config_cache=/cache/npm
    --env GOCACHE=/home/build/go --env TMPDIR=/src/nutriterm/target/linux-tmp)
for name in CARGO_BUILD_JOBS GOMAXPROCS NUTRITERM_UPDATE_PUBLIC_KEY NUTRITERM_UPDATE_CHANNEL \
    NUTRITERM_TERMINAL_UPDATE_CHANNEL NUTRITERM_SERVER_UPDATE_CHANNEL NUTRITERM_UPDATE_REHEARSAL \
    CARGO_PROFILE_RELEASE_OPT_LEVEL CARGO_PROFILE_RELEASE_LTO CARGO_PROFILE_RELEASE_CODEGEN_UNITS; do
    [[ -z ${!name+x} ]] || options+=(--env "$name")
done
[[ -z ${BUILD_CPUS:-} ]] || options+=(--cpus "$BUILD_CPUS")
[[ -z ${BUILD_MEMORY:-} ]] || options+=(--memory "$BUILD_MEMORY")
exec docker run "${options[@]}" "$image" "$@"
