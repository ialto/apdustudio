#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# Copyright 2026 Ialto
"""Writes THIRD-PARTY-NOTICES.txt: the licences of the crates built into ApduStudio's programs,
as their packages give them (LICENSE*, LICENCE*, COPYING*, NOTICE*), which the release archives
ship beside the programs. From the repository's root, after `cargo fetch`:

    .github/scripts/third-party-notices.py           writes the file
    .github/scripts/third-party-notices.py --check   fails if the file isn't up to date

The crates are those the programs link on the systems released for: the normal dependencies, not
those of the tests or of build scripts. Identical texts are written once, with the crates they cover.
"""

import json
import os
import subprocess
import sys

OUT = "THIRD-PARTY-NOTICES.txt"
PREFIXES = ("license", "licence", "copying", "notice")


# The systems the releases are built for.
TARGETS = ("x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu", "aarch64-apple-darwin")


def packages():
    by_id, seen = {}, set()
    for target in TARGETS:
        meta = json.loads(
            subprocess.run(
                ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target],
                check=True,
                capture_output=True,
            ).stdout
        )
        by_id.update({p["id"]: p for p in meta["packages"]})
        nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
        todo = [meta["resolve"]["root"]]
        while todo:
            node = nodes[todo.pop()]
            for dep in node["deps"]:
                normal = any(k["kind"] is None for k in dep["dep_kinds"])
                if normal and dep["pkg"] not in seen:
                    seen.add(dep["pkg"])
                    todo.append(dep["pkg"])
    return sorted(
        (by_id[i] for i in seen), key=lambda p: (p["name"].lower(), p["version"])
    )


def texts(package):
    """The package's licence files: (name, text), text with LF line ends."""
    folder = os.path.dirname(package["manifest_path"])
    found = []
    for name in sorted(os.listdir(folder), key=str.lower):
        path = os.path.join(folder, name)
        if name.lower().startswith(PREFIXES) and os.path.isfile(path):
            with open(path, encoding="utf-8", errors="replace") as f:
                text = f.read().replace("\r\n", "\n").replace("\r", "\n").strip("\n")
            found.append((name, text))
    return found


def notices():
    groups = {}  # text -> crates
    bare = []  # crates whose package has no licence file
    crates = packages()
    for p in crates:
        label = f'{p["name"]} {p["version"]} ({p.get("license") or "no licence given"})'
        files = texts(p)
        if not files:
            bare.append(label)
        for _, text in files:
            groups.setdefault(text, []).append(label)
    out = [
        "Third-party notices",
        "",
        "ApduStudio's programs are built with the crates below. Their licences follow, as their",
        "packages give them; each text is followed by the crates it comes with.",
        "",
        "Crates: " + str(len(crates)),
        "",
    ]
    out += ["  " + f'{p["name"]} {p["version"]}: {p.get("license") or "no licence given"}' for p in crates]
    if bare:
        out += ["", "These crates' packages hold no licence file; their licence is the one named:", ""]
        out += ["  " + b for b in bare]
    for text, labels in sorted(groups.items(), key=lambda g: (g[1][0].lower(), g[0])):
        out += ["", "=" * 78, "", "For: " + ", ".join(labels), "", text]
    return "\n".join(out) + "\n"


def main():
    text = notices()
    if "--check" in sys.argv[1:]:
        try:
            with open(OUT, encoding="utf-8", newline="") as f:
                current = f.read().replace("\r\n", "\n")
        except FileNotFoundError:
            current = ""
        if current != text:
            print(f"{OUT} isn't up to date: run .github/scripts/third-party-notices.py", file=sys.stderr)
            return 1
        print(f"{OUT} is up to date")
        return 0
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    print(f"{OUT} written")
    return 0


if __name__ == "__main__":
    sys.exit(main())
