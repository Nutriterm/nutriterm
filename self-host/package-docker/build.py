#!/usr/bin/env python3
"""Build Nutriterm's container images and the small kit that runs them.

Run "image" on an x86-64 and an ARM64 machine with the same source, collect the
files in one folder, then run "kit" there. Nothing is uploaded.
"""

import argparse
import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import platform
import re
import runpy
import subprocess
import tarfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
ARCH = {"x86_64": "amd64", "aarch64": "arm64", "arm64": "arm64"}
SOURCE = "https://github.com/Nutriterm/nutriterm"
IMAGES = {
    "sync": ("Nutriterm Sync, a private server for one person's diary", ["self-host"]),
    "web": ("Nutriterm Web, a food diary in the browser", ["--file", "web/Dockerfile", "."]),
}
# How the source tree builds each service, replaced by an image in the kit.
BUILDS = {
    "compose.yaml": ("sync", "    build: .\n"),
    "compose.web.yaml": ("web", "    build:\n      context: ..\n      dockerfile: web/Dockerfile\n"),
}
INDEX = "application/vnd.oci.image.index.v1+json"
MANIFEST = "application/vnd.oci.image.manifest.v1+json"


def version():
    return runpy.run_path(str(HERE.parent / "package-linux/build.py"))["version"]()


def labels(name, ver):
    title = "org.opencontainers.image."
    return {title + "title": f"nutriterm-{name}", title + "description": IMAGES[name][0],
            title + "version": ver, title + "source": SOURCE, title + "licenses": "AGPL-3.0-only"}


def image(args):
    """Build both images for this machine's own processor."""
    arch = ARCH[platform.machine()]
    ver = version()
    args.folder.mkdir(parents=True, exist_ok=True)
    jobs = os.environ.get("CARGO_BUILD_JOBS", "2")
    builder = f"nutriterm-{os.getpid()}"
    subprocess.run(["docker", "buildx", "create", "--name", builder, "--driver", "docker-container"],
                   check=True, stdout=subprocess.DEVNULL)
    try:
        for name, (_, context) in IMAGES.items():
            dest = (args.folder / f"nutriterm-{name}-{ver}-{arch}.tar").resolve()
            if dest.exists():
                raise ValueError(f"Choose a fresh folder. {dest.name} already exists")
            options = [f"--label={key}={value}" for key, value in labels(name, ver).items()]
            if name == "web":
                options.append(f"--build-arg=BUILD_JOBS={jobs}")
            subprocess.run(["docker", "buildx", "build", "--builder", builder, "--provenance=false",
                            "--platform", f"linux/{arch}", "--output", f"type=oci,dest={dest}",
                            *options, *context], cwd=ROOT, check=True)
            print(dest)
    finally:
        subprocess.run(["docker", "buildx", "rm", builder], check=False, stdout=subprocess.DEVNULL)


def read_image(path):
    """Return one platform's manifest entry and every file it needs, all checked."""
    blobs = {}
    with tarfile.open(path) as tar:
        top = json.load(tar.extractfile("index.json"))
        for member in tar:
            if member.isfile() and member.name.startswith("blobs/sha256/"):
                data = tar.extractfile(member).read()
                digest = Path(member.name).name
                if hashlib.sha256(data).hexdigest() != digest:
                    raise ValueError(f"{path.name} is damaged")
                blobs["sha256:" + digest] = data
    entries = top["manifests"]
    if len(entries) != 1 or entries[0]["mediaType"] != MANIFEST:
        raise ValueError(f"Expected one image in {path.name}")
    digest = entries[0]["digest"]
    manifest = json.loads(blobs[digest])
    config = json.loads(blobs[manifest["config"]["digest"]])
    used = {digest, manifest["config"]["digest"], *(layer["digest"] for layer in manifest["layers"])}
    kind = {key: config[key] for key in ("architecture", "os", "variant") if key in config}
    entry = {"mediaType": MANIFEST, "digest": digest, "size": len(blobs[digest]), "platform": kind}
    return entry, {key: blobs[key] for key in used}, config["config"].get("Labels") or {}


def add(tar, name, data, mode=0o644):
    info = tarfile.TarInfo(name)
    info.size, info.mode = len(data), mode
    tar.addfile(info, io.BytesIO(data))


def join(name, ver, folder):
    """Combine the per-processor images into one that every machine can pull."""
    entries, blobs = [], {}
    for path in sorted(folder.glob(f"nutriterm-{name}-{ver}-*64.tar")):
        entry, files, found = read_image(path)
        if any(found.get(key) != value for key, value in labels(name, ver).items()):
            raise ValueError(f"{path.name} was not built from this version")
        entries.append(entry)
        blobs.update(files)
    kinds = [entry["platform"]["architecture"] for entry in entries]
    if not kinds or len(set(kinds)) != len(kinds):
        raise ValueError(f"Expected one {name} image for each processor")
    index = json.dumps({"schemaVersion": 2, "mediaType": INDEX, "manifests": entries,
                        "annotations": labels(name, ver)}, separators=(",", ":")).encode()
    digest = "sha256:" + hashlib.sha256(index).hexdigest()
    blobs[digest] = index
    top = {"schemaVersion": 2, "mediaType": INDEX, "manifests": [
        {"mediaType": INDEX, "digest": digest, "size": len(index),
         "annotations": {"org.opencontainers.image.ref.name": ver}}]}
    with (folder / f"nutriterm-{name}-{ver}.oci.tar").open("xb") as out:
        with tarfile.open(fileobj=out, mode="w") as tar:
            add(tar, "oci-layout", b'{"imageLayoutVersion":"1.0.0"}')
            add(tar, "index.json", json.dumps(top, separators=(",", ":")).encode())
            for key, data in sorted(blobs.items()):
                add(tar, "blobs/" + key.replace(":", "/"), data)
    return digest, kinds


def compose(name, ver, refs):
    service, source = BUILDS[name]
    text = (HERE.parent / name).read_text(encoding="utf-8")
    if text.count(source) != 1 or text.count("build:") != 1:
        raise ValueError(f"{name} builds {service} in an unexpected way")
    return text.replace(source, f"    image: {refs[service]}\n").encode()


def kit(args):
    """Write the images to upload and the kit that pulls exactly those."""
    ver = version()
    if not re.fullmatch(r"[a-z0-9][a-z0-9.:/_-]*[a-z0-9]", args.registry):
        raise ValueError("Expected a registry such as ghcr.io/nutriterm")
    name = f"nutriterm-docker-{ver}"
    dest = args.folder / (name + ".tar.gz")
    if dest.exists():
        raise ValueError(f"Choose a fresh folder. {dest.name} already exists")
    refs = {}
    for service in IMAGES:
        digest, kinds = join(service, ver, args.folder)
        # The digest fixes the exact contents, even if a tag is moved later.
        refs[service] = f"{args.registry}/nutriterm-{service}:{ver}@{digest}"
        print(f"{refs[service]}  {' '.join(kinds)}")
    readme = (HERE / "README.md.in").read_text(encoding="utf-8").replace("@VERSION@", ver)
    files = {
        "README.md": readme.encode(),
        # Compose reads this, so plain "docker compose" commands include the web diary.
        ".env": b"COMPOSE_FILE=compose.yaml:compose.web.yaml\n",
        **{path: compose(path, ver, refs) for path in BUILDS},
        **{path: (HERE.parent / path).read_bytes()
           for path in ("transfer.sh", "LICENSE", "LICENSE-APACHE", "NOTICE")},
    }
    with dest.open("xb") as out, gzip.GzipFile(fileobj=out, filename="", mode="wb", mtime=0) as gz:
        with tarfile.open(fileobj=gz, mode="w") as tar:
            for path, data in sorted(files.items()):
                add(tar, f"{name}/{path}", data)
    digest = hashlib.sha256(dest.read_bytes()).hexdigest()
    (args.folder / (dest.name + ".sha256")).write_text(f"{digest}  {dest.name}\n")
    print(dest)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(required=True)
    for run in (image, kit):
        command = commands.add_parser(run.__name__, help=run.__doc__)
        command.set_defaults(run=run)
        command.add_argument("folder", type=Path)
        if run is kit:
            command.add_argument("--registry", required=True, help="where the images will be, e.g. ghcr.io/nutriterm")
    args = parser.parse_args()
    try:
        args.run(args)
    except (ValueError, FileExistsError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
