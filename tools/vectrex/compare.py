#!/usr/bin/env python3
"""Compares the processor and the timers of crates/vectrex with those of another program, as a black box: random programs run in both, and all that they
write to memory must be the same. Wants `mame` and the ROM of the machine: compare.py BIOS [SEEDS]"""
import os, re, subprocess, sys, tempfile, zipfile

LUA = """
local cpu = manager.machine.devices[":maincpu"]
local space = cpu.spaces["program"]
local out = io.open(os.getenv("OUT"), "w")
tap = space:install_write_tap(0xc800, 0xcfff, "w", function(at, v) out:write(string.format("%04x %02x %d\\n", at, v, manager.machine.time:as_ticks(1500000))) end)
over = emu.add_machine_stop_notifier(function() out:close() end)
"""

root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
bios, seeds = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 4
bad = 0
for seed in range(1, seeds + 1):
    with tempfile.TemporaryDirectory() as d:
        os.makedirs(f"{d}/roms/vectrex")
        with zipfile.ZipFile(f"{d}/roms/vectrex.zip", "w") as z:
            z.write(bios, "exec_rom.bin")
        said = subprocess.run([f"{root}/target/release/examples/compare", bios, str(seed), f"{d}/t"], check=True, capture_output=True, text=True).stdout.strip()
        open(f"{d}/w.lua", "w").write(LUA)
        env = dict(os.environ, OUT=f"{d}/other.txt", HOME=d, SDL_VIDEODRIVER="dummy", SDL_AUDIODRIVER="dummy")
        run = subprocess.run(["mame", "vectrex", "-rompath", f"{d}/roms", "-cart", f"{d}/t.vec", "-video", "none", "-sound", "none", "-nothrottle", "-seconds_to_run", "14", "-skip_gameinfo", "-autoboot_script", f"{d}/w.lua", "-autoboot_delay", "0", "-noplugins", "-bios", "bios0"], cwd=d, env=env, capture_output=True, text=True)
        if not os.path.exists(f"{d}/other.txt"):
            sys.exit(run.stdout + run.stderr)
        ours = open(f"{d}/t.txt").read().splitlines()
        other = open(f"{d}/other.txt").read().splitlines()
        # Theirs has the start of the machine in front: ours begins behind the last byte of the memory that is filled.
        begin = next((i for i in range(len(other) - 1, 2, -1) if [o[:4] for o in other[i - 2:i + 1]] == ["cbef", "cbf0", "cbf1"]), -1) + 1
        other = [o.split() for o in other[begin:]]
        tests = []
        for line in ours:
            if line[0] == "#":
                tests.append((line, []))
            else:
                tests[-1][1].append(line.split())
        wrong, i, last, late = [], 0, None, 0
        for name, own in tests:
            theirs = other[i:i + len(own)]
            i += len(own)
            # The timer's own place isn't compared: when it was written says more.
            same = [t[:2] if t[0] != "c880" else t[:1] for t in theirs] == [o[:2] if o[0] != "c880" else o[:1] for o in own]
            times = [int(t[2]) - int(o[2]) for t, o in zip(theirs, own)]
            if last is None:
                last = times[0]
            # From one writing to the next as many cycles.
            pace = [t - l for t, l in zip(times, [last] + times)]
            last = times[-1] if times else last
            if not same or any(pace):
                wrong.append((name, theirs, own, pace))
            if [t[0] for t in theirs] != [o[0] for o in own]:
                break
        print(f"seed {seed}: {said}, {i} bytes, {len(wrong)} different")
        for name, theirs, own, pace in wrong[:int(os.getenv("SHOW", "8"))]:
            print(f"  {name}: later by {pace}")
            print("    there", " ".join(f"{t[0]}:{t[1]}" for t in theirs))
            print("    here ", " ".join(f"{t[0]}:{t[1]}" for t in own))
        bad += len(wrong)
sys.exit(bad > 0)
