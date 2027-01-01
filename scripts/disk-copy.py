#!/usr/bin/env python3
"""Everything that is on a USB disk at Flyback, copied to this computer and back, with proof that it is the same: before a disk is formatted.

    scripts/disk-copy.py fetch ADDRESS /usb/NAME FOLDER    from the disk into FOLDER, which must not exist yet
    scripts/disk-copy.py check ADDRESS /usb/NAME FOLDER    reads the disk again and compares it with FOLDER; changes nothing
    scripts/disk-copy.py back ADDRESS /usb/NAME FOLDER     from FOLDER to the disk, which must be empty

Options before that: -i KEY, -p PORT, -F CONFIG, -o OPTION as for ssh. This computer has to be paired with Flyback already.

FOLDER has `files` (what was on the disk) and `sums.txt` (SHA-256 and size of each). Everything is read from the disk a second time, and the lists must
be the same in both directions: no file is missing, none is different, none is there that shouldn't be. The mark of Flyback's home, beam-home.txt, goes back
last, when all the others have been compared: until then the disk is nobody's home. What the Raspberry Pi starts from isn't written back: `bootdisk` does
that. End the games that are open first: what is saved meanwhile
makes a difference. The exit status is 0 only if everything is the same.
"""
import argparse
import hashlib
import pathlib
import shutil
import subprocess
import sys
import time

MARK = "beam-home.txt"


def is_system(name):
    """What the Raspberry Pi starts from. Flyback lets nobody write such a file from outside; the same rule is in crates/files/src/name.rs."""
    stem, _, ending = name.lower().rpartition(".")
    return name.lower() in ("system/beam-a.cfg", "system/beam-b.cfg") or "/" not in name and (ending in ("elf", "dat", "dtb", "cfg") or ending == "img" and stem.startswith("kernel") or name.lower() in ("config.txt", "tryboot.txt", "cmdline.txt", "bootcode.bin", "update.pub"))


class Failed(Exception):
    pass


def quoted(path):
    """As sftp reads a word: also none of the signs that stand for other names."""
    return '"' + "".join("\\" + c if c in '\\"*?[]' else c for c in str(path)) + '"'


class Flyback:
    def __init__(self, options):
        self.address = options.address
        self.words = ["-F", options.F] if options.F else []
        self.words += [w for o in ("BatchMode=yes", "ConnectTimeout=10", *options.o) for w in ("-o", o)]
        self.words += ["-i", options.i] if options.i else []
        self.words += ["-o", f"Port={options.p}"] if options.p else []

    def sftp(self, *lines):
        done = subprocess.run(["sftp", "-q", *self.words, "-b", "-", self.address], input="".join(f"{line}\n" for line in lines).encode(), stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        if done.returncode:
            raise Failed(f"sftp: {done.stderr.decode(errors='replace').strip()[-600:] or f'exit {done.returncode}'}")
        return done.stdout.decode(errors="replace")

    def says(self, command):
        done = subprocess.run(["ssh", *self.words, self.address, command], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        return done.returncode, done.stdout.decode(errors="replace").strip()

    def names(self, folder):
        """What is in a folder of Flyback."""
        lines = self.sftp(f"ls -1a {quoted(folder)}").splitlines()
        names = [line.rstrip("/").rsplit("/", 1)[-1] for line in lines if not line.startswith("sftp>")]
        return [n for n in names if n not in (".", "..", "")]


def contents(folder):
    """All files with their sums and sizes, and all folders, also the empty ones."""
    files, folders = {}, set()
    for path in sorted(folder.rglob("*")):
        name = path.relative_to(folder).as_posix()
        if path.is_symlink():
            raise Failed(f"{path} is a link")
        if path.is_dir():
            folders.add(name)
        else:
            with path.open("rb") as f:
                files[name] = (hashlib.file_digest(f, "sha256").hexdigest(), path.stat().st_size)
    return files, folders


def compare(a, b, first, second):
    """Both directions."""
    wrong = []
    for i, what in enumerate(("file", "folder")):
        wrong += [f"{what} only {first}: {n}" for n in sorted(set(a[i]) - set(b[i]))]
        wrong += [f"{what} only {second}: {n}" for n in sorted(set(b[i]) - set(a[i]))]
    wrong += [f"different: {n}, {a[0][n][1]} bytes {first} and {b[0][n][1]} {second}" for n in sorted(set(a[0]) & set(b[0])) if a[0][n] != b[0][n]]
    if wrong:
        more = f"\n  and {len(wrong) - 30} more" if len(wrong) > 30 else ""
        raise Failed("NOT the same:\n  " + "\n  ".join(wrong[:30]) + more)


def told(what, files, begun):
    size, seconds = sum(s for _, s in files.values()), time.monotonic() - begun
    print(f"{what}: {len(files)} files, {size / 1e6:.1f} MB, {seconds:.0f} s, {size / 1e6 / max(seconds, 0.01):.1f} MB/s", flush=True)


def written(sums):
    return "".join(f"{digest} {size} {name}\n" for name, (digest, size) in sorted(sums[0].items())) + "".join(f"folder - {name}\n" for name in sorted(sums[1]))


def noted(folder):
    """What sums.txt says; the files here have to be like that still."""
    files, folders = {}, set()
    try:
        lines = (folder / "sums.txt").read_text().splitlines()
    except OSError:
        raise Failed(f"{folder} has no sums.txt: it isn't a finished copy") from None
    for line in lines:
        digest, size, name = line.split(" ", 2)
        if digest == "folder":
            folders.add(name)
        else:
            files[name] = (digest, int(size))
    compare((files, folders), contents(folder / "files"), "in sums.txt", "in the copy here")
    return files, folders


def read(flyback, disk, to):
    """All of the disk into a new folder, and what that is."""
    begun = time.monotonic()
    flyback.sftp(f"get -R {quoted(disk)} {quoted(to)}")
    # One without anything on it doesn't make a folder everywhere.
    to.mkdir(exist_ok=True)
    found = contents(to)
    told("read", found[0], begun)
    return found


def again(flyback, disk, folder, sums, without=()):
    """Reads the disk once more, and compares. What was read is not kept."""
    to = folder / "again"
    if to.exists():
        shutil.rmtree(to)
    try:
        found = read(flyback, disk, to)
        compare(({n: s for n, s in sums[0].items() if n not in without}, sums[1]), found, "here", "on the disk")
    finally:
        shutil.rmtree(to, ignore_errors=True)


def fetch(flyback, disk, folder):
    folder.mkdir(parents=True)
    # Images of hard disks are known by their place, which a copy doesn't have: Flyback writes down which is which.
    code, said = flyback.says("home note")
    print(said)
    if code:
        raise Failed("Flyback couldn't write down its hard disks")
    sums = read(flyback, disk, folder / "files")
    if not sums[0]:
        raise Failed(f"there is nothing on {disk}")
    again(flyback, disk, folder, sums)
    (folder / "sums.txt").write_text(written(sums))
    noted(folder)
    print(f"{folder} has everything that is on {disk}, compared in both directions")


def check(flyback, disk, folder):
    again(flyback, disk, folder, noted(folder))
    print(f"{disk} and {folder} are the same, in both directions")


def back(flyback, disk, folder):
    sums = noted(folder)
    if there := flyback.names(disk):
        raise Failed(f"{disk} isn't empty: {', '.join(there[:5])}")
    begun, system = time.monotonic(), [n for n in sums[0] if is_system(n)]
    left = {MARK, *system}
    for path in sorted((folder / "files").iterdir()):
        if path.name not in left:
            flyback.sftp(f"put {'-R ' if path.is_dir() else ''}{quoted(path)} {quoted(disk + '/' + path.name if path.is_file() else disk + '/')}")
    # Flyback's settings, which it brings itself.
    for name in system:
        if "/" in name:
            flyback.sftp(f"rm {quoted(f'{disk}/{name}')}")
    told("written", {n: s for n, s in sums[0].items() if n not in left}, begun)
    again(flyback, disk, folder, sums, without=left)
    if MARK in sums[0]:
        flyback.sftp(f"put {quoted(folder / 'files' / MARK)} {quoted(f'{disk}/{MARK}')}")
        one = folder / "again.txt"
        try:
            flyback.sftp(f"get {quoted(f'{disk}/{MARK}')} {quoted(one)}")
            if one.read_bytes() != (folder / "files" / MARK).read_bytes():
                raise Failed(f"{MARK} is different on the disk")
        finally:
            one.unlink(missing_ok=True)
        print(f"{disk} is marked as a home of Flyback again: home set {disk} takes it")
    but = f", but the system ({len(system)} files): bootdisk writes that, to {disk} or the small partition beside it" if system else ""
    print(f"{disk} has everything that is in {folder}, compared in both directions{but}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("-i", metavar="KEY")
    parser.add_argument("-p", metavar="PORT", type=int)
    parser.add_argument("-F", metavar="CONFIG")
    parser.add_argument("-o", metavar="OPTION", action="append", default=[])
    parser.add_argument("command", choices=("fetch", "check", "back"))
    parser.add_argument("address")
    parser.add_argument("disk")
    parser.add_argument("folder", type=pathlib.Path)
    options = parser.parse_args()
    disk = options.disk.rstrip("/")
    if not disk.startswith("/usb/") or disk.count("/") != 2:
        parser.error("the disk is /usb/NAME")
    if options.command == "fetch" and options.folder.exists():
        parser.error(f"{options.folder} is there already: nothing is overwritten")
    try:
        {"fetch": fetch, "check": check, "back": back}[options.command](Flyback(options), disk, options.folder.absolute())
    except Failed as why:
        sys.exit(f"disk-copy: {why}")


if __name__ == "__main__":
    main()
