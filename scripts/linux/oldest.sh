#!/usr/bin/env bash
# Build each Linux program quickly in the container and start it on the oldest
# systems the guides name. The packagers stop if one needs a newer glibc.
set -euo pipefail
cd "$(dirname "$0")/../.."
out=target/oldest
if [[ ${1:-} != inside ]]; then
    mkdir -p target
    mkdir "$out"
    # The same checks as a release, with a key that has never signed anything.
    NUTRITERM_UPDATE_PUBLIC_KEY=$(printf 'a1%.0s' {1..32})
    export NUTRITERM_UPDATE_PUBLIC_KEY NUTRITERM_UPDATE_CHANNEL=linux-x64-portable
    export NUTRITERM_TERMINAL_UPDATE_CHANNEL=linux-x64 NUTRITERM_SERVER_UPDATE_CHANNEL=linux-x64
    export CARGO_PROFILE_RELEASE_OPT_LEVEL=0 CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
    bash scripts/linux/run.sh bash scripts/linux/oldest.sh inside
    for image in ubuntu:22.04 debian:12; do
        docker run --rm --network none --memory 1g -v "$PWD/$out:/programs:ro" "$image" bash -euc '
            cd /tmp
            for file in /programs/*.tar.gz; do tar -xzf "$file"; done
            nutriterm-*-x86_64-unknown-linux-gnu/nutriterm --version
            cd nutriterm-server-*
            ./nutriterm-web --version
            ./start sync &
            server=$!
            sleep 2
            ./start devices
            kill "$server"'
        echo "$image starts them"
    done
    exit
fi
python3 -B scripts/package.py --output "$out"
python3 -B scripts/check_archive.py "$out"/nutriterm-[0-9]*.tar.gz
python3 -B self-host/package-linux/build.py --output "$out"
npm --prefix renderer ci --ignore-scripts --no-audit --no-fund
npm --prefix renderer run build
[[ -e desktop/dist ]] || cp -R renderer/local-desktop/dist desktop/dist
cargo build --locked --release --manifest-path desktop/src-tauri/Cargo.toml --target-dir target/desktop
PYTHONPATH=scripts python3 -B -c 'import package, sys; package.check_glibc(sys.argv[1])' target/desktop/release/nutriterm-desktop
