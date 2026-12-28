#!/usr/bin/env python3
"""Build the self-contained Nutriterm Web and Sync kit on x86-64 Linux."""

import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import posixpath
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
HOST = "x86_64-unknown-linux-gnu"
sys.path.insert(0, str(ROOT / "scripts"))
from package import check_glibc, license_files, output, source_notices  # noqa: E402

ASSETS = (
    "app.css", "app.js", "charts.js", "base.css", "brand.svg", "sync.js", "RENDERER-LICENSES.txt",
    "media/Inter-Regular.ttf", "media/Inter-SemiBold.ttf", "media/OFL-Inter.txt",
    "fonts/jetbrains-mono-400.woff2", "fonts/jetbrains-mono-500.woff2",
    "fonts/jetbrains-mono-700.woff2", "fonts/vt323.woff2",
    "fonts/OFL-JetBrainsMono.txt", "fonts/OFL-VT323.txt",
)
PROGRAMS = {"nutriterm-web", "nutriterm-sync", "start"}
DOCS = {"LICENSE", "LICENSE-APACHE", "NOTICE", "LICENSING.md", "BUILDING.md",
        "CREDITS.md", "DISCLAIMER.md", "CONTRIBUTING.md", "SECURITY.md"}
# The same step-by-step guides as the source tree, adapted by guide() below.
GUIDES = {"docs/assistants.md", "docs/self-hosting.md", "docs/phones.md", "docs/migrate.md", "docs/tui-sync.md"}
TEMPLATES = {"start": "start.in", "README.md": "QUICKSTART.md.in", "OPERATIONS.md": "OPERATIONS.md.in"}
FILES = PROGRAMS | DOCS | GUIDES | {
    "README.md", "OPERATIONS.md", "GO-LICENSE", "RUST-COPYRIGHT.html",
    "THIRD_PARTY_NOTICES.md", "THIRD_PARTY_LICENSES.txt", "RENDERER-LICENSES.txt",
} | {"assets/" + path for path in ASSETS}


def guide(name):
    """Keep links that work inside the kit and turn the others into plain text."""
    # The kit's README and OPERATIONS come from templates, not the source tree.
    shipped = FILES - TEMPLATES.keys()

    def link(match):
        label, target = match.groups()
        if target.startswith("#") or "://" in target:
            return match[0]
        path = posixpath.normpath(posixpath.join(posixpath.dirname(name), target.partition("#")[0]))
        return match[0] if path in shipped else label

    text = (ROOT / name).read_text(encoding="utf-8")
    # Screenshots stay in the source tree.
    text = re.sub(r"<p align=\"center\"><img .*?</p>\n\n", "", text, flags=re.S)
    text = re.sub(r"\[([^\[\]]+)\]\(([^()\s]+)\)", link, text)
    title, body = text.split("\n\n", 1)
    return f"{title}\n\n*Guides mentioned without a link are in the matching source archive.*\n\n{body}"


def documents(stage, ver):
    for name in DOCS:
        shutil.copyfile(ROOT / name, stage / name)
    for name in GUIDES:
        dest = stage / name
        dest.parent.mkdir(exist_ok=True)
        with dest.open("x", encoding="utf-8") as out:
            out.write(guide(name))
    for name, template in TEMPLATES.items():
        with (stage / name).open("x", encoding="utf-8") as out:
            out.write((HERE / template).read_text(encoding="utf-8").replace("@VERSION@", ver))


def version():
    versions = {
        tomllib.loads((ROOT / name).read_text())["package"]["version"]
        for name in ("web/Cargo.toml", "Cargo.toml")
    }
    versions.add(json.loads((ROOT / "renderer/package.json").read_text())["version"])
    if len(versions) != 1 or not re.fullmatch(r"\d+\.\d+\.\d+[-.A-Za-z0-9]*", next(iter(versions))):
        raise ValueError("Expected matching web, core and renderer versions")
    return versions.pop()


def web_crates():
    # Use the web manifest's lockfile and target, excluding dev dependencies.
    manifest = ("--locked", "--manifest-path", "web/Cargo.toml")
    metadata = json.loads(output("cargo", "metadata", *manifest, "--format-version", "1",
                                 "--filter-platform", HOST))
    tree = output("cargo", "tree", *manifest, "--target", HOST, "--edges", "normal,build",
                  "--prefix", "none", "--format", "{p}")
    used = {tuple(line.split()[:2]) for line in tree.splitlines()}
    packages = {(p["name"], "v" + p["version"]): p for p in metadata["packages"]}
    return [packages[key] for key in sorted(used)
            if key[0] not in ("nutriterm", "nutriterm-web")]


def rust_notices(stage):
    crates = web_crates()
    with (stage / "THIRD_PARTY_NOTICES.md").open("xb") as dest:
        subprocess.run([sys.executable, "-B", ROOT / "scripts/gen_third_party_notices.py"],
                       input=json.dumps({"packages": crates}).encode(), stdout=dest, check=True)
    rust = Path(output("rustc", "--print", "sysroot").strip()) / "share/doc/rust"
    with (stage / "THIRD_PARTY_LICENSES.txt").open("xb") as dest:
        dest.write(f"Nutriterm Web for {HOST}\n\nRust standard library\n{output('rustc', '-V')}".encode())
        for old, new in [("LICENSE-APACHE", "Apache-2.0.txt"), ("LICENSE-MIT", "MIT.txt")]:
            path = rust / old
            if not path.is_file():
                path = rust / "licenses" / new
            dest.write(b"\n" + path.read_bytes() + b"\n")
        for crate in crates:
            name, ver = crate["name"], crate["version"]
            source = f"https://static.crates.io/crates/{name}/{name}-{ver}.crate"
            dest.write(f"\n{'=' * 72}\n{name} {ver}    {crate['license']}\nSource code at {source}\n".encode())
            for path, body in license_files(crate) + list(source_notices(crate)):
                dest.write(f"\n--- {path} ---\n".encode() + body + b"\n")
    copyright_file = rust / "COPYRIGHT-library.html"
    if not copyright_file.is_file():
        copyright_file = rust / "COPYRIGHT.html"
    shutil.copyfile(copyright_file, stage / "RUST-COPYRIGHT.html")


def binaries(stage, temp, rehearsal=False):
    if f"host: {HOST}" not in output("rustc", "-vV").splitlines():
        raise ValueError(f"Build on {HOST}")
    # Remap both logical and canonical paths on symlinked build volumes.
    cargo = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    target = temp / "target"
    paths = [(Path.home(), "/build"), (cargo, "/cargo"), (ROOT, "/src"),
             (target, "/target"), (Path(output("rustc", "--print", "sysroot").strip()), "/rust")]
    paths += [(path.resolve(), alias) for path, alias in paths if path.resolve() != path]
    flags = [f"--remap-path-prefix={src}={dst}" for src, dst in paths]
    env = dict(os.environ, CARGO_TARGET_DIR=str(target), CARGO_PROFILE_RELEASE_STRIP="symbols",
               CARGO_ENCODED_RUSTFLAGS="\x1f".join(flags),
               CFLAGS=" ".join(f"-ffile-prefix-map={src}={dst}" for src, dst in paths))
    # Only a kit built with both can replace itself from the browser.
    pin = env.get("NUTRITERM_UPDATE_PUBLIC_KEY")
    if (env.get("NUTRITERM_SERVER_UPDATE_CHANNEL") is None) != (pin is None):
        raise ValueError("Set both the server update channel and public key, or neither")
    if "NUTRITERM_UPDATE_REHEARSAL" in env and not rehearsal:
        raise ValueError("NUTRITERM_UPDATE_REHEARSAL is for --rehearsal builds only")
    subprocess.run(["cargo", "build", "--release", "--locked", "--quiet",
                    "--manifest-path", "web/Cargo.toml"], cwd=ROOT, env=env, check=True)
    web = stage / "nutriterm-web"
    shutil.copy(target / "release/nutriterm-web", web)
    data = web.read_bytes()
    if pin and pin.encode() not in data:
        raise ValueError("The update key is missing from the web host")
    if (b"Nutriterm-rehearsal" in data) != rehearsal:
        raise ValueError("Unexpected release server in the web host")
    check_glibc(web)
    subprocess.run(["go", "build", "-trimpath", "-buildvcs=false", "-ldflags=-s -w",
                    "-o", stage / "nutriterm-sync", "."], cwd=ROOT / "self-host",
                   env=dict(os.environ, CGO_ENABLED="0", GOOS="linux", GOARCH="amd64",
                            GOAMD64="v1"), check=True)
    shutil.copyfile(Path(output("go", "env", "GOROOT").strip()) / "LICENSE", stage / "GO-LICENSE")


def assets(stage, temp):
    # npm ci replaces node_modules. Build a clean copy away from the checkout.
    renderer = temp / "renderer"
    shutil.copytree(ROOT / "renderer", renderer,
                    ignore=shutil.ignore_patterns("node_modules", "dist", ".git", ".env*"))
    sync = ROOT / "desktop/sync.js"
    subprocess.run(["npm", "ci", "--ignore-scripts", "--no-audit", "--no-fund"],
                   cwd=renderer, check=True)
    subprocess.run(["npm", "run", "build"], cwd=renderer,
                   env=dict(os.environ, NUTRITERM_SYNC_JS=str(sync)), check=True)
    dist = renderer / "local-desktop/dist"
    if (dist / "sync.js").read_bytes() != sync.read_bytes():
        raise ValueError("Mismatched sync panel")
    built = {p.relative_to(dist).as_posix() for p in dist.rglob("*") if p.is_file()}
    if built != {*ASSETS, "index.html"}:  # The web host has its own page.
        raise ValueError("The renderer's files changed. Update ASSETS and web/src/assets.rs")
    for name in ASSETS:
        dest = stage / "assets" / name
        dest.parent.mkdir(exist_ok=True, parents=True)
        shutil.copyfile(dist / name, dest)
    # Use the same notices for the downloadable kit and the browser's license link.
    shutil.copyfile(dist / "RENDERER-LICENSES.txt", stage / "RENDERER-LICENSES.txt")


def archive(stage, dest):
    files = sorted(p for p in stage.rglob("*") if p.is_file())
    if {p.relative_to(stage).as_posix() for p in files} != FILES:
        raise ValueError("Package contents changed")
    paths = [Path.home(), ROOT, stage.parent, Path(output("rustc", "--print", "sysroot").strip())]
    paths += [p.resolve() for p in paths]
    with dest.open("xb") as out, gzip.GzipFile(fileobj=out, filename="", mode="wb", mtime=0) as gz:
        with tarfile.open(mode="w", fileobj=gz) as tar:
            for file in files:
                if file.is_symlink() or not file.stat().st_size:
                    raise ValueError(f"Expected a regular nonempty file: {file.name}")
                data = file.read_bytes()
                if any(os.fsencode(p) + b"/" in data for p in paths):
                    raise ValueError(f"A build path remains in {file.name}")
                info = tar.gettarinfo(str(file), file.relative_to(stage.parent).as_posix())
                info.uid = info.gid = info.mtime = 0
                info.uname = info.gname = ""
                info.mode = 0o755 if file.name in PROGRAMS else 0o644
                with file.open("rb") as src:
                    tar.addfile(info, src)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT / "target/dist")
    parser.add_argument("--rehearsal", action="store_true",
                        help="take updates from NUTRITERM_UPDATE_REHEARSAL on this computer; never publish it")
    args = parser.parse_args()
    if args.rehearsal:
        args.output /= "rehearsal"
    # These copies go into Sync's embedded source archive as well.
    for name in ("LICENSE", "LICENSE-APACHE", "NOTICE"):
        if (ROOT / "self-host" / name).read_bytes() != (ROOT / name).read_bytes():
            parser.error(f"Update self-host/{name} to match {name} before packaging")
    ver = version()
    name = f"nutriterm-server-{ver}-{HOST}"
    args.output.mkdir(exist_ok=True, parents=True)
    dest = args.output / (name + ".tar.gz")
    checksum = dest.with_name(dest.name + ".sha256")
    if dest.exists() or checksum.exists():
        parser.error("Choose a fresh output directory")
    with tempfile.TemporaryDirectory(prefix="nutriterm-build-") as tmp:
        temp = Path(tmp).resolve()
        stage = temp / name
        stage.mkdir()
        binaries(stage, temp, args.rehearsal)
        assets(stage, temp)
        rust_notices(stage)
        documents(stage, ver)
        archive(stage, dest)
    digest = hashlib.sha256(dest.read_bytes()).hexdigest()
    with checksum.open("x") as out:
        print(digest, dest.name, sep="  ", file=out)
    print(dest)


if __name__ == "__main__":
    main()
