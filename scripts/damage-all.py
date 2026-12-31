#!/usr/bin/env python3
"""Looks for harmful input (scripts/damage.sh) in all targets, on several processors: damage-all.py SECONDS PROCESSES [FOLDER] [TARGET...]

Each process takes one target for a few minutes and then the next one, so that those that still find new ways get more of the time. What they
find is shared between them and stays in FOLDER/TARGET (default: target/damage). Result: 1 if anything did harm."""
import pathlib
import random
import subprocess
import sys
import threading
import time

TURN = 300


def main():
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    seconds, processes = int(sys.argv[1]), int(sys.argv[2])
    folder = pathlib.Path(sys.argv[3] if len(sys.argv) > 3 else "target/damage")
    root = pathlib.Path(__file__).resolve().parent.parent
    subprocess.run([root / "scripts/damage.sh", "build"], check=True)
    host = subprocess.run(["rustc", "--print", "host-tuple"], check=True, capture_output=True, text=True).stdout.strip()
    program = root / "target" / host / "damage/luneo-beam-damage"
    targets = sys.argv[4:] or subprocess.run([program, "list"], check=True, capture_output=True, text=True).stdout.split()
    cases, news, lock = dict.fromkeys(targets, 0), dict.fromkeys(targets, 1.0), threading.Lock()
    waiting = list(targets)

    def count(target):
        return sum(1 for _ in (folder / target / "good").glob("*"))

    def work(number):
        seed = number * 100_000 + random.randrange(100_000)
        while (left := end - time.monotonic()) > 5:
            with lock:
                target = waiting.pop(0) if waiting else random.choices(targets, [news[t] for t in targets])[0]
            seed += 1
            before = count(target)
            done = subprocess.run(["nice", "-n", "19", program, target, str(int(min(TURN, left))), folder / target, str(seed)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
            with lock:
                # Half of it what was new now, and never nothing.
                news[target] = max(news[target] / 2 + (count(target) - before) / 2, 1.0)
                for line in done.stdout.splitlines():
                    if " cases in " in line:
                        cases[target] += int(line.split()[1])
                    print(line[:2000], flush=True)
                if done.returncode:
                    print(f"{target}: ended with {done.returncode}", flush=True)
                    # What it was doing is kept as harm.
                    subprocess.run([program, target, "0", folder / target, str(seed)], stdout=subprocess.DEVNULL)

    end = time.monotonic() + seconds
    threads = [threading.Thread(target=work, args=(n,)) for n in range(1, processes + 1)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    harm = 0
    print("\ntarget            cases  kept  harm")
    for t in targets:
        bad = [f.name for f in sorted((folder / t / "bad").glob("*")) if not f.name.endswith(".small")]
        harm += len(bad)
        print(f"{t:14} {cases[t]:>8}  {count(t):>4}  {len(bad)} {' '.join(bad)}")
    return harm > 0


if __name__ == "__main__":
    sys.exit(main())
