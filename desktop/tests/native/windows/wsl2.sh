#!/usr/bin/env bash
# Run inside the requested WSL2 distro against a trusted Linux terminal archive.
set -euo pipefail
umask 077
test "$#" -eq 2 || { echo 'Usage: bash wsl2.sh ARCHIVE SHA256' >&2; exit 2; }
grep -iq 'microsoft.*WSL2' /proc/sys/kernel/osrelease || {
  echo 'Expected a WSL2 kernel. Check wsl.exe --list --verbose.' >&2
  exit 1
}
[[ $(uname -m) == x86_64 && $2 =~ ^[0-9a-f]{64}$ ]]
for tool in python3 tar sha256sum; do command -v "$tool" >/dev/null; done
archive=$(realpath "$1")
printf '%s  %s\n' "$2" "$archive" | sha256sum -c -
here=$(cd "$(dirname "$0")" && pwd)
# A distro that has just started can still empty /tmp.
work=$(mktemp -d ~/nutriterm-wsl2.XXXXXXXX)
trap 'find "$work" -depth -delete' EXIT
cd "$work"
tar --no-same-owner --no-same-permissions -xkzf "$archive" --strip-components=1
export HOME="$work" NUTRITERM_DATA_DIR="$work/diary" XDG_DATA_HOME="$work/data" XDG_CONFIG_HOME="$work/config"
./nutriterm --version
./nutriterm --config "$work/test.toml" --json search banana | python3 -c 'import json,sys; assert "banana" in str(json.load(sys.stdin)).lower()'
./nutriterm --config "$work/test.toml" log --id 175334 --grams 100
./nutriterm --config "$work/test.toml" backup "$work/snapshot"
test -s "$work/snapshot/diary.sqlite3"
python3 "$here/check_terminal.py" ./nutriterm
printf 'WSL2 %s · initial catalog, search, logging, backup and PTY lifecycle passed\n' "$(uname -r)"
