"""Measure the offline terminal lab, including process startup, stdin and stdout."""
import argparse
import json
import math
import platform
import statistics
import subprocess
import time
from pathlib import Path

TAB_COUNTS = (1, 10, 30)
WARMUPS = 3


def fixture(n):
    if n not in TAB_COUNTS:
        raise ValueError("unsupported tab count")
    commands = ["documents"]
    rows = []

    def row(tabs, selected, page):
        rows.append(f"tabs={tabs} selected={selected} id={selected} address=nimbo://{page}")

    def page_of(index):
        return "documents" if index % 2 else "about"

    row(1, 1, "newtab")
    row(1, 1, "documents")
    for index in range(2, n + 1):
        commands.extend(("new", page_of(index)))
        row(index, index, "newtab")
        row(index, index, page_of(index))
    commands.extend(["next"] * 60)
    for step in range(1, 61):
        selected = (n - 1 + step) % n + 1
        row(n, selected, page_of(selected))
    script = ("\n".join(commands) + "\n").encode("ascii")
    if len(commands) > 128 or len(script) > 8192:
        raise ValueError("benchmark fixture exceeds lab limits")
    return script, "\n".join(rows) + "\n"


def sample_ms(binary, script, expected):
    start = time.perf_counter_ns()
    result = subprocess.run([str(binary), "--desktop-script"], input=script,
                            capture_output=True, timeout=5, shell=False)
    elapsed_ms = (time.perf_counter_ns() - start) / 1_000_000
    if (result.returncode or result.stderr or
            result.stdout.replace(b"\r\n", b"\n") != expected.encode("ascii")):
        raise ValueError("lab result differed from expected output or returned an error")
    return elapsed_ms


def summary(samples):
    result = {"samples": len(samples), "median_ms": statistics.median(samples),
              "min_ms": min(samples), "max_ms": max(samples)}
    if len(samples) >= 20:
        result["p95_ms"] = sorted(samples)[math.ceil(0.95 * len(samples)) - 1]
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, help="trusted, locally compiled nimbo-lab executable")
    parser.add_argument("--samples", type=int, default=30, choices=range(1, 31), metavar="1..30")
    args = parser.parse_args()
    cases = {n: fixture(n) for n in TAB_COUNTS}
    measured = {n: [] for n in TAB_COUNTS}
    try:
        binary = args.binary.resolve(strict=True)
        for cycle in range(WARMUPS + args.samples):
            for n, (script, expected) in cases.items():
                duration = sample_ms(binary, script, expected)
                if cycle >= WARMUPS:
                    measured[n].append(duration)
    except (OSError, ValueError, subprocess.TimeoutExpired) as error:
        parser.exit(1, f"Offline benchmark failed ({type(error).__name__}).\n")
    print(json.dumps({
        "scope": "offline CLI wall time including process and pipes",
        "os": platform.system(), "arch": platform.machine(), "discarded_warmups_per_case": WARMUPS,
        "p95_method": "nearest rank; shown with at least 20 samples",
        "cases": [{"tabs": n, "commands": len(cases[n][0].splitlines()), **summary(measured[n])}
                  for n in TAB_COUNTS],
    }, indent=2))


if __name__ == "__main__":
    main()
