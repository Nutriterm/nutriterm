#!/usr/bin/env python3
"""Tell whether a release pauses sync until every device has it.

Two changes do. A newer record format makes earlier clients stop, and changed
facts for a built-in food stop devices that logged it from agreeing.
"""

import argparse
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
FORMAT = "src/sync/mod.rs"
# A test keeps data/catalog.zip, which the apps read, the same as the archives.
FOODS = ("data/sr_legacy.zip", "data/fndds.zip", "data/supplements.json")
# These turn the same data into facts. A person has to judge an edit here.
READERS = ("src/import/bundled.rs", "src/import/sr_legacy.rs", "src/import/fndds.rs",
           "src/import/supplements.rs", "src/sync/records.rs")


def before(ref, path):
    result = subprocess.run(["git", "show", f"{ref}:{path}"], cwd=ROOT, capture_output=True)
    return result.stdout if result.returncode == 0 else None


def record_format(source):
    # Diaries from before 1.0 don't state a format, which means 1.
    found = re.search(rb"^const SCHEMA: u32 = (\d+);$", source or b"", re.M)
    return int(found[1]) if found else 1


def changes(ref):
    def read(path):
        return (ROOT / path).read_bytes()

    reasons = []
    old, new = record_format(before(ref, FORMAT)), record_format(read(FORMAT))
    if old != new:
        reasons.append(f"The record format went from {old} to {new}.")
    reasons += [f"{path} changed." for path in FOODS if before(ref, path) != read(path)]
    review = [path for path in READERS if before(ref, path) != read(path)]
    return reasons, review


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("previous", help="tag of the release people update from, such as v1.0.0")
    ref = parser.parse_args().previous
    known = subprocess.run(["git", "rev-parse", "--verify", "--quiet", "--end-of-options", f"{ref}^{{commit}}"],
                           cwd=ROOT, capture_output=True)
    if known.returncode:
        parser.error(f"Fetch {ref} first")
    reasons, review = changes(ref)
    for line in reasons + [f"Check whether {path} now reads the same foods differently."
                           for path in review]:
        print(line)
    print(f"Sign with --sync-change {'yes' if reasons else 'no'}"
          + (", or yes if one of those changes a food's facts." if review and not reasons else "."))


if __name__ == "__main__":
    sys.exit(main())
