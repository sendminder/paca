"""Validate fixed-rate HTTP samples and print per-case Markdown tables."""
import argparse
import json
import math
from pathlib import Path
from statistics import median

CASES = [("GET", 0), ("POST 1 KiB", 1024), ("POST 64 KiB", 65536)]
LANGUAGES = ("Paca", "Go")


def check_sample(row, duration):
    for key in ("ok", "offered", "errors", "dropped", "target"):
        if type(row[key]) is not int or row[key] < 0:
            raise ValueError(f"invalid {key}")
    if row["target"] == 0 or row["target"] * duration != row["offered"]:
        raise ValueError("offered count disagrees with rate and duration")
    if row["offered"] != row["ok"] + row["errors"] + row["dropped"]:
        raise ValueError("missing or double-counted requests")
    if not math.isfinite(row["seconds"]) or row["seconds"] < duration or not math.isclose(
            row["success_per_second"], row["ok"] / row["seconds"]):
        raise ValueError("inconsistent throughput")
    bins = sorted((int(k), v) for k, v in row["latency_us"].items())
    if (any(k < 0 or type(v) is not int or v < 1 for k, v in bins)
            or sum(v for _, v in bins) != row["ok"]):
        raise ValueError("invalid latency histogram")
    for p in (50, 95, 99):
        rank = (row["ok"] * p + 99) // 100
        bucket = 0
        for bucket, count in bins:
            rank -= count
            if rank <= 0:
                break
        # The Go client's histogram truncates to whole microseconds.
        us = row[f"p{p}_ms"] * 1000
        if not bucket - 1e-6 <= us < bucket + 1 or (not row["ok"] and us):
            raise ValueError(f"p{p} disagrees with histogram")
    for key in ("dispatch_p99_ms", "started_p99_ms", "server_cpu_seconds"):
        if not math.isfinite(row[key]) or row[key] < 0:
            raise ValueError(f"invalid {key}")


def load(path):
    with path.open(encoding="utf-8") as fp:
        meta = json.loads(fp.readline())
        rows = [json.loads(line) for line in fp]
    if not 1 <= meta["repeats"] <= 100 or meta["seconds"] <= 0:
        raise ValueError("invalid run configuration")
    expected = {(lang, size, i) for lang in LANGUAGES for _, size in CASES
                for i in range(1, meta["repeats"] + 1)}
    rates = {}
    for row in rows:
        key = row["language"], row["size"], row["repeat"]
        if key not in expected:
            raise ValueError(f"duplicate or unexpected sample {key}")
        expected.remove(key)
        if rates.setdefault(row["size"], row["target"]) != row["target"]:
            raise ValueError(f"rate changed within case {row['size']}")
        check_sample(row, meta["seconds"])
    if expected:
        raise ValueError(f"missing {len(expected)} samples")
    return meta, rows


def summary(rows):
    print("| 요청 | 언어 | 성공/예약 | 미전송 | 오류 | p50 | p99 [최소, 최대] | 시작 후 p99 | 배정 p99 | CPU µs/성공 |")
    print("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|")
    for case, size in CASES:
        for language in LANGUAGES:
            group = [r for r in rows if r["language"] == language and r["size"] == size]

            def total(key):
                return sum(r[key] for r in group)

            def med(key):
                return median(r[key] for r in group)

            p99 = [r["p99_ms"] for r in group]
            if all(r["ok"] for r in group):
                cpu = median(r["server_cpu_seconds"] * 1e6 / r["ok"] for r in group)
                stats = (f"{med('p50_ms'):.3f} | {median(p99):.3f} [{min(p99):.3f}, {max(p99):.3f}] "
                         f"| {med('started_p99_ms'):.3f} | {med('dispatch_p99_ms'):.3f} | {cpu:.1f}")
            else:
                stats = "— | — | — | — | —"
            print(f"| {case} | {language} | {total('ok')}/{total('offered')} | "
                  f"{total('dropped')} | {total('errors')} | {stats} |")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("files", nargs="+", type=Path)
    args = parser.parse_args()
    for path in args.files:
        try:
            meta, rows = load(path)
        except (ValueError, KeyError, TypeError, AttributeError, OSError) as err:
            parser.error(f"{path}: {err}")
        print(f"### 부하 발생기 작업 {meta['workers']}개\n")
        summary(rows)
        print()


if __name__ == "__main__":
    main()
