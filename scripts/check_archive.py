#!/usr/bin/env python3
# Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20.
"""Exercise a trusted local build on its native platform, using an empty diary."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile

from package import DOCS, ROOT


def check(archive):
    name = archive.name.removesuffix(".tar.gz")
    checksum = archive.with_name(archive.name + ".sha256")
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    assert checksum.read_text().strip() == f"{digest}  {archive.name}"
    files = {*DOCS, "nutriterm", "THIRD_PARTY_LICENSES.txt", "RUST-COPYRIGHT.html"}
    with tempfile.TemporaryDirectory() as tmp, tarfile.open(archive, "r:gz") as tar:
        home = Path(tmp)
        members = tar.getmembers()
        assert len(members) == len(files)
        assert {f.name for f in members} == {f"{name}/{path}" for path in files}
        assert all(f.isfile() and f.size and not f.uname and not f.gname for f in members)
        # Check Markdown links and HTML sources, including the dark-mode wordmark.
        assert b"GNU AFFERO GENERAL PUBLIC LICENSE" in tar.extractfile(f"{name}/LICENSE").read()
        assert b"Apache License" in tar.extractfile(f"{name}/LICENSE-APACHE").read()
        readme = tar.extractfile(f"{name}/README.md").read().decode("utf-8")
        assert readme == (ROOT / "TERMINAL.md").read_text(encoding="utf-8")
        images = set(re.findall(r'["(](docs/[\w.-]+\.(?:png|gif|svg|webp))', readme))
        assert images <= files, f"Missing README images: {sorted(images - files)}"
        licenses = tar.extractfile(f"{name}/THIRD_PARTY_LICENSES.txt").read()
        for line in ("// Portions Copyright (c) 2016, Google Inc.",
                     "// Copyright 2022 Rafael Fernández López.", "libsqlite3-sys "):
            assert line.encode() in licenses, line
        binary = home / "nutriterm"
        with binary.open("xb") as dest:
            shutil.copyfileobj(tar.extractfile(f"{name}/nutriterm"), dest)
        binary.chmod(tar.getmember(f"{name}/nutriterm").mode)
        env = dict(os.environ, HOME=tmp, XDG_CONFIG_HOME=tmp, XDG_DATA_HOME=tmp,
                   NUTRITERM_DATA_DIR=str(home / "diary"))

        def run(*args):
            return subprocess.check_output(
                [str(binary), "--config", str(home / "test.toml"), *args],
                env=env, cwd=home, text=True, timeout=90)

        def cli(*args):
            return json.loads(run("--json", *args))

        version = run("--version").strip().split()[-1]
        assert name.startswith(f"nutriterm-{version}-"), (name, version)
        assert cli("search", "banana")["results"][0]["food_id"] == 173944
        assert sum(s["count"] for s in cli("sources")["sources"]) == 13324
        entry = cli("log", "--id", "173944", "--meal", "Breakfast")
        cli("edit", str(entry["id"]), "--qty", "2")
        before = cli("list")["entries"]
        assert len(before) == 1 and before[0]["gram_weight"] == 450
        assert before[0]["calories"] == 400.5
        assert ",450,400.5," in run("export", "--csv")
        assert cli("nutrients")["food_entries"] == 1
        run("backup", "snapshot")
        shutil.copytree(home / "snapshot", home / "restored")
        env["NUTRITERM_DATA_DIR"] = str(home / "restored")
        assert cli("list")["entries"] == before
        print(f"{archive.name} passed checks for {len(members)} files, first use, edit, export and restore")


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run with Python assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    check(parser.parse_args().archive)
