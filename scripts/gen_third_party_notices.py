#!/usr/bin/env python3
"""Generate THIRD_PARTY_NOTICES.md from `cargo metadata`.

Usage:
    cargo metadata --locked --format-version 1 | python3 scripts/gen_third_party_notices.py > THIRD_PARTY_NOTICES.md
"""
import json
import sys
from collections import Counter


def main() -> None:
    m = json.load(sys.stdin)
    rows = []
    for p in m["packages"]:
        if p["name"] == "nutriterm":
            continue
        lic = p.get("license") or "UNKNOWN"
        repo = p.get("repository") or ""
        rows.append((p["name"], p["version"], lic, repo))
    rows.sort(key=lambda r: r[0].lower())

    out = []
    out.append("# Third-Party Notices")
    out.append("")
    out.append(
        "This file lists the open source software bundled with or used to build "
        "nutriterm and the licenses under which it is distributed. It is provided "
        "to satisfy the attribution requirements of the Apache License 2.0 and the "
        "licenses of the individual components."
    )
    out.append("")
    out.append(
        "Nutriterm itself is licensed under the [Apache License 2.0](LICENSE). The "
        "inclusion of a dependency in this list does not imply that the dependency "
        "endorses nutriterm or that nutriterm is affiliated with the dependency's "
        "authors."
    )
    out.append("")
    out.append(f"**Total third-party crates: {len(rows)}**")
    out.append("")
    out.append("## License summary")
    out.append("")
    out.append("| Count | License expression |")
    out.append("| ---: | --- |")
    c = Counter(r[2] for r in rows)
    for lic, n in c.most_common():
        out.append(f"| {n} | `{lic}` |")
    out.append("")
    out.append("## Components")
    out.append("")
    out.append("| Crate | Version | License | Source |")
    out.append("| --- | --- | --- | --- |")
    for name, ver, lic, repo in rows:
        repo_md = f"[link]({repo})" if repo else "—"
        out.append(f"| `{name}` | {ver} | `{lic}` | {repo_md} |")
    out.append("")
    out.append("## License texts")
    out.append("")
    out.append(
        "Full license texts for the SPDX identifiers listed above are available at:"
    )
    out.append("")
    out.append("- [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0)")
    out.append("- [MIT](https://opensource.org/license/mit)")
    out.append("- [BSD-2-Clause](https://opensource.org/license/bsd-2-clause)")
    out.append("- [BSD-3-Clause](https://opensource.org/license/bsd-3-clause)")
    out.append("- [ISC](https://opensource.org/license/isc-license-txt)")
    out.append("- [MPL-2.0](https://www.mozilla.org/en-US/MPL/2.0/)")
    out.append("- [Unlicense](https://unlicense.org/)")
    out.append("- [Zlib](https://opensource.org/license/zlib)")
    out.append("- [0BSD](https://opensource.org/license/0bsd)")
    out.append("- [BSL-1.0](https://www.boost.org/LICENSE_1_0.txt)")
    out.append("- [CDLA-Permissive-2.0](https://cdla.dev/permissive-2-0/)")
    out.append("- [Unicode-3.0](https://www.unicode.org/license.txt)")
    out.append("")
    out.append("## Regenerating this file")
    out.append("")
    out.append("This file is generated from `cargo metadata`. To refresh it after a dependency update, run:")
    out.append("")
    out.append("```")
    out.append("cargo metadata --locked --format-version 1 | python3 scripts/gen_third_party_notices.py > THIRD_PARTY_NOTICES.md")
    out.append("```")
    sys.stdout.write("\n".join(out) + "\n")


if __name__ == "__main__":
    main()
