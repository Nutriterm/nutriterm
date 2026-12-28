#!/usr/bin/env python3
"""Validate the application license, prior grants and distribution inputs offline."""

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parents[1]
TERMS = "AGPL-3.0-only"
DIGESTS = {
    "LICENSE": "0d96a4ff68ad6d4b6f1f30f713b18d5184912ba8dd389f86aa7710db079abcb0",
    "LICENSE-APACHE": "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30",
}


def require(test, message):
    if not test:
        raise SystemExit(message)


def check_contributions(base):
    """Check only the prospective PR range, never retroactively sign anything."""
    def git(*args):
        return subprocess.check_output(["git", *args], cwd=ROOT, text=True)

    require(re.fullmatch(r"[0-9a-f]{40}", base), "Expected full base SHA")
    commits = git("rev-list", "--no-merges", f"{base}..HEAD").splitlines()
    for commit in commits:
        author = git("show", "-s", "--format=%an <%ae>", commit).strip()
        trailers = git("show", "-s", "--format=%(trailers:key=Signed-off-by,valueonly)", commit)
        require(author in trailers.splitlines(), f"Missing author sign-off on {commit}")
    print(f"Checked {len(commits)} author sign-offs. Review provenance separately.")


def check_tree():
    for name, digest in DIGESTS.items():
        require(hashlib.sha256((ROOT / name).read_bytes()).hexdigest() == digest, name)
    for name in (*DIGESTS, "NOTICE"):
        require((ROOT / name).read_bytes() == (ROOT / "self-host" / name).read_bytes(),
                f"Sync copy differs from {name}")
    for path in ("Cargo.toml", "desktop/src-tauri/Cargo.toml", "web/Cargo.toml"):
        require(tomllib.loads((ROOT / path).read_text())["package"]["license"] == TERMS, path)
    for folder in ("renderer", "desktop"):
        manifest = json.loads((ROOT / folder / "package.json").read_text())
        lock = json.loads((ROOT / folder / "package-lock.json").read_text())
        require(manifest["license"] == lock["packages"][""]["license"] == TERMS, folder)
    require(json.loads((ROOT / "desktop/src-tauri/tauri.conf.json").read_text())["bundle"]["license"] == TERMS,
            "Tauri metadata")
    for file in ("scripts/package.py", "desktop/tests/native/windows/cross.sh",
                 "desktop/tests/native/bundle.sh", "web/Dockerfile", "self-host/Dockerfile",
                 "self-host/package-linux/build.py", "self-host/package-docker/build.py"):
        require("LICENSE-APACHE" in (ROOT / file).read_text(), f"Original terms missing in {file}")
    for path in ("README.md", "TERMINAL.md", "THIRD_PARTY_NOTICES.md", "RELEASE.md"):
        require("AGPLv3" in (ROOT / path).read_text() or "AGPL version 3" in (ROOT / path).read_text(), path)
    require("source.zip" in (ROOT / "self-host/main.go").read_text(), "Sync source link")
    require("NUTRITERM_SOURCE_URL" in (ROOT / "web/src/main.rs").read_text(), "Web source link")
    require("nutritermSourceUrl" in (ROOT / "renderer/local-desktop/main.tsx").read_text(),
            "Web settings source link")
    require("scripts/web_notices.py" in (ROOT / "web/Dockerfile").read_text(), "Web notices")
    for file in ("desktop/tests/native/windows/cross.sh", "desktop/tests/native/bundle.sh"):
        require("desktop_notices.py" in (ROOT / file).read_text(), f"Desktop notices missing in {file}")
    terms = (ROOT / "LICENSING.md").read_text(encoding="utf-8")
    for permission in ("through an app store", "WebView2Loader.dll or WebView2LoaderStatic.lib"):
        require(permission in terms, f"Additional permission missing: {permission}")
    require("doesn't grant trademark rights in the Nutriterm name or logo" in terms, "Name and logo")
    for path in ("NOTICE", "CONTRIBUTING.md"):
        require("with the additional permissions in" in (ROOT / path).read_text(encoding="utf-8"),
                f"Additional permissions missing in {path}")
    require("developercertificate.org" in (ROOT / "CONTRIBUTING.md").read_text(), "DCO instructions")
    print("Program licenses, manifests, notices and source references agree.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--contributions-since", help="Full PR base SHA for an optional sign-off check")
    opts = parser.parse_args()
    check_tree()
    if opts.contributions_since:
        check_contributions(opts.contributions_since)
