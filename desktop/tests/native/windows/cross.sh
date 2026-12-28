#!/usr/bin/env bash
# Cross-compile in a throwaway Debian build container. No host toolchain changes.
set -eu -o pipefail
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq --no-install-recommends gcc-mingw-w64-x86-64-posix nsis zip python3 >&2
rustup component add rust-docs
rustup target add x86_64-pc-windows-gnu
cargo build --manifest-path desktop/src-tauri/Cargo.toml --locked --release --target x86_64-pc-windows-gnu > /tmp/build.log 2>&1 || {
    tail -40 /tmp/build.log >&2; exit 1
}
binary="$CARGO_TARGET_DIR/x86_64-pc-windows-gnu/release"
if [[ -n ${NUTRITERM_UPDATE_PUBLIC_KEY:-} ]]; then
    LC_ALL=C grep -aFq "$NUTRITERM_UPDATE_PUBLIC_KEY" "$binary/nutriterm-desktop.exe"
fi
x86_64-w64-mingw32-objdump -p "$binary/nutriterm-desktop.exe" | grep 'DLL Name:' >&2
mkdir -p preview-windows/licenses
cp desktop/dist/RENDERER-LICENSES.txt preview-windows/licenses/
cp LICENSE LICENSE-APACHE LICENSING.md BUILDING.md CONTRIBUTING.md NOTICE THIRD_PARTY_NOTICES.md CREDITS.md local-desktop/media/OFL-Inter.txt public/fonts/OFL-*.txt preview-windows/licenses/
cp desktop/tests/native/windows/preview.nsi desktop/src-tauri/icons/icon.ico "$binary/nutriterm-desktop.exe" preview-windows/
# Use only the loader that this lockfile provided.
if [[ -f "$binary/WebView2Loader.dll" ]]; then
    cp "$binary/WebView2Loader.dll" preview-windows/
else
    version=$(awk '/^name = "webview2-com-sys"/{getline; gsub(/"/, "", $3); print $3}' desktop/src-tauri/Cargo.lock)
    [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
    loader=$(find "$CARGO_HOME/registry/src" -path "*/webview2-com-sys-$version/*/x64/WebView2Loader.dll" -print -quit)
    test -n "$loader"
    cp "$loader" preview-windows/
fi
python3 scripts/desktop_notices.py --target x86_64-pc-windows-gnu \
    --loader preview-windows/WebView2Loader.dll --output preview-windows/licenses
app_version=$(sed -n 's/^version = "\(.*\)"/\1/p' desktop/src-tauri/Cargo.toml | head -n 1)
test -n "$app_version"
(cd preview-windows; makensis -V2 "-DVERSION=$app_version" preview.nsi >&2)
cp preview-windows/Nutriterm-Setup-x64.exe /out/
# Package only the files the installer would copy. The sidecar test ZIP
# below is for automation and must never be sent to users.
mkdir Nutriterm
cp -R preview-windows/nutriterm-desktop.exe preview-windows/WebView2Loader.dll preview-windows/licenses Nutriterm/
zip -qr /out/Nutriterm-Windows-x64.zip Nutriterm
# The UI exercise supplies its own disposable diary. The installer contains none.
cp -R sample preview-windows/
# A second program on the same diary, and the one that reads the results.
cargo build --locked --release --bin nutriterm --target x86_64-pc-windows-gnu > /tmp/build.log 2>&1 || {
    tail -40 /tmp/build.log >&2; exit 1
}
cp "$binary/nutriterm.exe" preview-windows/
zip -qr /out/Nutriterm-Windows-x64-test.zip preview-windows -x '*/preview.nsi' '*/icon.ico'
chown "$OWNER_UID:$OWNER_GID" /out/Nutriterm-Windows-x64.zip /out/Nutriterm-Windows-x64-test.zip /out/Nutriterm-Setup-x64.exe
