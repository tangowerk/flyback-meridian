#!/usr/bin/env python3
"""Says when a thread of a program was kept from a processor by others, or stood still for a disk: qemu_waits.py PID, one line for each time of more than
20 ms: when it was over (time.monotonic()) and how many ms it was. For tests of how long something in QEMU takes. Linux; ends with the program."""
import os
import sys
import time


def main():
    folder, threads, turn = f"/proc/{sys.argv[1]}/task", {}, 0
    while True:
        if turn % 50 == 0:
            try:
                names = os.listdir(folder)
            except OSError:
                return
            for name in names:
                if name not in threads:
                    try:
                        threads[name] = [os.open(f"{folder}/{name}/schedstat", os.O_RDONLY), None, os.open(f"{folder}/{name}/stat", os.O_RDONLY), None]
                    except OSError:
                        pass  # it has ended
        turn += 1
        for name, thread in list(threads.items()):
            try:
                waited = int(os.pread(thread[0], 100, 0).split()[1]) / 1e6
                state = os.pread(thread[2], 400, 0).rpartition(b")")[2].split()[0]
            except (OSError, IndexError):
                del threads[name]
                os.close(thread[0])
                os.close(thread[2])
                continue
            if thread[1] is not None and waited - thread[1] > 20:
                print(f"{time.monotonic():.3f} {waited - thread[1]:.0f}", flush=True)
            thread[1] = waited
            # D: a disk, or a page that has to come from one.
            now = time.monotonic()
            if state != b"D":
                if thread[3] and now - thread[3] > 0.02:
                    print(f"{now:.3f} {(now - thread[3]) * 1000:.0f} disk", flush=True)
                thread[3] = None
            elif not thread[3]:
                thread[3] = now
        time.sleep(0.005)


if __name__ == "__main__":
    main()
