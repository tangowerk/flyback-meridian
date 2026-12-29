#!/usr/bin/env python3
"""exFAT against Linux itself: this computer's kernel runs in QEMU with an image as its disk, writes files there, crates/files reads and changes
them, and Linux reads all of it again. Needs no root. Not for CI: it wants qemu-system-x86_64, exfatprogs, a static libc and the exfat module."""

import os
import pathlib
import platform
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent

INIT = r"""
#define _GNU_SOURCE
#include <dirent.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/reboot.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>
#define TRY(x) do { if ((x) < 0) { perror(#x); fflush(stdout); sync(); reboot(RB_POWER_OFF); } } while (0)
static unsigned char data[1 << 20];
static void put(const char *path, size_t n) {
    int f = open(path, O_CREAT | O_WRONLY | O_TRUNC, 0644); TRY(f);
    for (size_t at = 0; at < n; at += sizeof data) TRY(write(f, data, n - at < sizeof data ? n - at : sizeof data));
    close(f);
}
static int by_name(const struct dirent **a, const struct dirent **b) { return strcmp((*a)->d_name, (*b)->d_name); }
static void sums(const char *folder) {
    struct dirent **all; int n = scandir(folder, &all, 0, by_name); TRY(n);
    for (int i = 0; i < n; i++) {
        if (!strcmp(all[i]->d_name, ".") || !strcmp(all[i]->d_name, "..")) continue;
        char path[2000]; snprintf(path, sizeof path, "%s/%s", folder, all[i]->d_name);
        struct stat s; TRY(stat(path, &s));
        if (S_ISDIR(s.st_mode)) { printf("SUM %s/\n", path + 4); sums(path); continue; }
        uint64_t h = 0xCBF29CE484222325ull; int f = open(path, O_RDONLY); TRY(f); ssize_t got;
        while ((got = read(f, data, sizeof data)) > 0) for (ssize_t k = 0; k < got; k++) h = (h ^ data[k]) * 0x100000001B3ull;
        TRY(got); close(f);
        printf("SUM %s %lld %lld %016llx\n", path + 4, (long long)s.st_size, (long long)s.st_mtime, (unsigned long long)h);
    }
}
int main(int argc, char **argv) {
    mkdir("/dev", 0755); mount("dev", "/dev", "devtmpfs", 0, 0);
    int c = open("/dev/ttyS0", O_RDWR); dup2(c, 0); dup2(c, 1); dup2(c, 2);
    int m = open("/exfat.ko", O_RDONLY); TRY(syscall(SYS_finit_module, m, "", 0));
    mkdir("/mnt", 0755); TRY(mount("/dev/vda", "/mnt", "exfat", 0, "iocharset=utf8"));
    int writes = 0;
    for (int i = 0; i < argc; i++) writes |= !strcmp(argv[i], "write");
    if (writes) {
        for (size_t i = 0; i < sizeof data; i++) data[i] = i * 13 + (i >> 8) + (i >> 16);
        char path[2000];
        TRY(mkdir("/mnt/linux", 0755)); TRY(mkdir("/mnt/linux/many", 0755)); TRY(mkdir("/mnt/linux/deep", 0755)); TRY(mkdir("/mnt/linux/deep/er", 0755));
        for (int i = 0; i < 300; i++) { snprintf(path, sizeof path, "/mnt/linux/many/file %d", i); put(path, i * 131); }
        for (int i = 0; i < 300; i += 7) { snprintf(path, sizeof path, "/mnt/linux/deep/er/Übermäßig lange Namen sind kein Problem, auch nicht für Nummer %d, die noch länger ist.txt", i); put(path, i * 1000); }
        put("/mnt/linux/grows", 1000000); put("/mnt/linux/in the way", 5000000); put("/mnt/linux/shrinks", 9000000);
        // Pieces all over the disk: two files that grow in turns.
        int a = open("/mnt/linux/a", O_CREAT | O_WRONLY, 0644), b = open("/mnt/linux/b", O_CREAT | O_WRONLY, 0644);
        for (int i = 0; i < 60; i++) { TRY(write(a, data + i, 70000)); fsync(a); TRY(write(b, data + 2 * i, 50000)); fsync(b); }
        close(a); close(b);
        int s = open("/mnt/linux/sparse", O_CREAT | O_RDWR, 0644); TRY(s); TRY(ftruncate(s, 6000000)); TRY(pwrite(s, "begin", 5, 0)); close(s);
    }
    printf("\n"); sums("/mnt"); TRY(umount("/mnt"));
    printf("DONE\n"); fflush(stdout); tcdrain(1); sync(); reboot(RB_POWER_OFF);
}
"""


def main():
    release = platform.release()
    modules = pathlib.Path("/usr/lib/modules") / release
    work = pathlib.Path(tempfile.mkdtemp(prefix="exfat-linux-"))
    try:
        files = work / "root"
        files.mkdir()
        (work / "init.c").write_text(INIT.replace("#include <unistd.h>", "#include <unistd.h>\n#include <termios.h>"))
        subprocess.run(["cc", "-static", "-O2", "-w", "-o", files / "init", work / "init.c"], check=True)
        with open(files / "exfat.ko", "wb") as out:
            subprocess.run(["zstd", "-dc", modules / "kernel/fs/exfat/exfat.ko.zst"], stdout=out, check=True)
        names = b"init\nexfat.ko\n"
        with open(work / "initrd", "wb") as out:
            subprocess.run(["cpio", "-o", "-H", "newc", "--quiet"], input=names, stdout=out, cwd=files, check=True)
        subprocess.run(["cargo", "build", "--release", "-q", "-p", "luneo-beam-files", "--example", "volume"], cwd=ROOT, check=True)
        tool = ROOT / "target/release/examples/volume"

        def linux(image, *args):
            command = ["qemu-system-x86_64", "-enable-kvm", "-cpu", "host", "-m", "512", "-kernel", modules / "vmlinuz", "-initrd", work / "initrd", "-nographic", "-no-reboot",
                       "-append", "console=ttyS0 quiet panic=-1 -- " + " ".join(args), "-drive", f"file={image},format=raw,if=virtio"]
            out = subprocess.run(command, stdin=subprocess.DEVNULL, capture_output=True, text=True, errors="replace", timeout=300).stdout.replace("\r", "")
            if "DONE\n" not in out or "exFAT-fs" in out:
                sys.exit(f"Linux: {out[-3000:]}")
            return sorted(line[4:] for line in out.splitlines() if line.startswith("SUM "))

        def beam(image, *args):
            return sorted(subprocess.run([tool, image, *args], check=True, capture_output=True, text=True).stdout.splitlines())

        def same(what, a, b):
            if a != b:
                sys.exit(f"{what}: " + "\n".join([f"- {x}" for x in a if x not in b][:9] + [f"+ {x}" for x in b if x not in a][:9]))
            print(f"{what}: {len(a)} files and folders")

        for cluster in ("512", "4K", "32K", "128K"):
            image = work / "image"
            with open(image, "wb") as f:
                f.truncate(200 << 20)
            subprocess.run(["mkfs.exfat", "-q", "-c", cluster, "-L", "TEST", image], check=True, stdout=subprocess.DEVNULL)
            same(f"clusters of {cluster}, written by Linux", linux(image, "write"), beam(image, "sums"))
            same(f"clusters of {cluster}, changed by Beam", beam(image, "work"), linux(image))
            fsck = subprocess.run(["fsck.exfat", "-n", image], capture_output=True, text=True)
            if fsck.returncode or "ERROR" in fsck.stdout + fsck.stderr:
                sys.exit(fsck.stdout + fsck.stderr)
    finally:
        shutil.rmtree(work, ignore_errors=True)


main()
