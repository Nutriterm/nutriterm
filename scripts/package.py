#!/usr/bin/env python3
# Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20.
"""Build a locked native Nutriterm archive. Run from the source tree."""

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

ROOT = Path(__file__).resolve().parents[1]
DOCS = ("README.md", "CREDITS.md", "LICENSE", "LICENSE-APACHE", "LICENSING.md",
        "BUILDING.md", "CONTRIBUTING.md", "NOTICE", "DISCLAIMER.md",
        "SECURITY.md", "THIRD_PARTY_NOTICES.md", "config.example.toml",
        "docs/assistants.md", "docs/cli.md", "docs/import.md", "docs/logging.md", "docs/migrate.md",
        "docs/blossom.png", "docs/broth-dark.svg", "docs/broth-light.svg",
        "docs/default.png", "docs/demo.gif", "docs/desktop.png", "docs/diary.png",
        "docs/focus.png", "docs/search.png", "docs/traces.png", "docs/shade.png")
# The oldest C library the guides promise. scripts/linux builds against it.
GLIBC = (2, 34)
NOTICE = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense)", re.I)


def copy_guide(path, destination):
    """Resolve terminal-only links the same way during packaging and link checks."""
    source = ROOT / ("TERMINAL.md" if path == "README.md" else path)
    if path not in ("docs/assistants.md", "docs/cli.md", "docs/import.md", "docs/logging.md", "docs/migrate.md"):
        shutil.copyfile(source, destination)
        return
    body = source.read_text(encoding="utf-8").replace("(../TERMINAL.md", "(../README.md")
    # Server and desktop setup live in the matching source package.
    body = re.sub(r"\[([^\]]+)\]\((?:\.\./(?:desktop|self-host)/README|self-hosting)\.md(?:#[^)]+)?\)", r"\1", body)
    with destination.open("x", encoding="utf-8") as out:
        out.write(body)


def output(*args):
    return subprocess.check_output(args, encoding="utf-8", cwd=ROOT)


def license_files(crate):
    root = Path(crate["manifest_path"]).parent
    files = {p for p in root.rglob("*") if p.is_file() and NOTICE.match(p.name)}
    if crate["license_file"]:
        files.add(root / crate["license_file"])
    if not files or not any(p.stat().st_size and not p.name.lower().startswith("notice")
                            for p in files):
        raise ValueError(f"Missing license for {crate['name']} {crate['version']}")
    return [(p.relative_to(root), p.read_bytes()) for p in sorted(files)]


def source_notices(crate):
    """Keep copyright and permission blocks that occur only in source files."""
    if crate["name"] not in ("ring", "rustls-webpki", "untrusted"):
        return
    root = Path(crate["manifest_path"]).parent
    seen = set()
    for path in sorted(root.rglob("*")):
        if not path.is_file() or path.suffix.lower() not in (
                ".rs", ".c", ".h", ".s", ".asm", ".pl", ".inl", ".inc"):
            continue
        data = path.read_bytes()
        comments = re.finditer(
            rb"/\*.*?\*/|(?:^[ \t]*(?://|#(?![a-z])|;|@)[^\n]*(?:\n|$))+",
            data, re.M | re.S)
        for match in comments:
            note = match[0].strip()
            if b"copyright" in note.lower() and note not in seen:
                seen.add(note)
                yield path.relative_to(root), note


def dependency_licenses(metadata, host):
    tree = output("cargo", "tree", "--locked", "--target", host, "--edges",
                  "normal,build", "--prefix", "none", "--format", "{p}")
    used = {tuple(line.split()[:2]) for line in tree.splitlines()}
    packages = {(p["name"], "v" + p["version"]): p for p in metadata["packages"]}
    used.remove(("nutriterm", "v" + root_package(metadata)["version"]))
    for key in sorted(used):
        crate = packages[key]
        name, version = crate["name"], crate["version"]
        source = f"https://static.crates.io/crates/{name}/{name}-{version}.crate"
        yield f"\n{'=' * 72}\n{name} {version}    {crate['license']}\nSource code at {source}\n".encode()
        for path, body in license_files(crate) + list(source_notices(crate)):
            yield f"\n--- {path} ---\n".encode()
            yield body + b"\n"


def root_package(metadata):
    return next(p for p in metadata["packages"] if p["id"] == metadata["resolve"]["root"])


def notices(metadata, host, directory):
    rust = Path(output("rustc", "--print", "sysroot").strip()) / "share/doc/rust"
    with (directory / "THIRD_PARTY_LICENSES.txt").open("xb") as dest:
        dest.write(f"Nutriterm for {host}\n\nRust standard library\n{output('rustc', '-V')}".encode())
        for old, new in [("LICENSE-APACHE", "Apache-2.0.txt"), ("LICENSE-MIT", "MIT.txt")]:
            path = rust / old
            if not path.is_file():
                path = rust / "licenses" / new
            dest.write(b"\n" + path.read_bytes() + b"\n")
        for chunk in dependency_licenses(metadata, host):
            dest.write(chunk)
    copyright_file = rust / "COPYRIGHT-library.html"
    if not copyright_file.exists():
        copyright_file = rust / "COPYRIGHT.html"
    shutil.copyfile(copyright_file, directory / "RUST-COPYRIGHT.html")


def check_glibc(binary):
    """A download has to start on the oldest Linux system the guides name."""
    versions = re.findall(r"GLIBC_(\d+)\.(\d+)", output("readelf", "-V", binary))
    if not versions:
        raise ValueError(f"{Path(binary).name} doesn't use glibc")
    needed = max((int(x), int(y)) for x, y in versions)
    if needed > GLIBC:
        note = "{} needs glibc {}.{}. For {}.{}, build with scripts/linux/run.sh".format(
            Path(binary).name, *needed, *GLIBC)
        if "NUTRITERM_UPDATE_PUBLIC_KEY" in os.environ:
            raise ValueError(note)
        print(note)


def build(metadata, host, directory, rehearsal=False):
    target = Path(metadata["target_directory"])
    cargo = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    flags = [f"--remap-path-prefix={src}={dest}" for src, dest in
             [(Path.home(), "/build"), (cargo, "/cargo"), (ROOT, "/src"),
              (target, "/target")]]
    env = dict(os.environ, CARGO_ENCODED_RUSTFLAGS="\x1f".join(flags))
    # A direct download can replace itself. Leave both unset for any package
    # that another tool installs. The build itself rejects a mismatched pair.
    channel = env.get("NUTRITERM_TERMINAL_UPDATE_CHANNEL")
    pin = env.get("NUTRITERM_UPDATE_PUBLIC_KEY")
    if (channel is None) != (pin is None):
        raise ValueError("Set both the terminal update channel and public key, or neither")
    if "NUTRITERM_UPDATE_REHEARSAL" in env and not rehearsal:
        raise ValueError("NUTRITERM_UPDATE_REHEARSAL is for --rehearsal builds only")
    subprocess.run(["cargo", "build", "--release", "--locked", "--target", host,
                    "--bin", "nutriterm"], cwd=ROOT, env=env, check=True)
    binary = target / host / "release/nutriterm"
    data = binary.read_bytes()
    for path in (Path.home(), cargo, ROOT, target):
        if os.fsencode(path) + b"/" in data:
            raise ValueError("An absolute build path remains in the executable")
    if pin and pin.encode() not in data:
        raise ValueError("The update key is missing from the executable")
    if (b"Nutriterm-rehearsal" in data) != rehearsal:
        raise ValueError("Unexpected release server in the executable")
    if host.endswith("linux-gnu"):
        check_glibc(binary)
    shutil.copy(binary, directory / "nutriterm")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT / "target/dist")
    parser.add_argument("--rehearsal", action="store_true",
                        help="take updates from NUTRITERM_UPDATE_REHEARSAL on this computer; never publish it")
    args = parser.parse_args()
    if args.rehearsal:
        args.output /= "rehearsal"
    host = next(line.split()[1] for line in output("rustc", "-vV").splitlines()
                if line.startswith("host:"))
    metadata = json.loads(output("cargo", "metadata", "--locked", "--format-version", "1"))
    name = f"nutriterm-{root_package(metadata)['version']}-{host}"
    args.output.mkdir(parents=True, exist_ok=True)
    archive = args.output / (name + ".tar.gz")
    checksum = archive.with_name(archive.name + ".sha256")
    if archive.exists() or checksum.exists():
        parser.error("Choose an empty output directory to avoid replacing a release")
    with tempfile.TemporaryDirectory() as tmp:
        stage = Path(tmp) / name
        stage.mkdir()
        notices(metadata, host, stage)
        build(metadata, host, stage, args.rehearsal)
        (stage / "docs").mkdir()
        for path in DOCS:
            # The binary download includes the terminal guide and its images.
            # The repository README also links to other apps and source files.
            copy_guide(path, stage / path)
        with tarfile.open(archive, "x:gz") as tar:
            for file in sorted(stage.rglob("*")):
                if file.is_file():
                    info = tar.gettarinfo(str(file), str(file.relative_to(tmp)))
                    info.uid = info.gid = 0
                    info.uname = info.gname = ""
                    info.mode = 0o755 if file.name == "nutriterm" else 0o644
                    with file.open("rb") as src:
                        tar.addfile(info, src)
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    with checksum.open("x") as dest:
        print(digest, archive.name, sep="  ", file=dest)
    print(archive)


if __name__ == "__main__":
    main()
