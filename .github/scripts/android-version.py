#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# Copyright 2026 Ialto
"""ApduStudio for Android's version, from its release tag (android/RELEASING.md).

The app has its own tags, apart from the desktop's vX.Y.Z: android-vX.Y.Z for a release,
android-vX.Y.Z-beta.N for a test build before it, N from 1 to 98. The versionName is the tag
without "android-v"; the versionCode is X*1000000 + Y*10000 + Z*100 + N, with N = 99 for the
release, so each beta comes before its release and every build after the one before it:

>>> version("android-v1.0.0-beta.1")
('1.0.0-beta.1', 1000001)
>>> version("android-v1.0.0-beta.98")
('1.0.0-beta.98', 1000098)
>>> version("android-v1.0.0")
('1.0.0', 1000099)
>>> version("android-v1.2.3")
('1.2.3', 1020399)
>>> version("android-v2099.99.99")
('2099.99.99', 2099999999)

Google Play takes codes up to 2100000000, and Y and Z have two digits each:

>>> version("android-v2100.0.0")
Traceback (most recent call last):
...
ValueError: android-v2100.0.0: X goes up to 2099, as Google Play takes versionCodes up to 2100000000
>>> version("android-v1.100.0")
Traceback (most recent call last):
...
ValueError: android-v1.100.0: Y and Z go up to 99 (two digits each in the versionCode)
>>> version("android-v1.0.0-beta.99")
Traceback (most recent call last):
...
ValueError: android-v1.0.0-beta.99: N goes from 1 to 98 (99 is the release's)
>>> version("android-v1.0.0-beta.0")
Traceback (most recent call last):
...
ValueError: android-v1.0.0-beta.0: N goes from 1 to 98 (99 is the release's)

The desktop's tags, and anything else, are refused:

>>> version("v1.4.0")
Traceback (most recent call last):
...
ValueError: v1.4.0: not an app tag; write android-vX.Y.Z, or android-vX.Y.Z-beta.N for a test build
>>> version("android-v1.0")
Traceback (most recent call last):
...
ValueError: android-v1.0: not an app tag; write android-vX.Y.Z, or android-vX.Y.Z-beta.N for a test build
>>> version("android-v01.0.0")
Traceback (most recent call last):
...
ValueError: android-v01.0.0: not an app tag; write android-vX.Y.Z, or android-vX.Y.Z-beta.N for a test build
>>> version("android-v1\u0661.0.0")
Traceback (most recent call last):
...
ValueError: android-v1\u0661.0.0: not an app tag; write android-vX.Y.Z, or android-vX.Y.Z-beta.N for a test build

Run with a tag, it prints the name and the code; with --github-output, it writes them as the
step's outputs `name` and `code` too. With no argument, it runs the examples above.
"""

import os
import re
import sys

# [0-9], not \d, which takes other scripts' digits too.
TAG = re.compile(r"android-v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-beta\.(0|[1-9][0-9]*))?")


def version(tag):
    """The versionName and the versionCode of the build the tag names."""
    match = TAG.fullmatch(tag)
    if not match:
        raise ValueError(f"{tag}: not an app tag; write android-vX.Y.Z, or android-vX.Y.Z-beta.N for a test build")
    x, y, z = (int(part) for part in match.group(1, 2, 3))
    beta = match.group(4)
    if x > 2099:
        raise ValueError(f"{tag}: X goes up to 2099, as Google Play takes versionCodes up to 2100000000")
    if y > 99 or z > 99:
        raise ValueError(f"{tag}: Y and Z go up to 99 (two digits each in the versionCode)")
    if beta is not None and not 1 <= int(beta) <= 98:
        raise ValueError(f"{tag}: N goes from 1 to 98 (99 is the release's)")
    n = 99 if beta is None else int(beta)
    return tag.removeprefix("android-v"), x * 1_000_000 + y * 10_000 + z * 100 + n


def main(args):
    if not args:
        import doctest

        failures, tried = doctest.testmod()
        print(f"{tried - failures} of {tried} examples passed")
        return 1 if failures else 0
    try:
        name, code = version(args[0])
    except ValueError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    print(f"versionName {name}, versionCode {code}")
    if "--github-output" in args[1:]:
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
            out.write(f"name={name}\ncode={code}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
