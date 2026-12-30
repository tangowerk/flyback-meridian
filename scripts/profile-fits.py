#!/usr/bin/env python3
"""How much of a profile still fits what has just been built with it: the kernel (scripts/build.sh calls it), or the apps that have one (scripts/apps.sh).

    profile-fits.py PROFILE SAID PROGRAM...          SAID: what the compiler said. Everything in it that isn't about the profile is passed on.
    profile-fits.py --note PROFILE SAID PROGRAM...   writes down how many functions of a fresh profile are in the programs, and how many fit, to compare with later

A function that has changed is reported by the compiler. One that has another name now, or is gone, is not: there are fewer names of the profile in the
programs then than there were when it was made. Never an error: such functions are compiled as without a profile."""
import pathlib
import re
import subprocess
import sys

FEW = 90  # Percent of those that fitted when it was made. Below that it says so.
BIN = next(pathlib.Path(subprocess.run(["rustc", "--print", "sysroot"], capture_output=True, text=True, check=True).stdout.strip()).glob("lib/rustlib/*/bin/llvm-nm")).parent


def lines(tool, *args):
    return subprocess.run([BIN / tool, *map(str, args)], capture_output=True, text=True, check=True).stdout.splitlines()


note = sys.argv[1] == "--note"
profile, said, *programs = map(pathlib.Path, sys.argv[1 + note:])
changed, others = set(), []
for part in re.split(r"\n\n+", said.read_text(errors="replace")):
    if found := re.search(r"\(hash mismatch\) (\S+)", part):
        changed.add(found[1])
    elif part.strip() and not re.fullmatch(r"\s*\S*warning\S*: `[^`]*` \([^)]*\) generated \d+ warnings?.*", part):
        others.append(part.rstrip())
if others:
    print("\n\n".join(others), file=sys.stderr)
if not profile.exists() or not (BIN / "llvm-profdata").exists():
    sys.exit()


def crates(names):
    """The names of the crates that functions are from, with what makes them unique. The first one in a name: another one at the end only says which crate had
    a function of `core` made for its types, and in another program that may be another crate."""
    found = (re.search(r"Cs([0-9A-Za-z]+)_(\d+)", name) for name in names)
    return {(m[1], m.string[m.end():m.end() + int(m[2])]) for m in found if m}


names = {line.strip().removesuffix(":").split(";")[-1] for line in lines("llvm-profdata", "show", "--all-functions", profile) if re.fullmatch(r"  \S+:", line)}
there = {re.sub(r"\.llvm\.\d+$", "", line.split()[-1]) for program in programs for line in lines("llvm-nm", "--defined-only", program)}
present = len(names & there)
about = profile.parent / "made-by.txt"
if note:
    if lost := {name for _, name in crates(names) - crates(there)} - {"luneo_beam_emu_check"}:
        sys.exit(f"the profile has functions of {', '.join(sorted(lost))} that nothing has that was built with it: were names made differently?")
    before = present
    about.write_text(f"{about.read_text().splitlines()[0]}\n{present} of its {len(names)} functions are in what is built with it by name\n")
else:
    before = int(about.read_text().splitlines()[1].split()[0])
fit = max(len(names) - len(changed & names) - max(before - present, 0), 0)
if note:
    with about.open("a") as f:
        f.write(f"{fit} of them fit\n")
first = about.read_text().splitlines()[2:]
first = int(first[0].split()[0]) if first else len(names)
print(f"profile {profile.stem}: {fit} of {len(names)} functions fit" + "".join(f", not {n}" for n in sorted(changed & names)[:5]))
if fit * 100 < first * FEW:
    print("warning: much has changed since the profile was made, so what it is for is slower than it could be: scripts/profile.sh", file=sys.stderr)
