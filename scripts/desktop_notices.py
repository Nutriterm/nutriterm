#!/usr/bin/env python3
"""Collect the locked Tauri runtime and build notices into an installer resource directory.

Run with Python 3.9+, Cargo and rust-docs. The normal registry cache must still
be present. The two output files complement the application's own documents.
"""
import argparse
import hashlib
import json
import re
import subprocess
import sys
import tarfile
from pathlib import Path

from package import NOTICE, source_notices

ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "desktop/src-tauri/Cargo.toml"
LEDGER = ROOT / "licenses/desktop"
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"
WEBVIEW_DLL = "86545b66cdb0603bc26b626fb9ad610cb6e71f28d468f5ea66df23b03dda96d5"
WINAPI_MANIFEST = "d158846cdb1259d606bfbeb050e386484cb18f14db41478568114eddb76ec43e"
SOURCES = "83dd71d4519d9faba640bf6f40700822a30b1d3bcfe8ae3b94e2cad9a766b4b7"


def checked(condition, message):
    if not condition:
        raise ValueError(message)


def command(*args):
    return subprocess.check_output(args, cwd=ROOT, encoding="utf-8").strip()


def target_packages(target):
    options = ("--manifest-path", str(MANIFEST), "--locked")
    tree = command("cargo", "tree", *options, "--target", target,
                   "--edges", "normal,build", "--prefix", "none", "--format", "{p}")
    raw = json.loads(command("cargo", "metadata", *options, "--format-version", "1"))
    crates = {}
    for item in raw["packages"]:
        key = (item["name"], "v" + item["version"])
        checked(key not in crates, f"Ambiguous Cargo identity {key}")
        crates[key] = item
    used = {tuple(line.split()[:2]) for line in tree.splitlines()}
    local = {Path(crates[k]["manifest_path"]).resolve() for k in used if not crates[k]["source"]}
    checked(local == {MANIFEST, ROOT / "Cargo.toml"}, "Review the Tauri local crate set")
    # Cargo writes a canonical header for every registry package. Accept only
    # that form so the macOS system Python needs no additional TOML package.
    lock = MANIFEST.with_name("Cargo.lock").read_text(encoding="utf-8")
    header = (r'^\[\[package\]\]\nname = "([\w-]+)"\nversion = "([\w.+-]+)"\n'
              rf'source = "{re.escape(REGISTRY)}"\nchecksum = "([a-f0-9]{{64}})"$')
    pins = {(n, "v" + v): sha for n, v, sha in re.findall(header, lock, re.MULTILINE)}
    packages = []
    for key in sorted(used):
        item = crates[key]
        if not item["source"]:
            continue
        checked(item["source"] == REGISTRY and key in pins, f"Unknown dependency {key}")
        checked(item["license"] or item["license_file"], f"No license declared by {key}")
        packages.append((item, pins[key]))
    checked(packages, "No Tauri dependencies")
    return packages


def read_terms():
    # A line array preserves the exact published whitespace and terminal newline.
    terms = json.loads((LEDGER / "terms.json").read_text(encoding="utf-8"))
    for name, info in terms.items():
        data = "\n".join(info["lines"]).encode("utf-8")
        if "git_blob" in info:
            header = f"blob {len(data)}\0".encode()
            ok = hashlib.sha1(header + data, usedforsecurity=False).hexdigest() == info["git_blob"]
        else:
            ok = hashlib.sha256(data).hexdigest() == info["sha256"]
        checked(ok and len(data.strip()) > 400, f"Altered or incomplete license {name}")
        info["body"] = data
    return terms


def archive_licenses(item, root, checksum):
    # Inspect the archive too. A partially removed license in the extracted
    # crate must fail even when a second license file still exists.
    base = f'{item["name"]}-{item["version"]}'
    archive = root.parents[2] / "cache" / root.parent.name / (base + ".crate")
    with archive.open("rb") as src:
        digest = hashlib.sha256()
        for block in iter(lambda: src.read(1024 * 1024), b""):
            digest.update(block)
        checked(digest.hexdigest() == checksum,
                f"Registry archive differs from Cargo.lock for {base}")
        src.seek(0)
        declared = item["license_file"]
        if declared:
            declared = (root / declared).resolve().relative_to(root).as_posix()
        docs = {}
        with tarfile.open(fileobj=src, mode="r|gz") as tar:
            for entry in tar:
                if not entry.isfile():
                    continue
                path = Path(entry.name).relative_to(base)
                if path.as_posix() != declared and not NOTICE.match(path.name):
                    continue
                checked(".." not in path.parts and path not in docs, f"Invalid path in {base}")
                data = tar.extractfile(entry).read()
                checked(data.strip() and data == (root / path).read_bytes(),
                        f"License file changed in {base} at {path}")
                docs[path] = data
        if declared:
            checked(Path(declared) in docs, f"Missing declared license in {base}")
        return sorted(docs.items())


def supplemental(item, root, record, terms):
    key = item["name"] + "/" + item["version"]
    repo, rev, path = record["repo"], record["revision"], record["path"]
    checked((repo, record["license"]) == (item["repository"], item["license"]),
            f"Upstream license or repository differs for {key}")
    if key == "winapi-x86_64-pc-windows-gnu/0.4.0":
        # Predates .cargo_vcs_info.json. Cargo.toml.orig matches this upstream commit.
        checked(hashlib.sha256((root / "Cargo.toml.orig").read_bytes()).hexdigest()
                == WINAPI_MANIFEST, "Unexpected winapi manifest")
        header = (root / "src/lib.rs").read_bytes().split(b"#![no_std]", 1)[0]
        checked(header.startswith(b"// Copyright") and b"LICENSE-MIT" in header,
                "Review the import library source notice")
        yield "src/lib.rs", header
    else:
        vcs = json.loads((root / ".cargo_vcs_info.json").read_text(encoding="utf-8"))
        checked((vcs["git"]["sha1"], vcs["path_in_vcs"]) == (rev, path),
                f"Upstream revision or source path differs for {key}")
    if item["name"] == "webview2-com-sys":
        # Microsoft.Web.WebView2 1.0.3800.47, build/native/x64/WebView2Loader.dll.
        checked(hashlib.sha256((root / "x64/WebView2Loader.dll").read_bytes()).hexdigest()
                == WEBVIEW_DLL, "Review Microsoft SDK notices for the new WebView2 loader")
    yield "Upstream source", f"{repo}/tree/{rev}/{path}".encode()
    if item["name"] == "selectors":
        # The package refers its users to the MPL text in source headers.
        notice = (root / "lib.rs").read_bytes().split(b"*/", 1)[0]
        checked(b"mozilla.org/MPL/2.0" in notice, "Review the selectors source notice")
        yield "lib.rs", notice + b"*/"
    for name in record["texts"]:
        doc = terms[name]
        yield doc["source"], doc["body"]


def collect(target, packages):
    terms = read_terms()
    # Pin the mapping too so removal of a second required text cannot go unnoticed.
    sources = (LEDGER / "sources.json").read_text(encoding="utf-8")
    checked(hashlib.sha256(sources.encode()).hexdigest() == SOURCES,
            "Review changes to the desktop license source list")
    missing = json.loads(sources)
    docs = Path(command("rustc", "--print", "sysroot")) / "share/doc/rust"
    text = bytearray(f"Nutriterm Desktop for {target}\n\nRust standard library\n"
                     f"{command('rustc', '-V')}\n".encode())
    for old, new in [("LICENSE-APACHE", "Apache-2.0.txt"), ("LICENSE-MIT", "MIT.txt")]:
        path = docs / old
        if not path.is_file():
            path = docs / "licenses" / new
        body = path.read_bytes()
        checked(len(body.strip()) > 400, f"Missing Rust license {path.name}")
        text.extend(b"\n" + body + b"\n")
    copyright_file = docs / "COPYRIGHT-library.html"
    if not copyright_file.exists():
        copyright_file = docs / "COPYRIGHT.html"
    copyright_html = copyright_file.read_bytes()
    checked(copyright_html.strip(), "Empty Rust copyright notices")
    for item, checksum in packages:
        name, version = item["name"], item["version"]
        key = name + "/" + version
        root = Path(item["manifest_path"]).resolve().parent
        files = archive_licenses(item, root, checksum)
        if key in missing:
            files.extend(supplemental(item, root, missing[key], terms))
        checked(any(len(body.strip()) > 400 and not Path(path).name.lower().startswith(
            ("notice", "copyright")) for path, body in files), f"Missing license text for {key}")
        files.extend(source_notices(item))
        source = f"https://static.crates.io/crates/{name}/{name}-{version}.crate"
        label = item["license"] or item["license_file"]
        text.extend(f"\n{'=' * 72}\n{name} {version}    {label}\nSource code at {source}\n".encode())
        if key in missing and item["authors"]:
            text.extend(("Authors in Cargo.toml: " + ", ".join(item["authors"]) + "\n").encode())
        for path, body in files:
            text.extend(f"\n--- {path} ---\n".encode() + body + b"\n")
    return text, copyright_html


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", help="Target triple (defaults to the rustc host)")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--loader", type=Path, help="Also compare the staged Windows x64 loader")
    args = parser.parse_args()
    target = args.target or next(line.split()[1] for line in command("rustc", "-vV").splitlines()
                                 if line.startswith("host:"))
    checked(re.fullmatch(r"[a-zA-Z0-9_]+(?:-[a-zA-Z0-9_]+)+", target), "Expected target triple")
    if args.loader:
        checked(target == "x86_64-pc-windows-gnu" and
                hashlib.sha256(args.loader.read_bytes()).hexdigest() == WEBVIEW_DLL,
                "Staged WebView2 loader does not match the reviewed Windows build")
    paths = [args.output / f for f in ("THIRD_PARTY_LICENSES.txt", "RUST-COPYRIGHT.html")]
    for path in paths:
        checked(not path.exists() and not path.is_symlink(), f"Refusing to replace {path}")
    packages = target_packages(target)
    outputs = collect(target, packages)
    args.output.mkdir(exist_ok=True, parents=True)
    for path, body in zip(paths, outputs):
        with path.open("xb") as out:
            out.write(body)
    print(f"Desktop notices for {target} include {len(packages)} Cargo dependencies",
          file=sys.stderr)


if __name__ == "__main__":
    main()
