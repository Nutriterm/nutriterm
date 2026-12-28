#!/usr/bin/env python3
"""Validate local links and versions in the guides, in the source tree and in both Linux archives."""

from pathlib import Path
import re
import sys
import tempfile
import tomllib
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]
GUIDES = [
    "LICENSING.md", "BUILDING.md", "README.md", "TERMINAL.md", "RELEASE.md", "CREDITS.md", "CONTRIBUTING.md",
    "desktop/README.md", "web/README.md", "renderer/README.md", "self-host/README.md",
    "self-host/package-linux/README.md",
    "docs/assistants.md", "docs/cli.md", "docs/self-hosting.md", "docs/migrate.md", "docs/import.md", "docs/logging.md", "docs/phones.md", "docs/tui-sync.md",
]


def anchors(path):
    headings = re.findall(r"^#{1,6} (.+)$", path.read_text(encoding="utf-8"), re.M)
    return {re.sub(r"[^\w -]", "", h.lower()).replace(" ", "-") for h in headings}


def links(root, guides):
    """Return broken local links under root and the number checked."""
    errors = []
    checked = 0
    root = root.resolve()
    for guide in guides:
        path = root / guide
        body = re.sub(r"```.*?```", "", path.read_text(encoding="utf-8"), flags=re.S)
        for link in re.findall(r'(?:\]\(|(?:src|srcset|href)=")([^"\s)]+)', body):
            parts = urlsplit(link)
            if parts.scheme or parts.netloc:
                continue
            target = (path.parent / unquote(parts.path)).resolve() if parts.path else path
            checked += 1
            if not target.is_relative_to(root) or not target.exists():
                errors.append(f"{guide} missing {link}")
            elif parts.fragment and target.suffix == ".md":
                if unquote(parts.fragment) not in anchors(target):
                    errors.append(f"{guide} missing heading {link}")
    return errors, checked


def versions():
    """A release bump must reach every filename and title that names a version."""
    expected = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    short = expected.partition("-")[2].replace(".", "")
    errors = []
    for guide in GUIDES + ["self-host/package-linux/QUICKSTART.md.in", "self-host/package-linux/OPERATIONS.md.in",
                           "self-host/package-docker/README.md.in"]:
        text = (ROOT / guide).read_text(encoding="utf-8")
        for found in re.findall(r"\d+\.\d+\.\d+[-~]rc\.\d+", text):
            if found.replace("~", "-") != expected:
                errors.append(f"{guide} names {found}, not {expected}")
        # An old download name or address would be a dead link. The upgrade steps name 0.6.1 folders.
        for found in re.findall(r"(?:nutriterm-(?:desktop[_-]|server-|mobile-|terminal-|docker-)?|releases/download/v"
                                r"|releases/tag/v|--branch v)(\d+\.\d+\.\d+)(?!-backup|-diary)", text, flags=re.I):
            if found not in (expected.partition("-")[0], "0.6.1"):
                errors.append(f"{guide} names download {found}, not {expected}")
        # Catch short directory and source archive names such as nutriterm-terminal-rc3.
        for found in re.findall(r"\brc\d+\b", text, flags=re.I):
            if found.lower() != short:
                errors.append(f"{guide} names {found}, not {expected}")
    return errors


def packaged(stage):
    """Lay out each archive's guides with placeholders for its other files."""
    sys.dont_write_bytecode = True
    sys.path[:0] = [str(ROOT / "scripts"), str(ROOT / "self-host/package-linux")]
    import build as kit
    import package as terminal

    server = stage / "server"
    server.mkdir()
    kit.documents(server, kit.version())
    archive = stage / "terminal"
    for name in terminal.DOCS:
        dest = archive / name
        dest.parent.mkdir(exist_ok=True, parents=True)
        terminal.copy_guide(name, dest)
    for folder, files in ((server, kit.FILES), (archive, {"THIRD_PARTY_LICENSES.txt", "RUST-COPYRIGHT.html"})):
        guides = sorted(p.relative_to(folder).as_posix() for p in folder.rglob("*.md"))
        for name in files:
            (folder / name).parent.mkdir(exist_ok=True, parents=True)
            (folder / name).touch()
        yield folder, guides


def check():
    errors, checked = links(ROOT, GUIDES)
    errors += versions()
    print(f"{len(GUIDES)} guides, {checked} internal links checked")
    with tempfile.TemporaryDirectory() as tmp:
        for folder, guides in packaged(Path(tmp)):
            broken, checked = links(folder, guides)
            errors += [f"{folder.name} archive: {error}" for error in broken]
            print(f"{folder.name} archive, {len(guides)} guides, {checked} internal links checked")
    if errors:
        raise SystemExit("\n".join(errors))


if __name__ == "__main__":
    check()
