#!/usr/bin/env python3
"""Check, or set, the one version the repository ships at.

sando and sando-cli release together, and sando-cli is published against
sando at that version, so every place that states it must agree:

- Cargo.toml, `[workspace.package] version` (every crate inherits it);
- Cargo.toml, the `version` of `sando` in `[workspace.dependencies]`, which
  is what sando-cli's published manifest asks crates.io for.

The lockfile's entries for the workspace's crates follow the manifests;
`cargo update --workspace` (run by scripts/release.sh) writes them, and
`cargo build --locked` fails when they lag.

Usage:
    scripts/versions.py              fail unless every place states one version
    scripts/versions.py --set X.Y.Z  write X.Y.Z into every place
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MANIFEST = ROOT / "Cargo.toml"
VERSION = re.compile(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$")

PLACES = {
    "[workspace.package] version": re.compile(
        r'(^\[workspace\.package\]\n(?:(?!^\[).*\n)*?^version = ")([^"]*)(")', re.MULTILINE
    ),
    "[workspace.dependencies] sando": re.compile(
        r'(^\[workspace\.dependencies\]\n(?:(?!^\[).*\n)*?^sando = \{[^}\n]*version = ")([^"]*)(")', re.MULTILINE
    ),
}


def versions(text: str) -> dict[str, str]:
    found = {}
    for name, pattern in PLACES.items():
        match = pattern.search(text)
        if match is None:
            sys.exit(f"Cargo.toml has no {name}")
        found[name] = match.group(2)
    return found


def main() -> None:
    arguments = sys.argv[1:]
    text = MANIFEST.read_text()
    if arguments[:1] == ["--set"] and len(arguments) == 2:
        version = arguments[1]
        if not VERSION.match(version):
            sys.exit(f"{version} is not a version (X.Y.Z)")
        for pattern in PLACES.values():
            text = pattern.sub(lambda m: m.group(1) + version + m.group(3), text, count=1)
        MANIFEST.write_text(text)
    elif arguments:
        sys.exit(__doc__)

    found = versions(text)
    if len(set(found.values())) != 1:
        listing = "\n".join(f"  {name}: {version}" for name, version in found.items())
        sys.exit(f"the versions disagree:\n{listing}\nset them together with scripts/versions.py --set X.Y.Z")
    print(f"every version states {next(iter(found.values()))}")


if __name__ == "__main__":
    main()
