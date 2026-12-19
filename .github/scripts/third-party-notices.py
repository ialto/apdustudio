#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# Copyright 2026 Ialto
"""Writes THIRD-PARTY-NOTICES.txt: the licences of the crates built into ApduStudio's programs,
as their packages give them (LICENSE*, LICENCE*, COPYING*, NOTICE*, and those a package keeps
in a folder of its own: the fonts egui embeds, QuickJS's), which the release archives ship
beside the programs. A crate under MIT whose package holds no licence file gets MIT's text,
with the authors its Cargo.toml names. From the repository's root, after `cargo fetch`:

    .github/scripts/third-party-notices.py           writes the file
    .github/scripts/third-party-notices.py --check   fails if the file isn't up to date

The crates are those built into the programs for each system released for, as `cargo tree` lists
its normal dependencies: not those of the tests or of build scripts. Identical texts are written
once, with the crates they cover.
"""

import json
import os
import subprocess
import sys

OUT = "THIRD-PARTY-NOTICES.txt"
PREFIXES = ("license", "licence", "copying", "notice")

# Licence files a package keeps in a folder of its own, for what it builds into the programs.
EXTRA = {
    # The fonts egui embeds as its defaults (the default_fonts feature).
    "epaint_default_fonts": (
        "fonts/Hack-Regular.txt",
        "fonts/OFL.txt",
        "fonts/UFL.txt",
        "fonts/emoji-icon-font-mit-license.txt",
    ),
    # QuickJS, the JavaScript engine compiled into the programs.
    "rquickjs-sys": ("quickjs/LICENSE",),
}

MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""


# The systems the releases are built for.
TARGETS = ("x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu", "aarch64-apple-darwin")


def cargo(*args):
    return subprocess.run(["cargo", *args], check=True, capture_output=True).stdout.decode("utf-8")


def packages():
    """The crates built for each system, as `cargo tree` lists its normal dependencies.

    Not `cargo metadata`'s resolve: it also names the optional dependencies that a feature only
    mentions (`dep?/feature`), which nothing builds.
    """
    meta = json.loads(cargo("metadata", "--format-version", "1", "--locked"))
    root = meta["resolve"]["root"]
    by_key = {(p["name"], p["version"]): p for p in meta["packages"] if p["id"] != root}
    found = {}
    for target in TARGETS:
        tree = cargo("tree", "--locked", "-e", "normal", "--target", target, "--prefix", "none", "--format", "{p}")
        for line in tree.splitlines():
            if not line.strip():
                continue
            name, version = line.split()[:2]
            key = (name, version.removeprefix("v"))
            if key in by_key:
                found[key] = by_key[key]
            elif not any(p["id"] == root and p["name"] == name for p in meta["packages"]):
                sys.exit(f"cargo tree names {name} {version}, which cargo metadata doesn't")
    return sorted(found.values(), key=lambda p: (p["name"].lower(), p["version"]))


def read(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        return f.read().replace("\r\n", "\n").replace("\r", "\n").strip("\n")


def texts(package):
    """The package's licence files: (name, text), text with LF line ends."""
    folder = os.path.dirname(package["manifest_path"])
    found = []
    for name in sorted(os.listdir(folder), key=str.lower):
        path = os.path.join(folder, name)
        if name.lower().startswith(PREFIXES) and os.path.isfile(path):
            found.append((name, read(path)))
    for name in EXTRA.get(package["name"], ()):
        found.append((name, read(os.path.join(folder, *name.split("/")))))
    return found


def choices(package):
    """The licences a crate is offered under, one of which it is used under: ["MIT", "Apache-2.0"]
    for "MIT OR Apache-2.0". Empty for an expression that combines licences with AND."""
    named = package.get("license") or ""
    if " AND " in named:
        return []
    return [c.strip("() ") for c in named.split(" OR ")]


def mit(package):
    """MIT's text for a crate whose package holds no licence file, with its authors' names."""
    authors = [a.split("<")[0].strip() for a in package.get("authors") or []]
    holders = ", ".join(a for a in authors if a) or "its authors"
    how = "as" if package.get("license") == "MIT" else "one of the licences"
    head = f"MIT License, {how} {package['name']}'s Cargo.toml gives it (its package holds no licence file)"
    return f"{head}\n\nCopyright (c) {holders}\n\n{MIT}"


def is_apache(text):
    return text.lstrip().startswith("Apache License") and "Version 2.0, January 2004" in text[:300]


def notices():
    groups = {}  # text -> crates
    bare = []  # crates whose package has no licence file
    apache = []  # those of them under Apache-2.0, not MIT: Apache-2.0's text covers them
    crates = packages()
    for p in crates:
        label = f'{p["name"]} {p["version"]} ({p.get("license") or "no licence given"})'
        files = texts(p)
        if not files:
            bare.append(label)
            if "MIT" in choices(p):
                files = [("", mit(p))]
            elif "Apache-2.0" in choices(p):
                apache.append(label)
        for _, text in files:
            groups.setdefault(text, []).append(label)
    if apache:
        # The text as the first crate that ships it gives it.
        text = next((t for t, labels in sorted(groups.items(), key=lambda g: g[1][0].lower()) if is_apache(t)), None)
        if text is None:
            sys.exit("no package gives Apache-2.0's text for " + ", ".join(apache))
        groups[text] += apache
    out = [
        "Third-party notices",
        "",
        "ApduStudio's programs are built with the crates below. Their licences follow, as their",
        "packages give them; each text is followed by the crates it comes with. A crate offered",
        "under a choice of licences is used under MIT or Apache-2.0 when one of them is offered,",
        "else under the first one named.",
        "",
        "Crates: " + str(len(crates)),
        "",
    ]
    out += ["  " + f'{p["name"]} {p["version"]}: {p.get("license") or "no licence given"}' for p in crates]
    if bare:
        out += [
            "",
            "These crates' packages hold no licence file; their licence is the one named. MIT's text,",
            "with their authors, follows for those offered under MIT; Apache-2.0's, for those under",
            "Apache-2.0 and not MIT:",
            "",
        ]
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
