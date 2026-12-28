#!/usr/bin/env python3
"""Verify a trusted local build using disposable browser and sync diaries."""

import argparse
import hashlib
from http.client import HTTPConnection
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tarfile
import tempfile
from zipfile import ZipFile

from build import DOCS, FILES, GUIDES, HERE, HOST, PROGRAMS, ROOT, guide, version
from check_guides import links  # build.py adds scripts/ to the path


def unpack(archive, scratch):
    name = f"nutriterm-server-{version()}-{HOST}"
    if archive.name != name + ".tar.gz":
        raise ValueError(f"Expected {name}.tar.gz")
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    checksum = archive.with_name(archive.name + ".sha256")
    if checksum.read_text().strip() != f"{digest}  {archive.name}":
        raise ValueError("Unexpected checksum")
    with tarfile.open(archive, mode="r:gz") as tar:
        members = tar.getmembers()
        if len(members) != len(FILES) or {m.name for m in members} != {f"{name}/{p}" for p in FILES}:
            raise ValueError("Unexpected archive contents")
        for m in members:
            mode = 0o755 if Path(m.name).name in PROGRAMS else 0o644
            if (not m.isfile() or m.mode != mode or not m.size or
                    m.uname or m.gname or m.uid or m.gid or m.mtime):
                raise ValueError(f"Unexpected member attributes for {m.name}")
        tar.extractall(scratch, filter="data")
    kit = scratch / name
    for doc in DOCS:
        if (kit / doc).read_bytes() != (ROOT / doc).read_bytes():
            raise ValueError(f"Archive doesn't match the supplied source for {doc}")
    for doc in GUIDES:
        if (kit / doc).read_text(encoding="utf-8") != guide(doc):
            raise ValueError(f"Archive doesn't match the supplied source for {doc}")
    errors, _ = links(kit, sorted(name for name in FILES if name.endswith(".md")))
    if errors:
        raise ValueError("Broken links in the archive: " + ", ".join(errors))
    if (kit / "RENDERER-LICENSES.txt").read_bytes() != (kit / "assets/RENDERER-LICENSES.txt").read_bytes():
        raise ValueError("Web and archive notices differ")
    for doc in ["start", "README.md", "OPERATIONS.md"]:
        if "@VERSION@" in (kit / doc).read_text():
            raise ValueError(f"Missing version in {doc}")
    subprocess.run(["bash", "-n", kit / "start"], check=True)
    check_service_flags(kit)
    if subprocess.check_output([kit / "nutriterm-web", "--version"], text=True).strip() != (
            f"nutriterm-web {version()}"):
        raise ValueError("Unexpected web version")
    print(f"Verified {len(FILES)} files and SHA-256 {digest}", flush=True)
    return kit


def check_service_flags(kit):
    barcodes, updates = "NUTRITERM_WEB_BARCODE_DOWNLOADS", "NUTRITERM_WEB_UPDATES"
    origin = {"NUTRITERM_WEB_ORIGIN": "https://diary.invalid"}
    for flag, given, expected in (
            (barcodes, {}, "0"), (barcodes, {barcodes: "1"}, "1"), (barcodes, {barcodes: "yes"}, "0"),
            (updates, {}, "1"), (updates, {updates: "0"}, "0"), (updates, {updates: "no"}, "0"),
            # An outside address needs the operator's own decision.
            (updates, origin, "0"), (updates, {**origin, updates: "1"}, "1")):
        env = {k: v for k, v in os.environ.items() if not k.startswith("NUTRITERM_")}
        unit = subprocess.check_output([kit / "start", "service-file"], env={**env, **given}, text=True)
        if [line for line in unit.splitlines() if flag in line] != [f'Environment="{flag}={expected}"']:
            raise ValueError(f"Incorrect {flag} in generated service")
        # Sync keeps its daily backups unless the operator turned them off.
        off = subprocess.check_output([kit / "start", "service-file"],
                                      env={**env, **given, "NUTRITERM_SYNC_BACKUPS": "0"}, text=True)
        if "NUTRITERM_SYNC_BACKUPS" in unit or 'Environment="NUTRITERM_SYNC_BACKUPS=0"' not in off:
            raise ValueError("The service doesn't follow NUTRITERM_SYNC_BACKUPS")
    # The service answers a home network only when asked to, either way.
    listen = 'Environment="NUTRITERM_LISTEN=0.0.0.0"'
    for more, given, expected in (([], {}, False), (["--home"], {}, True), ([], {"NUTRITERM_LISTEN": "0.0.0.0"}, True)):
        unit = subprocess.check_output([kit / "start", "service-file", *more], env={**env, **given}, text=True)
        if (listen in unit) != expected or ("NUTRITERM_LISTEN" in unit) != expected:
            raise ValueError("The service doesn't follow the home network option")


def check_web_source(kit, scratch):
    """Check the unlock page without routing any requests off the machine."""
    key = scratch / "browser key"
    web = kit / "nutriterm-web"
    subprocess.run([web, "keygen", key], check=True)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    origin = "https://diary.invalid"
    source = "https://source.invalid/nutriterm.tar.gz"
    args = [web, "--assets", kit / "assets", "--key-file", key,
            "--data-dir", scratch / "standalone", "--port", str(port), "--origin", origin]
    env = dict(os.environ)
    env.pop("NUTRITERM_SOURCE_URL", None)
    missing = subprocess.run(args, env=env, capture_output=True, text=True, timeout=10)
    if missing.returncode == 0 or "NUTRITERM_SOURCE_URL" not in missing.stderr:
        raise ValueError("An external origin must require a source URL")
    env["NUTRITERM_SOURCE_URL"] = source
    # Once a browser can change the version, a fixed link would go stale.
    fixed = subprocess.run([*args, "--kit", kit], env=env, capture_output=True, text=True, timeout=10)
    if fixed.returncode == 0 or "{version}" not in fixed.stderr:
        raise ValueError("Browser updates must require a source URL that follows the version")
    env["NUTRITERM_SOURCE_URL"] = "https://source.invalid/{version}/nutriterm.tar.gz"
    source = f"https://source.invalid/{version()}/nutriterm.tar.gz"
    args += ["--kit", kit]
    with subprocess.Popen(args, env=env, stdout=subprocess.PIPE, text=True) as webhost:
        try:
            if webhost.stdout.readline().strip() != "Nutriterm ready at " + origin:
                raise ValueError("Web could not start with a source URL")
            conn = HTTPConnection("127.0.0.1", port, timeout=10)
            try:
                conn.request("GET", "/", headers={"Host": "diary.invalid"})
                response = conn.getresponse()
                if response.status != 200 or f'href="{source}"' not in response.read().decode():
                    raise ValueError("Unlock page is missing the supplied source URL")
            finally:
                conn.close()
        finally:
            webhost.terminate()
            webhost.wait(timeout=10)
    print("Web required a source URL and displayed it on the unlock page.")


# Stands in for a version whose browser just asked for the update. Everything
# but the download and its signature runs for real.
OLD_WEB = """#!/bin/sh
case "$1" in --version|keygen|activate) exec {web} "$@" ;; esac
[ -e {mark} ] || { : > {mark}; exit 75; }
exec {web} "$@"
"""


def check_upgrades(kit, scratch):
    def ports():
        with socket.socket() as one, socket.socket() as two:
            one.bind(("127.0.0.1", 0))
            two.bind(("127.0.0.1", 0))
            return {"NUTRITERM_WEB_PORT": str(one.getsockname()[1]),
                    "NUTRITERM_PORT": str(two.getsockname()[1])}

    def launch(command, env, log):
        """Start, wait until the web host is ready, then stop it."""
        with log.open("w") as out, subprocess.Popen(command, env=env, stdout=subprocess.PIPE,
                                                    stderr=out, text=True) as child:
            try:
                lines = []
                for line in child.stdout:
                    lines.append(line)
                    if line.startswith("Nutriterm ready at "):
                        break
                else:
                    raise ValueError("Nutriterm didn't come back: " + log.read_text())
                conn = HTTPConnection("127.0.0.1", int(env["NUTRITERM_WEB_PORT"]), timeout=10)
                conn.request("GET", "/healthz")
                if conn.getresponse().status != 204:
                    raise ValueError("Web isn't answering")
                conn.close()
            finally:
                child.terminate()
                child.wait(timeout=30)
        if child.returncode:
            raise ValueError("The launcher stopped with an error: " + log.read_text())
        return "".join(lines) + log.read_text()

    clean = {k: v for k, v in os.environ.items() if not k.startswith("NUTRITERM_")}
    for name, mode, moved in (("both", [], True), ("web", ["web"], True),
                              ("extra files", [], False), ("no backup", [], False)):
        root = scratch / f"upgrade {name}"
        old, following, previous = (root / part for part in
                                    ("server kit", ".server kit.next", ".server kit.previous"))
        shutil.copytree(kit, old)
        shutil.copytree(kit, following)
        store = root / "home/NutritermServer"
        store.parent.mkdir()
        env = {**clean, **ports(), "HOME": str(store.parent)}
        launch([kit / "start"], env, root / "first.log")
        (old / "README.md").write_text("old")
        web = old / "nutriterm-web"
        web.unlink()
        quoted = {"{web}": f"'{kit / 'nutriterm-web'}'", "{mark}": f"'{root / 'asked'}'"}
        script = OLD_WEB
        for key, value in quoted.items():
            script = script.replace(key, value)
        web.write_text(script)
        web.chmod(0o755)
        if name == "extra files":
            (old / "NutritermServer").mkdir()
        if name == "no backup":
            env.update(HOME=str(root / "missing"), NUTRITERM_SERVER_HOME=str(store))
        said = launch([old / "start", *mode], env, root / "update.log")
        backups = list(store.parent.glob("nutriterm-backup-*.tar.gz"))
        if moved != ((old / "README.md").read_text() != "old") or moved != previous.exists():
            raise ValueError(f"Unexpected kit after an update with {name}: {said}")
        if len(backups) != (name != "no backup") or ("wasn't installed" in said) == moved:
            raise ValueError(f"Unexpected result of an update with {name}: {said}")
        if moved:
            if (previous / "README.md").read_text() != "old" or following.exists():
                raise ValueError("The previous kit wasn't kept")
            with tarfile.open(backups[0]) as saved:
                if "./diary/diary.sqlite3" not in saved.getnames():
                    raise ValueError("The backup before an update has no diary")
            # A terminal left open in the old folder must not start the old version.
            stale = subprocess.run([previous / "start"], env=env, capture_output=True, text=True, timeout=10)
            if stale.returncode == 0 or "was updated" not in stale.stderr:
                raise ValueError("The previous kit started on an updated diary")
    print("Updates kept a backup and the previous kit, and a refused one restarted the old version.")


def check_sync_source(download):
    inputs = {"main.go", "go.mod", "Dockerfile", "compose.yaml", ".dockerignore", "transfer.sh",
              "README.md", "LICENSE", "LICENSE-APACHE", "NOTICE"}
    with ZipFile(download) as source:
        if sorted(source.namelist()) != sorted(inputs):
            raise ValueError("Unexpected Sync source files")
        for path in inputs:
            if source.read(path) != (ROOT / "self-host" / path).read_bytes():
                raise ValueError(f"Sync source differs for {path}")
    print("Embedded Sync sources match the supplied build inputs.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="nutriterm kit ") as tmp:
        scratch = Path(tmp)
        kit = unpack(args.archive, scratch)
        check_web_source(kit, scratch)
        for file in ("package.json", "package-lock.json"):
            shutil.copyfile(ROOT / "renderer" / file, scratch / file)
        subprocess.run(["npm", "ci", "--ignore-scripts", "--no-fund", "--no-audit"],
                       cwd=scratch, check=True)
        if not os.environ.get("PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD"):
            subprocess.run([scratch / "node_modules/.bin/playwright", "install", "chromium"],
                           cwd=scratch, check=True)
        env = dict(os.environ)
        env.pop("NUTRITERM_SOURCE_URL", None)
        for script, params in [
            (ROOT / "web/tests/browser.mjs", [kit / "nutriterm-web", kit / "nutriterm-sync",
                                              kit / "assets"]),
            (HERE / "quickstart.mjs", [kit]),
        ]:
            shutil.copyfile(script, scratch / script.name)
            subprocess.run(["timeout", "360s", "node", script.name, *params],
                           cwd=scratch, env=env, check=True)
        check_sync_source(scratch / "source.zip")
        check_upgrades(kit, scratch)
    print("Packaged runtime checks passed.")


if __name__ == "__main__":
    main()
