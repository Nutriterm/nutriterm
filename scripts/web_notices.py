#!/usr/bin/env python3
"""Stage Web's locked Cargo and Rust notices for a native Docker build."""

import argparse
import re
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "self-host/package-linux"))
import build as kit  # noqa: E402

INDEX = "THIRD_PARTY_NOTICES.md"
TEXT = "THIRD_PARTY_LICENSES.txt"
COPYRIGHT = "RUST-COPYRIGHT.html"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True, help="new directory to stage for COPY")
    dest = parser.parse_args().output
    if dest.exists() or dest.is_symlink():
        parser.error(f"Refusing to replace {dest}")
    # The packaged kit targets x86-64. Docker builds the Rust executable natively
    # on each image architecture, so query the same toolchain as cargo build.
    host = re.search(r"^host: (\S+)$", kit.output("rustc", "-vV"), re.MULTILINE)
    if not host:
        raise ValueError("rustc did not report its native target")
    kit.HOST = host[1]
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        stage = Path(tmp)
        kit.rust_notices(stage)
        index = (stage / INDEX).read_text(encoding="utf-8")
        text = (stage / TEXT).read_text(encoding="utf-8")
        entries = re.findall(r"^\| `([^`]+)` \| (\S+) \| `", index, re.MULTILINE)
        if not entries or not text.startswith(f"Nutriterm Web for {kit.HOST}\n"):
            raise ValueError("Expected a nonempty Web dependency list and native license texts")
        for name, version in entries:
            source = f"https://static.crates.io/crates/{name}/{name}-{version}.crate"
            if f"\nSource code at {source}\n" not in text:
                raise ValueError(f"Missing Web dependency notices for {name} {version}")
        if not (stage / COPYRIGHT).read_bytes().strip():
            raise ValueError("Missing Rust standard library notices")
        dest.mkdir()
        for filename in (INDEX, TEXT, COPYRIGHT):
            (stage / filename).rename(dest / filename)
    print(f"Staged {len(entries)} Web dependencies and Rust notices for {kit.HOST}", file=sys.stderr)


if __name__ == "__main__":
    main()
