#!/usr/bin/env python3
"""How much of the profile in crates/kernel/profile still fits the kernel that has just been built (scripts/build.sh calls it).

    profile-fits.py KERNEL.elf SAID        SAID: what the compiler said. Everything in it that isn't about the profile is passed on.
    profile-fits.py KERNEL.elf SAID note   writes down how many functions of a fresh profile are in the kernel, to compare with later

A function that has changed is reported by the compiler. One that has another name now, or is gone, is not: there are fewer names of the profile in the
kernel then than there were when it was made. Never an error: such functions are compiled as without a profile."""
import pathlib
import re
import subprocess
import sys

FEW = 90  # Percent. Below that it says so.
HERE = pathlib.Path(__file__).resolve().parent.parent / "crates/kernel/profile"
BIN = next(pathlib.Path(subprocess.run(["rustc", "--print", "sysroot"], capture_output=True, text=True, check=True).stdout.strip()).glob("lib/rustlib/*/bin/llvm-nm")).parent


def lines(tool, *args):
    return subprocess.run([BIN / tool, *map(str, args)], capture_output=True, text=True, check=True).stdout.splitlines()


kernel, said = sys.argv[1:3]
changed, others = set(), []
for part in re.split(r"\n\n+", pathlib.Path(said).read_text(errors="replace")):
    if found := re.search(r"\(hash mismatch\) (\S+)", part):
        changed.add(found[1])
    elif part.strip() and not re.fullmatch(r"\s*\S*warning\S*: `[^`]*` \([^)]*\) generated \d+ warnings?.*", part):
        others.append(part.rstrip())
if others:
    print("\n\n".join(others), file=sys.stderr)
if not (HERE / "kernel.profdata").exists() or not (BIN / "llvm-profdata").exists():
    sys.exit()
def crates(names):
    """The names of the crates in names of functions, with what makes them unique."""
    return {(m[1], name[m.end():m.end() + int(m[2])]) for name in names for m in re.finditer(r"Cs([0-9A-Za-z]+)_(\d+)", name)}


names = {line.strip().removesuffix(":").split(";")[-1] for line in lines("llvm-profdata", "show", "--all-functions", HERE / "kernel.profdata") if re.fullmatch(r"  \S+:", line)}
there = {re.sub(r"\.llvm\.\d+$", "", line.split()[-1]) for line in lines("llvm-nm", "--defined-only", kernel)}
present = len(names & there)
about = HERE / "made-by.txt"
if sys.argv[3:]:
    if lost := {name for _, name in crates(names) - crates(there)} - {"luneo_beam_emu_check"}:
        sys.exit(f"the profile has functions of {', '.join(sorted(lost))} that no kernel has: were names made differently?")
    about.write_text(f"{about.read_text().splitlines()[0]}\n{present} of its {len(names)} functions are in the kernel by name\n")
before = int(about.read_text().splitlines()[1].split()[0])
fit = max(len(names) - len(changed & names) - max(before - present, 0), 0)
print(f"profile: {fit} of {len(names)} functions fit" + "".join(f", not {n}" for n in sorted(changed & names)[:5]))
if fit * 100 < len(names) * FEW:
    print("warning: much has changed since the profile was made, so this kernel is slower than it could be: scripts/profile.sh", file=sys.stderr)
