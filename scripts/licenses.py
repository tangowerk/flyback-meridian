#!/usr/bin/env python3
"""Writes the licenses of all that is in the kernel to a file: licenses.py FILE. Fails if a crate has none that fits the GPL, or brings no text."""
import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
# Licenses that may be part of a program under GPL-3.0.
FIT = {"MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "0BSD", "ISC", "Zlib", "Unlicense", "CC0-1.0", "Unicode-3.0", "MIT-0", "GPL-3.0-only"}
RULE = "=" * 78
# For what is under it but brings no text of its own.
MIT = """MIT License

Copyright (c) {}

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to
deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or
sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE."""


def packages():
    """All crates of the kernel that aren't ours."""
    run = subprocess.run(["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", "aarch64-unknown-none",
                          "--manifest-path", ROOT / "crates/kernel/Cargo.toml"], check=True, stdout=subprocess.PIPE)
    data = json.loads(run.stdout)
    used = {node["id"] for node in data["resolve"]["nodes"]}
    return sorted((p for p in data["packages"] if p["id"] in used and p["license"] != "GPL-3.0-only"), key=lambda p: (p["name"], p["version"]))


def texts(package):
    """The license files; of several to choose from only the MIT one."""
    folder = pathlib.Path(package["manifest_path"]).parent
    files = sorted(f for f in folder.iterdir() if f.is_file() and re.match(r"(?i)(licen[cs]e|copying|unlicense|notice)", f.name))
    expression = package["license"] or ""
    names = set(re.findall(r"[\w.-]+", expression)) - {"OR", "AND", "WITH"}
    if not names or names - FIT:
        sys.exit(f"{package['name']}: license {expression!r} isn't known to fit")
    if "AND" not in expression and "MIT" in names and (mit := [f for f in files if "MIT" in f.name.upper()]):
        files = mit
    if not files and "MIT" in names and "AND" not in expression:
        # Without names the project itself is named.
        return MIT.format(", ".join(re.sub(r"\s*<.*?>", "", a) for a in package["authors"]) or f"the authors of {package['name']}, {package['repository']}")
    if not files and names <= {"0BSD", "MIT-0", "CC0-1.0", "Unlicense"}:
        return "No text comes with it, and its license asks for none to be passed on."
    if not files:
        sys.exit(f"{package['name']}: no text of its license {expression}")
    return "\n\n".join(f.read_text(encoding="utf-8", errors="replace").strip() for f in files)


def main():
    rust = {"name": "core, alloc, compiler_builtins", "version": "of the Rust compiler", "license": "MIT OR Apache-2.0", "repository": "https://github.com/rust-lang/rust"}
    parts = {MIT.format("The Rust Project Contributors"): [rust]}
    for package in packages():
        parts.setdefault(texts(package), []).append(package)
    out = ["luneo-beam is free software under the GNU General Public License, version 3: gpl-3.0.txt.", "It comes without any warranty.",
           "Its source, for every release: https://github.com/tangowerk/luneo-beam", "", (ROOT / "docs/third-party.md").read_text().strip()]
    for text, those in parts.items():
        out += ["", RULE, *(f"{p['name']} {p['version']} ({p['license']}){' ' + p['repository'] if p['repository'] else ''}" for p in those), RULE, "", text]
    # Not a crate, but a part of the kernel (docs/third-party.md).
    out += ["", RULE, "SeaBIOS 1.17.0 (LGPL-3.0-only) https://www.seabios.org", RULE, "", (ROOT / "crates/pc/bios/COPYING.LESSER").read_text().strip("\n")]
    pathlib.Path(sys.argv[1]).write_text("\n".join(out) + "\n")
    print(f"{sum(map(len, parts.values()))} crates, {len(parts)} texts")


main()
