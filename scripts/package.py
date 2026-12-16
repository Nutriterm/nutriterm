#!/usr/bin/env python3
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
DOCS = ("README.md", "CREDITS.md", "LICENSE", "NOTICE", "DISCLAIMER.md",
        "SECURITY.md", "THIRD_PARTY_NOTICES.md", "AGENTS.md", "config.example.toml",
        "docs/blossom.png", "docs/broth-dark.svg", "docs/broth-light.svg",
        "docs/default.png", "docs/demo.gif", "docs/desktop.png", "docs/diary.png",
        "docs/focus.png", "docs/search.png", "docs/traces.png")
NOTICE = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense)", re.I)


def output(*args):
    return subprocess.check_output(args, text=True, cwd=ROOT)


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


def build(metadata, host, directory):
    target = Path(metadata["target_directory"])
    cargo = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    flags = [f"--remap-path-prefix={src}={dest}" for src, dest in
             [(Path.home(), "/build"), (cargo, "/cargo"), (ROOT, "/src"),
              (target, "/target")]]
    env = dict(os.environ, CARGO_ENCODED_RUSTFLAGS="\x1f".join(flags))
    subprocess.run(["cargo", "build", "--release", "--locked", "--target", host,
                    "--bin", "nutriterm"], cwd=ROOT, env=env, check=True)
    binary = target / host / "release/nutriterm"
    data = binary.read_bytes()
    for path in (Path.home(), cargo, ROOT, target):
        if os.fsencode(path) + b"/" in data:
            raise ValueError("An absolute build path remains in the executable")
    shutil.copy(binary, directory / "nutriterm")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT / "target/dist")
    args = parser.parse_args()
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
        build(metadata, host, stage)
        (stage / "docs").mkdir()
        for path in DOCS:
            shutil.copyfile(ROOT / path, stage / path)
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
