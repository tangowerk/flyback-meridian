#!/usr/bin/env python3
"""Whether a showcase.zip may go beside a release: scripts/showcase-check.py ZIP TAG

It has what scripts/showcase.sh puts in and nothing else, with the notice of the Fluid SoundFont, whose licence asks for it, and its app runs with
the kernel of that release: the reader in crates/app is asked, which has to be the one of the tag."""
import pathlib
import subprocess
import sys
import tempfile
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
FILES = {f"showcase/{name}" for name in ("LICENSE.txt", "NOTICE-Fluid.txt", "README.txt", "meridian.app")}
NOTICE = ("Frank Wen", "Permission is hereby granted, free of charge", "The above copyright notice and this permission notice shall be", 'THE SOFTWARE IS PROVIDED "AS IS"')


def check(path, tag):
    if subprocess.run(["git", "rev-parse", "--quiet", "--verify", f"{tag}^{{commit}}"], cwd=ROOT, stdout=subprocess.DEVNULL).returncode:
        return f"there is no {tag} here"
    if subprocess.run(["git", "diff", "--quiet", tag, "--", "crates/app/src"], cwd=ROOT).returncode:
        return f"crates/app isn't the one of {tag}: check that out, make the package anew there and try again"
    try:
        with zipfile.ZipFile(path) as package:
            names = package.namelist()
            if sorted(names) != sorted(FILES):
                return f"it has {', '.join(sorted(names))}, and not {', '.join(sorted(FILES))}"
            files = {name.partition("/")[2]: package.read(name) for name in names}
    except (OSError, zipfile.BadZipFile) as e:
        return str(e)
    notice = files["NOTICE-Fluid.txt"].decode(errors="replace")
    if missing := [words for words in NOTICE if words not in notice]:
        return f"NOTICE-Fluid.txt isn't the whole notice of the Fluid SoundFont: no {missing[0]!r}"
    if files["LICENSE.txt"] != (ROOT / "LICENSE").read_bytes():
        return "LICENSE.txt isn't the licence of this repository"
    with tempfile.NamedTemporaryFile(suffix=".app") as app:
        app.write(files["meridian.app"])
        app.flush()
        said = subprocess.run(["cargo", "run", "--quiet", "--release", "--package", "flyback-package", "--example", "check", app.name], cwd=ROOT, capture_output=True, text=True)
    if said.returncode:
        return f"meridian.app: {said.stderr.strip()}"
    if not said.stdout.startswith("MERIDIAN "):
        return f"meridian.app is another app: {said.stdout.strip()}"
    print(f"{path}: {said.stdout.strip()}, fits {tag}")
    return None


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    if wrong := check(*sys.argv[1:]):
        sys.exit(f"{sys.argv[1]}: {wrong}")
