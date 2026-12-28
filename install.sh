#!/bin/sh
# Install Nutriterm on Linux or macOS, or run this again to update it.
#
#   curl -fsSL https://github.com/Nutriterm/nutriterm/releases/latest/download/install.sh | sh
#   curl -fsSL https://github.com/Nutriterm/nutriterm/releases/latest/download/install.sh | sh -s -- --desktop
#
# It works in your home folder without sudo and never changes your diary.
# The braces make the shell read the whole file before it runs any of it, so
# a download that stops early does nothing.
{
set -eu
umask 022

RELEASES=https://github.com/Nutriterm/nutriterm/releases
PUBLISHER=5V67D9WW8A # Richly Labs Inc., for the signature check on a Mac

usage() {
    cat <<'HELP'
Install or update Nutriterm for your user. The terminal app is the default.

  --terminal   The terminal app and command, in ~/.local/bin
  --desktop    The desktop app
  --server     The browser app and sync server for Linux, in ~/nutriterm-server
  --docker     The same server with Docker, started for you

You can choose more than one.
HELP
}
say() { printf '%s\n' "$*"; }
die() { printf '%s\n' "$*" >&2; exit 1; }
has() { command -v "$1" > /dev/null 2>&1; }
from_source() {
    die "There's no ready-made $1 for $system. You can still build it from source.
https://github.com/Nutriterm/nutriterm/blob/main/BUILDING.md"
}

fetch() {
    if has curl; then
        curl -fsSL --proto '=https' --retry 3 -o "$2" "$1"
    elif has wget; then
        wget -q --https-only -O "$2" "$1"
    else
        die "Install curl first, then run this again."
    fi || die "This download failed, so nothing was installed from it.
$1"
}

sha256() {
    if has sha256sum; then sha256sum; else shasum -a 256; fi < "$1" | cut -d ' ' -f 1
}

# Find the one file for this computer in the release's list of checksums.
find_release() {
    [ -s "$work/SHA256SUMS" ] || fetch "$RELEASES/latest/download/SHA256SUMS" "$work/SHA256SUMS"
    found=$(awk -v start="$1" -v end="$2" '
        NF == 2 && length($1) == 64 && $1 !~ /[^0-9a-f]/ {
            version = substr($2, length(start) + 1, length($2) - length(start) - length(end))
            if (start version end == $2 && version ~ /^[0-9]+\.[0-9]+\.[0-9]+$/) { print version, $1; n++ }
        }
        END { exit n != 1 }' "$work/SHA256SUMS") ||
        die "The latest release doesn't list one $1VERSION$2 file, so nothing was installed."
    version=${found% *}
    checksum=${found#* }
    file=$1$version$2
}

download() {
    say "Downloading $file"
    fetch "$RELEASES/download/v$version/$file" "$work/$file"
    [ "$(sha256 "$work/$file")" = "$checksum" ] ||
        die "$file doesn't match the release's checksum, so it wasn't installed."
}

unpack() {
    download
    tar -xzf "$work/$file" -C "$work"
    unpacked=$work/${file%.tar.gz}
}

version_of() { "$1" --version 2> /dev/null | awk 'NR == 1 { print $NF }'; }

# Whether version $1 comes before version $2.
older() {
    awk -v a="$1" -v b="$2" 'BEGIN {
        split(a, x, /[.-]/); split(b, y, /[.-]/)
        for (i = 1; i <= 3; i++) if (x[i] + 0 != y[i] + 0) exit !(x[i] + 0 < y[i] + 0)
        exit !(a ~ /-/ && b !~ /-/)
    }'
}

# Whether version $1, read from $2, still needs this release.
outdated() {
    [ -z "$1" ] || older "$1" "$version" || {
        say "Nutriterm $1 is already installed in $2"
        return 1
    }
}

# Succeeds when the program needs installing. The version it had is in $had.
needs() {
    had=
    if [ -L "$1" ] || { [ -e "$1" ] && [ ! -f "$1" ]; }; then
        die "$1 is a link or a folder, so something else may manage it. Move it away, then run this again."
    fi
    [ -e "$1" ] || return 0
    had=$(version_of "$1") || had=
    outdated "$had" "$1"
}

# Try the new program where it is, then move it into place in one step.
place() {
    chmod 755 "$1"
    [ "$(version_of "$1")" = "$version" ] || die "$3"
    mv -f "$1" "$2"
}
BROKEN="The new version doesn't start on this computer, so it wasn't installed."

keep_notices() {
    notices=$HOME/.local/share/doc/$1
    mkdir -p "$HOME/.local/share/doc"
    rm -rf "$notices"
    mv "$2" "$notices"
}

# A Mac can also check that the program comes from the publisher.
signed() {
    rule="anchor apple generic and identifier \"$2\" and certificate leaf[subject.OU] = \"$PUBLISHER\""
    rule="$rule and certificate leaf[field.1.2.840.113635.100.6.1.13] exists"
    rule="$rule and certificate 1[field.1.2.840.113635.100.6.2.6] exists"
    if ! /usr/bin/codesign --verify --strict --deep "$1" 2> /dev/null ||
        ! /usr/bin/codesign --verify "-R=$rule" "$1" 2> /dev/null; then
        die "macOS can't confirm that $file comes from Richly Labs Inc., so it wasn't installed."
    fi
}

check_linux() {
    libc=$(getconf GNU_LIBC_VERSION 2> /dev/null) || libc="glibc 0"
    ! older "${libc#glibc }.0" 2.34.0 ||
        die "Nutriterm needs glibc 2.34 or newer, as in Ubuntu 22.04 and Debian 12. You can still build it from source.
https://github.com/Nutriterm/nutriterm/blob/main/BUILDING.md"
}

install_terminal() {
    case $system in
        "Linux x86_64") check_linux; platform=x86_64-unknown-linux-gnu ;;
        "Darwin arm64") platform=aarch64-apple-darwin ;;
        *) from_source "terminal app" ;;
    esac
    find_release nutriterm- "-$platform.tar.gz"
    program=$bin/nutriterm
    if needs "$program"; then
        unpack
        [ "$system" != "Darwin arm64" ] || signed "$unpacked/nutriterm" com.richlylabs.nutriterm.cli
        # 1.0 changes the diary's format, so keep the program that reads the old one.
        old=
        case $had in
            0.*) old=$bin/nutriterm-$had; cp -p "$program" "$old" ;;
        esac
        place "$unpacked/nutriterm" "$program" "$BROKEN"
        mkdir "$work/notices"
        for name in LICENSE LICENSE-APACHE NOTICE CREDITS.md THIRD_PARTY_NOTICES.md THIRD_PARTY_LICENSES.txt RUST-COPYRIGHT.html; do
            mv "$unpacked/$name" "$work/notices/"
        done
        keep_notices nutriterm "$work/notices"
        say "Installed Nutriterm $version in $program" "with its licenses in $notices"
        [ -z "$old" ] || say "Before you open it, save a copy of your diary with the version you had.
  $old backup \"\$HOME/nutriterm-$had-backup\""
    fi
    first=$(command -v nutriterm 2> /dev/null) || first=
    if [ "$first" = "$program" ]; then
        say "Start it with  nutriterm"
        return
    fi
    say "Start it with  $program"
    if [ -n "$first" ]; then
        say "Another copy in $first comes first when you type nutriterm."
        return
    fi
    case ${SHELL:-} in
        */fish) short="fish_add_path ~/.local/bin" ;;
        */zsh) short="echo 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> ~/.zshrc" ;;
        *) short="echo 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> ~/.bashrc" ;;
    esac
    say "To type just nutriterm in new terminals, run this once.
  $short"
}

webkit_help() {
    get=
    # shellcheck disable=SC1091
    case " $(. /etc/os-release 2> /dev/null && printf '%s %s' "${ID:-}" "${ID_LIKE:-}") " in
        *" debian "* | *" ubuntu "*) get="sudo apt install libwebkit2gtk-4.1-0 zenity" ;;
        *" fedora "*) get="sudo dnf install webkit2gtk4.1 zenity" ;;
        *" arch "*) get="sudo pacman -S webkit2gtk-4.1 zenity" ;;
        *" suse "*) get="sudo zypper install libwebkit2gtk-4_1-0 zenity" ;;
    esac
    say "The desktop app needs WebKitGTK 4.1 and Zenity from your system, so it wasn't installed.${get:+ Run this, then try again.
  $get}"
}

linux_desktop() {
    [ ! -e /usr/bin/nutriterm-desktop ] ||
        die "Your package manager installed the desktop app. Update it in the app, from Settings → Updates."
    check_linux
    find_release Nutriterm- -Linux-x64-licenses.tar.gz
    program=$bin/nutriterm-desktop
    share=$HOME/.local/share
    if needs "$program"; then
        has zenity || die "$(webkit_help)"
        unpack
        find_release Nutriterm- -Linux-x64
        download
        place "$work/$file" "$program" "$(webkit_help)"
        mkdir -p "$share/applications" "$share/icons/hicolor/256x256/apps"
        mv -f "$unpacked/nutriterm-desktop.png" "$share/icons/hicolor/256x256/apps/"
        # A menu doesn't always look in ~/.local/bin.
        case $program in
            *[\"\\\`\$%\|\&]*) say "Your home folder's name keeps Nutriterm out of the menu." ;;
            *)
                sed "s|^Exec=.*|Exec=\"$program\"|" "$unpacked/nutriterm-desktop.desktop" > "$work/entry"
                mv -f "$work/entry" "$share/applications/nutriterm-desktop.desktop"
                ;;
        esac
        rm -f "$unpacked/nutriterm-desktop.desktop"
        keep_notices nutriterm-desktop "$unpacked"
        say "Installed Nutriterm Desktop $version in $program" "with its licenses in $notices"
    fi
    say "Open Nutriterm from your application menu, or run  $program"
}

app_version() {
    /usr/libexec/PlistBuddy -c "Print :CFBundleShortVersionString" "$1/Contents/Info.plist" 2> /dev/null
}

mac_desktop() {
    [ ! -e /Applications/Nutriterm.app ] ||
        die "Nutriterm is already in Applications. Update it in the app, from Settings → Updates."
    find_release Nutriterm- -macOS-arm64.zip
    app=$HOME/Applications/Nutriterm.app
    [ ! -L "$app" ] || die "$app is a link. Move it away, then run this again."
    had=$(app_version "$app") || had=
    if outdated "$had" "$app"; then
        ! /usr/bin/pgrep -qx -U "$(id -u)" nutriterm-desktop ||
            die "Quit Nutriterm first, then run this again."
        download
        /usr/bin/ditto -xk "$work/$file" "$work/app"
        signed "$work/app/Nutriterm.app" com.richlylabs.nutriterm.local
        [ "$(app_version "$work/app/Nutriterm.app")" = "$version" ] || die "$BROKEN"
        mkdir -p "$HOME/Applications"
        [ ! -e "$app" ] || mv "$app" "$work/old.app"
        mv "$work/app/Nutriterm.app" "$app" || {
            [ ! -e "$work/old.app" ] || mv "$work/old.app" "$app"
            die "Couldn't write to $HOME/Applications, so nothing was installed."
        }
        say "Installed Nutriterm Desktop $version in $app"
    fi
    say "Start it with  open ~/Applications/Nutriterm.app"
}

install_desktop() {
    case $system in
        "Linux x86_64") linux_desktop ;;
        "Darwin arm64") mac_desktop ;;
        *) from_source "desktop app" ;;
    esac
}

# Stop unless $1 is free or holds a server from an earlier run.
server_folder() {
    [ ! -L "$1" ] && { [ ! -e "$1" ] || [ -f "$1/nutriterm-web" ]; } ||
        die "$1 isn't a Nutriterm server. Move it away, then run this again."
}

install_server() {
    [ "$system" = "Linux x86_64" ] || die "On $system the server runs in Docker. Use --docker instead of --server."
    check_linux
    find_release nutriterm-server- -x86_64-unknown-linux-gnu.tar.gz
    kit=$HOME/nutriterm-server
    previous=$HOME/.nutriterm-server.previous
    server_folder "$kit"
    server_folder "$previous"
    had=
    [ ! -e "$kit" ] || had=$(version_of "$kit/nutriterm-web") || had=
    if outdated "$had" "$kit"; then
        # A home folder can itself be a link, as on Fedora Silverblue.
        if [ -e "$kit" ] && ls -l /proc/[0-9]*/exe 2> /dev/null | grep -qF -- "-> $(cd "$kit" && pwd -P)/"; then
            die "Nutriterm is running. Update it in the browser, from Settings → Updates, or stop it and run this again."
        fi
        unpack
        if [ "$(version_of "$unpacked/nutriterm-web")" != "$version" ] || ! "$unpacked/start" help > /dev/null; then
            die "$BROKEN"
        fi
        if [ -e "$kit" ]; then
            data=${NUTRITERM_SERVER_HOME:-$HOME/NutritermServer}
            if [ -s "$data/diary/diary.sqlite3" ] || [ -s "$data/sync/diary.json" ]; then
                "$unpacked/start" backup || die "The backup failed, so the server wasn't updated."
            fi
            rm -rf "$previous"
            mv "$kit" "$previous"
        fi
        mv "$unpacked" "$kit" || {
            [ ! -e "$previous" ] || [ -e "$kit" ] || mv "$previous" "$kit"
            die "Couldn't write to $HOME, so the server wasn't installed."
        }
        say "Installed Nutriterm Server $version in $kit"
    fi
    say "Start it with  ~/nutriterm-server/start
Then open http://127.0.0.1:8175 and choose browser.key from ~/NutritermServer"
}

install_docker() {
    if ! has docker || ! docker compose version > /dev/null 2>&1; then
        die "Install Docker with Compose first, then run this again.
https://docs.docker.com/compose/install/"
    fi
    docker ps > /dev/null 2>&1 || die "Docker isn't running, or it needs sudo here.
https://docs.docker.com/engine/install/linux-postinstall/"
    find_release nutriterm-docker- .tar.gz
    kit=$HOME/${file%.tar.gz}
    if [ ! -e "$kit" ]; then
        unpack
        mv "$unpacked" "$kit"
        say "Installed the Docker files for Nutriterm $version in $kit"
    fi
    cd "$kit"
    # Containers from another folder are an earlier version, also after an
    # upgrade that failed.
    project=label=com.docker.compose.project=nutriterm
    if [ "$(docker ps -aq --filter "$project")" != \
        "$(docker ps -aq --filter "$project" --filter "label=com.docker.compose.project.working_dir=$PWD")" ]; then
        sh transfer.sh upgrade
        return
    fi
    # This picks up a first setup that stopped half-way. A finished one keeps its
    # ports and settings.
    docker compose up -d --no-recreate
    # A server whose port was taken the last time starts without any port, and
    # this makes it again.
    docker compose port sync 8174 > /dev/null 2>&1 || docker compose up -d
    if docker compose exec -T sync /nutriterm-sync devices | grep -qx webhost; then
        say "Nutriterm $version is set up and running in $kit
Its keys are in the private folder there. For another copy of browser.key, run
  cd ~/${kit##*/} && sh transfer.sh browser-key"
        return
    fi
    sh transfer.sh browser-key
    sh transfer.sh pair webhost
    say "Open http://127.0.0.1:8175 and choose browser.key from the first folder above.
Pick Self-hosted and choose webhost.token from the second."
}

main() {
    parts=
    for option; do
        case $option in
            --terminal | --desktop | --server | --docker) parts="$parts ${option#--}" ;;
            -h | --help) usage; exit ;;
            *) usage >&2; exit 2 ;;
        esac
    done
    case ${HOME:-} in
        /*) [ -d "$HOME" ] && [ -w "$HOME" ] || die "Your home folder isn't writable." ;;
        *) die "HOME doesn't name your home folder." ;;
    esac
    [ -z "${SUDO_USER:-}" ] || [ "$(id -u)" != 0 ] || die "Run this without sudo. It installs for your own user."
    system="$(uname -s) $(uname -m)"
    # An Intel shell says x86_64 on Apple silicon too.
    if [ "$system" = "Darwin x86_64" ] && [ "$(/usr/sbin/sysctl -n hw.optional.arm64 2> /dev/null)" = 1 ]; then
        system="Darwin arm64"
    fi
    bin=$HOME/.local/bin
    mkdir -p "$bin"
    # Beside the programs, so that moving one into place is a single step.
    work=$(mktemp -d "$bin/.nutriterm-install.XXXXXXXX")
    trap 'rm -rf "$work"' EXIT
    trap 'exit 1' HUP INT TERM
    for part in ${parts:-terminal}; do
        "install_$part"
    done
}

main "$@" < /dev/null
exit
}
