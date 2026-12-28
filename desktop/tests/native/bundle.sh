#!/usr/bin/env bash
# Stage in an empty build directory. The archive includes the matching renderer
# as desktop/dist and the two manifests for the pinned Tauri CLI.
set -euo pipefail
umask 022
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-$(getconf _NPROCESSORS_ONLN)}
# Keep concurrent jobs from picking up another version's staged packages.
export CARGO_TARGET_DIR="$PWD/target"
export CARGO_TERM_COLOR=never
export RUSTFLAGS="--remap-path-prefix=$PWD=/build --remap-path-prefix=$(pwd -P)=/build --remap-path-prefix=$HOME/.cargo=/cargo --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$HOME/.rustup=/rustup"
cd desktop
mkdir out src-tauri/licenses
python3 ../scripts/desktop_notices.py --output src-tauri/licenses
test -s dist/charts.js
cp dist/RENDERER-LICENSES.txt src-tauri/licenses/
cp ../LICENSE ../LICENSE-APACHE ../LICENSING.md ../BUILDING.md ../CONTRIBUTING.md ../NOTICE ../CREDITS.md ../THIRD_PARTY_NOTICES.md \
  ../public/fonts/OFL-*.txt ../local-desktop/media/OFL-Inter.txt src-tauri/licenses/
npm ci --prefer-offline --ignore-scripts --no-audit --no-fund --loglevel=error >&2
case "$(uname -sm)" in
  "Darwin arm64") bundles=app ;;
  "Linux x86_64") bundles=deb,rpm ;;
  *) echo "Packaging needs Apple silicon or x86-64 Linux." >&2; exit 2 ;;
esac
build=(--bundles "$bundles")
# The single file for other distributions replaces itself, so it has a channel
# of its own and no package around it.
if [[ ${NUTRITERM_UPDATE_CHANNEL:-} == linux-x64-portable ]]; then build=(--no-bundle); fi
configs='{"bundle":{"resources":["licenses/*"]}}'
npm run tauri -- build --ci --config "$configs" "${build[@]}" -- --locked > bundle.log 2>&1 || {
    tail -40 bundle.log >&2; exit 1
}
tail -6 bundle.log >&2
release="$CARGO_TARGET_DIR/release"
if [[ -n ${NUTRITERM_UPDATE_PUBLIC_KEY:-} ]]; then
    LC_ALL=C grep -aFq "$NUTRITERM_UPDATE_PUBLIC_KEY" "$release/nutriterm-desktop"
fi
if [[ $bundles != app ]]; then
    PYTHONPATH=../scripts python3 -B -c 'import package, sys; package.check_glibc(sys.argv[1])' "$release/nutriterm-desktop" >&2
fi
if [[ ${build[0]} == --no-bundle ]]; then
    name=Nutriterm-$("$release/nutriterm-desktop" --version | cut -d' ' -f2)-Linux-x64
    cp "$release/nutriterm-desktop" "out/$name"
    chmod 755 "out/$name"
    # A single file has nowhere to put these. install.sh uses the menu entry.
    cp src-tauri/nutriterm.desktop src-tauri/licenses/nutriterm-desktop.desktop
    cp 'src-tauri/icons/128x128@2x.png' src-tauri/licenses/nutriterm-desktop.png
    tar -czf "out/$name-licenses.tar.gz" --owner=0 --group=0 --transform="s,^licenses,$name-licenses," -C src-tauri licenses
elif [[ $bundles == app ]]; then
    app="$release/bundle/macos/Nutriterm.app"
    # Preserve the original linker output privately, before assembling a
    # developer-signed app. Test archives below remain ad hoc.
    cp "$release/nutriterm-desktop" out/nutriterm-desktop.linker
    mkdir preview-mac
    ditto "$app" "preview-mac/Nutriterm.app"
    app="preview-mac/Nutriterm.app"
    test -f "$app/Contents/Resources/licenses/NOTICE"
    for notice in LICENSE LICENSE-APACHE THIRD_PARTY_LICENSES.txt RUST-COPYRIGHT.html RENDERER-LICENSES.txt; do
        test -s "$app/Contents/Resources/licenses/$notice"
    done
    if ! codesign --verify --strict "$app" 2>/dev/null; then
        codesign --sign - --timestamp=none "$app" >&2
    fi
    codesign --verify --strict --verbose=2 "$app" >&2
    file "$app/Contents/MacOS/nutriterm-desktop" >&2
    COPYFILE_DISABLE=1 tar -czf out/Nutriterm-Mac-arm64.tar.gz preview-mac
    ditto -c -k --keepParent "$app" out/Nutriterm-Mac-arm64.zip
else
    "$release/nutriterm-desktop" --version >&2
    cp "$release"/bundle/deb/nutriterm-desktop_*.deb "$release"/bundle/rpm/nutriterm-desktop-*.rpm out/
    dpkg-deb --info out/*.deb >&2
    test "$(dpkg-deb -f out/*.deb Package)" = nutriterm-desktop
    dpkg-deb --extract out/*.deb unpacked
    test -e unpacked/usr/bin/nutriterm-desktop
    test ! -e unpacked/usr/bin/nutriterm
    grep -qx 'Name=Nutriterm' unpacked/usr/share/applications/*.desktop
    grep -qx 'Exec=nutriterm-desktop' unpacked/usr/share/applications/*.desktop
    find unpacked/usr/share/icons -name 'nutriterm-desktop.png' -print -quit | grep -q .
    find unpacked -name NOTICE -print -quit | grep -q .
fi
tar -cf - -C out .
